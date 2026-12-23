//! Tes unduhan yt-dlp dengan yt-dlp PALSU (skrip shell) supaya deterministik dan tanpa jaringan.
//! Pemeriksaan terhadap yt-dlp sungguhan ada di `real_ytdlp_downloads_a_youtube_video` (`#[ignore]`).

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use opendownloader_core::engine::{list_video_qualities, parts_dir, BrowserMedia, BrowserMediaResolver, DownloadRequest, Engine, EngineConfig, Outcome, Phase, Progress};
use opendownloader_core::error::Error;
use opendownloader_core::storage::Store;
use opendownloader_core::ytdlp::AudioFormat;
use tokio_util::sync::CancellationToken;

mod support;
use support::{ServerConfig, TestServer};

const PAGE_URL: &str = "https://www.youtube.com/watch?v=jNQXAC9IVRw";

/// Jalankan skrip palsu. `$HOME_DIR` adalah folder dari argumen `-P home:`.
const PRELUDE: &str = r#"#!/bin/sh
HOME_DIR=""
for a in "$@"; do case "$a" in home:*) HOME_DIR="${a#home:}";; esac; done
"#;

fn fake_ytdlp(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("{PRELUDE}{body}")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn engine(dir: &Path, ytdlp: Option<PathBuf>) -> Engine {
    let store = Arc::new(Store::open(&dir.join("state.db")).unwrap());
    let cfg = EngineConfig {
        ytdlp,
        // Palsu tidak memanggil ffmpeg, tapi engine memeriksa keberadaannya sebelum menjalankan yt-dlp.
        ffmpeg: Some(PathBuf::from("/bin/sh")),
        ..EngineConfig::default()
    };
    Engine::new(cfg, store).unwrap()
}

fn request(dest: &Path) -> DownloadRequest {
    DownloadRequest { url: PAGE_URL.to_owned(), dest: dest.to_path_buf(), headers: vec![], expected_sha256: None, max_height: None, audio: None }
}

async fn run(engine: &Engine, dest: &Path) -> (Result<Outcome, Error>, Arc<Progress>) {
    let progress = Arc::new(Progress::default());
    let result = engine.download(request(dest), Arc::clone(&progress), CancellationToken::new()).await;
    (result, progress)
}

const TWO_STREAMS: &str = r#"
echo "odl-p downloading 100 400 NA"
echo "odl-p finished 400 400 NA"
echo "odl-p downloading 50 300 NA"
echo "odl-p finished 300 300 NA"
printf 'VIDEO-BYTES' > "$HOME_DIR/result.mp4"
echo "odl-final $HOME_DIR/result.mp4"
"#;

#[tokio::test]
async fn unknown_html_page_uses_the_existing_ytdlp_download_path() {
    let server = TestServer::start(ServerConfig::new(vec![])
        .with_route("/watch", "<html><title>Embedded video</title></html>", "text/html")).await;
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(dir.path(), "generic.sh", TWO_STREAMS);
    let engine = engine(dir.path(), Some(ytdlp));
    let dest = dir.path().join("watch");
    let request = DownloadRequest { url: server.url("/watch"), ..request(&dest) };
    let progress = Arc::new(Progress::default());

    let outcome = engine.download(request, Arc::clone(&progress), CancellationToken::new()).await;

    assert_eq!(outcome.unwrap(), Outcome::Completed { bytes: 11 });
    assert_eq!(progress.final_path(), Some(dest.with_extension("mp4")));
    assert_eq!(std::fs::read(dest.with_extension("mp4")).unwrap(), b"VIDEO-BYTES");
}

struct TestBrowser(String);

#[async_trait::async_trait]
impl BrowserMediaResolver for TestBrowser {
    async fn resolve(&self, page_url: String) -> Option<BrowserMedia> {
        assert!(page_url.ends_with("/watch.html"));
        Some(BrowserMedia { url: self.0.clone(), user_agent: "Test browser".to_owned() })
    }
}

struct AnchorBrowser(Option<String>);

#[async_trait::async_trait]
impl BrowserMediaResolver for AnchorBrowser {
    async fn resolve(&self, page_url: String) -> Option<BrowserMedia> {
        assert!(page_url.ends_with("/watch.html#second-video"));
        self.0.clone().map(|url| BrowserMedia { url, user_agent: "Test browser".to_owned() })
    }
}

#[tokio::test]
async fn anchored_html_uses_the_selected_source_and_never_the_page_wide_extractor() {
    let clip = b"selected clip";
    let server = TestServer::start(ServerConfig::new(vec![])
        .with_route("/watch.html", "<html><title>Two videos</title></html>", "text/html")
        .with_route("/bird-video.mp4", clip.as_slice(), "video/mp4")).await;
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(dir.path(), "first-video.sh", TWO_STREAMS);
    let dest = dir.path().join("watch.html");
    let url = format!("{}#second-video", server.url("/watch.html"));
    let progress = Arc::new(Progress::default());
    let with_candidate = engine(dir.path(), Some(ytdlp.clone()))
        .with_browser_resolver(Some(Arc::new(AnchorBrowser(Some(server.url("/bird-video.mp4"))))));
    let spec = DownloadRequest { url: url.clone(), ..request(&dest) };
    let outcome = with_candidate.download(spec, Arc::clone(&progress), CancellationToken::new()).await;

    let output = dir.path().join("bird-video.mp4");
    assert_eq!(outcome.unwrap(), Outcome::Completed { bytes: clip.len() as u64 });
    assert_eq!(progress.final_path(), Some(output.clone()));
    assert_eq!(std::fs::read(output).unwrap(), clip);

    let no_candidate = engine(dir.path(), Some(ytdlp)).with_browser_resolver(Some(Arc::new(AnchorBrowser(None))));
    let spec = DownloadRequest { url, ..request(&dest) };
    let outcome = no_candidate.download(spec, Arc::new(Progress::default()), CancellationToken::new()).await;
    assert!(matches!(outcome, Err(Error::Unsupported(_))));
    assert!(!dest.exists() && !dest.with_extension("mp4").exists());
}

#[tokio::test]
async fn browser_source_replaces_an_unextractable_html_page_without_overwriting_a_file() {
    let video = b"browser video";
    let server = TestServer::start(ServerConfig::new(vec![])
        .with_route("/watch.html", "<html><title>Video added by JS</title></html>", "text/html")
        .with_route("/media", video.as_slice(), "video/webm")).await;
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(dir.path(), "unsupported.sh", "echo 'ERROR: Unsupported URL: test' >&2; exit 1");
    let engine = engine(dir.path(), Some(ytdlp)).with_browser_resolver(Some(Arc::new(TestBrowser(server.url("/media")))));
    let dest = dir.path().join("watch.html");
    std::fs::write(dest.with_extension("webm"), b"another download").unwrap();
    let request = DownloadRequest { url: server.url("/watch.html"), ..request(&dest) };
    let progress = Arc::new(Progress::default());
    let outcome = engine.download(request, Arc::clone(&progress), CancellationToken::new()).await;

    assert_eq!(outcome.unwrap(), Outcome::Completed { bytes: video.len() as u64 });
    let output = dir.path().join("watch (1).webm");
    assert_eq!(progress.final_path(), Some(output.clone()));
    assert_eq!(std::fs::read(output).unwrap(), video);
    assert_eq!(std::fs::read(dest.with_extension("webm")).unwrap(), b"another download");
    assert!(!dest.exists() && !parts_dir(&dest).exists());
}

#[tokio::test]
async fn player_frame_discovered_by_browser_retries_ytdlp_with_the_embed_url() {
    let server = TestServer::start(ServerConfig::new(vec![])
        .with_route("/watch.html", "<html><title>Embedded player</title></html>", "text/html")).await;
    let dir = tempfile::tempdir().unwrap();
    let script = r#"
for arg in "$@"; do
    test "$arg" != "--cookies" || exit 2
done
case "$arg" in
    */watch.html)
        printf 'OLD-PARTIAL' > "$HOME_DIR/result.mp4"
        echo "ERROR: Unsupported URL: $arg" >&2
        exit 1
        ;;
    'https://player.vimeo.com/video/328769500?h=example'|\
    'https://www.youtube.com/embed/M7lc1UVf-VE?start=20'|\
    'https://www.youtube-nocookie.com/embed/M7lc1UVf-VE'|\
    'https://www.dailymotion.com/embed/video/x84sh87'|\
    'https://geo.dailymotion.com/player/x8lr5.html?video=x84sh87&mute=true'|\
    'https://geo.dailymotion.com/player.html?video=x84sh87')
        test ! -e "$HOME_DIR/result.mp4" || exit 3
        printf 'VIDEO-FROM-IFRAME' > "$HOME_DIR/result.mp4"
        echo "odl-final $HOME_DIR/result.mp4"
        ;;
    *) exit 4 ;;
