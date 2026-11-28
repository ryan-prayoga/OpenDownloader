mod support;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aes::Aes128;
use cbc::cipher::{block_padding::Pkcs7, BlockModeEncrypt, KeyIvInit};
use opendownloader_core::checksum::sha256_file;
use opendownloader_core::engine::{parts_dir, DownloadRequest, Engine, EngineConfig, Outcome, Progress};
use opendownloader_core::error::Error;
use opendownloader_core::storage::Store;
use support::{OnRange, Partial, ServerConfig, TestServer};
use tokio_util::sync::CancellationToken;

const NO_FFMPEG: &str = "/nonexistent/ffmpeg";

struct Harness {
    dir: tempfile::TempDir,
    engine: Arc<Engine>,
    server: TestServer,
}

fn config(ffmpeg: Option<&str>) -> EngineConfig {
    EngineConfig {
        max_segments: 4,
        retry_base_delay: Duration::from_millis(10),
        max_retries: 3,
        checkpoint_interval: Duration::from_millis(20),
        ffmpeg: ffmpeg.map(PathBuf::from),
        ..EngineConfig::default()
    }
}

impl Harness {
    async fn new(server: ServerConfig) -> Harness {
        Self::with_config(server, config(Some(NO_FFMPEG))).await
    }

    async fn with_config(server: ServerConfig, cfg: EngineConfig) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("state.db")).unwrap());
        Harness { engine: Arc::new(Engine::new(cfg, store).unwrap()), server: TestServer::start(server).await, dir }
    }

    fn dest(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn request(&self, path: &str, name: &str) -> DownloadRequest {
        DownloadRequest { url: self.server.url(path), dest: self.dest(name), headers: vec![], expected_sha256: None, max_height: None, audio: None }
    }

    async fn run(&self, req: DownloadRequest) -> (Result<Outcome, Error>, Arc<Progress>) {
        let progress = Arc::new(Progress::default());
        let r = self.engine.download(req, Arc::clone(&progress), CancellationToken::new()).await;
        (r, progress)
    }

    fn hits(&self, prefix: &str) -> usize {
        self.server.requests().iter().filter(|r| r.method == "GET" && r.path.starts_with(prefix)).count()
    }
}

const M3U8: &str = "application/vnd.apple.mpegurl";

fn vod(segments: &[&str], head: &str) -> String {
    let mut text = format!("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:4\n#EXT-X-MEDIA-SEQUENCE:0\n{head}");
    for s in segments {
        text.push_str(&format!("#EXTINF:4.0,\n{s}\n"));
    }
    text.push_str("#EXT-X-ENDLIST\n");
    text
}

fn ts(seed: u8, packets: usize) -> Vec<u8> {
    (0..packets * 188).map(|i| if i % 188 == 0 { 0x47 } else { (i as u8).wrapping_mul(seed).wrapping_add(seed) }).collect()
}

fn fmp4_init() -> Vec<u8> {
    let mut v = vec![0, 0, 0, 0x18];
    v.extend_from_slice(b"ftypiso5\0\0\0\x01iso5dash");
    v.extend((0..500).map(|i| (i % 97) as u8));
    v
}

fn fmp4_fragment(seed: u8) -> Vec<u8> {
    let mut v = vec![0, 0, 0, 0x10];
    v.extend_from_slice(b"moof");
    v.extend((0..40_000).map(|i| (i as u8).wrapping_mul(seed)));
    v
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_default()
}

fn concat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

// ---------------------------------------------------------------- perakitan

