mod support;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use opendownloader_core::engine::{parts_dir, DownloadRequest, Engine, EngineConfig, Outcome, Progress};
use opendownloader_core::error::Error;
use opendownloader_core::storage::Store;
use support::{ServerConfig, TestServer};
use tokio_util::sync::CancellationToken;

const NO_FFMPEG: &str = "/nonexistent/ffmpeg";
const MPD: &str = "application/dash+xml";

struct Harness {
    dir: tempfile::TempDir,
    engine: Arc<Engine>,
    server: TestServer,
}

fn config(ffmpeg: Option<PathBuf>) -> EngineConfig {
    EngineConfig {
        max_segments: 4,
        retry_base_delay: Duration::from_millis(10),
        max_retries: 3,
        checkpoint_interval: Duration::from_millis(20),
        ffmpeg,
        ..EngineConfig::default()
    }
}

impl Harness {
    async fn new(server: ServerConfig, ffmpeg: Option<PathBuf>) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("state.db")).unwrap());
        Harness { engine: Arc::new(Engine::new(config(ffmpeg), store).unwrap()), server: TestServer::start(server).await, dir }
    }

    fn dest(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    async fn run(&self, path: &str, name: &str) -> (Result<Outcome, Error>, Arc<Progress>) {
        let request = DownloadRequest { url: self.server.url(path), dest: self.dest(name), headers: vec![], expected_sha256: None, max_height: None, audio: None };
        let progress = Arc::new(Progress::default());
        let result = self.engine.download(request, Arc::clone(&progress), CancellationToken::new()).await;
        (result, progress)
    }

    fn hits(&self, prefix: &str) -> usize {
        self.server.requests().iter().filter(|r| r.method == "GET" && r.path.starts_with(prefix)).count()
    }
}