esac
"#;
    let ytdlp = fake_ytdlp(dir.path(), "embed.sh", script);
    for (index, embed) in [
        "https://player.vimeo.com/video/328769500?h=example",
        "https://www.youtube.com/embed/M7lc1UVf-VE?start=20",
        "https://www.youtube-nocookie.com/embed/M7lc1UVf-VE",
        "https://www.dailymotion.com/embed/video/x84sh87",
        "https://geo.dailymotion.com/player/x8lr5.html?video=x84sh87&mute=true",
        "https://geo.dailymotion.com/player.html?video=x84sh87",
    ].into_iter().enumerate() {
        let engine = engine(dir.path(), Some(ytdlp.clone())).with_browser_resolver(Some(Arc::new(TestBrowser(embed.to_owned()))));
        let dest = dir.path().join(format!("watch-{index}.html"));
        let request = DownloadRequest {
            url: server.url("/watch.html"),
            headers: vec![("Cookie".to_owned(), "page=only".to_owned())],
            ..request(&dest)
        };
        let outcome = engine.download(request, Arc::new(Progress::default()), CancellationToken::new()).await;

        assert_eq!(outcome.unwrap(), Outcome::Completed { bytes: 17 }, "{embed}");
        assert_eq!(std::fs::read(dest.with_extension("mp4")).unwrap(), b"VIDEO-FROM-IFRAME");
        assert!(!parts_dir(&dest).exists());
    }
}

#[tokio::test]
#[ignore = "butuh yt-dlp dan ffmpeg lokal"]
async fn real_ytdlp_extracts_a_video_from_an_unknown_html_page() {
    let dir = tempfile::tempdir().unwrap();
    let clip = dir.path().join("fixture.mp4");
    let status = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "color=size=160x90:rate=10", "-t", "1", "-c:v", "libx264"])
        .arg(&clip)
        .status()
        .unwrap();
    assert!(status.success());
    let video = std::fs::read(clip).unwrap();
    let page = r#"<!doctype html><title>Embedded clip</title><video controls src="/clip.mp4"></video>"#;
    let plain = "<!doctype html><title>No video</title>";
    let server = TestServer::start(ServerConfig::new(vec![])
        .with_route("/watch.html", page, "text/html")
        .with_route("/plain", plain, "text/html")
        .with_route("/clip.mp4", video.clone(), "video/mp4")).await;
    let store = Arc::new(Store::open(&dir.path().join("state.db")).unwrap());
    let engine = Engine::new(EngineConfig::default(), store).unwrap();
    let dest = dir.path().join("watch.html");
    let request_for = |route, dest: &Path| DownloadRequest { url: server.url(route), ..request(dest) };
    let progress = Arc::new(Progress::default());

    let outcome = engine.download(request_for("/watch.html", &dest), Arc::clone(&progress), CancellationToken::new()).await;

    assert_eq!(outcome.unwrap(), Outcome::Completed { bytes: video.len() as u64 });
    let output = progress.final_path().expect("fallback harus menghasilkan berkas video");
    assert_eq!(output.extension().and_then(|ext| ext.to_str()), Some("mp4"));
    assert_eq!(std::fs::read(output).unwrap(), video);
    assert!(!dest.exists());

    let dest = dir.path().join("plain");
    let outcome = engine.download(request_for("/plain", &dest), Arc::new(Progress::default()), CancellationToken::new()).await;
    assert_eq!(outcome.unwrap(), Outcome::Completed { bytes: plain.len() as u64 });
    assert_eq!(std::fs::read_to_string(dest).unwrap(), plain);
}

