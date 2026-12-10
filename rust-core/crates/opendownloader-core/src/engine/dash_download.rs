//! Unduhan DASH: MPD -> track video/audio -> segmen paralel di `<dest>.odparts/` -> satu MP4.
//!
//! Tiap track (init + segmen fMP4) digabung langsung. Satu track menjadi hasil akhir apa adanya;
//! video + audio digabung ffmpeg tanpa transcode (`-c copy`). ffmpeg dicek SEBELUM mengunduh,
//! supaya tidak ada gigabyte yang terbuang untuk hasil yang pasti gagal dirakit.
//! Segmen, resume, dan pembersihan memakai mesin yang sama dengan HLS (`hls_download`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sha2::{Digest, Sha256};
use tokio::task::spawn_blocking;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::hls_download::{
    concat_files, fetch_bytes, find_ffmpeg, non_empty_len, parts_dir, prepare_dir, segment_path, sniff_container,
    write_atomically, Container, HlsJob, MAX_PLAYLIST_BYTES, MAX_SEGMENT_BYTES,
};
use super::{join_error, part_path, Engine, Outcome, Progress};
use crate::dash::{self, DashPlan};
use crate::error::{Error, Result};
use crate::hls::HlsSegment;

fn fingerprint(manifest_url: &Url, plan: &DashPlan) -> String {
    let mut hasher = Sha256::new();
    hasher.update(manifest_url.as_str());
    for (t, track) in plan.tracks.iter().enumerate() {
        hasher.update(format!("\ntrack{t}:{:?}", track.kind));
        if let Some(init) = &track.init {
            hasher.update(b"\ninit:");
            hasher.update(init.as_str());
        }
        for url in &track.segments {
            hasher.update(b"\n");
            hasher.update(url.as_str());
        }
    }
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn init_path(dir: &Path, track: usize) -> PathBuf {
    dir.join(format!("init-{track}.seg"))
}

impl Engine {
    /// ffmpeg yang benar-benar ada (dari konfigurasi atau pencarian otomatis).
    pub(super) fn usable_ffmpeg(&self) -> Option<PathBuf> {
        self.cfg.ffmpeg.clone().or_else(find_ffmpeg).filter(|p| p.is_file())
    }

    pub(super) async fn download_dash(&self, job: HlsJob, progress: Arc<Progress>, cancel: CancellationToken) -> Result<Outcome> {
        progress.set_resumable(true); // potongan yang sudah terunduh disimpan saat dijeda
        let HlsJob { request, dest_key, headers, expected_sha256 } = job;
        let dest = request.dest.clone();
        progress.set_total(None);
        progress.set_downloaded(0);
        progress.clear_segments();

        let start = Url::parse(&request.url).map_err(|_| Error::InvalidRequest("URL manifest tidak valid".to_owned()))?;
        let Some(manifest) =
            fetch_bytes(&self.client, &start, &headers, MAX_PLAYLIST_BYTES, self.cfg.max_retries, self.cfg.retry_base_delay, &cancel).await?
        else {
            return Ok(Outcome::Stopped);
        };
        let plan = dash::parse(&manifest.final_url, &manifest.body, self.max_height_for(&request))?;

        let ffmpeg = if plan.tracks.len() > 1 {
            Some(self.usable_ffmpeg().ok_or_else(|| {
                Error::Unsupported("ffmpeg diperlukan untuk menggabungkan video dan audio DASH (brew install ffmpeg)".to_owned())
            })?)
        } else {
            None
        };

        let dir = parts_dir(&dest);
        {
            let (dir, print) = (dir.clone(), fingerprint(&manifest.final_url, &plan));
            spawn_blocking(move || prepare_dir(&dir, &print)).await.map_err(join_error)??;
        }

        // Semua segmen semua track dalam satu daftar dengan indeks unik, supaya satu pool unduhan
        // dan satu perkiraan ukuran melayani semuanya.
        let mut segments: Vec<HlsSegment> = Vec::new();
        let mut layout: Vec<Vec<usize>> = Vec::new();
        for track in &plan.tracks {
            let mut indices = Vec::with_capacity(track.segments.len());
            for url in &track.segments {
                let index = segments.len();
                indices.push(index);
                segments.push(HlsSegment { index, sequence: index as u64, url: url.clone(), duration: 0.0, key: None });
            }
            layout.push(indices);
        }

        for (t, track) in plan.tracks.iter().enumerate() {
            let Some(init) = &track.init else { continue };
            let path = init_path(&dir, t);
            if non_empty_len(&path).is_some() {
                continue;
            }
            let Some(fetched) =
                fetch_bytes(&self.client, init, &headers, MAX_SEGMENT_BYTES, self.cfg.max_retries, self.cfg.retry_base_delay, &cancel).await?
            else {
                return Ok(Outcome::Stopped);
            };
            let len = spawn_blocking(move || -> Result<u64> {
                write_atomically(&path, &fetched.body)?;
                Ok(fetched.body.len() as u64)
            })
            .await
            .map_err(join_error)??;
            progress.add(len);
        }

        if !self.download_segments(&segments, &dir, HashMap::new(), &headers, &progress, &cancel).await? {
            return Ok(Outcome::Stopped);
        }

        // Perakitan: tiap track menjadi satu fMP4 utuh.
        let part = part_path(&dest);
        let mut track_files: Vec<PathBuf> = Vec::new();
        for (t, track) in plan.tracks.iter().enumerate() {
            let mut inputs: Vec<PathBuf> = Vec::new();
            if track.init.is_some() {
                inputs.push(init_path(&dir, t));
            }
            inputs.extend(layout[t].iter().map(|&i| segment_path(&dir, i)));
            let out = if plan.tracks.len() == 1 { part.clone() } else { dir.join(format!("track-{t}.mp4")) };
            let (inputs, target) = (inputs, out.clone());
            spawn_blocking(move || -> Result<()> {
                match sniff_container(&inputs[0])? {
                    Container::Fmp4 => {}
                    Container::Ts => {
                        return Err(Error::InvalidResponse("segmen DASH bukan fMP4 (ISO-BMFF)".to_owned()));
                    }
                }
                concat_files(&inputs, &target)?;
                Ok(())
            })
            .await
            .map_err(join_error)??;
            track_files.push(out);
        }

        if let Some(ffmpeg) = ffmpeg {
            self.mux_tracks(&ffmpeg, &track_files, &part, &cancel).await.inspect_err(|_| {
                let _ = std::fs::remove_file(&part);
            })?;
        }

        self.finish_assembled(dest.clone(), part, &dest, dest_key, headers, expected_sha256, &request.url, &progress).await
    }

    /// Gabungkan video (track 0) dan audio (track 1) ke `output` tanpa transcode.
    async fn mux_tracks(&self, ffmpeg: &Path, inputs: &[PathBuf], output: &Path, cancel: &CancellationToken) -> Result<()> {
        let mut command = tokio::process::Command::new(ffmpeg);
        command.args(["-nostdin", "-y", "-loglevel", "error"]);
        for input in inputs {
            command.arg("-i").arg(input);
        }
        command
            .args(["-map", "0:v:0", "-map", "1:a:0", "-c", "copy", "-movflags", "+faststart", "-f", "mp4"])
            .arg(output)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let child = command.spawn().map_err(|e| Error::Io(std::io::Error::other(format!("ffmpeg tidak bisa dijalankan: {e}"))))?;
        let finished = tokio::select! {
            out = child.wait_with_output() => out,
            _ = cancel.cancelled() => return Err(Error::Network("dibatalkan saat merakit MP4".to_owned())),
        };
        let out = finished.map_err(Error::Io)?;
        if out.status.success() && std::fs::metadata(output).is_ok_and(|m| m.len() > 0) {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        let tail: String = stderr.trim().chars().rev().take(300).collect::<Vec<_>>().into_iter().rev().collect();
        Err(Error::Io(std::io::Error::other(format!("ffmpeg gagal menggabungkan video dan audio: {tail}"))))
    }
}
