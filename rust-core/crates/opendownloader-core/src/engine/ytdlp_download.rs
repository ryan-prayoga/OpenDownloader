//! Unduhan lewat yt-dlp (YouTube dan situs video lain yang URL medianya tidak bisa diambil dari
//! lalu lintas mentah). yt-dlp berjalan sebagai subprocess dan mengunduh sendiri ke
//! `<dest>.odparts/`; kita membaca progresnya, menghentikannya saat jeda/batal, lalu memindahkan
//! hasilnya ke `dest` lewat jalur penyelesaian yang sama dengan HLS/DASH (fsync, SHA-256, rename).
//!
//! Jeda = hentikan prosesnya dan simpan folder sementara; lanjut = jalankan lagi, yt-dlp
//! meneruskan berkas `.part` miliknya.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use opendownloader_ipc::message::FormatOption;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::hls_download::{find_executable, HlsJob};
use super::{part_path, Engine, Outcome, Phase, Progress};
use crate::error::{Error, Result};
use crate::ytdlp::{self, AudioFormat, ProgressTracker};

/// Nama berkas hasil di dalam folder sementara; ekstensinya dipilih yt-dlp.
const RESULT_STEM: &str = "result";
/// Stderr yang disimpan untuk pesan galat (bagian akhirnya saja).
const STDERR_KEEP: usize = 16 * 1024;
const TERM_GRACE: Duration = Duration::from_secs(3);
const EXTRA_BIN_DIRS: [&str; 3] = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"];

fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    dirs.extend(EXTRA_BIN_DIRS.map(PathBuf::from));
    dirs
}

/// yt-dlp dari `OPENDOWNLOADER_YTDLP`, PATH, lalu lokasi Homebrew (aplikasi GUI tidak mewarisi PATH shell).
pub fn find_ytdlp() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("OPENDOWNLOADER_YTDLP").map(PathBuf::from) {
        return explicit.is_file().then_some(explicit);
    }
    find_executable("yt-dlp", &search_dirs())
}

/// `PATH` untuk yt-dlp: milik proses ditambah lokasi Homebrew.
fn child_path() -> Result<std::ffi::OsString> {
    let mut path_env = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
    path_env.extend(EXTRA_BIN_DIRS.map(PathBuf::from));
    std::env::join_paths(path_env).map_err(|e| Error::InvalidRequest(e.to_string()))
}

/// Sumber info video untuk satu unduhan.
#[derive(Clone, Copy)]
enum Source<'a> {
    /// Halaman yang diekstrak yt-dlp.
    Url(&'a str),
    /// Info yang sudah diekstrak saat daftar kualitas dibuat.
    Info(&'a Path),
}

/// Argumen yt-dlp untuk satu unduhan. Murni, supaya bisa dites tanpa menjalankan apa pun.
#[allow(clippy::too_many_arguments)]
fn build_args(
    source: Source<'_>,
    work_dir: &Path,
    ffmpeg_dir: &Path,
    deno: Option<&Path>,
    max_height: Option<u64>,
    cookies: Option<&Path>,
    audio: Option<AudioFormat>,
) -> Vec<std::ffi::OsString> {
    use std::ffi::OsString;
    let mut args: Vec<OsString> = [
        "--no-playlist",
        // Cadangan kalau URL ternyata daftar putar: hasilnya harus satu berkas.
        "--playlist-items",
        "1",
        "--no-warnings",
        "--no-colors",
        "--newline",
        "--quiet",
        "--progress",
        "--no-simulate",
        "--no-mtime",
        "--no-config-locations",
        "-N",
        "4",
    ]
    .map(OsString::from)
    .into();
    args.extend(ytdlp::quality_args(max_height, audio).into_iter().map(OsString::from));
    args.push("--ffmpeg-location".into());
    args.push(ffmpeg_dir.into());
    if let Some(deno) = deno {
        args.push("--js-runtimes".into());
        let mut runtime = OsString::from("deno:");
        runtime.push(deno);
        args.push(runtime);
    }
    if let Some(cookies) = cookies {
        args.push("--cookies".into());
        args.push(cookies.into());
    }
    for (scope, dir) in [("home", work_dir), ("temp", work_dir)] {
        args.push("-P".into());
        let mut value = OsString::from(format!("{scope}:"));
        value.push(dir);
        args.push(value);
    }
    args.extend(["-o".into(), format!("{RESULT_STEM}.%(ext)s").into()]);
    args.extend(["--progress-template".into(), ytdlp::progress_template().into()]);
    args.extend(["--print".into(), ytdlp::title_print_template().into()]);
    args.extend(["--print".into(), ytdlp::processing_print_template().into()]);
    args.extend(["--print".into(), ytdlp::sizes_print_template().into()]);
    args.extend(["--print".into(), ytdlp::final_print_template().into()]);
    match source {
        Source::Info(path) => args.extend(["--load-info-json".into(), path.into()]),
        // `--` supaya URL tidak pernah dibaca sebagai opsi.
        Source::Url(url) => args.extend(["--".into(), url.into()]),
    }
    args
}

/// Hasil yt-dlp di `dir` kalau baris `odl-final` tidak sempat terbaca: berkas `result.<ext>` yang
/// bukan sisa parsial.
fn find_result(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .find(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            // Hasil akhir = `result.<ext>` dengan satu ekstensi; sisa seperti `result.f137.mp4`,
            // `result.mp4.part`, `result.mp4.ytdl`, dan `result.temp.mp4` punya titik tambahan.
            name.strip_prefix(RESULT_STEM)
                .and_then(|rest| rest.strip_prefix('.'))
                .is_some_and(|ext| !ext.is_empty() && !ext.contains('.'))
                && path.is_file()
        })
}