#[tokio::test]
async fn completes_and_moves_result_to_dest() {
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(dir.path(), "ok.sh", TWO_STREAMS);
    let engine = engine(dir.path(), Some(ytdlp));
    let dest = dir.path().join("clip.mp4");

    let (result, progress) = run(&engine, &dest).await;

    assert_eq!(result.unwrap(), Outcome::Completed { bytes: 11 });
    assert_eq!(std::fs::read(&dest).unwrap(), b"VIDEO-BYTES");
    assert!(!parts_dir(&dest).exists(), "folder sementara harus dibersihkan");
    assert_eq!(progress.final_path(), None);
    assert_eq!(progress.downloaded(), 11);
    assert_eq!(progress.total(), Some(11));
}

const TITLED: &str = r#"
echo "odl-title Me at the zoo / part: 1"
echo "odl-p downloading 10 100 NA"
printf 'VIDEO' > "$HOME_DIR/result.mp4"
echo "odl-final $HOME_DIR/result.mp4"
"#;

#[tokio::test]
async fn file_is_named_after_the_video_title() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Some(fake_ytdlp(dir.path(), "titled.sh", TITLED)));
    let dest = dir.path().join("youtube-jNQXAC9IVRw.mp4");

    let (result, progress) = run(&engine, &dest).await;

    assert!(matches!(result.unwrap(), Outcome::Completed { bytes: 5 }));
    let titled = dir.path().join("Me at the zoo _ part_ 1.mp4");
    assert_eq!(progress.final_path(), Some(titled.clone()));
    assert_eq!(std::fs::read(&titled).unwrap(), b"VIDEO");
    assert!(!dest.exists(), "nama sementara dari URL tidak boleh tertinggal");
}

#[tokio::test]
async fn titled_name_avoids_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Me at the zoo _ part_ 1.mp4"), b"old").unwrap();
    let engine = engine(dir.path(), Some(fake_ytdlp(dir.path(), "titled.sh", TITLED)));

    let (result, progress) = run(&engine, &dir.path().join("youtube-x.mp4")).await;

    assert!(result.is_ok());
    let expected = dir.path().join("Me at the zoo _ part_ 1 (1).mp4");
    assert_eq!(progress.final_path(), Some(expected.clone()));
    assert_eq!(std::fs::read(&expected).unwrap(), b"VIDEO");
    assert_eq!(std::fs::read(dir.path().join("Me at the zoo _ part_ 1.mp4")).unwrap(), b"old");
}

#[tokio::test]
async fn titled_name_is_published_while_still_downloading() {
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(dir.path(), "slow.sh", "echo \"odl-title Live Title\"\necho \"odl-p downloading 1 10 NA\"\nsleep 30\n");
    let engine = Arc::new(engine(dir.path(), Some(ytdlp)));
    let dest = dir.path().join("youtube-x.mp4");
    let progress = Arc::new(Progress::default());
    let cancel = CancellationToken::new();
    let task = {
        let (engine, progress, cancel, dest) = (Arc::clone(&engine), Arc::clone(&progress), cancel.clone(), dest.clone());
        tokio::spawn(async move { engine.download(request(&dest), progress, cancel).await })
    };
    for _ in 0..100 {
        if progress.downloaded() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(progress.final_path(), Some(dir.path().join("Live Title.mp4")), "daftar unduhan harus sudah memakai judul");
    cancel.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(10), task).await;
}

#[tokio::test]
async fn titled_name_follows_a_different_result_extension() {
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(
        dir.path(),
        "audio.sh",
        "echo \"odl-title Song\"\nprintf 'A' > \"$HOME_DIR/result.m4a\"\necho \"odl-final $HOME_DIR/result.m4a\"\n",
    );
    let engine = engine(dir.path(), Some(ytdlp));

    let (result, progress) = run(&engine, &dir.path().join("soundcloud-x.mp4")).await;

    assert!(result.is_ok());
    assert_eq!(progress.final_path(), Some(dir.path().join("Song.m4a")));
    assert_eq!(std::fs::read(dir.path().join("Song.m4a")).unwrap(), b"A");
}

#[tokio::test]
async fn unusable_title_keeps_the_requested_name() {
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(dir.path(), "bad.sh", "echo \"odl-title ...\"\nprintf 'V' > \"$HOME_DIR/result.mp4\"\n");
    let engine = engine(dir.path(), Some(ytdlp));
    let dest = dir.path().join("youtube-x.mp4");

    let (result, progress) = run(&engine, &dest).await;

    assert!(result.is_ok());
    assert_eq!(progress.final_path(), None);
    assert!(dest.exists());
}

#[tokio::test]
async fn result_with_other_extension_becomes_final_path() {
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(
        dir.path(),
        "audio.sh",
        r#"printf 'AUDIO' > "$HOME_DIR/result.m4a"
echo "odl-final $HOME_DIR/result.m4a"
"#,
    );
    let engine = engine(dir.path(), Some(ytdlp));
    let dest = dir.path().join("song.mp4");

    let (result, progress) = run(&engine, &dest).await;

    assert!(matches!(result.unwrap(), Outcome::Completed { bytes: 5 }));
    let final_path = dir.path().join("song.m4a");
    assert_eq!(progress.final_path(), Some(final_path.clone()));
    assert_eq!(std::fs::read(final_path).unwrap(), b"AUDIO");
    assert!(!dest.exists());
}

#[tokio::test]
async fn falls_back_to_scanning_when_final_line_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(dir.path(), "silent.sh", "printf 'X' > \"$HOME_DIR/result.mp4\"\n");
    let engine = engine(dir.path(), Some(ytdlp));
    let dest = dir.path().join("clip.mp4");

    let (result, _) = run(&engine, &dest).await;

    assert!(matches!(result.unwrap(), Outcome::Completed { bytes: 1 }));
    assert_eq!(std::fs::read(&dest).unwrap(), b"X");
}

#[tokio::test]
async fn failure_reports_redacted_error_and_leaves_no_dest() {
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(
        dir.path(),
        "fail.sh",
        r#"echo "WARNING: noise" >&2
echo "ERROR: [youtube] x: Video unavailable https://example.com/p?token=SECRET" >&2
exit 1
"#,
    );
    let engine = engine(dir.path(), Some(ytdlp));
    let dest = dir.path().join("clip.mp4");

    let (result, _) = run(&engine, &dest).await;

    let message = result.unwrap_err().to_string();
    assert!(message.contains("Video unavailable"), "{message}");
    assert!(!message.contains("SECRET"), "{message}");
    assert!(!dest.exists());
}