#[tokio::test(flavor = "multi_thread")]
async fn fmp4_streams_are_assembled_into_a_playable_mp4_without_ffmpeg() {
    let (init, a, b, c) = (fmp4_init(), fmp4_fragment(3), fmp4_fragment(5), fmp4_fragment(7));
    let cfg = ServerConfig::new(vec![])
        .with_route("/v/index.m3u8", vod(&["a.m4s", "b.m4s", "c.m4s"], "#EXT-X-MAP:URI=\"init.mp4\"\n"), M3U8)
        .with_route("/v/init.mp4", init.clone(), "video/mp4")
        .with_route("/v/a.m4s", a.clone(), "video/iso.segment")
        .with_route("/v/b.m4s", b.clone(), "video/iso.segment")
        .with_route("/v/c.m4s", c.clone(), "video/iso.segment");
    let h = Harness::new(cfg).await;

    let (result, progress) = h.run(h.request("/v/index.m3u8", "out.mp4")).await;

    let expected = concat(&[&init, &a, &b, &c]);
    assert_eq!(result.unwrap(), Outcome::Completed { bytes: expected.len() as u64 });
    assert!(read(&h.dest("out.mp4")) == expected, "isi harus init + segmen berurutan");
    assert!(!parts_dir(&h.dest("out.mp4")).exists(), "folder segmen harus dibersihkan");
    assert_eq!(progress.downloaded(), expected.len() as u64);
    assert_eq!(progress.final_path(), None, "nama tujuan tidak berubah");
}