fn mpd(attrs: &str, body: &str) -> String {
    format!(r#"<?xml version="1.0"?><MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" {attrs}>{body}</MPD>"#)
}

fn video_set(extra: &str) -> String {
    format!(
        r#"<AdaptationSet contentType="video" mimeType="video/mp4">{extra}
  <SegmentTemplate timescale="1000" duration="4000" startNumber="1" initialization="v/init.mp4" media="v/seg$Number$.m4s"/>
  <Representation id="v1" bandwidth="1000000" height="360"/>
</AdaptationSet>"#
    )
}

const AUDIO_SET: &str = r#"<AdaptationSet contentType="audio" mimeType="audio/mp4">
  <SegmentTemplate timescale="1000" duration="4000" startNumber="1" initialization="a/init.mp4" media="a/seg$Number$.m4s"/>
  <Representation id="a1" bandwidth="64000"/>
</AdaptationSet>"#;

fn fmp4_init() -> Vec<u8> {
    let mut v = vec![0, 0, 0, 0x18];
    v.extend_from_slice(b"ftypiso5\0\0\0\x01iso5dash");
    v.extend((0..500).map(|i| (i % 97) as u8));
    v
}

fn fmp4_fragment(seed: u8) -> Vec<u8> {
    let mut v = vec![0, 0, 0, 0x10];
    v.extend_from_slice(b"moof");
    v.extend((0..30_000).map(|i| (i as u8).wrapping_mul(seed)));
    v
}

fn video_routes(cfg: ServerConfig) -> (ServerConfig, Vec<u8>) {
    let (init, a, b, c) = (fmp4_init(), fmp4_fragment(3), fmp4_fragment(5), fmp4_fragment(7));
    let expected = [init.clone(), a.clone(), b.clone(), c.clone()].concat();
    let cfg = cfg
        .with_route("/v/init.mp4", init, "video/mp4")
        .with_route("/v/seg1.m4s", a, "video/iso.segment")
        .with_route("/v/seg2.m4s", b, "video/iso.segment")
        .with_route("/v/seg3.m4s", c, "video/iso.segment");
    (cfg, expected)
}

// ---------------------------------------------------------------- perakitan

#[tokio::test(flavor = "multi_thread")]
async fn a_single_video_track_is_assembled_without_ffmpeg() {
    let manifest = mpd(r#"mediaPresentationDuration="PT12S""#, &format!("<Period>{}</Period>", video_set("")));
    // BaseURL "/" membuat "v/seg1.m4s" menjadi /v/seg1.m4s walau manifest berada di folder lain.
    let manifest = manifest.replace("<Period>", "<BaseURL>/</BaseURL><Period>");
    let (cfg, expected) = video_routes(ServerConfig::new(vec![]).with_route("/v/manifest.mpd", manifest, MPD));
    let h = Harness::new(cfg, Some(PathBuf::from(NO_FFMPEG))).await;

    let (result, progress) = h.run("/v/manifest.mpd", "out.mp4").await;

    assert_eq!(result.unwrap(), Outcome::Completed { bytes: expected.len() as u64 });
    assert!(std::fs::read(h.dest("out.mp4")).unwrap() == expected, "isi harus init + segmen berurutan");
    assert!(!parts_dir(&h.dest("out.mp4")).exists(), "folder segmen harus dibersihkan");
    assert_eq!(progress.total(), Some(expected.len() as u64));
    assert_eq!(progress.downloaded(), expected.len() as u64);
}

#[tokio::test(flavor = "multi_thread")]
async fn video_plus_audio_needs_ffmpeg_and_fails_before_downloading_any_segment() {
    let manifest = mpd(
        r#"mediaPresentationDuration="PT12S""#,
        &format!("<BaseURL>/</BaseURL><Period>{}{}</Period>", video_set(""), AUDIO_SET),
    );
    let (cfg, _) = video_routes(ServerConfig::new(vec![]).with_route("/m.mpd", manifest, MPD));
    let h = Harness::new(cfg, Some(PathBuf::from(NO_FFMPEG))).await;

    let (result, _) = h.run("/m.mpd", "out.mp4").await;

    assert!(matches!(&result, Err(Error::Unsupported(m)) if m.contains("ffmpeg")), "{result:?}");
    assert_eq!(h.hits("/v/"), 0, "tidak boleh mengunduh segmen kalau perakitan pasti gagal");
    assert_eq!(h.hits("/a/"), 0);
    assert!(!h.dest("out.mp4").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn protected_and_live_manifests_are_refused_with_a_clear_error() {
    let drm = mpd(
        r#"mediaPresentationDuration="PT12S""#,
        &format!(
            "<BaseURL>/</BaseURL><Period>{}</Period>",
            video_set(r#"<ContentProtection schemeIdUri="urn:mpeg:dash:mp4protection:2011" value="cenc"/>"#)
        ),
    );
    let live = mpd(r#"mediaPresentationDuration="PT12S""#, &format!("<Period>{}</Period>", video_set(""))).replace(r#"type="static""#, r#"type="dynamic""#);
    let (cfg, _) = video_routes(ServerConfig::new(vec![]).with_route("/drm.mpd", drm, MPD).with_route("/live.mpd", live, MPD));
    let h = Harness::new(cfg, Some(PathBuf::from(NO_FFMPEG))).await;

    for (path, needle) in [("/drm.mpd", "ContentProtection"), ("/live.mpd", "live")] {
        let (result, _) = h.run(path, "x.mp4").await;
        assert!(matches!(&result, Err(Error::Unsupported(m)) if m.contains(needle)), "{path}: {result:?}");
    }
    assert_eq!(h.hits("/v/"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn segments_that_are_not_fmp4_are_rejected_instead_of_producing_a_broken_file() {
    let manifest = mpd(r#"mediaPresentationDuration="PT12S""#, &format!("<BaseURL>/</BaseURL><Period>{}</Period>", video_set("")));
    let garbage = vec![0x47u8; 188 * 10];
    let cfg = ServerConfig::new(vec![])
        .with_route("/m.mpd", manifest, MPD)
        .with_route("/v/init.mp4", garbage.clone(), "video/mp4")
        .with_route("/v/seg1.m4s", garbage.clone(), "video/mp4")
        .with_route("/v/seg2.m4s", garbage.clone(), "video/mp4")
        .with_route("/v/seg3.m4s", garbage, "video/mp4");
    let h = Harness::new(cfg, Some(PathBuf::from(NO_FFMPEG))).await;

    let (result, _) = h.run("/m.mpd", "out.mp4").await;

    assert!(matches!(result, Err(Error::InvalidResponse(_))), "{result:?}");
    assert!(!h.dest("out.mp4").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_manifest_without_the_mpd_extension_is_recognised_by_content_type() {
    let manifest = mpd(r#"mediaPresentationDuration="PT12S""#, &format!("<BaseURL>/</BaseURL><Period>{}</Period>", video_set("")));
    let (cfg, expected) = video_routes(ServerConfig::new(vec![]).with_route("/stream/manifest", manifest, MPD));
    let h = Harness::new(cfg, Some(PathBuf::from(NO_FFMPEG))).await;

    let (result, _) = h.run("/stream/manifest", "out.mp4").await;

    assert_eq!(result.unwrap(), Outcome::Completed { bytes: expected.len() as u64 });
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failing_segment_fails_the_download_and_keeps_finished_segments_for_resume() {
    let manifest = mpd(r#"mediaPresentationDuration="PT12S""#, &format!("<BaseURL>/</BaseURL><Period>{}</Period>", video_set("")));
    let (init, a, b, c) = (fmp4_init(), fmp4_fragment(3), fmp4_fragment(5), fmp4_fragment(7));
    let mut cfg = ServerConfig::new(vec![])
        .with_route("/m.mpd", manifest, MPD)
        .with_route("/v/init.mp4", init, "video/mp4")
        .with_route("/v/seg1.m4s", a, "video/iso.segment")
        .with_route("/v/seg2.m4s", b, "video/iso.segment")
        .with_route("/v/seg3.m4s", c, "video/iso.segment");
    cfg.flaky.insert("/v/seg3.m4s".to_owned(), 1000);
    let h = Harness::new(cfg, Some(PathBuf::from(NO_FFMPEG))).await;

    let (result, _) = h.run("/m.mpd", "out.mp4").await;

    assert!(matches!(result, Err(Error::HttpStatus(503))), "{result:?}");
    assert!(!h.dest("out.mp4").exists());
    let dir = parts_dir(&h.dest("out.mp4"));
    assert!(dir.join("init-0.seg").exists() && dir.join("000000.seg").exists(), "bagian yang selesai disimpan untuk resume");
}

// ---------------------------------------------------------------- media nyata dengan ffmpeg

fn tool(name: &str) -> Option<PathBuf> {
    ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].iter().map(|d| Path::new(d).join(name)).find(|p| p.exists())
}

/// DASH nyata: video dan audio di AdaptationSet terpisah, SegmentTemplate + SegmentTimeline.
fn make_real_dash(dir: &Path) -> Option<Vec<(String, Vec<u8>)>> {
    let mut cmd = Command::new(tool("ffmpeg")?);
    cmd.args(["-nostdin", "-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=160x120:rate=10:duration=4", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=44100:duration=4"]);
    cmd.args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "10", "-keyint_min", "10", "-sc_threshold", "0", "-c:a", "aac"]);
    cmd.args(["-f", "dash", "-seg_duration", "1", "-use_template", "1", "-use_timeline", "1", "-adaptation_sets", "id=0,streams=v id=1,streams=a"]);
    cmd.arg(dir.join("manifest.mpd"));
    if !cmd.status().ok()?.success() {
        return None;
    }
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        files.push((path.file_name()?.to_string_lossy().into_owned(), std::fs::read(&path).ok()?));
    }
    Some(files)
}

/// (durasi, jenis stream) hasil ffprobe.
fn probe(file: &Path) -> Option<(f64, Vec<String>)> {
    let out = Command::new(tool("ffprobe")?)
        .args(["-v", "error", "-show_entries", "format=duration:stream=codec_type", "-of", "default=nw=1"])
        .arg(file)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let duration = text.lines().find_map(|l| l.strip_prefix("duration=")?.parse().ok())?;
    let streams = text.lines().filter_map(|l| l.strip_prefix("codec_type=").map(str::to_owned)).collect();
    Some((duration, streams))
}

#[tokio::test(flavor = "multi_thread")]
async fn real_dash_with_separate_audio_and_video_becomes_one_playable_mp4() {
    let media_dir = tempfile::tempdir().unwrap();
    let Some(files) = make_real_dash(media_dir.path()) else {
        eprintln!("ffmpeg tidak tersedia: tes media nyata dilewati");
        return;
    };
    let mut cfg = ServerConfig::new(vec![]);
    for (name, bytes) in files {
        let ct = if name.ends_with(".mpd") { MPD } else { "video/iso.segment" };
        cfg = cfg.with_route(&format!("/real/{name}"), bytes, ct);
    }
    let h = Harness::new(cfg, None).await; // ffmpeg ditemukan otomatis

    let (result, progress) = h.run("/real/manifest.mpd", "real.mp4").await;

    assert!(result.is_ok(), "{result:?}");
    let size = std::fs::metadata(h.dest("real.mp4")).unwrap().len();
    assert_eq!(progress.total(), Some(size), "total harus sama dengan berkas akhir");
    assert_eq!(progress.downloaded(), size);
    let (duration, streams) = probe(&h.dest("real.mp4")).expect("ffprobe gagal membaca hasil");
    assert!((3.0..=4.6).contains(&duration), "durasi {duration}");
    assert!(streams.contains(&"video".to_owned()) && streams.contains(&"audio".to_owned()), "stream: {streams:?}");
    assert!(!parts_dir(&h.dest("real.mp4")).exists());
}