/// Kirim `signal` ke seluruh grup proses (yt-dlp dan ffmpeg anaknya).
fn signal_group(pid: u32, signal: libc::c_int) {
    // SAFETY: kill(2) dengan pid negatif menarget grup proses yang kita buat sendiri lewat
    // `process_group(0)`; tidak ada memori yang disentuh.
    unsafe {
        libc::kill(-(pid as libc::pid_t), signal);
    }
}

async fn terminate(child: &mut tokio::process::Child) {
    let Some(pid) = child.id() else { return };
    signal_group(pid, libc::SIGTERM);
    if tokio::time::timeout(TERM_GRACE, child.wait()).await.is_err() {
        signal_group(pid, libc::SIGKILL);
        let _ = child.wait().await;
    }
}

/// `<folder dest>/<judul>.<ext>`, atau `<judul> (N).<ext>` kalau sudah ada. Nama tujuan awal (`dest`)
/// dihitung bebas karena memang belum ada.
fn titled_destination(dest: &Path, stem: &str, ext: &str) -> PathBuf {
    let folder = dest.parent().map(Path::to_path_buf).unwrap_or_default();
    let name = ytdlp::unique_file_name(stem, ext, |candidate| folder.join(candidate).try_exists().unwrap_or(true));
    folder.join(name)
}

/// Berkas rahasia (cookie, info video bertanda tangan) yang dihapus saat guard dilepas, apa pun jalur keluarnya (selesai, galat, batal).
struct PrivateFile(PathBuf);

impl PrivateFile {
    /// Tulis berkas baru yang hanya bisa dibaca pemiliknya.
    fn create(path: PathBuf, content: &str) -> std::io::Result<PrivateFile> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;