#[tokio::test(flavor = "multi_thread")]
async fn ts_streams_without_ffmpeg_end_as_a_ts_file_next_to_the_requested_name() {
    let segs: Vec<Vec<u8>> = (1..=5).map(|i| ts(i, 40)).collect();
    let mut cfg = ServerConfig::new(vec![]).with_route("/v/index.m3u8", vod(&["s0.ts", "s1.ts", "s2.ts", "s3.ts", "s4.ts"], ""), M3U8);
    for (i, s) in segs.iter().enumerate() {
        cfg = cfg.with_route(&format!("/v/s{i}.ts"), s.clone(), "video/mp2t");
    }
    let h = Harness::new(cfg).await;

    let (result, progress) = h.run(h.request("/v/index.m3u8", "out.mp4")).await;

    let expected: Vec<u8> = segs.concat();
    assert_eq!(result.unwrap(), Outcome::Completed { bytes: expected.len() as u64 });
    assert!(!h.dest("out.mp4").exists(), "TS mentah tidak boleh menyamar sebagai .mp4");
    assert!(read(&h.dest("out.ts")) == expected);
    assert_eq!(progress.final_path(), Some(h.dest("out.ts")));
    assert!(!parts_dir(&h.dest("out.mp4")).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn master_playlists_pick_the_best_variant_or_the_one_within_the_height_limit() {
    let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080\nhigh.m3u8\n";
    let build = || {
        ServerConfig::new(vec![])
            .with_route("/m/master.m3u8", master, M3U8)
            .with_route("/m/low.m3u8", vod(&["low0.m4s"], ""), M3U8)
            .with_route("/m/high.m3u8", vod(&["high0.m4s"], ""), M3U8)
            .with_route("/m/low0.m4s", fmp4_fragment(1), "video/mp4")
            .with_route("/m/high0.m4s", fmp4_fragment(2), "video/mp4")
    };

    let h = Harness::new(build()).await;
    h.run(h.request("/m/master.m3u8", "best.mp4")).await.0.unwrap();
    assert_eq!((h.hits("/m/high0"), h.hits("/m/low0")), (1, 0));
    assert!(read(&h.dest("best.mp4")) == fmp4_fragment(2));

    let limited = EngineConfig { hls_max_height: Some(480), ..config(Some(NO_FFMPEG)) };
    let h = Harness::with_config(build(), limited).await;
    h.run(h.request("/m/master.m3u8", "small.mp4")).await.0.unwrap();
    assert_eq!((h.hits("/m/high0"), h.hits("/m/low0")), (0, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn per_request_height_limit_overrides_engine_default() {
    let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=500000,RESOLUTION=640x360\nlow.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=3000000,RESOLUTION=1920x1080\nhigh.m3u8\n";
    let server = || {
        ServerConfig::new(vec![])
            .with_route("/m/master.m3u8", master, M3U8)
            .with_route("/m/low.m3u8", vod(&["low0.m4s"], ""), M3U8)
            .with_route("/m/high.m3u8", vod(&["high0.m4s"], ""), M3U8)
            .with_route("/m/low0.m4s", fmp4_fragment(1), "video/mp4")
            .with_route("/m/high0.m4s", fmp4_fragment(2), "video/mp4")
    };
    // Bawaan engine 1080 (tidak membatasi), permintaan 480: permintaan menang.
    let h = Harness::new(server()).await;
    let mut request = h.request("/m/master.m3u8", "capped.mp4");
    request.max_height = Some(480);
    h.run(request).await.0.unwrap();
    assert_eq!((h.hits("/m/high0"), h.hits("/m/low0")), (0, 1));

    // Bawaan engine 480, permintaan 1080: permintaan juga menang atas bawaan.
    let engine_default = EngineConfig { hls_max_height: Some(480), ..config(Some(NO_FFMPEG)) };
    let h = Harness::with_config(server(), engine_default).await;
    let mut request = h.request("/m/master.m3u8", "raised.mp4");
    request.max_height = Some(1080);
    h.run(request).await.0.unwrap();
    assert_eq!((h.hits("/m/high0"), h.hits("/m/low0")), (1, 0));
}

// ---------------------------------------------------------------- AES-128

fn encrypt(plain: &[u8], key: &[u8; 16], iv: &[u8; 16]) -> Vec<u8> {
    cbc::Encryptor::<Aes128>::new(key.into(), iv.into()).encrypt_padded_vec::<Pkcs7>(plain)
}

#[tokio::test(flavor = "multi_thread")]
async fn aes128_segments_are_decrypted_with_explicit_and_sequence_derived_ivs() {
    let key = *b"0123456789abcdef";
    let (p0, p1, p2) = (fmp4_fragment(3), fmp4_fragment(5), fmp4_fragment(7));
    let explicit = [0xAAu8; 16];
    let head = "#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\",IV=0xAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\n";
    // Segmen 0 dan 1 memakai IV eksplisit; kunci baru tanpa IV untuk segmen 2 (IV = nomor urut 2).
    let playlist = format!(
        "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-MEDIA-SEQUENCE:0\n{head}#EXTINF:4,\na.m4s\n#EXTINF:4,\nb.m4s\n\
#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n#EXTINF:4,\nc.m4s\n#EXT-X-ENDLIST\n"
    );
    let mut iv2 = [0u8; 16];
    iv2[15] = 2;
    let cfg = ServerConfig::new(vec![])
        .with_route("/e/index.m3u8", playlist, M3U8)
        .with_route("/e/key.bin", key.to_vec(), "application/octet-stream")
        .with_route("/e/a.m4s", encrypt(&p0, &key, &explicit), "video/mp4")
        .with_route("/e/b.m4s", encrypt(&p1, &key, &explicit), "video/mp4")
        .with_route("/e/c.m4s", encrypt(&p2, &key, &iv2), "video/mp4");
    let h = Harness::new(cfg).await;

    let (result, _) = h.run(h.request("/e/index.m3u8", "enc.mp4")).await;

    assert!(result.is_ok(), "{result:?}");
    assert!(read(&h.dest("enc.mp4")) == concat(&[&p0, &p1, &p2]));
    assert_eq!(h.hits("/e/key.bin"), 1, "kunci yang sama hanya diambil sekali");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_key_length_is_rejected() {
    let cfg = ServerConfig::new(vec![])
        .with_route("/e/index.m3u8", vod(&["a.ts"], "#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n"), M3U8)
        .with_route("/e/key.bin", vec![1u8; 15], "application/octet-stream")
        .with_route("/e/a.ts", vec![0u8; 32], "video/mp2t");
    let h = Harness::new(cfg).await;
    let (result, _) = h.run(h.request("/e/index.m3u8", "bad.mp4")).await;
    assert!(matches!(result.unwrap_err(), Error::InvalidResponse(_)));
    assert!(!h.dest("bad.mp4").exists());
}

// ---------------------------------------------------------------- ketahanan

#[tokio::test(flavor = "multi_thread")]
async fn transient_segment_failures_are_retried() {
    let (a, b) = (fmp4_fragment(3), fmp4_fragment(5));
    let mut cfg = ServerConfig::new(vec![])
        .with_route("/r/index.m3u8", vod(&["a.m4s", "b.m4s"], ""), M3U8)
        .with_route("/r/a.m4s", a.clone(), "video/mp4")
        .with_route("/r/b.m4s", b.clone(), "video/mp4");
    cfg.flaky.insert("/r/a.m4s".to_owned(), 2);
    let h = Harness::new(cfg).await;
    let (result, _) = h.run(h.request("/r/index.m3u8", "r.mp4")).await;
    assert!(result.is_ok(), "{result:?}");
    assert!(read(&h.dest("r.mp4")) == concat(&[&a, &b]));
    assert_eq!(h.hits("/r/a.m4s"), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_segment_that_keeps_failing_fails_the_download_but_keeps_finished_segments() {
    let mut cfg = ServerConfig::new(vec![])
        .with_route("/f/index.m3u8", vod(&["a.m4s", "b.m4s"], ""), M3U8)
        .with_route("/f/a.m4s", fmp4_fragment(3), "video/mp4")
        .with_route("/f/b.m4s", fmp4_fragment(5), "video/mp4");
    cfg.flaky.insert("/f/b.m4s".to_owned(), 1000);
    let h = Harness::new(cfg).await;
    let (result, _) = h.run(h.request("/f/index.m3u8", "f.mp4")).await;
    assert!(matches!(result.unwrap_err(), Error::HttpStatus(503)));
    assert!(!h.dest("f.mp4").exists());
    assert!(parts_dir(&h.dest("f.mp4")).join("000000.seg").exists(), "segmen yang selesai disimpan untuk resume");
}

// ---------------------------------------------------------------- balasan 206

/// Dua segmen fMP4; `b.m4s` selalu dibalas 206.
fn partial_server(cap: usize, on_range: OnRange) -> (ServerConfig, Vec<u8>) {
    let (a, b) = (fmp4_fragment(3), fmp4_fragment(5));
    let mut cfg = ServerConfig::new(vec![])
        .with_route("/p/index.m3u8", vod(&["a.m4s", "b.m4s"], ""), M3U8)
        .with_route("/p/a.m4s", a.clone(), "video/mp4")
        .with_route("/p/b.m4s", b.clone(), "video/mp4");
    cfg.partial.insert("/p/b.m4s".to_owned(), Partial { cap, on_range });
    (cfg, concat(&[&a, &b]))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unrequested_206_that_covers_the_whole_segment_is_accepted() {
    let (cfg, expected) = partial_server(usize::MAX, OnRange::Honor);
    let h = Harness::new(cfg).await;

    let (result, _) = h.run(h.request("/p/index.m3u8", "p.mp4")).await;

    assert!(result.is_ok(), "{result:?}");
    assert!(read(&h.dest("p.mp4")) == expected);
    assert_eq!(h.hits("/p/b.m4s"), 1, "sudah lengkap: tidak perlu diminta lagi");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_truncated_206_is_continued_with_range_requests_until_complete() {
    let (cfg, expected) = partial_server(15_000, OnRange::Honor);
    let h = Harness::new(cfg).await;

    let (result, _) = h.run(h.request("/p/index.m3u8", "p.mp4")).await;

    assert!(result.is_ok(), "{result:?}");
    assert!(read(&h.dest("p.mp4")) == expected, "berkas tidak boleh bolong");
    let ranges: Vec<Option<String>> = h.server.requests().into_iter().filter(|r| r.path == "/p/b.m4s").map(|r| r.range).collect();
    assert_eq!(ranges, [None, Some("bytes=15000-".to_owned()), Some("bytes=30000-".to_owned())]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_200_answer_to_the_continuation_replaces_the_partial_data() {
    let (cfg, expected) = partial_server(15_000, OnRange::FullBody);
    let h = Harness::new(cfg).await;

    let (result, _) = h.run(h.request("/p/index.m3u8", "p.mp4")).await;

    assert!(result.is_ok(), "{result:?}");
    assert!(read(&h.dest("p.mp4")) == expected, "potongan awal tidak boleh dobel");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_206_from_the_wrong_offset_fails_instead_of_saving_a_broken_file() {
    let (cfg, _) = partial_server(15_000, OnRange::RepeatFirst);
    let h = Harness::new(cfg).await;

    let (result, _) = h.run(h.request("/p/index.m3u8", "p.mp4")).await;

    assert!(matches!(result, Err(Error::InvalidResponse(_))), "{result:?}");
    assert!(!h.dest("p.mp4").exists());
    assert!(!parts_dir(&h.dest("p.mp4")).join("000001.seg").exists(), "segmen cacat tidak boleh tersimpan");
}

fn seg_files(dir: &Path) -> usize {
    std::fs::read_dir(dir).map(|d| d.filter_map(|e| e.ok()).filter(|e| e.path().extension().is_some_and(|x| x == "seg")).count()).unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_and_resume_only_fetches_the_missing_segments() {
    let names: Vec<String> = (0..8).map(|i| format!("s{i}.m4s")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let frags: Vec<Vec<u8>> = (1..=8).map(fmp4_fragment).collect();
    let mut cfg = ServerConfig::new(vec![]).with_route("/z/index.m3u8", vod(&refs, ""), M3U8);
    for (n, f) in names.iter().zip(&frags) {
        cfg = cfg.with_route(&format!("/z/{n}"), f.clone(), "video/mp4");
    }
    cfg.route_delay = Duration::from_millis(120);
    let h = Harness::new(cfg).await;

    let cancel = CancellationToken::new();
    let progress = Arc::new(Progress::default());
    let task = {
        let (engine, req, progress, cancel) = (Arc::clone(&h.engine), h.request("/z/index.m3u8", "z.mp4"), Arc::clone(&progress), cancel.clone());
        tokio::spawn(async move { engine.download(req, progress, cancel).await })
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while seg_files(&parts_dir(&h.dest("z.mp4"))) < 2 {
        assert!(Instant::now() < deadline, "tidak ada segmen yang selesai");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    cancel.cancel();
    assert_eq!(task.await.unwrap().unwrap(), Outcome::Stopped);
    let done_before = seg_files(&parts_dir(&h.dest("z.mp4")));
    assert!((2..8).contains(&done_before), "{done_before}");
    assert!(!h.dest("z.mp4").exists());

    h.server.clear_requests();
    h.server.update(|c| c.route_delay = Duration::ZERO);
    let (result, _) = h.run(h.request("/z/index.m3u8", "z.mp4")).await;

    assert!(result.is_ok(), "{result:?}");
    assert!(read(&h.dest("z.mp4")) == frags.concat());
    assert_eq!(h.hits("/z/s"), 8 - done_before, "segmen yang sudah ada tidak boleh diunduh lagi");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_playlist_discards_the_old_segments() {
    let (old_a, old_b) = (fmp4_fragment(1), fmp4_fragment(2));
    let (new_a, new_b) = (fmp4_fragment(8), fmp4_fragment(9));
    let mut cfg = ServerConfig::new(vec![])
        .with_route("/c/index.m3u8", vod(&["a.m4s", "b.m4s"], ""), M3U8)
        .with_route("/c/a.m4s", old_a, "video/mp4")
        .with_route("/c/b.m4s", old_b, "video/mp4");
    cfg.flaky.insert("/c/b.m4s".to_owned(), 1000);
    let h = Harness::new(cfg).await;
    assert!(h.run(h.request("/c/index.m3u8", "c.mp4")).await.0.is_err());
    assert_eq!(seg_files(&parts_dir(&h.dest("c.mp4"))), 1);

    // Playlist sekarang menunjuk segmen lain dengan isi lain.
    h.server.update(|c| {
        c.flaky.clear();
        c.routes.insert("/c/index.m3u8".into(), (Arc::new(vod(&["a2.m4s", "b2.m4s"], "").into_bytes()), M3U8.into()));
        c.routes.insert("/c/a2.m4s".into(), (Arc::new(new_a.clone()), "video/mp4".into()));
        c.routes.insert("/c/b2.m4s".into(), (Arc::new(new_b.clone()), "video/mp4".into()));
    });
    h.server.clear_requests();
    let (result, _) = h.run(h.request("/c/index.m3u8", "c.mp4")).await;
    assert!(result.is_ok(), "{result:?}");
    assert!(read(&h.dest("c.mp4")) == concat(&[&new_a, &new_b]), "tidak boleh tercampur segmen lama");
}

// ---------------------------------------------------------------- penolakan jujur

async fn refused(playlist: &str) -> (Error, Harness) {
    let cfg = ServerConfig::new(vec![]).with_route("/u/index.m3u8", playlist, M3U8).with_route("/u/a.ts", ts(1, 4), "video/mp2t");
    let h = Harness::new(cfg).await;
    let (result, _) = h.run(h.request("/u/index.m3u8", "u.mp4")).await;
    (result.unwrap_err(), h)
}

#[tokio::test(flavor = "multi_thread")]
async fn live_streams_are_refused_without_leaving_files() {
    let (err, h) = refused("#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\na.ts\n").await;
    assert!(matches!(err, Error::Unsupported(_)), "{err:?}");
    assert!(!h.dest("u.mp4").exists() && !h.dest("u.ts").exists());
    assert!(!parts_dir(&h.dest("u.mp4")).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn drm_and_separate_audio_are_refused_with_a_reason() {
    let (err, _) = refused("#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"k\"\n#EXTINF:4,\na.ts\n#EXT-X-ENDLIST\n").await;
    assert!(matches!(err, Error::Unsupported(ref m) if m.contains("SAMPLE-AES")), "{err:?}");

    let master = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"en\",URI=\"audio.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=1000,AUDIO=\"aud\"\nindex2.m3u8\n";
    let cfg = ServerConfig::new(vec![]).with_route("/u/index.m3u8", master, M3U8).with_route("/u/index2.m3u8", vod(&["a.ts"], ""), M3U8);
    let h = Harness::new(cfg).await;
    let err = h.run(h.request("/u/index.m3u8", "u.mp4")).await.0.unwrap_err();
    assert!(matches!(err, Error::Unsupported(ref m) if m.to_lowercase().contains("audio")), "{err:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn http_errors_on_the_playlist_are_reported() {
    let mut cfg = ServerConfig::new(vec![]);
    cfg.flaky.insert("/p/index.m3u8".to_owned(), 1000);
    let h = Harness::new(cfg).await;
    let err = h.run(h.request("/p/index.m3u8", "p.mp4")).await.0.unwrap_err();
    assert!(matches!(err, Error::HttpStatus(503)), "{err:?}");
}

// ---------------------------------------------------------------- pengenalan dan header

#[tokio::test(flavor = "multi_thread")]
async fn playlists_without_an_extension_are_recognised_by_content_type() {
    let a = fmp4_fragment(4);
    let cfg = ServerConfig::new(vec![]).with_route("/stream/play", vod(&["a.m4s"], ""), M3U8).with_route("/stream/a.m4s", a.clone(), "video/mp4");
    let h = Harness::new(cfg).await;
    let (result, _) = h.run(h.request("/stream/play", "s.mp4")).await;
    assert!(result.is_ok(), "{result:?}");
    assert!(read(&h.dest("s.mp4")) == a);
}

#[tokio::test(flavor = "multi_thread")]
async fn browser_headers_are_sent_with_every_request_including_keys() {
    let key = [5u8; 16];
    let plain = fmp4_fragment(6);
    let cfg = ServerConfig::new(vec![])
        .with_route("/h/index.m3u8", vod(&["a.m4s"], "#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n"), M3U8)
        .with_route("/h/k", key.to_vec(), "application/octet-stream")
        .with_route("/h/a.m4s", encrypt(&plain, &key, &[0; 16]), "video/mp4");
    let h = Harness::new(cfg).await;
    let mut req = h.request("/h/index.m3u8", "h.mp4");
    req.headers = vec![("Cookie".into(), "s=1".into())];
    let (result, _) = h.run(req).await;
    assert!(result.is_ok(), "{result:?}");
    let reqs = h.server.requests();
    assert!(reqs.len() >= 3 && reqs.iter().all(|r| r.cookie.as_deref() == Some("s=1")), "{reqs:?}");
}

// ---------------------------------------------------------------- selesai, batal, checksum

#[tokio::test(flavor = "multi_thread")]
async fn the_final_output_is_verified_against_the_expected_sha256() {
    let a = fmp4_fragment(2);
    let build = || ServerConfig::new(vec![]).with_route("/k/index.m3u8", vod(&["a.m4s"], ""), M3U8).with_route("/k/a.m4s", a.clone(), "video/mp4");

    let h = Harness::new(build()).await;
    let reference = h.dest("ref.bin");
    std::fs::write(&reference, &a).unwrap();
    let mut ok = h.request("/k/index.m3u8", "ok.mp4");
    ok.expected_sha256 = Some(sha256_file(&reference).unwrap());
    assert!(h.run(ok).await.0.is_ok());

    let mut bad = h.request("/k/index.m3u8", "bad.mp4");
    bad.expected_sha256 = Some("0".repeat(64));
    let err = h.run(bad).await.0.unwrap_err();
    assert!(matches!(err, Error::ChecksumMismatch { .. }), "{err:?}");
    assert!(!h.dest("bad.mp4").exists());
    assert!(!parts_dir(&h.dest("bad.mp4")).exists(), "data yang gagal verifikasi tidak boleh dipakai untuk resume");
}

#[tokio::test(flavor = "multi_thread")]
async fn discard_removes_the_segment_folder() {
    let mut cfg = ServerConfig::new(vec![]).with_route("/d/index.m3u8", vod(&["a.m4s", "b.m4s"], ""), M3U8).with_route("/d/a.m4s", fmp4_fragment(1), "video/mp4");
    cfg.flaky.insert("/d/b.m4s".to_owned(), 1000);
    let h = Harness::new(cfg).await;
    assert!(h.run(h.request("/d/index.m3u8", "d.mp4")).await.0.is_err());
    assert!(parts_dir(&h.dest("d.mp4")).exists());
    h.engine.discard(&h.dest("d.mp4")).unwrap();
    assert!(!parts_dir(&h.dest("d.mp4")).exists());
    h.engine.discard(&h.dest("d.mp4")).unwrap();
}

// ---------------------------------------------------------------- media nyata dengan ffmpeg

fn tool(name: &str) -> Option<PathBuf> {
    ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].iter().map(|d| Path::new(d).join(name)).find(|p| p.exists())
}

fn make_real_hls(dir: &Path, fmp4: bool) -> Option<Vec<(String, Vec<u8>)>> {
    let ffmpeg = tool("ffmpeg")?;
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-nostdin", "-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=160x120:rate=10", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=44100", "-t", "3"]);
    cmd.args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-f", "hls", "-hls_time", "1", "-hls_playlist_type", "vod"]);
    if fmp4 {
        cmd.args(["-hls_segment_type", "fmp4", "-hls_fmp4_init_filename", "init.mp4", "-hls_segment_filename"]).arg(dir.join("seg%d.m4s"));
    } else {
        cmd.arg("-hls_segment_filename").arg(dir.join("seg%d.ts"));
    }
    cmd.arg(dir.join("index.m3u8"));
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

fn probe_duration(file: &Path) -> Option<(f64, String)> {
    let out = Command::new(tool("ffprobe")?)
        .args(["-v", "error", "-show_entries", "format=duration,format_name", "-of", "default=nw=1"])
        .arg(file)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let get = |key: &str| text.lines().find_map(|l| l.strip_prefix(&format!("{key}=")).map(str::to_owned));
    Some((get("duration")?.parse().ok()?, get("format_name")?))
}

async fn real_stream_roundtrip(fmp4: bool, ffmpeg_for_engine: Option<PathBuf>) {
    let media_dir = tempfile::tempdir().unwrap();
    let Some(files) = make_real_hls(media_dir.path(), fmp4) else {
        eprintln!("ffmpeg tidak tersedia: tes media nyata dilewati");
        return;
    };
    let mut cfg = ServerConfig::new(vec![]);
    for (name, bytes) in files {
        let ct = if name.ends_with(".m3u8") { M3U8 } else { "application/octet-stream" };
        cfg = cfg.with_route(&format!("/real/{name}"), bytes, ct);
    }
    let h = Harness::with_config(cfg, EngineConfig { ffmpeg: ffmpeg_for_engine, ..config(None) }).await;

    let (result, progress) = h.run(h.request("/real/index.m3u8", "real.mp4")).await;

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(progress.final_path(), None, "harus berakhir sebagai .mp4");
    let final_size = std::fs::metadata(h.dest("real.mp4")).unwrap().len();
    assert_eq!(progress.total(), Some(final_size), "total harus sama dengan berkas akhir, bukan jumlah segmen TS");
    assert_eq!(progress.downloaded(), final_size);
    let (duration, format) = probe_duration(&h.dest("real.mp4")).expect("ffprobe gagal membaca hasil");
    assert!((2.5..=3.6).contains(&duration), "durasi {duration}");
    assert!(format.contains("mp4"), "format {format}");
}

#[tokio::test(flavor = "multi_thread")]
async fn real_ts_hls_is_remuxed_to_a_valid_mp4_with_ffmpeg() {
    real_stream_roundtrip(false, tool("ffmpeg")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn real_ts_hls_is_remuxed_even_when_ffmpeg_is_found_automatically() {
    // Tanpa `ffmpeg` eksplisit, engine mencari sendiri (Homebrew tidak ada di PATH aplikasi GUI).
    real_stream_roundtrip(false, None).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn real_fmp4_hls_becomes_a_valid_mp4_without_needing_ffmpeg() {
    real_stream_roundtrip(true, Some(PathBuf::from(NO_FFMPEG))).await;
}

#[test]
fn find_executable_only_returns_real_executables_in_the_given_directories() {
    use opendownloader_core::engine::find_executable;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("ffmpeg"), "#!/bin/sh\n").unwrap();
    assert_eq!(find_executable("ffmpeg", &[dir.path().to_owned()]), None, "tanpa izin eksekusi");
    std::fs::set_permissions(dir.path().join("ffmpeg"), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(find_executable("ffmpeg", &[other.path().to_owned(), dir.path().to_owned()]), Some(dir.path().join("ffmpeg")));
    std::fs::create_dir(other.path().join("tool")).unwrap();
    assert_eq!(find_executable("tool", &[other.path().to_owned()]), None, "direktori bukan executable");
    assert_eq!(find_executable("absent", &[dir.path().to_owned()]), None);
}