#[tokio::test]
async fn success_exit_without_any_file_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(dir.path(), "empty.sh", "exit 0\n");
    let engine = engine(dir.path(), Some(ytdlp));

    let (result, _) = run(&engine, &dir.path().join("clip.mp4")).await;

    assert!(matches!(result, Err(Error::InvalidResponse(_))), "{result:?}");
}

#[tokio::test]
async fn missing_ytdlp_is_reported_with_install_hint() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), Some(PathBuf::from("/nonexistent/yt-dlp")));

    // `Some(path yang tidak ada)` tidak boleh jatuh ke yt-dlp lain di mesin ini.
    let (result, _) = run(&engine, &dir.path().join("clip.mp4")).await;

    match result {
        Err(Error::Unsupported(message)) => assert!(message.contains("yt-dlp"), "{message}"),
        other => panic!("diharapkan Unsupported, dapat {other:?}"),
    }
}

#[tokio::test]
async fn missing_ffmpeg_is_reported_before_running_ytdlp() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let ytdlp = fake_ytdlp(dir.path(), "mark.sh", &format!("touch '{}'\n", marker.display()));
    let store = Arc::new(Store::open(&dir.path().join("state.db")).unwrap());
    let cfg = EngineConfig { ytdlp: Some(ytdlp), ffmpeg: Some(PathBuf::from("/nonexistent/ffmpeg")), ..EngineConfig::default() };
    let engine = Engine::new(cfg, store).unwrap();

    let (result, _) = run(&engine, &dir.path().join("clip.mp4")).await;

    assert!(matches!(result, Err(Error::Unsupported(_))), "{result:?}");
    assert!(!marker.exists(), "yt-dlp tidak boleh dijalankan tanpa ffmpeg");
}

#[tokio::test]
async fn cancel_stops_the_process_group_and_keeps_work_dir() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("pid");
    let ytdlp = fake_ytdlp(
        dir.path(),
        "slow.sh",
        &format!(
            "echo $$ > '{}'\necho \"odl-p downloading 10 1000 NA\"\nprintf 'partial' > \"$HOME_DIR/result.f137.mp4.part\"\nsleep 30\n",
            pid_file.display()
        ),
    );
    let engine = Arc::new(engine(dir.path(), Some(ytdlp)));
    let dest = dir.path().join("clip.mp4");
    let progress = Arc::new(Progress::default());
    let cancel = CancellationToken::new();

    let task = {
        let (engine, progress, cancel, dest) = (Arc::clone(&engine), Arc::clone(&progress), cancel.clone(), dest.clone());
        tokio::spawn(async move { engine.download(request(&dest), progress, cancel).await })
    };
    for _ in 0..100 {
        if progress.downloaded() == 10 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(progress.downloaded(), 10, "progres harus terbaca sebelum dibatalkan");
    cancel.cancel();

    let outcome = tokio::time::timeout(Duration::from_secs(10), task).await.expect("harus berhenti cepat").unwrap();
    assert_eq!(outcome.unwrap(), Outcome::Stopped);
    assert!(parts_dir(&dest).join("result.f137.mp4.part").exists(), "sisa parsial dipertahankan untuk lanjut");
    assert!(!dest.exists());

    let pid: i32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
    let alive = std::process::Command::new("kill").args(["-0", &pid.to_string()]).stderr(std::process::Stdio::null()).status().unwrap().success();
    assert!(!alive, "proses yt-dlp palsu masih hidup setelah dibatalkan");
}

fn request_with_cookie(dest: &Path, cookie: &str) -> DownloadRequest {
    DownloadRequest {
        headers: vec![("Cookie".to_owned(), cookie.to_owned())],
        ..request(dest)
    }
}

