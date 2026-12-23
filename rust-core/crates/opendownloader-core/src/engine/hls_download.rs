//! Unduhan HLS: playlist -> segmen paralel di `<dest>.odparts/` -> dirakit menjadi MP4 (atau TS).
//!
//! Tiap segmen ditulis utuh ke `NNNNNN.seg` (lewat `.part` lalu rename), jadi resume cukup
//! melewati berkas yang sudah ada. Playlist yang berubah (sidik jari beda) membuang folder lama.
//! fMP4 digabung langsung; TS diubah ke MP4 dengan ffmpeg kalau ada, kalau tidak menjadi `.ts`.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::header::{ACCEPT_ENCODING, CONTENT_RANGE, RANGE};
use sha2::{Digest, Sha256};
use tokio::task::{spawn_blocking, JoinSet};
use tokio_util::sync::CancellationToken;
use url::Url;

use super::{backoff, join_error, part_path, DownloadRequest, Engine, Job, Outcome, Progress};
use crate::crypto::decrypt_aes128_cbc;
use crate::error::{Error, Result};
use crate::hls::{self, HlsSegment, MediaPlan, Parsed};
use crate::http::RequestHeaders;
use crate::probe::{parse_content_range, ProbeInfo};

pub(super) const MAX_PLAYLIST_BYTES: usize = 8 * 1024 * 1024;
const MAX_KEY_BYTES: usize = 1024;
/// Batas permintaan lanjutan untuk satu respons yang dipotong-potong server (206).
const MAX_PARTS_PER_RESPONSE: usize = 1024;
pub(super) const MAX_SEGMENT_BYTES: usize = 256 * 1024 * 1024;

/// Permintaan unduhan stream (HLS atau DASH) yang sudah divalidasi.
pub(super) struct HlsJob {
    pub(super) request: DownloadRequest,
    pub(super) dest_key: String,
    pub(super) headers: RequestHeaders,
    pub(super) expected_sha256: Option<String>,
}

impl HlsJob {
    pub(super) fn new(
        request: DownloadRequest,
        dest_key: String,
        headers: RequestHeaders,
        expected_sha256: Option<String>,
    ) -> Self {
        HlsJob { request, dest_key, headers, expected_sha256 }
    }
}

/// Folder kerja segmen untuk `dest`.
pub fn parts_dir(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".odparts");
    dest.with_file_name(name)
}