        let _ = std::fs::remove_file(&path);
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
        let guard = PrivateFile(path);
        file.write_all(content.as_bytes())?;
        Ok(guard)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for PrivateFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Tulis nilai header `Cookie` sebagai berkas cookie Netscape di `work`. `None` kalau tidak
/// ada cookie atau situsnya tidak dikenal (cookie tidak akan dikirim ke domain yang tidak jelas).
fn write_cookie_file(work: &Path, url: &str, header: Option<&str>) -> Result<Option<PrivateFile>> {
    let Some(header) = header else { return Ok(None) };
    let Some(domain) = ytdlp::cookie_domain(url) else { return Ok(None) };
    let Some(content) = ytdlp::netscape_cookie_file(header, &domain) else { return Ok(None) };
    Ok(Some(PrivateFile::create(work.join("cookies.txt"), &content)?))
}

/// Yang dibaca dari satu kali menjalankan yt-dlp sampai prosesnya selesai.
struct Run {
    status: std::process::ExitStatus,
    stderr: String,
    reported_path: Option<PathBuf>,
    /// `(tujuan, stem)` dari judul video, kalau yt-dlp sempat melaporkannya.
    titled: Option<(PathBuf, String)>,
}

/// Jalankan yt-dlp sekali sambil meneruskan progres. `None` berarti dihentikan lewat `cancel`.
async fn run_ytdlp(
    mut command: tokio::process::Command,
    dest: &Path,
    audio: Option<AudioFormat>,
    progress: &Progress,
    cancel: &CancellationToken,
) -> Result<Option<Run>> {
    let mut child = command
        .spawn()
        .map_err(|e| Error::Io(std::io::Error::other(format!("could not run yt-dlp: {e}"))))?;

    let stdout = child.stdout.take().ok_or_else(|| Error::Io(std::io::Error::other("yt-dlp stdout is unavailable")))?;
    let mut stderr = child.stderr.take().ok_or_else(|| Error::Io(std::io::Error::other("yt-dlp stderr is unavailable")))?;
    // Stderr dikuras terus supaya yt-dlp tidak macet saat pipanya penuh; hanya ekornya yang disimpan.
    let stderr_task = tokio::spawn(async move {
        let mut tail: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        while let Ok(n) = stderr.read(&mut chunk).await {
            if n == 0 {
                break;
            }
            tail.extend_from_slice(&chunk[..n]);
            if tail.len() > STDERR_KEEP {
                tail.drain(..tail.len() - STDERR_KEEP);
            }
        }
        String::from_utf8_lossy(&tail).into_owned()
    });

    let mut lines = BufReader::new(stdout).lines();
    let mut tracker = ProgressTracker::default();
    let mut reported_path: Option<PathBuf> = None;
    // Nama berkas dari judul video; dipilih begitu yt-dlp melaporkan judulnya, jadi daftar unduhan
    // sudah memakai nama itu selama unduhan berjalan (snapshot mengikuti `final_path`).
    let mut titled: Option<(PathBuf, String)> = None;
    loop {
        tokio::select! {
            line = lines.next_line() => match line {
                Ok(Some(line)) => {
                    if let Some(parsed) = ytdlp::parse_progress_line(&line) {
                        let (downloaded, total) = tracker.update(parsed);
                        progress.set_phase((audio == Some(AudioFormat::Mp3)).then_some(Phase::TransferringSource));
                        progress.set_downloaded(downloaded);
                        progress.set_total(total);
                    } else if ytdlp::is_processing_start(&line) {
                        progress.set_phase(Some(Phase::Processing));
                    } else if line.starts_with(ytdlp::SIZES_PREFIX) {
                        tracker.set_planned_total(ytdlp::parse_sizes_line(&line));
                    } else if let Some(path) = ytdlp::parse_final_line(&line) {
                        reported_path = Some(PathBuf::from(path));
                    } else if let Some(stem) = ytdlp::parse_title_line(&line).and_then(ytdlp::sanitize_title) {
                        let ext = match audio {
                            Some(format) => format.extension(),
                            None => dest.extension().and_then(|e| e.to_str()).unwrap_or("mp4"),
                        }
                        .to_owned();
                        let target = titled_destination(dest, &stem, &ext);
                        if target != dest {
                            progress.set_final_path(target.clone());
                        }
                        titled = Some((target, stem));
                    }
                }
                Ok(None) | Err(_) => break,
            },
            _ = cancel.cancelled() => {
                terminate(&mut child).await;
                stderr_task.abort();
                return Ok(None);
            }
        }
    }

    let status = tokio::select! {
        status = child.wait() => status.map_err(Error::Io)?,
        _ = cancel.cancelled() => {
            terminate(&mut child).await;
            stderr_task.abort();
            return Ok(None);
        }
    };
    let stderr = stderr_task.await.unwrap_or_default();
    Ok(Some(Run { status, stderr, reported_path, titled }))
}

/// Batas satu percobaan mengambil info video.
const LIST_TIMEOUT: Duration = Duration::from_secs(20);
/// Batas ukuran JSON info yang dibaca.
const MAX_INFO_BYTES: u64 = 16 * 1024 * 1024;

/// Folder sementara privat (0700) untuk berkas cookie; dihapus saat dilepas.
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn create() -> std::io::Result<ScratchDir> {
        use std::os::unix::fs::DirBuilderExt;
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let name = format!("odl-formats-{}-{}-{nanos}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(ScratchDir(path))
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct PreviewOptions {
    referer: String,
    max_height: Option<u64>,
    audio: Option<AudioFormat>,
}

/// Satu kali `yt-dlp -J`. `Err` berisi ringkasan galat yang aman ditampilkan.
async fn dump_info(
    bin: &Path, url: &str, cookies: Option<&Path>, preview: Option<PreviewOptions>,
) -> std::result::Result<String, String> {
    let mut command = tokio::process::Command::new(bin);
    command.args(["--no-playlist", "--playlist-items", "1", "--no-warnings", "--no-colors", "--no-config-locations", "-J"]);
    if let Some(deno) = find_executable("deno", &search_dirs()) {
        let mut runtime = std::ffi::OsString::from("deno:");
        runtime.push(deno);
        command.arg("--js-runtimes").arg(runtime);
    }
    if let Some(cookies) = cookies {
        command.arg("--cookies").arg(cookies);
    }
    if let Some(preview) = preview {
        command.args([
            "--ignore-config", "--skip-download", "--ignore-no-formats-error",
            "--socket-timeout", "6", "--retries", "0", "--extractor-retries", "0",
            "--referer", &preview.referer,
        ]);
        command.args(ytdlp::quality_args(preview.max_height, preview.audio));
    }
    command
        .arg("--")
        .arg(url)
        .env("PATH", child_path().map_err(|e| e.to_string())?)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .process_group(0);
    let mut child = command.spawn().map_err(|e| format!("could not run yt-dlp: {e}"))?;
    let pid = child.id();
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err("yt-dlp pipes are unavailable".to_owned());
    };
    let finished = tokio::time::timeout(LIST_TIMEOUT, async {
        let (mut info, mut errors) = (Vec::new(), Vec::new());
        let (mut stdout, mut stderr) = (stdout.take(MAX_INFO_BYTES), stderr.take(MAX_INFO_BYTES));
        let (read_info, read_errors) = tokio::join!(stdout.read_to_end(&mut info), stderr.read_to_end(&mut errors));
        read_info.and(read_errors)?;
        Ok::<_, std::io::Error>((child.wait().await?, info, errors))
    })
    .await;
    match finished {
        Ok(Ok((status, info, _))) if status.success() => Ok(String::from_utf8_lossy(&info).into_owned()),
        Ok(Ok((_, _, errors))) => Err(ytdlp::error_summary(&String::from_utf8_lossy(&errors))),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => {
            if let Some(pid) = pid {
                signal_group(pid, libc::SIGKILL);
            }
            Err("timed out while reading video information".to_owned())
        }
    }
}

/// Info video dipakai ulang selama ini. URL media YouTube berlaku beberapa jam, jadi masih aman.
const INFO_TTL: Duration = Duration::from_secs(10 * 60);
/// Satu info YouTube sekitar 0,7 MB.
const MAX_CACHED_INFO: usize = 8;

/// yt-dlp, URL, dan apakah memakai cookie (jendela privat tidak boleh memakai info sesi biasa).
type InfoKey = (PathBuf, String, bool);
type InfoCell = Arc<tokio::sync::OnceCell<String>>;

/// Hasil `yt-dlp -J` terakhir, di memori saja. Ekstraksi YouTube makan beberapa detik; unduhan yang
/// dipilih dari daftar kualitas memakai hasil yang sama, atau menunggu ekstraksi yang masih berjalan.
static INFO_CACHE: std::sync::Mutex<Vec<(InfoKey, std::time::Instant, InfoCell)>> = std::sync::Mutex::new(Vec::new());

fn info_cell(key: &InfoKey, create: bool) -> Option<InfoCell> {
    let mut cache = INFO_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|(_, created, _)| created.elapsed() < INFO_TTL);
    if let Some((_, _, cell)) = cache.iter().find(|(k, _, _)| k == key) {
        return Some(Arc::clone(cell));
    }
    if !create {
        return None;
    }
    if cache.len() >= MAX_CACHED_INFO {
        cache.remove(0);
    }
    let cell = InfoCell::default();
    cache.push((key.clone(), std::time::Instant::now(), Arc::clone(&cell)));
    Some(cell)
}

fn forget_info(key: &InfoKey) {
    INFO_CACHE.lock().unwrap_or_else(|e| e.into_inner()).retain(|(k, _, _)| k != key);
}

/// Info yang sudah ada, atau hasil ekstraksi yang sedang berjalan. Tidak pernah memulai ekstraksi.
async fn known_info(key: &InfoKey) -> Option<String> {
    let cell = info_cell(key, false)?;
    cell.get_or_try_init(|| async { Err::<String, ()>(()) }).await.ok().cloned()
}

/// Pilihan kualitas satu halaman video, tanpa mengunduh. Cookie yang ditolak YouTube diulang
/// sekali tanpa cookie, sama seperti unduhan. `ytdlp = None` berarti cari yt-dlp terpasang.
pub async fn list_video_qualities(url: &str, cookies: Option<&str>, ytdlp: Option<PathBuf>) -> std::result::Result<Vec<FormatOption>, String> {
    if !ytdlp::is_extractor_url(url) {
        return Err("not a supported video page".to_owned());
    }
    let bin = ytdlp.or_else(find_ytdlp).filter(|p| p.is_file()).ok_or_else(|| "yt-dlp is required for this site (brew install yt-dlp)".to_owned())?;
    let cell = info_cell(&(bin.clone(), url.to_owned(), cookies.is_some()), true).unwrap_or_default();
    let info = cell.get_or_try_init(|| extract_info(&bin, url, cookies)).await?;
    Ok(ytdlp::parse_qualities(info))
}

/// Info video yang memuat pilihan kualitas.
async fn extract_info(bin: &Path, url: &str, cookies: Option<&str>) -> std::result::Result<String, String> {
    let scratch = ScratchDir::create().map_err(|e| e.to_string())?;
    let cookie_file = write_cookie_file(&scratch.0, url, cookies).map_err(|e| e.to_string())?;
    let mut result = dump_info(bin, url, cookie_file.as_ref().map(|f| f.path()), None).await;
    if cookie_file.is_some() && result.as_ref().is_err_and(|e| ytdlp::is_cookie_session_rejection(e)) {
        drop(cookie_file);
        result = dump_info(bin, url, None, None).await;
    }
    let info = result?;
    if ytdlp::parse_qualities(&info).is_empty() {
        return Err("no quality options for this page".to_owned());
    }
    Ok(info)
}

#[derive(uniffi::Record)]
pub struct VideoPreview {
    pub duration: Option<f64>,
    pub bytes: Option<u64>,
    pub estimated_size: bool,
    pub size_profile_height: Option<u32>,
}

fn positive_number(info: &Value, key: &str) -> Option<f64> {
    info.get(key)?.as_f64().filter(|value| value.is_finite() && *value > 0.0)
}

async fn preview_size(info: &Value, duration: Option<f64>, client: &reqwest::Client) -> Option<(u64, bool)> {
    if let Some(bytes) = info["filesize"].as_u64().filter(|size| *size > 0) {
        return Some((bytes, false));
    }
    if let Some(bytes) = positive_number(info, "filesize_approx") {
        return Some((bytes.round() as u64, true));
    }
    if let Some(bytes) = probe_http_size(info, client).await {
        return Some((bytes, false));
    }
    bitrate_size(info, duration).map(|bytes| (bytes, true))
}

fn bitrate_size(info: &Value, duration: Option<f64>) -> Option<u64> {
    let bytes = duration? * positive_number(info, "tbr")? * 125.0;
    (bytes.is_finite() && bytes >= 1.0).then(|| bytes.round() as u64)
}

fn hls_variant_size(formats: &[Value], duration: Option<f64>) -> Option<u64> {
    let [video, audio] = formats else { return None };
    let manifest = video["manifest_url"].as_str()?;
    if !matches!(video["protocol"].as_str(), Some("m3u8" | "m3u8_native"))
        || audio["protocol"] != video["protocol"]
        || audio["manifest_url"].as_str() != Some(manifest)
        || audio["vcodec"] != "none"
    {
        return None;
    }
    // Bandwidth varian HLS meliputi kombinasi video dan audionya (RFC 8216 §4.3.4.2).
    bitrate_size(video, duration)
}

async fn probe_http_size(info: &Value, client: &reqwest::Client) -> Option<u64> {
    if !matches!(info["protocol"].as_str(), Some("http" | "https")) {
        return None;
    }
    let url = reqwest::Url::parse(info["url"].as_str()?).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let mut request = client.head(url).timeout(Duration::from_secs(5)).header("Accept-Encoding", "identity");
    if let Some(headers) = info["http_headers"].as_object() {
        for (name, value) in headers {
            if let Some(value) = value.as_str().filter(|_| {
                name.eq_ignore_ascii_case("referer") || name.eq_ignore_ascii_case("user-agent")
            }) {
                request = request.header(name, value);
            }
        }
    }
    let response = request.send().await.ok()?;
    if response.status() != reqwest::StatusCode::OK
        || response.headers().get("content-type").and_then(|value| value.to_str().ok()).is_some_and(|value| value.starts_with("text/html"))
    {
        return None;
    }
    response.headers().get("content-length")?.to_str().ok()?.parse::<u64>().ok().filter(|size| *size > 0)
}

pub async fn video_preview(
    url: &str, page: &str, max_height: Option<u64>, audio: Option<AudioFormat>,
) -> Option<VideoPreview> {
    let url = url::Url::parse(url).ok()?;
    let (provider, id) = ytdlp::embed_player_id(&url)?;
    let page = url::Url::parse(page).ok()?;
    if !matches!(page.scheme(), "http" | "https") {
        return None;
    }
    let referer = format!("{}/", page.origin().ascii_serialization());
    let source = if provider == "dailymotion" {
        format!("https://www.dailymotion.com/video/{id}")
    } else {
        url.into()
    };
    let bin = find_ytdlp()?;
    let result = dump_info(&bin, &source, None, Some(PreviewOptions { referer, max_height, audio })).await.ok()?;
    let payload: Value = serde_json::from_str(&result).ok()?;
    let info = payload["entries"].as_array().and_then(|entries| entries.first()).unwrap_or(&payload);
    let mut preview = preview_from_info(info, audio).await;
    if provider == "dailymotion" && audio.is_none() && preview.bytes.is_none() {
        if let Some((bytes, height)) = dailymotion_profile_preview(&id, max_height).await {
            preview.bytes = Some(bytes);
            preview.estimated_size = true;
            preview.size_profile_height = Some(height);
        }
    }
    Some(preview)
}

async fn dailymotion_profile_preview(id: &str, max_height: Option<u64>) -> Option<(u64, u32)> {
    let client = crate::http::build_client().ok()?;
    // Gunakan metadata publik pemutar. Manifest dan segmen media tidak diperlukan.
    let mut response = client.get(format!("https://www.dailymotion.com/player/metadata/video/{id}"))
        .timeout(Duration::from_secs(5)).send().await.ok()?.error_for_status().ok()?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > 256 * 1024 {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    let info: Value = serde_json::from_slice(&body).ok()?;
    dailymotion_profile_size(&info, id, max_height)
}

fn dailymotion_profile_size(info: &Value, id: &str, max_height: Option<u64>) -> Option<(u64, u32)> {
    if info["id"] != id || info["mode"] != "vod" || info["error"].is_object() {
        return None;
    }
    let limit = max_height.filter(|height| *height > 0).unwrap_or(u64::MAX);
    let height = info["stream_formats"].as_object()?.keys().filter_map(|key| key.parse::<u32>().ok())
        .min_by_key(|&height| {
            if u64::from(height) <= limit { (false, u32::MAX - height) } else { (true, height) }
        })?;
    // Bitrate nominal dari Dailymotion Video fields, bukan ukuran hasil encoding video ini.
    // https://developers.dailymotion.com/v0/reference/video-fields#stream_h264_hd_url
    let kbps = match height {
        240 => 260.0,
        384 => 465.0,
        480 => 845.0,
        720 => 2_170.0,
        1080 => 6_250.0,
        1440 => 10_400.0,
        2160 => 16_500.0,
        _ => return None,
    };
    let bytes = positive_number(info, "duration")? * kbps * 125.0;
    (bytes.is_finite() && bytes >= 1.0).then(|| (bytes.round() as u64, height))
}

async fn preview_from_info(info: &Value, audio: Option<AudioFormat>) -> VideoPreview {
    let duration = positive_number(info, "duration");
    let mut preview = VideoPreview { duration, bytes: None, estimated_size: false, size_profile_height: None };
    // Ukuran hasil konversi audio tidak dapat ditentukan dari ukuran sumber.
    if audio.is_some() {
        return preview;
    }
    let Ok(client) = crate::http::build_client() else { return preview };
    let size = if let Some(formats) = info["requested_formats"].as_array().filter(|formats| !formats.is_empty()) {
        // Ukuran tingkat atas dari yt-dlp kadang hanya memuat satu stream.
        let sizes = futures_util::future::join_all(formats.iter().map(|format| preview_size(format, duration, &client))).await;
        sizes.into_iter().try_fold(0_u64, |total, size| total.checked_add(size?.0))
            .or_else(|| hls_variant_size(formats, duration))
            .map(|bytes| (bytes, true))
    } else {
        preview_size(info, duration, &client).await
    };
    if let Some((bytes, estimated)) = size {
        preview.bytes = Some(bytes);
        preview.estimated_size = estimated;
    }
    preview
}

impl Engine {
    fn usable_ytdlp(&self) -> Option<PathBuf> {
        self.cfg.ytdlp.clone().or_else(find_ytdlp).filter(|p| p.is_file())
    }

    pub(super) fn can_fallback_to_ytdlp(&self) -> bool {
        self.usable_ytdlp().is_some() && self.usable_ffmpeg().is_some()
    }

    pub(super) async fn download_ytdlp(
        &self, job: HlsJob, work: PathBuf, progress: Arc<Progress>, cancel: CancellationToken,
    ) -> Result<Outcome> {
        progress.set_resumable(true); // potongan yang sudah terunduh disimpan saat dijeda
        let HlsJob { request, dest_key, headers, expected_sha256 } = job;
        let dest = request.dest.clone();
        progress.set_total(None);
        progress.set_downloaded(0);
        progress.clear_segments();
        progress.set_phase(Some(Phase::Preparing));

        // Dicek sebelum proses apa pun jalan, dengan pesan yang memberi tahu cara memperbaikinya.
        let ytdlp_bin = self
            .usable_ytdlp()
            .ok_or_else(|| Error::Unsupported("yt-dlp is required for this site (brew install yt-dlp)".to_owned()))?;
        let ffmpeg = self.usable_ffmpeg()
            .ok_or_else(|| Error::Unsupported("ffmpeg is required to merge video and audio (brew install ffmpeg)".to_owned()))?;
        let ffmpeg_dir = ffmpeg.parent().map(Path::to_path_buf).unwrap_or_default();
        let deno = find_executable("deno", &search_dirs());

        std::fs::create_dir_all(&work)?;

        // Cookie sesi browser (video privat, berbatas usia, khusus anggota). Berkasnya berisi rahasia:
        // 0600, hanya selama proses berjalan (guard menghapusnya di semua jalur keluar).
        let cookie_header = request.headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("cookie")).map(|(_, value)| value.as_str());
        let mut cookie_file = write_cookie_file(&work, &request.url, cookie_header)?;
        let path_env = child_path()?;
        let max_height = self.max_height_for(&request);

        let info_key = (ytdlp_bin.clone(), request.url.clone(), cookie_header.is_some());
        let known = tokio::select! {
            known = known_info(&info_key) => known,
            _ = cancel.cancelled() => return Ok(Outcome::Stopped),
        };
        let mut info_file = known.map(|info| PrivateFile::create(work.join("info.json"), &info)).transpose()?;

        // Galat percobaan bercookie, kalau sedang mengulang tanpa cookie.
        let mut rejected_with_cookies: Option<String> = None;
        let run = loop {
            let source = info_file.as_ref().map_or(Source::Url(&request.url), |file| Source::Info(file.path()));
            let args = build_args(source, &work, &ffmpeg_dir, deno.as_deref(), max_height, cookie_file.as_ref().map(|f| f.path()), request.audio);
            let mut command = tokio::process::Command::new(&ytdlp_bin);
            command
                .args(&args)
                .env("PATH", &path_env)
                .env("PYTHONUNBUFFERED", "1")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .process_group(0);
            let Some(run) = run_ytdlp(command, &dest, request.audio, &progress, &cancel).await? else {
                return Ok(Outcome::Stopped);
            };
            if run.status.success() {
                break run;
            }
            // Info tersimpan bisa kedaluwarsa atau ditolak: ulangi dengan ekstraksi baru.
            if info_file.take().is_some() {
                forget_info(&info_key);
                progress.set_downloaded(0);
                progress.set_total(None);
                progress.set_phase(Some(Phase::Preparing));
                continue;
            }
            let summary = ytdlp::error_summary(&run.stderr);
            if ytdlp::is_generic_page_candidate(&request.url) && summary.starts_with("Unsupported URL:") {
                // Halaman tanpa media tetap bisa diunduh sebagai HTML. Jangan hapus fragmen
                // yang mungkin sudah ada dari percobaan terdahulu.
                drop(cookie_file);
                let _ = std::fs::remove_dir(&work);
                progress.set_resumable(false);
                progress.set_phase(None);
                return Err(Error::WebPage);
            }
            // YouTube bisa menolak sesi bercookie padahal videonya publik: coba sekali tanpa cookie.
            if cookie_file.is_some() && ytdlp::is_cookie_session_rejection(&summary) {
                cookie_file = None; // melepas guard menghapus berkasnya
                rejected_with_cookies = Some(summary);
                progress.set_downloaded(0);
                progress.set_total(None);
                progress.set_phase(Some(Phase::Preparing));
                continue;
            }
            let message = match &rejected_with_cookies {
                Some(first) => format!("{first} (retried without cookies: {summary})"),
                None => summary,
            };
            return Err(Error::Extractor(message));
        };
        let Run { reported_path, titled, .. } = run;

        let produced = reported_path
            .filter(|p| p.is_file())
            .or_else(|| find_result(&work))
            .ok_or_else(|| Error::InvalidResponse("yt-dlp finished without producing a file".to_owned()))?;

        // Ekstensi hasil mengikuti yt-dlp (mis. audio SoundCloud menjadi .m4a); tujuan menyesuaikan.
        let produced_ext = produced.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_owned();
        let final_dest = match &titled {
            // Bernama judul video: cari nama bebas lagi (unduhan lain bisa memakai nama itu sejak tadi).
            Some((_, stem)) => titled_destination(&dest, stem, &produced_ext),
            None if dest.extension().and_then(|e| e.to_str()) != Some(produced_ext.as_str()) => dest.with_extension(&produced_ext),
            None => dest.clone(),
        };
        if final_dest != dest {
            if titled.is_none() && final_dest.try_exists()? {
                return Err(Error::DestinationExists(final_dest.display().to_string()));
            }
            progress.set_final_path(final_dest.clone());
        }
        let part = part_path(&final_dest);
        std::fs::rename(&produced, &part)?;

        self.finish_assembled(final_dest, part, &dest, dest_key, headers, expected_sha256, &request.url, &progress).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dailymotion_profile_uses_an_advertised_quality_and_the_clip_duration() {
        let info = serde_json::json!({
            "id": "example", "mode": "vod", "duration": 87,
            "stream_formats": { "380": "mpegts", "480": "mpegts", "720": "mpegts" }
        });
        assert_eq!(dailymotion_profile_size(&info, "example", None), Some((23_598_750, 720)));
        assert_eq!(dailymotion_profile_size(&info, "example", Some(480)), Some((9_189_375, 480)));
        assert_eq!(dailymotion_profile_size(&info, "example", Some(400)), None);
        assert_eq!(dailymotion_profile_size(&info, "different", None), None);
    }

    #[tokio::test]
    async fn preview_counts_both_streams_and_marks_muxed_size_as_estimated() {
        let preview = preview_from_info(&serde_json::json!({
            "duration": 60,
            "filesize_approx": 250_000,
            "requested_formats": [{ "tbr": 1000 }, { "filesize": 250_000 }]
        }), None).await;
        assert_eq!(preview.duration, Some(60.0));
        assert_eq!(preview.bytes, Some(7_750_000));
        assert!(preview.estimated_size);
    }

    #[tokio::test]
    async fn preview_keeps_duration_when_formats_or_one_stream_size_are_missing() {
        for formats in [serde_json::json!([]), serde_json::json!([{}, { "filesize": 200_000 }])] {
            let preview = preview_from_info(&serde_json::json!({
                "duration": 87,
                "requested_formats": formats
            }), None).await;
            assert_eq!(preview.duration, Some(87.0));
            assert_eq!(preview.bytes, None);
        }
    }

    #[tokio::test]
    async fn preview_estimates_hls_variant_when_audio_has_no_bitrate() {
        let preview = preview_from_info(&serde_json::json!({
            "duration": 60,
            "requested_formats": [
                { "tbr": 2501, "protocol": "m3u8_native", "manifest_url": "https://example.org/master.m3u8" },
                { "vcodec": "none", "protocol": "m3u8_native", "manifest_url": "https://example.org/master.m3u8" }
            ]
        }), None).await;
        assert_eq!(preview.bytes, Some(18_757_500));
        assert!(preview.estimated_size);
    }

    fn strings(args: &[std::ffi::OsString]) -> Vec<String> {
        args.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn args_end_with_double_dash_and_url() {
        let args = strings(&build_args(Source::Url("https://youtu.be/x"), Path::new("/w"), Path::new("/f"), None, None, None, None));
        assert_eq!(&args[args.len() - 2..], ["--", "https://youtu.be/x"]);
    }

    #[test]
    fn saved_info_replaces_the_url() {
        let args = strings(&build_args(Source::Info(Path::new("/w/info.json")), Path::new("/w"), Path::new("/f"), None, None, None, None));
        assert_eq!(&args[args.len() - 2..], ["--load-info-json", "/w/info.json"]);
        assert!(!args.contains(&"--".to_owned()));
    }

    #[test]
    fn args_confine_output_and_temp_to_work_dir() {
        let args = strings(&build_args(Source::Url("https://youtu.be/x"), Path::new("/w/a.mp4.odparts"), Path::new("/f"), None, None, None, None));
        assert!(args.windows(2).any(|w| w == ["-P", "home:/w/a.mp4.odparts"]));
        assert!(args.windows(2).any(|w| w == ["-P", "temp:/w/a.mp4.odparts"]));
        assert!(args.windows(2).any(|w| w == ["-o", "result.%(ext)s"]));
        assert!(args.contains(&"--no-playlist".to_owned()));
    }

    #[test]
    fn args_include_deno_and_height_cap_only_when_given() {
        let plain = strings(&build_args(Source::Url("https://youtu.be/x"), Path::new("/w"), Path::new("/f"), None, None, None, None));
        assert!(!plain.iter().any(|a| a == "--js-runtimes" || a == "-S"));
        let full = strings(&build_args(Source::Url("https://youtu.be/x"), Path::new("/w"), Path::new("/f"), Some(Path::new("/bin/deno")), Some(1080), None, None));
        assert!(full.windows(2).any(|w| w == ["--js-runtimes", "deno:/bin/deno"]));
        assert!(full.windows(2).any(|w| w == ["-S", "res:1080"]));
    }

    #[test]
    fn audio_only_extracts_m4a_without_video_options() {
        let args = strings(&build_args(Source::Url("https://youtu.be/x"), Path::new("/w"), Path::new("/f"), None, Some(720), None, Some(AudioFormat::M4a)));
        assert!(args.windows(2).any(|w| w == ["-f", "ba[ext=m4a]/ba/b"]), "{args:?}");
        assert!(args.contains(&"-x".to_owned()));
        assert!(args.windows(2).any(|w| w == ["--audio-format", "m4a"]));
        assert!(!args.contains(&"-S".to_owned()), "batas tinggi tidak berlaku untuk audio");
        assert!(!args.windows(2).any(|w| w == ["-t", "mp4"]));
    }

    #[test]
    fn video_mode_keeps_the_mp4_preset() {
        let args = strings(&build_args(Source::Url("https://youtu.be/x"), Path::new("/w"), Path::new("/f"), None, None, None, None));
        assert!(args.windows(2).any(|w| w == ["-t", "mp4"]));
        assert!(!args.contains(&"-x".to_owned()));
    }

    #[test]
    fn args_pass_the_cookie_file_only_when_given() {
        let none = strings(&build_args(Source::Url("https://youtu.be/x"), Path::new("/w"), Path::new("/f"), None, None, None, None));
        assert!(!none.contains(&"--cookies".to_owned()));
        let some = strings(&build_args(Source::Url("https://youtu.be/x"), Path::new("/w"), Path::new("/f"), None, None, Some(Path::new("/w/cookies.txt")), None));
        assert!(some.windows(2).any(|w| w == ["--cookies", "/w/cookies.txt"]));
    }

    #[test]
    fn find_result_skips_partial_and_fragment_files() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["result.f137.mp4.part", "result.f137.mp4", "result.mp4.ytdl", "result.temp.mp4", "plan.id"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        assert_eq!(find_result(dir.path()), None);
        std::fs::write(dir.path().join("result.mp4"), b"x").unwrap();
        assert_eq!(find_result(dir.path()), Some(dir.path().join("result.mp4")));
    }
}