#[tokio::test]
async fn browser_cookies_reach_ytdlp_as_a_private_file_that_is_removed_afterwards() {
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.txt");
    let perms = dir.path().join("perms.txt");
    let ytdlp = fake_ytdlp(
        dir.path(),
        "cookies.sh",
        &format!(
            r#"COOKIES=""
while [ $# -gt 0 ]; do if [ "$1" = "--cookies" ]; then COOKIES="$2"; fi; shift; done
[ -n "$COOKIES" ] || exit 7
cp "$COOKIES" '{seen}'
stat -f '%Lp' "$COOKIES" > '{perms}'
printf 'V' > "$HOME_DIR/result.mp4"
echo "odl-final $HOME_DIR/result.mp4"
"#,
            seen = seen.display(),
            perms = perms.display()
        ),
    );
    let engine = engine(dir.path(), Some(ytdlp));
    let dest = dir.path().join("clip.mp4");
    let progress = Arc::new(Progress::default());

    let result = engine
        .download(request_with_cookie(&dest, "SID=abc; HSID=d"), progress, CancellationToken::new())
        .await;

    assert!(matches!(result.unwrap(), Outcome::Completed { bytes: 1 }));
    let content = std::fs::read_to_string(&seen).unwrap();
    assert!(content.contains(".youtube.com\tTRUE\t/\tTRUE\t0\tSID\tabc"), "{content}");
    assert!(content.contains("\tHSID\td"), "{content}");
    assert_eq!(std::fs::read_to_string(&perms).unwrap().trim(), "600");
    assert!(!parts_dir(&dest).exists());
}

#[tokio::test]
async fn cookie_file_is_removed_when_ytdlp_fails_and_when_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(dir.path(), "fail.sh", "echo 'ERROR: boom' >&2\nexit 1\n");
    let failing = engine(dir.path(), Some(ytdlp));
    let dest = dir.path().join("clip.mp4");

    let result = failing
        .download(request_with_cookie(&dest, "SID=abc"), Arc::new(Progress::default()), CancellationToken::new())
        .await;

    assert!(result.is_err());
    assert!(!parts_dir(&dest).join("cookies.txt").exists(), "cookie tidak boleh tertinggal setelah gagal");

    let slow = fake_ytdlp(dir.path(), "slow.sh", "echo \"odl-p downloading 1 10 NA\"\nsleep 30\n");
    let engine = Arc::new(engine(dir.path(), Some(slow)));
    let dest2 = dir.path().join("clip2.mp4");
    let progress = Arc::new(Progress::default());
    let cancel = CancellationToken::new();
    let task = {
        let (engine, progress, cancel, dest2) = (Arc::clone(&engine), Arc::clone(&progress), cancel.clone(), dest2.clone());
        tokio::spawn(async move { engine.download(request_with_cookie(&dest2, "SID=abc"), progress, cancel).await })
    };
    for _ in 0..100 {
        if progress.downloaded() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(parts_dir(&dest2).join("cookies.txt").exists(), "cookie ada selama yt-dlp berjalan");
    cancel.cancel();
    let outcome = tokio::time::timeout(Duration::from_secs(10), task).await.unwrap().unwrap();
    assert_eq!(outcome.unwrap(), Outcome::Stopped);
    assert!(!parts_dir(&dest2).join("cookies.txt").exists(), "cookie dihapus setelah dibatalkan");
}

#[tokio::test]
async fn no_cookie_file_without_cookie_header() {
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(
        dir.path(),
        "nocookie.sh",
        "for a in \"$@\"; do [ \"$a\" = \"--cookies\" ] && exit 9; done\nprintf 'V' > \"$HOME_DIR/result.mp4\"\n",
    );
    let engine = engine(dir.path(), Some(ytdlp));

    let (result, _) = run(&engine, &dir.path().join("clip.mp4")).await;

    assert!(matches!(result.unwrap(), Outcome::Completed { bytes: 1 }));
}

/// yt-dlp palsu yang mencatat tiap pemanggilan ke `runs` (`cookie` atau `anon`), lalu menjalankan
/// `with_cookies` atau `anonymous` sesuai ada tidaknya `--cookies`.
fn cookie_aware(dir: &Path, runs: &Path, with_cookies: &str, anonymous: &str) -> PathBuf {
    fake_ytdlp(
        dir,
        "aware.sh",
        &format!(
            r#"MODE=anon
for a in "$@"; do [ "$a" = "--cookies" ] && MODE=cookie; done
echo "$MODE" >> '{runs}'
if [ "$MODE" = cookie ]; then
{with_cookies}
else
[ -e "$HOME_DIR/cookies.txt" ] && exit 8
{anonymous}
fi
"#,
            runs = runs.display()
        ),
    )
}

const RELOAD_ERROR: &str = "echo 'ERROR: [youtube] abc: The page needs to be reloaded.' >&2\nexit 1";
const SUCCEED: &str = "printf 'V' > \"$HOME_DIR/result.mp4\"\necho \"odl-final $HOME_DIR/result.mp4\"";

async fn run_with_cookie(ytdlp: PathBuf, dir: &Path) -> (Result<Outcome, Error>, PathBuf) {
    let dest = dir.join("clip.mp4");
    let result = engine(dir, Some(ytdlp))
        .download(request_with_cookie(&dest, "SID=abc"), Arc::new(Progress::default()), CancellationToken::new())
        .await;
    (result, dest)
}

#[tokio::test]
async fn rejected_cookie_session_is_retried_once_without_cookies() {
    let dir = tempfile::tempdir().unwrap();
    let runs = dir.path().join("runs.txt");
    let ytdlp = cookie_aware(dir.path(), &runs, RELOAD_ERROR, SUCCEED);

    let (result, dest) = run_with_cookie(ytdlp, dir.path()).await;

    assert!(matches!(result, Ok(Outcome::Completed { bytes: 1 })), "{result:?}");
    assert_eq!(std::fs::read_to_string(&runs).unwrap(), "cookie\nanon\n");
    assert_eq!(std::fs::read(&dest).unwrap(), b"V");
}

#[tokio::test]
async fn other_errors_with_cookies_are_not_retried() {
    let dir = tempfile::tempdir().unwrap();
    let runs = dir.path().join("runs.txt");
    let ytdlp = cookie_aware(dir.path(), &runs, "echo 'ERROR: boom' >&2\nexit 1", SUCCEED);

    let (result, _) = run_with_cookie(ytdlp, dir.path()).await;

    assert!(result.unwrap_err().to_string().contains("boom"));
    assert_eq!(std::fs::read_to_string(&runs).unwrap(), "cookie\n");
}

#[tokio::test]
async fn failed_anonymous_retry_reports_both_errors() {
    let dir = tempfile::tempdir().unwrap();
    let runs = dir.path().join("runs.txt");
    let ytdlp = cookie_aware(dir.path(), &runs, RELOAD_ERROR, "echo 'ERROR: Private video' >&2\nexit 1");

    let (result, _) = run_with_cookie(ytdlp, dir.path()).await;

    let message = result.unwrap_err().to_string();
    assert!(message.contains("The page needs to be reloaded") && message.contains("Private video"), "{message}");
    assert_eq!(std::fs::read_to_string(&runs).unwrap(), "cookie\nanon\n");
}

#[tokio::test]
async fn reload_error_without_cookies_is_not_retried() {
    let dir = tempfile::tempdir().unwrap();
    let runs = dir.path().join("runs.txt");
    let ytdlp = cookie_aware(dir.path(), &runs, SUCCEED, RELOAD_ERROR);

    let (result, _) = run(&engine(dir.path(), Some(ytdlp)), &dir.path().join("clip.mp4")).await;

    assert!(result.unwrap_err().to_string().contains("reloaded"));
    assert_eq!(std::fs::read_to_string(&runs).unwrap(), "anon\n");
}

const PRINT_INFO: &str = r#"echo '{"formats":[{"vcodec":"h264","width":1280,"height":720}]}'"#;

#[tokio::test]
async fn listing_qualities_reads_the_info_json_without_downloading() {
    let dir = tempfile::tempdir().unwrap();
    let args = dir.path().join("args.txt");
    let ytdlp = fake_ytdlp(dir.path(), "info.sh", &format!("printf '%s\\n' \"$@\" > '{}'\n{PRINT_INFO}\n", args.display()));

    let list = list_video_qualities(PAGE_URL, None, Some(ytdlp)).await.unwrap();

    assert_eq!(list.iter().map(|q| q.label.as_str()).collect::<Vec<_>>(), ["720p"]);
    let args = std::fs::read_to_string(args).unwrap();
    assert!(args.lines().any(|a| a == "-J"), "{args}");
    assert!(args.ends_with(&format!("--\n{PAGE_URL}\n")), "{args}");
    assert!(!args.contains("--cookies"), "{args}");
}

#[tokio::test]
async fn listing_retries_without_rejected_cookies_and_removes_the_cookie_file() {
    let dir = tempfile::tempdir().unwrap();
    let runs = dir.path().join("runs.txt");
    let cookie_path = dir.path().join("cookie-path.txt");
    let with_cookies = format!(
        "while [ $# -gt 0 ]; do [ \"$1\" = \"--cookies\" ] && echo \"$2\" > '{}'; shift; done\n{RELOAD_ERROR}",
        cookie_path.display()
    );
    // `$@` habis oleh `shift`, jadi cabang bercookie tidak memakainya lagi.
    let ytdlp = cookie_aware(dir.path(), &runs, &with_cookies, PRINT_INFO);

    let list = list_video_qualities(PAGE_URL, Some("SID=abc"), Some(ytdlp)).await.unwrap();

    assert_eq!(list.len(), 1);
    assert_eq!(std::fs::read_to_string(&runs).unwrap(), "cookie\nanon\n");
    let used = PathBuf::from(std::fs::read_to_string(&cookie_path).unwrap().trim());
    assert!(!used.exists() && !used.parent().unwrap().exists(), "{used:?} tertinggal");
}

#[tokio::test]
async fn listing_reports_errors_and_rejects_other_urls() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let ytdlp = fake_ytdlp(dir.path(), "fail.sh", &format!("touch '{}'\necho 'ERROR: Private video https://x/?token=S' >&2\nexit 1\n", marker.display()));

    let message = list_video_qualities("https://example.com/a", None, Some(ytdlp.clone())).await.unwrap_err();
    assert!(!marker.exists(), "{message}");

    let message = list_video_qualities(PAGE_URL, None, Some(ytdlp)).await.unwrap_err();
    assert!(message.contains("Private video") && !message.contains("token"), "{message}");

    let empty = fake_ytdlp(dir.path(), "empty.sh", "echo '{}'\n");
    assert!(list_video_qualities(PAGE_URL, None, Some(empty)).await.is_err());
}