/// Hapus folder segmen dan sisa rakitan untuk `dest` (idempoten).
pub(super) fn remove_leftovers(dest: &Path) -> Result<()> {
    match std::fs::remove_dir_all(parts_dir(dest)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    // Rakitan TS tanpa ffmpeg berakhir sebagai `<nama>.ts`; sisa parsialnya ikut dibersihkan.
    match std::fs::remove_file(part_path(&dest.with_extension("ts"))) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

// ---------------------------------------------------------------- ffmpeg

/// Berkas executable bernama `name` di salah satu `dirs`.
pub fn find_executable(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    dirs.iter().map(|d| d.join(name)).find(|p| {
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

/// ffmpeg dari `OPENDOWNLOADER_FFMPEG`, PATH, lalu lokasi Homebrew (aplikasi GUI tidak mewarisi
/// PATH shell, jadi lokasi umum dicoba juga).
pub fn find_ffmpeg() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("OPENDOWNLOADER_FFMPEG").map(PathBuf::from) {
        return explicit.is_file().then_some(explicit);
    }
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    find_executable("ffmpeg", &dirs)
}

// ---------------------------------------------------------------- pengambilan

pub(super) struct Fetched {
    pub(super) final_url: Url,
    pub(super) body: Vec<u8>,
}

/// Satu GET utuh. Sebagian CDN membalas 206 walau `Range` tidak diminta, dan isinya bisa seluruh
/// berkas atau hanya potongan awal; potongan diteruskan dengan `Range` sampai ukurannya lengkap.
async fn fetch_whole(client: &reqwest::Client, url: &Url, headers: &RequestHeaders, max_bytes: usize) -> Result<Fetched> {
    let invalid = |what: &str| Error::InvalidResponse(format!("HLS response: {what}"));
    let mut body = Vec::new();
    let mut expected_total = None;
    for _ in 0..MAX_PARTS_PER_RESPONSE {
        let offset = body.len() as u64;
        let mut request = headers.apply(client.get(url.clone())).header(ACCEPT_ENCODING, "identity");
        if offset > 0 {
            request = request.header(RANGE, format!("bytes={offset}-"));
        }
        let response = request.send().await.map_err(Error::from_reqwest)?;
        let part = match response.status().as_u16() {
            // 200 selalu berisi seluruh berkas, juga kalau `Range` lanjutan diabaikan.
            200 => {
                body.clear();
                None
            }
            206 => {
                let range = response
                    .headers()
                    .get(CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .and_then(parse_content_range)
                    .ok_or_else(|| invalid("invalid Content-Range in a 206 response"))?;
                let total = range.total.ok_or_else(|| invalid("206 response without a full size"))?;
                if range.start != offset || expected_total.is_some_and(|t| t != total) {
                    return Err(invalid("206 parts do not line up"));
                }
                expected_total = Some(total);
                Some((range.end - range.start + 1, total))
            }
            code => return Err(Error::HttpStatus(code)),
        };
        let final_url = response.url().clone();
        let before = body.len();
        let mut stream = std::pin::pin!(response.bytes_stream());
        while let Some(chunk) = stream.next().await {
            body.extend_from_slice(&chunk.map_err(Error::from_reqwest)?);
            if body.len() > max_bytes {
                return Err(invalid("exceeds the size limit"));
            }
        }
        match part {
            None => return Ok(Fetched { final_url, body }),
            Some((len, total)) => {
                if (body.len() - before) as u64 != len {
                    return Err(invalid("206 body does not match its Content-Range"));
                }
                if body.len() as u64 == total {
                    return Ok(Fetched { final_url, body });
                }
            }
        }
    }
    Err(invalid("too many 206 parts"))
}

/// GET dengan retry untuk kegagalan sementara. `Ok(None)` = dibatalkan.
pub(super) async fn fetch_bytes(
    client: &reqwest::Client,
    url: &Url,
    headers: &RequestHeaders,
    max_bytes: usize,
    retries: u32,
    base_delay: Duration,
    cancel: &CancellationToken,
) -> Result<Option<Fetched>> {
    let mut failures = 0u32;
    loop {
        let outcome = tokio::select! {
            r = fetch_whole(client, url, headers, max_bytes) => r,
            _ = cancel.cancelled() => return Ok(None),
        };
        match outcome {
            Ok(fetched) => return Ok(Some(fetched)),
            Err(e) if e.is_retryable() && failures < retries => {
                failures += 1;
                tokio::select! {
                    _ = tokio::time::sleep(backoff(base_delay, failures)) => {}
                    _ = cancel.cancelled() => return Ok(None),
                }
            }
            Err(e) => return Err(e),
        }
    }
}

struct Stats {
    completed: AtomicUsize,
    bytes: AtomicU64,
}

struct SegmentContext {
    client: reqwest::Client,
    headers: RequestHeaders,
    dir: PathBuf,
    keys: HashMap<Url, [u8; 16]>,
    progress: Arc<Progress>,
    stats: Stats,
    total_segments: usize,
    retries: u32,
    base_delay: Duration,
    stop: CancellationToken,
}

pub(super) fn segment_path(dir: &Path, index: usize) -> PathBuf {
    dir.join(format!("{index:06}.seg"))
}

pub(super) fn non_empty_len(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().filter(|m| m.is_file() && m.len() > 0).map(|m| m.len())
}

impl SegmentContext {
    /// Ambil, dekripsi (kalau perlu), dan simpan satu segmen secara atomik.
    async fn fetch_segment(&self, seg: &HlsSegment) -> Result<()> {
        let path = segment_path(&self.dir, seg.index);
        if non_empty_len(&path).is_some() {
            return Ok(());
        }
        let Some(fetched) =
            fetch_bytes(&self.client, &seg.url, &self.headers, MAX_SEGMENT_BYTES, self.retries, self.base_delay, &self.stop).await?
        else {
            return Ok(());
        };
        let decryption = seg.key.as_ref().map(|k| (self.keys[&k.url], hls::iv_for(k, seg.sequence)));
        let len = spawn_blocking(move || -> Result<u64> {
            let data = match decryption {
                Some((key, iv)) => decrypt_aes128_cbc(&fetched.body, &key, &iv)?,
                None => fetched.body,
            };
            write_atomically(&path, &data)?;
            Ok(data.len() as u64)
        })
        .await
        .map_err(join_error)??;

        self.progress.add(len);
        let done = self.stats.completed.fetch_add(1, Ordering::Relaxed) + 1;
        let bytes = self.stats.bytes.fetch_add(len, Ordering::Relaxed) + len;
        // Perkiraan ukuran akhir dari rata-rata segmen yang sudah selesai.
        let estimate = (bytes as u128 * self.total_segments as u128 / done as u128) as u64;
        self.progress.set_total(Some(estimate.max(self.progress.downloaded())));
        Ok(())
    }
}

pub(super) fn write_atomically(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("part");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(data)?;
    file.sync_data()?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

fn fingerprint(media_url: &Url, plan: &MediaPlan) -> String {
    let mut hasher = Sha256::new();
    hasher.update(media_url.as_str());
    if let Some(init) = &plan.init {
        hasher.update(b"\ninit:");
        hasher.update(init.url.as_str());
    }
    for seg in &plan.segments {
        hasher.update(b"\n");
        hasher.update(seg.url.as_str());
        if let Some(k) = &seg.key {
            hasher.update(b"|");
            hasher.update(k.url.as_str());
        }
    }
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Siapkan folder segmen; folder dari playlist yang berbeda dibuang.
pub(super) fn prepare_dir(dir: &Path, fingerprint: &str) -> Result<()> {
    let id_path = dir.join("plan.id");
    let same = std::fs::read_to_string(&id_path).is_ok_and(|s| s.trim() == fingerprint);
    if !same {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        std::fs::create_dir_all(dir)?;
        std::fs::write(&id_path, fingerprint)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- perakitan

pub(super) enum Container {
    Ts,
    Fmp4,
}

pub(super) fn sniff_container(first_segment: &Path) -> Result<Container> {
    use std::io::Read;
    let mut head = [0u8; 12];
    let n = std::fs::File::open(first_segment)?.read(&mut head)?;
    let head = &head[..n];
    if head.first() == Some(&0x47) {
        return Ok(Container::Ts);
    }
    if head.len() >= 8 && matches!(&head[4..8], b"ftyp" | b"styp" | b"moof" | b"moov" | b"sidx") {
        return Ok(Container::Fmp4);
    }
    Err(Error::InvalidResponse("unknown HLS segment format (neither TS nor fMP4)".to_owned()))
}

/// Gabungkan berkas berurutan ke `out`, lalu fsync. Mengembalikan jumlah byte.
pub(super) fn concat_files(inputs: &[PathBuf], out: &Path) -> Result<u64> {
    let mut writer = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(out)?);
    let mut total = 0;
    for input in inputs {
        total += std::io::copy(&mut std::fs::File::open(input)?, &mut writer)?;
    }
    writer.flush()?;
    writer.get_ref().sync_all()?;
    Ok(total)
}

impl Engine {
    pub(super) async fn download_hls(
        &self,
        job: HlsJob,
        progress: Arc<Progress>,
        cancel: CancellationToken,
    ) -> Result<Outcome> {
        progress.set_resumable(true); // potongan yang sudah terunduh disimpan saat dijeda
        let HlsJob { request, dest_key, headers, expected_sha256 } = job;
        let dest = request.dest.clone();
        progress.set_total(None);
        progress.set_downloaded(0);
        progress.clear_segments();

        let start = Url::parse(&request.url).map_err(|_| Error::InvalidRequest("invalid playlist URL".to_owned()))?;
        let Some((media_url, plan)) = self.resolve_media_plan(&start, &headers, self.max_height_for(&request), &cancel).await? else {
            return Ok(Outcome::Stopped);
        };

        let dir = parts_dir(&dest);
        {
            let (dir, print) = (dir.clone(), fingerprint(&media_url, &plan));
            spawn_blocking(move || prepare_dir(&dir, &print)).await.map_err(join_error)??;
        }

        // Kunci AES: diambil sekali per URL sebelum segmen mulai.
        let mut keys: HashMap<Url, [u8; 16]> = HashMap::new();
        let key_urls = plan.segments.iter().filter_map(|s| s.key.as_ref()).chain(plan.init.iter().filter_map(|i| i.key.as_ref()));
        for key in key_urls {
            if keys.contains_key(&key.url) {
                continue;
            }
            let Some(fetched) = fetch_bytes(&self.client, &key.url, &headers, MAX_KEY_BYTES, self.cfg.max_retries, self.cfg.retry_base_delay, &cancel).await? else {
                return Ok(Outcome::Stopped);
            };
            let bytes: [u8; 16] = fetched
                .body
                .as_slice()
                .try_into()
                .map_err(|_| Error::InvalidResponse("an AES-128 key must be 16 bytes".to_owned()))?;
            keys.insert(key.url.clone(), bytes);
        }

        if let Some(init) = &plan.init {
            let path = dir.join("init.seg");
            if non_empty_len(&path).is_none() {
                let Some(fetched) = fetch_bytes(&self.client, &init.url, &headers, MAX_SEGMENT_BYTES, self.cfg.max_retries, self.cfg.retry_base_delay, &cancel).await? else {
                    return Ok(Outcome::Stopped);
                };
                let decryption = init.key.as_ref().map(|k| (keys[&k.url], hls::iv_for(k, plan.segments[0].sequence)));
                let len = spawn_blocking(move || -> Result<u64> {
                    let data = match decryption {
                        Some((key, iv)) => decrypt_aes128_cbc(&fetched.body, &key, &iv)?,
                        None => fetched.body,
                    };
                    write_atomically(&path, &data)?;
                    Ok(data.len() as u64)
                })
                .await
                .map_err(join_error)??;
                progress.add(len);
            }
        }

        if !self.download_segments(&plan.segments, &dir, keys, &headers, &progress, &cancel).await? {
            return Ok(Outcome::Stopped);
        }
        self.assemble_hls(&plan, &dest, dest_key, headers, expected_sha256, &request.url, &progress, &cancel).await
    }

    /// Unduh semua `segments` yang belum ada di `dir`, paralel (maksimal `max_segments`), dan tambahkan
    /// byte yang sudah ada ke kemajuan (resume). `Ok(true)` = lengkap, `Ok(false)` = dihentikan oleh
    /// `cancel` sebelum lengkap. Dipakai HLS dan DASH.
    pub(super) async fn download_segments(
        &self,
        segments: &[HlsSegment],
        dir: &Path,
        keys: HashMap<Url, [u8; 16]>,
        headers: &RequestHeaders,
        progress: &Arc<Progress>,
        cancel: &CancellationToken,
    ) -> Result<bool> {
        let stop = cancel.child_token();
        let ctx = Arc::new(SegmentContext {
            client: self.client.clone(),
            headers: headers.clone(),
            dir: dir.to_owned(),
            keys,
            progress: Arc::clone(progress),
            stats: Stats { completed: AtomicUsize::new(0), bytes: AtomicU64::new(0) },
            total_segments: segments.len(),
            retries: self.cfg.max_retries,
            base_delay: self.cfg.retry_base_delay,
            stop: stop.clone(),
        });

        // Kemajuan dari segmen yang sudah ada (resume).
        let mut already: u64 = 0;
        let mut pending: Vec<&HlsSegment> = Vec::new();
        for seg in segments {
            match non_empty_len(&segment_path(dir, seg.index)) {
                Some(len) => {
                    already += len;
                    ctx.stats.completed.fetch_add(1, Ordering::Relaxed);
                    ctx.stats.bytes.fetch_add(len, Ordering::Relaxed);
                }
                None => pending.push(seg),
            }
        }
        progress.add(already);

        // Segmen diunduh paralel, tetap berurutan menurut indeks, maksimal `max_segments` sekaligus.
        let limit = self.cfg.max_segments.clamp(1, 32) as usize;
        let mut set: JoinSet<Result<()>> = JoinSet::new();
        let mut first_error: Option<Error> = None;
        for seg in pending {
            while set.len() >= limit {
                match set.join_next().await {
                    Some(Ok(Ok(()))) => {}
                    Some(Ok(Err(e))) => { first_error.get_or_insert(e); stop.cancel(); }
                    Some(Err(e)) => { first_error.get_or_insert(join_error(e)); stop.cancel(); }
                    None => break,
                }
            }
            if stop.is_cancelled() {
                break;
            }
            let (ctx, seg) = (Arc::clone(&ctx), seg.clone());
            set.spawn(async move { ctx.fetch_segment(&seg).await });
        }
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok(Ok(())) => {}
                Ok(Err(e)) => { first_error.get_or_insert(e); stop.cancel(); }
                Err(e) => { first_error.get_or_insert(join_error(e)); stop.cancel(); }
            }
        }
        if let Some(e) = first_error {
            return Err(e);
        }
        if segments.iter().all(|s| non_empty_len(&segment_path(dir, s.index)).is_some()) {
            return Ok(true);
        }
        if cancel.is_cancelled() {
            Ok(false)
        } else {
            Err(Error::Network("the download stopped before it was complete".to_owned()))
        }
    }

    /// Master playlist -> rendisi terpilih -> media playlist. `None` = dibatalkan.
    async fn resolve_media_plan(
        &self,
        start: &Url,
        headers: &RequestHeaders,
        max_height: Option<u64>,
        cancel: &CancellationToken,
    ) -> Result<Option<(Url, MediaPlan)>> {
        let fetch = |url: Url| async move {
            fetch_bytes(&self.client, &url, headers, MAX_PLAYLIST_BYTES, self.cfg.max_retries, self.cfg.retry_base_delay, cancel).await
        };
        let Some(first) = fetch(start.clone()).await? else { return Ok(None) };
        match hls::parse(&first.final_url, &first.body)? {
            Parsed::Media(plan) => Ok(Some((first.final_url, plan))),
            Parsed::Master(variants) => {
                let chosen = hls::pick_variant(&variants, max_height)
                    .ok_or_else(|| Error::InvalidResponse("master playlist has no renditions".to_owned()))?;
                if chosen.needs_separate_audio {
                    return Err(Error::Unsupported("separate audio (EXT-X-MEDIA with a URI); this rendition cannot be merged".to_owned()));
                }
                let Some(second) = fetch(chosen.url.clone()).await? else { return Ok(None) };
                match hls::parse(&second.final_url, &second.body)? {
                    Parsed::Media(plan) => Ok(Some((second.final_url, plan))),
                    Parsed::Master(_) => Err(Error::InvalidResponse("the rendition playlist is another master playlist".to_owned())),
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn assemble_hls(
        &self,
        plan: &MediaPlan,
        dest: &Path,
        dest_key: String,
        headers: RequestHeaders,
        expected_sha256: Option<String>,
        url: &str,
        progress: &Arc<Progress>,
        cancel: &CancellationToken,
    ) -> Result<Outcome> {
        let dir = parts_dir(dest);
        let mut inputs: Vec<PathBuf> = Vec::new();
        if plan.init.is_some() {
            inputs.push(dir.join("init.seg"));
        }
        inputs.extend(plan.segments.iter().map(|s| segment_path(&dir, s.index)));

        let container = {
            let first = inputs[0].clone();
            spawn_blocking(move || sniff_container(&first)).await.map_err(join_error)??
        };

        let (final_dest, part) = match container {
            Container::Fmp4 => {
                let part = part_path(dest);
                let (inputs, out) = (inputs.clone(), part.clone());
                spawn_blocking(move || concat_files(&inputs, &out)).await.map_err(join_error)??;
                (dest.to_owned(), part)
            }
            Container::Ts => {
                let all_ts = dir.join("all.ts");
                let (inputs, out) = (inputs.clone(), all_ts.clone());
                spawn_blocking(move || concat_files(&inputs, &out)).await.map_err(join_error)??;

                let mp4_part = part_path(dest);
                if self.remux_to_mp4(&all_ts, &mp4_part, cancel).await? {
                    (dest.to_owned(), mp4_part)
                } else {
                    // Tanpa ffmpeg (atau gagal): TS mentah dengan nama yang jujur.
                    let _ = std::fs::remove_file(&mp4_part);
                    let ts_dest = dest.with_extension("ts");
                    let part = part_path(&ts_dest);
                    std::fs::rename(&all_ts, &part)?;
                    progress.set_final_path(ts_dest.clone());
                    (ts_dest, part)
                }
            }
        };

        self.finish_assembled(final_dest, part, dest, dest_key, headers, expected_sha256, url, progress).await
    }

    /// Berkas `part` sudah utuh: fsync, verifikasi SHA-256 (kalau diminta), rename atomik ke
    /// `final_dest`, lalu bersihkan folder segmen milik `dest`. Dipakai HLS dan DASH.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn finish_assembled(
        &self,
        final_dest: PathBuf,
        part: PathBuf,
        dest: &Path,
        dest_key: String,
        headers: RequestHeaders,
        expected_sha256: Option<String>,
        url: &str,
        progress: &Arc<Progress>,
    ) -> Result<Outcome> {
        let job = Job {
            url: url.to_owned(),
            dest: final_dest,
            dest_key,
            headers,
            expected_sha256,
            info: ProbeInfo { final_url: url.to_owned(), total: None, accepts_ranges: false, validator: None, content_type: None, is_web_page: false },
        };
        let file = Arc::new(std::fs::OpenOptions::new().read(true).write(true).open(&part)?);
        let outcome = self.finalize(&job, &file, &part, None, None).await?;
        // Remux ke MP4 mengubah ukuran; kartu harus menampilkan ukuran berkas akhir.
        if let Outcome::Completed { bytes } = outcome {
            progress.set_total(Some(bytes));
            progress.set_downloaded(bytes);
        }
        let _ = remove_leftovers(dest);
        Ok(outcome)
    }

    /// Ubah `input` (TS) menjadi MP4 di `output`. `false` kalau ffmpeg tidak ada atau gagal.
    async fn remux_to_mp4(&self, input: &Path, output: &Path, cancel: &CancellationToken) -> Result<bool> {
        let Some(ffmpeg) = self.cfg.ffmpeg.clone().or_else(find_ffmpeg) else { return Ok(false) };
        let mut command = tokio::process::Command::new(ffmpeg);
        command
            .args(["-nostdin", "-y", "-loglevel", "error", "-i"])
            .arg(input)
            .args(["-c", "copy", "-bsf:a", "aac_adtstoasc", "-movflags", "+faststart", "-f", "mp4"])
            .arg(output)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        let Ok(mut child) = command.spawn() else { return Ok(false) };
        let status = tokio::select! {
            status = child.wait() => status,
            _ = cancel.cancelled() => {
                let _ = child.kill().await;
                return Err(Error::Network("cancelled while assembling the MP4".to_owned()));
            }
        };
        Ok(status.is_ok_and(|s| s.success()) && std::fs::metadata(output).is_ok_and(|m| m.len() > 0))
    }
}