/// yt-dlp palsu: `-J` mencetak info (setelah `delay` detik), `--load-info-json` menjalankan
/// `with_info`, dan unduhan dari URL berhasil. Tiap pemanggilan dicatat ke `runs`.
fn info_aware(dir: &Path, runs: &Path, delay: &str, with_info: &str) -> PathBuf {
    fake_ytdlp(
        dir,
        "info-aware.sh",
        &format!(
            r#"MODE=url; INFO=""; PREV=""
for a in "$@"; do
  [ "$a" = "-J" ] && MODE=list
  [ "$PREV" = "--load-info-json" ] && MODE=info && INFO="$a"
  PREV="$a"
done
echo "$MODE" >> '{runs}'
case "$MODE" in
list) sleep {delay}; {PRINT_INFO} ;;
info) grep -q formats "$INFO" || exit 9
[ "$(stat -f %Lp "$INFO")" = 600 ] || exit 10
{with_info} ;;
url) {SUCCEED} ;;
esac
"#,
            runs = runs.display()
        ),
    )
}

#[tokio::test]
async fn download_reuses_the_info_of_the_quality_list() {
    let dir = tempfile::tempdir().unwrap();
    let runs = dir.path().join("runs.txt");
    let ytdlp = info_aware(dir.path(), &runs, "0", SUCCEED);

    list_video_qualities(PAGE_URL, None, Some(ytdlp.clone())).await.unwrap();
    list_video_qualities(PAGE_URL, None, Some(ytdlp.clone())).await.unwrap();
    let (result, _) = run(&engine(dir.path(), Some(ytdlp.clone())), &dir.path().join("a.mp4")).await;
    assert!(matches!(result, Ok(Outcome::Completed { bytes: 1 })), "{result:?}");
    assert_eq!(std::fs::read_to_string(&runs).unwrap(), "list\ninfo\n");

    // Info tanpa cookie tidak dipakai untuk unduhan bercookie.
    let (result, _) = run_with_cookie(ytdlp, dir.path()).await;
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(std::fs::read_to_string(&runs).unwrap(), "list\ninfo\nurl\n");
}

#[tokio::test]
async fn download_waits_for_a_quality_list_that_is_still_loading() {
    let dir = tempfile::tempdir().unwrap();
    let runs = dir.path().join("runs.txt");
    let ytdlp = info_aware(dir.path(), &runs, "1", SUCCEED);

    let listing = tokio::spawn({
        let ytdlp = ytdlp.clone();
        async move { list_video_qualities(PAGE_URL, None, Some(ytdlp)).await }
    });
    while !runs.exists() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let (result, _) = run(&engine(dir.path(), Some(ytdlp)), &dir.path().join("a.mp4")).await;

    assert!(result.is_ok(), "{result:?}");
    assert!(listing.await.unwrap().is_ok());
    assert_eq!(std::fs::read_to_string(&runs).unwrap(), "list\ninfo\n");
}

#[tokio::test]
async fn rejected_saved_info_falls_back_to_a_fresh_extraction() {
    let dir = tempfile::tempdir().unwrap();
    let runs = dir.path().join("runs.txt");
    let ytdlp = info_aware(dir.path(), &runs, "0", "echo 'ERROR: HTTP Error 403' >&2; exit 1");

    list_video_qualities(PAGE_URL, None, Some(ytdlp.clone())).await.unwrap();
    let (result, _) = run(&engine(dir.path(), Some(ytdlp)), &dir.path().join("a.mp4")).await;

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(std::fs::read_to_string(&runs).unwrap(), "list\ninfo\nurl\n");
}

#[tokio::test]
async fn phases_cover_the_time_before_and_after_the_transfer() {
    let dir = tempfile::tempdir().unwrap();
    let step = |name: &str| format!("while [ ! -e '{}' ]; do sleep 0.02; done\n", dir.path().join(name).display());
    let body = format!(
        "{}echo 'odl-p downloading 50 100 NA'\n{}echo 'odl-p finished 100 100 NA'\necho 'odl-pp abc'\n{}{SUCCEED}\n",
        step("one"), step("two"), step("three"),
    );
    let ytdlp = fake_ytdlp(dir.path(), "phases.sh", &body);
    let engine = engine(dir.path(), Some(ytdlp));
    let progress = Arc::new(Progress::default());
    let mut request = request(&dir.path().join("a.mp3"));
    request.audio = Some(AudioFormat::Mp3);
    let task = tokio::spawn({
        let progress = Arc::clone(&progress);
        async move { engine.download(request, progress, CancellationToken::new()).await }
    });

    for (phase, next) in [(Phase::Preparing, "one"), (Phase::TransferringSource, "two"), (Phase::Processing, "three")] {
        tokio::time::timeout(Duration::from_secs(10), async {
            while progress.phase() != Some(phase) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("tahap {phase:?} tidak pernah tampil"));
        std::fs::write(dir.path().join(next), b"").unwrap();
    }
    assert!(task.await.unwrap().is_ok());
}

/// yt-dlp palsu yang menyimpan argumennya (satu per baris) ke `args.txt` di `dir`.
fn args_recorder(dir: &Path) -> PathBuf {
    fake_ytdlp(
        dir,
        "record.sh",
        &format!("printf '%s\\n' \"$@\" > '{}'\nprintf 'V' > \"$HOME_DIR/result.mp4\"\n", dir.join("args.txt").display()),
    )
}

fn recorded_args(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("args.txt")).unwrap().lines().map(str::to_owned).collect()
}

#[tokio::test]
async fn quality_cap_comes_from_the_request_then_the_engine_default() {
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = args_recorder(dir.path());

    // Permintaan 720 mengalahkan bawaan engine 480.
    let store = Arc::new(Store::open(&dir.path().join("s1.db")).unwrap());
    let cfg = EngineConfig { ytdlp: Some(ytdlp.clone()), ffmpeg: Some(PathBuf::from("/bin/sh")), hls_max_height: Some(480), ..EngineConfig::default() };
    let first = Engine::new(cfg.clone(), store).unwrap();
    let mut req = request(&dir.path().join("a.mp4"));
    req.max_height = Some(720);
    first.download(req, Arc::new(Progress::default()), CancellationToken::new()).await.unwrap();
    let args = recorded_args(dir.path());
    assert!(args.windows(2).any(|w| w == ["-S", "res:720"]), "{args:?}");

    // Tanpa batas di permintaan: bawaan engine.
    let store = Arc::new(Store::open(&dir.path().join("s2.db")).unwrap());
    let second = Engine::new(cfg, store).unwrap();
    second.download(request(&dir.path().join("b.mp4")), Arc::new(Progress::default()), CancellationToken::new()).await.unwrap();
    assert!(recorded_args(dir.path()).windows(2).any(|w| w == ["-S", "res:480"]));

    // Tanpa keduanya: tidak ada -S sama sekali (terbaik).
    let other = tempfile::tempdir().unwrap();
    let ytdlp = args_recorder(other.path());
    let third = engine(other.path(), Some(ytdlp));
    third.download(request(&other.path().join("c.mp4")), Arc::new(Progress::default()), CancellationToken::new()).await.unwrap();
    assert!(!recorded_args(other.path()).contains(&"-S".to_owned()));
}

#[tokio::test]
async fn m4a_request_asks_for_m4a_and_names_the_file_after_the_title() {
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(
        dir.path(),
        "audio.sh",
        &format!(
            "printf '%s\\n' \"$@\" > '{}'\necho \"odl-title Me at the zoo\"\nprintf 'AAC' > \"$HOME_DIR/result.m4a\"\necho \"odl-final $HOME_DIR/result.m4a\"\n",
            dir.path().join("args.txt").display()
        ),
    );
    let engine = engine(dir.path(), Some(ytdlp));
    // Nama awal dari app memakai .mp4; hasil audio tetap berakhir sebagai .m4a berjudul video.
    let mut req = request(&dir.path().join("youtube-x.mp4"));
    req.audio = Some(AudioFormat::M4a);
    let progress = Arc::new(Progress::default());

    let result = engine.download(req, Arc::clone(&progress), CancellationToken::new()).await;

    assert!(matches!(result.unwrap(), Outcome::Completed { bytes: 3 }));
    let expected = dir.path().join("Me at the zoo.m4a");
    assert_eq!(progress.final_path(), Some(expected.clone()));
    assert_eq!(std::fs::read(expected).unwrap(), b"AAC");
    let args = recorded_args(dir.path());
    assert!(args.contains(&"-x".to_owned()) && args.windows(2).any(|w| w == ["--audio-format", "m4a"]), "{args:?}");
    assert!(!dir.path().join("youtube-x.mp4").exists());
}

#[tokio::test]
async fn mp3_request_asks_for_mp3_and_names_the_file_after_the_title() {
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(
        dir.path(),
        "mp3.sh",
        &format!(
            "printf '%s\\n' \"$@\" > '{}'\necho \"odl-title Me at the zoo\"\nprintf 'ID3' > \"$HOME_DIR/result.mp3\"\necho \"odl-final $HOME_DIR/result.mp3\"\n",
            dir.path().join("args.txt").display()
        ),
    );
    let engine = engine(dir.path(), Some(ytdlp));
    let mut req = request(&dir.path().join("youtube-x.mp4"));
    req.audio = Some(AudioFormat::Mp3);
    let progress = Arc::new(Progress::default());

    let result = engine.download(req, Arc::clone(&progress), CancellationToken::new()).await;

    assert!(matches!(result.unwrap(), Outcome::Completed { bytes: 3 }));
    assert_eq!(progress.final_path(), Some(dir.path().join("Me at the zoo.mp3")));
    let args = recorded_args(dir.path());
    assert!(args.windows(2).any(|w| w == ["--audio-format", "mp3"]), "{args:?}");
    assert!(!args.iter().any(|a| a.contains("m4a")), "{args:?}");
}

#[tokio::test]
async fn existing_destination_is_rejected_before_running() {
    let dir = tempfile::tempdir().unwrap();
    let ytdlp = fake_ytdlp(dir.path(), "ok.sh", TWO_STREAMS);
    let engine = engine(dir.path(), Some(ytdlp));
    let dest = dir.path().join("clip.mp4");
    std::fs::write(&dest, b"old").unwrap();

    let (result, _) = run(&engine, &dest).await;

    assert!(matches!(result, Err(Error::DestinationExists(_))), "{result:?}");
    assert_eq!(std::fs::read(&dest).unwrap(), b"old");
}

/// Memakai yt-dlp, ffmpeg, dan jaringan sungguhan. Jalankan manual:
/// `cargo test -p opendownloader-core --test ytdlp -- --ignored --nocapture`
#[tokio::test]
#[ignore = "butuh jaringan, yt-dlp, dan ffmpeg terpasang"]
async fn real_ytdlp_downloads_a_youtube_video() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), None);
    let engine = {
        // `engine()` mengisi ffmpeg palsu; di sini ffmpeg sungguhan diperlukan.
        let store = Arc::new(Store::open(&dir.path().join("real.db")).unwrap());
        drop(engine);
        Engine::new(EngineConfig::default(), store).unwrap()
    };
    let dest = dir.path().join("zoo.mp4");

    let (result, progress) = run(&engine, &dest).await;

    let outcome = result.expect("unduhan yt-dlp sungguhan gagal");
    let Outcome::Completed { bytes } = outcome else { panic!("{outcome:?}") };
    assert!(bytes > 100_000, "ukuran {bytes}");
    assert_eq!(progress.downloaded(), bytes);
    let titled = dir.path().join("Me at the zoo.mp4");
    assert_eq!(progress.final_path(), Some(titled.clone()), "nama berkas harus judul asli video");
    let dest = titled;
    let probe = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "stream=codec_type", "-of", "csv=p=0"])
        .arg(&dest)
        .output()
        .expect("ffprobe");
    let streams = String::from_utf8_lossy(&probe.stdout);
    assert!(streams.contains("video") && streams.contains("audio"), "streams: {streams}");
}

/// yt-dlp sungguhan dengan batas 144p. Video uji juga punya 240p (tanpa batas, bawaan memilih 240p),
/// jadi hasil 144 tinggi membuktikan batas dipakai.
#[tokio::test]
#[ignore = "butuh jaringan, yt-dlp, dan ffmpeg terpasang"]
async fn real_ytdlp_respects_the_height_cap() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("cap.db")).unwrap());
    let engine = Engine::new(EngineConfig::default(), store).unwrap();
    let mut req = request(&dir.path().join("cap.mp4"));
    req.max_height = Some(144);
    let progress = Arc::new(Progress::default());

    engine.download(req, Arc::clone(&progress), CancellationToken::new()).await.expect("unduhan gagal");

    let file = progress.final_path().unwrap_or_else(|| dir.path().join("cap.mp4"));
    let probe = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=height", "-of", "csv=p=0"])
        .arg(&file)
        .output()
        .expect("ffprobe");
    let height: u32 = String::from_utf8_lossy(&probe.stdout).trim().parse().expect("tinggi video");
    assert_eq!(height, 144, "batas 144p harus menghasilkan video 144p, bukan {height}p");
}

/// yt-dlp sungguhan, MP3: hasil harus berkas MP3 tanpa aliran video.
#[tokio::test]
#[ignore = "butuh jaringan, yt-dlp, dan ffmpeg terpasang"]
async fn real_ytdlp_mp3_produces_an_mp3_without_video() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("mp3.db")).unwrap());
    let engine = Engine::new(EngineConfig::default(), store).unwrap();
    let mut req = request(&dir.path().join("youtube-x.mp3"));
    req.audio = Some(AudioFormat::Mp3);
    let progress = Arc::new(Progress::default());

    engine.download(req, Arc::clone(&progress), CancellationToken::new()).await.expect("unduhan gagal");

    let file = progress.final_path().expect("nama dari judul");
    assert_eq!(file, dir.path().join("Me at the zoo.mp3"));
    let probe = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "stream=codec_type,codec_name", "-of", "csv=p=0"])
        .arg(&file)
        .output()
        .expect("ffprobe");
    let streams = String::from_utf8_lossy(&probe.stdout);
    assert!(streams.contains("mp3") && !streams.contains("video"), "streams: {streams}");
}

/// yt-dlp sungguhan, hanya audio: hasil harus M4A tanpa aliran video.
#[tokio::test]
#[ignore = "butuh jaringan, yt-dlp, dan ffmpeg terpasang"]
async fn real_ytdlp_audio_only_produces_an_m4a_without_video() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("audio.db")).unwrap());
    let engine = Engine::new(EngineConfig::default(), store).unwrap();
    let mut req = request(&dir.path().join("youtube-x.m4a"));
    req.audio = Some(AudioFormat::M4a);
    let progress = Arc::new(Progress::default());

    engine.download(req, Arc::clone(&progress), CancellationToken::new()).await.expect("unduhan gagal");

    let file = progress.final_path().expect("nama dari judul");
    assert_eq!(file, dir.path().join("Me at the zoo.m4a"));
    let probe = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "stream=codec_type,codec_name", "-of", "csv=p=0"])
        .arg(&file)
        .output()
        .expect("ffprobe");
    let streams = String::from_utf8_lossy(&probe.stdout);
    assert!(streams.contains("audio") && !streams.contains("video"), "streams: {streams}");
}

/// yt-dlp sungguhan: unduhan setelah daftar kualitas tidak mengekstrak ulang, dan tahap konversi tampil.
#[tokio::test]
#[ignore = "butuh jaringan, yt-dlp, dan ffmpeg terpasang"]
async fn real_ytdlp_download_after_listing_starts_sooner_and_reports_conversion() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("reuse.db")).unwrap());
    let engine = Engine::new(EngineConfig::default(), store).unwrap();
    let url = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
    let started = std::time::Instant::now();
    list_video_qualities(url, None, None).await.expect("daftar kualitas");
    let listing = started.elapsed();

    let mut req = request(&dir.path().join("x.mp3"));
    req.url = url.to_owned();
    req.audio = Some(AudioFormat::Mp3);
    let progress = Arc::new(Progress::default());
    let started = std::time::Instant::now();
    let watcher = tokio::spawn({
        let progress = Arc::clone(&progress);
        async move {
            let mut phases = Vec::new();
            loop {
                if phases.last().map(|(phase, _)| *phase) != Some(progress.phase()) {
                    phases.push((progress.phase(), started.elapsed()));
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
                if phases.last().is_some_and(|(phase, _)| *phase == Some(Phase::Processing)) {
                    return phases;
                }
            }
        }
    });
    engine.download(req, Arc::clone(&progress), CancellationToken::new()).await.expect("unduhan gagal");
    let phases = tokio::time::timeout(Duration::from_secs(1), watcher).await.expect("tahap konversi").unwrap();
    println!("daftar {listing:?}, tahap {phases:?}, selesai {:?}", started.elapsed());

    let first_bytes = phases.iter().find(|(phase, _)| *phase == Some(Phase::TransferringSource)).expect("transfer").1;
    assert!(first_bytes < listing, "mulai {first_bytes:?}, daftar {listing:?}");
}
