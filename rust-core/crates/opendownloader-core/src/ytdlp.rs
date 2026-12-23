//! Integrasi yt-dlp: mengenali URL halaman yang harus diekstrak yt-dlp dan menerjemahkan
//! keluarannya. Bagian ini murni (tanpa proses/jaringan) supaya bisa dites; subprocess ada di
//! `engine::ytdlp_download`.
//!
//! yt-dlp mengunduh sendiri (bukan hanya mengekstrak URL): URL media YouTube bertanda tangan,
//! berumur pendek, dan aturan penyampaiannya berubah-ubah, jadi hanya yt-dlp yang bisa
//! mengikutinya. Mesin kita memegang proses, jeda/lanjut, penamaan, dan penyelesaian berkas.

use std::collections::BTreeMap;

use opendownloader_ipc::message::FormatOption;
use serde_json::Value;
use url::Url;

/// Format audio untuk unduhan hanya-audio dari halaman video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AudioFormat {
    /// AAC dalam M4A. Sumber AAC (YouTube) disalin tanpa encode ulang.
    M4a,
    /// MP3 VBR kualitas tertinggi (V0). Selalu encode ulang dari sumber audio terbaik.
    Mp3,
}

impl AudioFormat {
    pub fn extension(self) -> &'static str {
        match self {
            AudioFormat::M4a => "m4a",
            AudioFormat::Mp3 => "mp3",
        }
    }

    /// Dari nilai IPC (`"m4a"` atau `"mp3"`, huruf kecil).
    pub fn parse(value: &str) -> Option<AudioFormat> {
        match value {
            "m4a" => Some(AudioFormat::M4a),
            "mp3" => Some(AudioFormat::Mp3),
            _ => None,
        }
    }
}

/// Awalan baris yang kita minta dari yt-dlp lewat `--progress-template` dan `--print`.
/// Awalan khusus membuat baris kita tidak tertukar dengan teks lain yt-dlp.
pub const PROGRESS_PREFIX: &str = "odl-p";
pub const FINAL_PREFIX: &str = "odl-final";
pub const TITLE_PREFIX: &str = "odl-title";
pub const SIZES_PREFIX: &str = "odl-sizes";
pub const PROCESSING_PREFIX: &str = "odl-pp";
/// Batas panjang nama berkas (byte), sama dengan `DestinationPlanner.maxFileNameBytes` di app.
const MAX_FILE_NAME_BYTES: usize = 200;

/// Situs halaman (bukan CDN) yang ditangani yt-dlp. Cocok untuk host itu sendiri dan subdomainnya
/// pada batas titik, jadi `cdninstagram.com` atau `googlevideo.com` tidak ikut.
const EXTRACTOR_HOSTS: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "youtube-nocookie.com",
    "vimeo.com",
    "twitter.com",
    "x.com",
    "instagram.com",
    "facebook.com",
    "fb.watch",
    "tiktok.com",
    "twitch.tv",
    "reddit.com",
    "dailymotion.com",
    "bilibili.com",
    "soundcloud.com",
    "streamable.com",
];

/// Segmen terakhir path yang berekstensi (`clip.mp4`, `a.pdf`, `index.m3u8`) berarti URL itu berkas
/// atau stream langsung, bukan halaman: ditangani mesin biasa. ID halaman video (YouTube, Vimeo,
/// X, Instagram, TikTok, dll.) tidak memakai titik.
fn looks_like_file(path: &str) -> bool {
    let last = path.rsplit('/').next().unwrap_or("");
    match last.rsplit_once('.') {
        Some((stem, ext)) => !stem.is_empty() && (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()),
        None => false,
    }
}

fn host_matches(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    EXTRACTOR_HOSTS.iter().any(|h| host == *h || host.strip_suffix(h).is_some_and(|rest| rest.ends_with('.')))
}

/// `true` untuk URL halaman situs video yang didukung yt-dlp.
pub fn is_extractor_url(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else { return false };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else { return false };
    if host == "geo.dailymotion.com" {
        return embed_player_id(&parsed).is_some();
    }
    if !host_matches(host) {
        return false;
    }
    let path = parsed.path();
    if path.trim_matches('/').is_empty() || looks_like_file(path) {
        return false;
    }
    !is_youtube_host(host) || is_youtube_video_path(&parsed)
}

/// Fallback hanya untuk host di luar jalur khusus, setelah probe memastikan responsnya HTML.
/// Pembatasan halaman YouTube (misalnya kanal dan playlist) tetap berlaku.
pub(crate) fn is_generic_page_candidate(url: &str) -> bool {
    Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(|host| !host_matches(host)))
        .unwrap_or(false)
}

pub(crate) fn embed_player_id(url: &Url) -> Option<(&'static str, String)> {
    if url.scheme() != "https" || url.port().is_some() || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let path = url.path().trim_end_matches('/');
    match url.host_str()? {
        "player.vimeo.com" => {
            let id = path.strip_prefix("/video/")?;
            (!id.is_empty() && id.len() <= 20 && id.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| ("vimeo", id.to_owned()))
        }
        "youtube.com" | "www.youtube.com" | "youtube-nocookie.com" | "www.youtube-nocookie.com" => {
            let id = path.strip_prefix("/embed/")?;
            (id.len() == 11 && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')))
                .then(|| ("youtube", id.to_owned()))
        }
        "dailymotion.com" | "www.dailymotion.com" => {
            let id = path.strip_prefix("/embed/video/")?;
            dailymotion_id(id).then(|| ("dailymotion", id.to_owned()))
        }
        "geo.dailymotion.com" => {
            let player = path.strip_suffix(".html")?;
            if player != "/player" && !player.strip_prefix("/player/").is_some_and(dailymotion_id) {
                return None;
            }
            let (_, id) = url.query_pairs().find(|(key, _)| key == "video")?;
            dailymotion_id(&id).then(|| ("dailymotion", id.into_owned()))
        }
        _ => None,
    }
}

fn dailymotion_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn is_youtube_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    ["youtube.com", "youtube-nocookie.com"].iter().any(|h| host == *h || host.strip_suffix(h).is_some_and(|r| r.ends_with('.')))
}

/// Di YouTube hanya halaman satu video yang diunduh: kanal, playlist, beranda, dan feed akan
/// menarik puluhan video sekaligus. `youtu.be/<id>` lolos lewat aturan umum (bukan host YouTube di sini).
fn is_youtube_video_path(url: &Url) -> bool {
    let path = url.path();
    if path == "/watch" {
        return url.query_pairs().any(|(k, v)| k == "v" && !v.is_empty());
    }
    ["/shorts/", "/live/", "/embed/", "/v/"].iter().any(|prefix| path.strip_prefix(prefix).is_some_and(|id| !id.trim_matches('/').is_empty()))
}

/// Domain cookie untuk `url`: host terdaftar yang cocok dengan awalan titik (`www.youtube.com` ->
/// `.youtube.com`), supaya cookie berlaku di subdomain situs itu.
pub fn cookie_domain(url: &str) -> Option<String> {
    let host = Url::parse(url).ok()?.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    EXTRACTOR_HOSTS
        .iter()
        .find(|h| host == **h || host.strip_suffix(*h).is_some_and(|rest| rest.ends_with('.')))
        .map(|h| format!(".{h}"))
}

/// Ubah nilai header `Cookie` (`a=1; b=2`) menjadi berkas cookie format Netscape yang dibaca
/// `yt-dlp --cookies`. Pasangan tanpa nama, bernama berawalan `#`, atau memuat tab/kontrol dilewati
/// (tab memecah kolom; `#` dibaca sebagai komentar). `None` kalau tidak ada yang tersisa.
pub fn netscape_cookie_file(cookie_header: &str, domain: &str) -> Option<String> {
    if domain.is_empty() || domain.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let lines: Vec<String> = cookie_header
        .split(';')
        .filter_map(|pair| {
            let (name, value) = pair.trim().split_once('=')?;
            let ok = |text: &str| !text.chars().any(|c| c.is_control());
            (!name.is_empty() && !name.starts_with('#') && ok(name) && ok(value))
                // domain, subdomain, path, secure, kedaluwarsa (0 = sesi), nama, nilai
                .then(|| format!("{domain}\tTRUE\t/\tTRUE\t0\t{name}\t{value}"))
        })
        .collect();
    (!lines.is_empty()).then(|| format!("# Netscape HTTP Cookie File\n{}\n", lines.join("\n")))
}

/// Argumen pemilihan format: video MP4 (dengan batas tinggi) atau hanya audio. Untuk M4A, sumber
/// AAC dipilih lebih dulu supaya tidak ada encode ulang; untuk MP3, audio terbaik di-encode ke V0.
pub fn quality_args(max_height: Option<u64>, audio: Option<AudioFormat>) -> Vec<String> {
    let owned = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    match audio {
        Some(AudioFormat::M4a) => owned(&["-f", "ba[ext=m4a]/ba/b", "-x", "--audio-format", "m4a", "--audio-quality", "0"]),
        Some(AudioFormat::Mp3) => owned(&["-f", "ba/b", "-x", "--audio-format", "mp3", "--audio-quality", "0"]),
        None => {
            let mut args = owned(&["-t", "mp4"]);
            args.extend(format_sort_args(max_height));
            args
        }
    }
}

/// Batas tinggi video untuk `-S res:N`.
pub fn format_sort_args(max_height: Option<u64>) -> Vec<String> {
    match max_height {
        Some(height) if height > 0 => vec!["-S".to_owned(), format!("res:{height}")],
        _ => Vec::new(),
    }
}

/// Jumlah pilihan kualitas terbanyak yang ditawarkan (yang tertinggi dipertahankan).
pub const MAX_QUALITIES: usize = 12;
/// Sisi pendek di atas ini dianggap data rusak.
const MAX_SHORT_SIDE: u64 = 10_000;

fn codec<'a>(format: &'a Value, key: &str) -> Option<&'a str> {
    format.get(key).and_then(Value::as_str)
}

fn positive(format: &Value, key: &str) -> Option<f64> {
    format.get(key).and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0)
}

/// Sisi pendek (arti `res` di yt-dlp) untuk format yang berisi video. `vcodec` kosong dianggap
/// mungkin video, seperti yt-dlp; storyboard (`mhtml`) dan format audio dilewati.
fn short_side(format: &Value) -> Option<u32> {
    if codec(format, "vcodec") == Some("none") || codec(format, "protocol") == Some("mhtml") {
        return None;
    }
    let height = format.get("height").and_then(Value::as_u64).filter(|v| *v > 0)?;
    let side = format.get("width").and_then(Value::as_u64).filter(|v| *v > 0).map_or(height, |width| width.min(height));
    (side <= MAX_SHORT_SIDE).then(|| u32::try_from(side).ok()).flatten()
}

/// `(ukuran byte, pasti?)` satu format.
fn format_size(format: &Value, duration: Option<f64>) -> Option<(f64, bool)> {
    if let Some(exact) = positive(format, "filesize") {
        return Some((exact, true));
    }
    positive(format, "filesize_approx")
        .or_else(|| Some(positive(format, "tbr")? * 125.0 * duration?))
        .map(|size| (size, false))
}

/// Peringkat meniru preset `-t mp4`: H.264 dulu, lalu ukuran pasti, lalu bitrate tertinggi.
fn video_rank(format: &Value) -> (bool, bool, u64) {
    let h264 = codec(format, "vcodec").is_some_and(|c| c.starts_with("avc") || c.starts_with("h264"));
    (h264, positive(format, "filesize").is_some(), positive(format, "tbr").unwrap_or(0.0) as u64)
}

/// `1080p` atau `1080p60` dari awal `format_note` (YouTube); angka ini yang dikenal penonton,
/// juga untuk video yang rasionya bukan 16:9. Catatan lain (`DASH video`) diabaikan.
fn note_label(format: &Value) -> Option<String> {
    let note = codec(format, "format_note")?;
    let digits = |text: &str| text.chars().take_while(char::is_ascii_digit).count();
    let lines = digits(note);
    if !(3..=4).contains(&lines) || note.as_bytes().get(lines) != Some(&b'p') {
        return None;
    }
    let end = lines + 1 + digits(&note[lines + 1..]).min(3);
    Some(note[..end].to_owned())
}

/// Daftar kualitas dari keluaran `yt-dlp -J`, tertinggi dulu, satu per sisi pendek.
pub fn parse_qualities(info: &str) -> Vec<FormatOption> {
    let Ok(info) = serde_json::from_str::<Value>(info) else { return Vec::new() };
    let Some(formats) = info.get("formats").and_then(Value::as_array) else { return Vec::new() };
    let duration = positive(&info, "duration");

    // Audio yang akan digabung dengan format video tanpa suara: AAC/M4A dulu, lalu bitrate tertinggi.
    let audio = formats
        .iter()
        .filter(|f| codec(f, "vcodec") == Some("none") && codec(f, "acodec").is_some_and(|c| c != "none"))
        .max_by_key(|f| (codec(f, "acodec").is_some_and(|c| c.starts_with("mp4a")), positive(f, "tbr").unwrap_or(0.0) as u64))
        .and_then(|f| format_size(f, duration));

    let mut by_side: BTreeMap<u32, Vec<&Value>> = BTreeMap::new();
    for format in formats {
        if let Some(side) = short_side(format) {
            by_side.entry(side).or_default().push(format);
        }
    }

    by_side
        .into_iter()
        .rev()
        .take(MAX_QUALITIES)
        .filter_map(|(height, group)| {
            let best = *group.iter().max_by_key(|f| video_rank(f))?;
            let label = note_label(best)
                .or_else(|| group.iter().find_map(|f| note_label(f)))
                .unwrap_or_else(|| format!("{height}p"));
            let size_bytes = format_size(best, duration).and_then(|(video, _)| {
                let extra = if codec(best, "acodec") == Some("none") { audio?.0 } else { 0.0 };
                Some((video + extra) as u64)
            });
            Some(FormatOption { height, label, size_bytes })
        })
        .collect()
}

/// Template progres yang dipahami `parse_progress_line`. Urutan kolom harus sama.
pub fn progress_template() -> String {
    format!(
        "download:{PROGRESS_PREFIX} %(progress.status)s %(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.total_bytes_estimate)s"
    )
}

/// Judul video, dicetak yt-dlp sekali sebelum unduhan dimulai (tanpa ekstraksi tambahan).
pub fn title_print_template() -> String {
    format!("before_dl:{TITLE_PREFIX} %(title)s")
}

/// Ukuran tiap stream yang akan digabung, supaya total gabungannya diketahui sejak awal.
pub fn sizes_print_template() -> String {
    format!("before_dl:{SIZES_PREFIX} %(requested_formats.:.{{filesize,filesize_approx}})j")
}

/// Dicetak setelah semua stream terunduh, tepat sebelum penggabungan atau konversi audio.
/// Bukan `--progress-template postprocess:`, karena dengan `--quiet` baris itu keluar di stderr.
pub fn processing_print_template() -> String {
    format!("post_process:{PROCESSING_PREFIX} %(id)s")
}

/// `true` untuk baris yang menandai pascaproses mulai.
pub fn is_processing_start(line: &str) -> bool {
    line.strip_prefix(PROCESSING_PREFIX).is_some_and(|rest| rest.starts_with(' '))
}

/// Jumlah ukuran semua stream dari baris `odl-sizes [...]`; `None` kalau ada yang tidak diketahui.
pub fn parse_sizes_line(line: &str) -> Option<u64> {
    let streams: Vec<Value> = serde_json::from_str(line.strip_prefix(SIZES_PREFIX)?.trim()).ok()?;
    let sizes = streams.iter().map(|stream| format_size(stream, None).map(|(size, _)| size as u64));
    sizes.sum::<Option<u64>>().filter(|total| *total > 0)
}

pub fn final_print_template() -> String {
    format!("after_move:{FINAL_PREFIX} %(filepath)s")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgressLine {
    /// `true` untuk status `finished` (satu stream selesai; mungkin masih ada stream berikutnya).
    pub finished: bool,
    pub downloaded: u64,
    pub total: Option<u64>,
}

fn number(field: &str) -> Option<u64> {
    // yt-dlp mencetak "NA" untuk nilai kosong dan kadang bilangan pecahan untuk perkiraan.
    if field == "NA" {
        return None;
    }
    field.parse::<u64>().ok().or_else(|| field.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0).map(|v| v as u64))
}

/// Parse satu baris progres; `None` untuk baris lain (termasuk yang cacat).
pub fn parse_progress_line(line: &str) -> Option<ProgressLine> {
    let rest = line.strip_prefix(PROGRESS_PREFIX)?.strip_prefix(' ')?;
    let mut fields = rest.split_whitespace();
    let status = fields.next()?;
    let downloaded = number(fields.next()?)?;
    let exact = fields.next().and_then(number);
    let estimate = fields.next().and_then(number);
    let finished = match status {
        "finished" => true,
        "downloading" => false,
        _ => return None,
    };
    Some(ProgressLine { finished, downloaded, total: exact.or(estimate).filter(|t| *t > 0) })
}

/// Judul dari baris `odl-title <judul>`; `None` untuk `NA` atau kosong.
pub fn parse_title_line(line: &str) -> Option<&str> {
    let title = line.strip_prefix(TITLE_PREFIX)?.strip_prefix(' ')?.trim();
    (!title.is_empty() && title != "NA").then_some(title)
}

/// Nama berkas aman dari judul video, tanpa ekstensi: pemisah path dan `:` menjadi `_`, karakter
/// kontrol dibuang, titik di awal dibuang (berkas tersembunyi dan `..`), panjang dibatasi
/// (dengan ruang untuk ` (NNN)` dan ekstensi). `None` kalau tidak ada yang tersisa.
pub fn sanitize_title(title: &str) -> Option<String> {
    let replaced: String = title.chars().filter(|c| !c.is_control()).map(|c| if matches!(c, '/' | '\\' | ':') { '_' } else { c }).collect();
    let trimmed = replaced.trim().trim_start_matches('.').trim();
    let mut name = String::new();
    for c in trimmed.chars() {
        // Sisakan ruang untuk ekstensi dan sufiks ` (9999)`.
        if name.len() + c.len_utf8() > MAX_FILE_NAME_BYTES - 16 {
            break;
        }
        name.push(c);
    }
    let name = name.trim_end().to_owned();
    (!name.is_empty()).then_some(name)
}

/// `stem.ext`, lalu `stem (1).ext`, `stem (2).ext`, ... sampai `exists` menyatakan nama itu bebas.
pub fn unique_file_name(stem: &str, ext: &str, exists: impl Fn(&str) -> bool) -> String {
    let first = format!("{stem}.{ext}");
    if !exists(&first) {
        return first;
    }
    (1..10_000)
        .map(|n| format!("{stem} ({n}).{ext}"))
        .find(|candidate| !exists(candidate))
        .unwrap_or_else(|| format!("{stem} ({}).{ext}", std::process::id()))
}

/// Path berkas akhir dari baris `odl-final <path>`. Path boleh berisi spasi.
pub fn parse_final_line(line: &str) -> Option<&str> {
    let path = line.strip_prefix(FINAL_PREFIX)?.strip_prefix(' ')?.trim_end();
    (!path.is_empty() && path != "NA").then_some(path)
}

/// Menyatukan progres beberapa stream (video lalu audio) menjadi satu penghitung.
/// Tiap stream memulai `downloaded_bytes` dari nol; stream yang sudah `finished` dijumlahkan.
/// Total memakai jumlah ukuran semua stream (`set_planned_total`) kalau diketahui. Tanpa itu total
/// hanya mencakup stream yang sedang berjalan, jadi bilah bisa turun saat stream berikutnya mulai.
#[derive(Debug, Default)]
pub struct ProgressTracker {
    finished_bytes: u64,
    current: u64,
    current_total: Option<u64>,
    planned_total: Option<u64>,
}

impl ProgressTracker {
    pub fn set_planned_total(&mut self, total: Option<u64>) {
        self.planned_total = total;
    }

    /// Mengembalikan `(byte terunduh, total kalau diketahui)`.
    pub fn update(&mut self, line: ProgressLine) -> (u64, Option<u64>) {
        if line.finished {
            self.finished_bytes = self.finished_bytes.saturating_add(line.downloaded);
            self.current = 0;
            self.current_total = None;
            return (self.finished_bytes, Some(self.finished_bytes.max(self.planned_total.unwrap_or(0))));
        }
        self.current = line.downloaded;
        self.current_total = line.total;
        (
            self.finished_bytes.saturating_add(self.current),
            self.current_total
                .map(|t| self.finished_bytes.saturating_add(t.max(self.current)))
                .max(self.planned_total.map(|t| t.max(self.finished_bytes.saturating_add(self.current)))),
        )
    }
}

/// Buang URL dari teks galat yt-dlp: bisa memuat token di query dan sampai ke UI/log.
pub fn redact_urls(text: &str) -> String {
    text.split_whitespace()
        .map(|word| if word.starts_with("http://") || word.starts_with("https://") { "<url>" } else { word })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Pesan galat paling informatif dari stderr yt-dlp: baris `ERROR:` terakhir, kalau tidak ada
/// baris terakhir yang tidak kosong. URL disensor dan panjangnya dibatasi.
pub fn error_summary(stderr: &str) -> String {
    let line = stderr
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with("ERROR:"))
        .or_else(|| stderr.lines().rev().find(|l| !l.trim().is_empty()))
        .unwrap_or("no message");
    let cleaned = redact_urls(line.trim().trim_start_matches("ERROR:").trim());
    cleaned.chars().take(300).collect()
}

/// `true` untuk ringkasan galat yang di YouTube muncul saat sesi bercookie ditolak
/// (lihat isu yt-dlp #16212 dan #17389); video publik bisa dicoba ulang tanpa cookie.
pub fn is_cookie_session_rejection(summary: &str) -> bool {
    summary.contains("The page needs to be reloaded")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_video_sites_and_subdomains() {
        for url in [
            "https://www.youtube.com/watch?v=jNQXAC9IVRw",
            "https://youtube.com/shorts/abc",
            "https://www.youtube.com/live/abc123",
            "https://www.youtube.com/embed/abc123",
            "https://m.youtube.com/watch?v=x",
            "https://youtu.be/jNQXAC9IVRw",
            "https://vimeo.com/76979871",
            "https://x.com/user/status/1",
            "https://www.instagram.com/reel/abc/",
            "HTTPS://WWW.TikTok.com/@u/video/1",
            "https://old.reddit.com/r/x/comments/1/",
            "https://geo.dailymotion.com/player/x6k7z.html?video=x87q9wv",
        ] {
            assert!(is_extractor_url(url), "{url}");
        }
    }

    #[test]
    fn rejects_cdns_lookalikes_and_other_hosts() {
        for url in [
            "https://www.youtube.com/",
            "https://www.youtube.com/@channel",
            "https://www.youtube.com/playlist?list=PL1",
            "https://www.youtube.com/feed/subscriptions",
            "https://www.youtube.com/watch",
            "https://vimeo.com/",
            "https://rr1---sn-abc.googlevideo.com/videoplayback?id=1",
            "https://scontent.cdninstagram.com/v/t50/1.mp4",
            "https://notyoutube.com/watch?v=1",
            "https://youtube.com.evil.example/watch?v=1",
            "https://example.com/video",
            "https://github.com/x/y",
            "https://geo.dailymotion.com/player/x6k7z.html?playlist=x87q9wv",
            "ftp://youtube.com/watch",
            "bukan url",
        ] {
            assert!(!is_extractor_url(url), "{url}");
        }
    }

    #[test]
    fn files_on_a_listed_host_go_to_the_normal_engine() {
        for url in [
            "https://player.vimeo.com/video/1/master.m3u8",
            "https://vimeo.com/x/manifest.mpd?token=1",
            "https://www.reddit.com/clip.MP4",
            "https://x.com/media/audio.m4a",
            "https://x.com/a.bin",
            "https://www.youtube.com/doc/report.pdf",
        ] {
            assert!(!is_extractor_url(url), "{url}");
        }
    }

    #[test]
    fn parses_progress_lines() {
        assert_eq!(
            parse_progress_line("odl-p downloading 1024 433081 NA"),
            Some(ProgressLine { finished: false, downloaded: 1024, total: Some(433_081) })
        );
        assert_eq!(
            parse_progress_line("odl-p downloading 5000 NA 90000.7"),
            Some(ProgressLine { finished: false, downloaded: 5000, total: Some(90_000) })
        );
        assert_eq!(
            parse_progress_line("odl-p finished 309288 309288 NA"),
            Some(ProgressLine { finished: true, downloaded: 309_288, total: Some(309_288) })
        );
        assert_eq!(parse_progress_line("odl-p downloading 10 NA NA").map(|l| l.total), Some(None));
    }

    #[test]
    fn ignores_foreign_and_malformed_progress_lines() {
        for line in ["", "[download] 10%", "odl-p", "odl-p downloading", "odl-p downloading abc 1 1", "odl-p error 1 1 1", "xodl-p downloading 1 1 1"] {
            assert_eq!(parse_progress_line(line), None, "{line:?}");
        }
    }

    #[test]
    fn zero_total_is_unknown() {
        assert_eq!(parse_progress_line("odl-p downloading 0 0 0").map(|l| l.total), Some(None));
    }

    #[test]
    fn final_line_keeps_spaces_in_path() {
        assert_eq!(parse_final_line("odl-final /tmp/a b/result.mp4"), Some("/tmp/a b/result.mp4"));
        assert_eq!(parse_final_line("odl-final NA"), None);
        assert_eq!(parse_final_line("odl-final "), None);
        assert_eq!(parse_final_line("other /x"), None);
    }

    fn line(finished: bool, downloaded: u64, total: Option<u64>) -> ProgressLine {
        ProgressLine { finished, downloaded, total }
    }

    #[test]
    fn tracker_accumulates_streams() {
        let mut t = ProgressTracker::default();
        assert_eq!(t.update(line(false, 100, Some(400))), (100, Some(400)));
        assert_eq!(t.update(line(true, 400, Some(400))), (400, Some(400)));
        // Stream kedua mulai dari nol; total = stream selesai + total stream ini.
        assert_eq!(t.update(line(false, 50, Some(300))), (450, Some(700)));
        assert_eq!(t.update(line(true, 300, Some(300))), (700, Some(700)));
    }

    #[test]
    fn tracker_without_total_reports_unknown() {
        let mut t = ProgressTracker::default();
        assert_eq!(t.update(line(false, 100, None)), (100, None));
    }

    #[test]
    fn tracker_total_never_below_downloaded() {
        let mut t = ProgressTracker::default();
        assert_eq!(t.update(line(false, 120, Some(100))), (120, Some(120)));
    }

    #[test]
    fn planned_total_keeps_the_total_steady_across_streams() {
        let line = |finished, downloaded, total| ProgressLine { finished, downloaded, total: Some(total) };
        let mut tracker = ProgressTracker::default();
        tracker.set_planned_total(parse_sizes_line(r#"odl-sizes [{"filesize": 400}, {"filesize_approx": 300}]"#));
        assert_eq!(tracker.update(line(false, 100, 400)), (100, Some(700)));
        assert_eq!(tracker.update(line(true, 400, 400)), (400, Some(700)));
        assert_eq!(tracker.update(line(false, 50, 300)), (450, Some(700)));
        assert_eq!(tracker.update(line(true, 300, 300)), (700, Some(700)));
    }

    #[test]
    fn sizes_need_every_stream_to_be_known() {
        for line in ["odl-sizes NA", "odl-sizes []", r#"odl-sizes [{"filesize": 400}, {}]"#, "odl-p x"] {
            assert_eq!(parse_sizes_line(line), None, "{line}");
        }
    }

    #[test]
    fn error_summary_prefers_last_error_line_and_redacts_urls() {
        let stderr = "WARNING: x\nERROR: [generic] Unsupported URL: https://example.com/a?token=SECRET\n";
        let summary = error_summary(stderr);
        assert_eq!(summary, "[generic] Unsupported URL: <url>");
        assert!(!summary.contains("SECRET"));
        assert_eq!(error_summary("only this line\n"), "only this line");
        assert_eq!(error_summary(""), "no message");
    }

    #[test]
    fn cookie_domain_follows_the_listed_site() {
        assert_eq!(cookie_domain("https://www.youtube.com/watch?v=1").as_deref(), Some(".youtube.com"));
        assert_eq!(cookie_domain("https://youtu.be/abc").as_deref(), Some(".youtu.be"));
        assert_eq!(cookie_domain("https://old.reddit.com/r/x").as_deref(), Some(".reddit.com"));
        assert_eq!(cookie_domain("https://example.com/"), None);
        assert_eq!(cookie_domain("https://notyoutube.com/"), None);
    }

    #[test]
    fn netscape_file_has_one_tab_separated_line_per_cookie() {
        let file = netscape_cookie_file("SID=abc; HSID=d=e; __Secure-3PSID=x", ".youtube.com").unwrap();
        assert_eq!(
            file,
            "# Netscape HTTP Cookie File\n\
             .youtube.com\tTRUE\t/\tTRUE\t0\tSID\tabc\n\
             .youtube.com\tTRUE\t/\tTRUE\t0\tHSID\td=e\n\
             .youtube.com\tTRUE\t/\tTRUE\t0\t__Secure-3PSID\tx\n"
        );
    }

    #[test]
    fn netscape_file_skips_unsafe_pairs_and_empty_input() {
        let file = netscape_cookie_file("ok=1; =novalue; #c=1; bad=a\tb; noequals; ctl=a\u{7}b", ".x.com").unwrap();
        assert_eq!(file.lines().count(), 2, "{file}");
        assert!(file.contains("\tok\t1"));
        for input in ["", "  ;; ", "noequals"] {
            assert_eq!(netscape_cookie_file(input, ".x.com"), None, "{input:?}");
        }
        assert_eq!(netscape_cookie_file("a=1", ""), None);
        assert_eq!(netscape_cookie_file("a=1", ".x\n.com"), None);
    }

    #[test]
    fn parses_title_line() {
        assert_eq!(parse_title_line("odl-title Me at the zoo"), Some("Me at the zoo"));
        assert_eq!(parse_title_line("odl-title   spasi   "), Some("spasi"));
        assert_eq!(parse_title_line("odl-title NA"), None);
        assert_eq!(parse_title_line("odl-title "), None);
        assert_eq!(parse_title_line("odl-p downloading 1 1 1"), None);
    }

    #[test]
    fn sanitize_title_makes_a_safe_file_name() {
        assert_eq!(sanitize_title("Me at the zoo").as_deref(), Some("Me at the zoo"));
        assert_eq!(sanitize_title("AC/DC: Live").as_deref(), Some("AC_DC_ Live"));
        assert_eq!(sanitize_title("..\\..\\etc/passwd").as_deref(), Some("_.._etc_passwd"));
        assert_eq!(sanitize_title("  ..hidden  ").as_deref(), Some("hidden"));
        assert_eq!(sanitize_title("a\u{0}b\nc").as_deref(), Some("abc"));
        assert_eq!(sanitize_title("日本語のタイトル").as_deref(), Some("日本語のタイトル"));
        for empty in ["", "   ", "...", "\n"] {
            assert_eq!(sanitize_title(empty), None, "{empty:?}");
        }
    }

    #[test]
    fn sanitize_title_truncates_on_a_char_boundary_with_room_for_suffix() {
        let long = "あ".repeat(500);
        let name = sanitize_title(&long).unwrap();
        assert!(name.len() <= MAX_FILE_NAME_BYTES - 16, "{}", name.len());
        assert!(name.chars().all(|c| c == 'あ'));
        let ascii = sanitize_title(&"x".repeat(1000)).unwrap();
        assert_eq!(ascii.len(), MAX_FILE_NAME_BYTES - 16);
        assert!(format!("{ascii} (9999).m4a").len() <= MAX_FILE_NAME_BYTES);
    }

    #[test]
    fn unique_file_name_counts_up_like_the_app() {
        let taken = ["a.mp4", "a (1).mp4", "a (2).mp4"];
        let exists = |name: &str| taken.contains(&name);
        assert_eq!(unique_file_name("b", "mp4", exists), "b.mp4");
        assert_eq!(unique_file_name("a", "mp4", exists), "a (3).mp4");
        assert_eq!(unique_file_name("a", "m4a", exists), "a.m4a");
    }

    #[test]
    fn format_sort_only_when_capped() {
        assert!(format_sort_args(None).is_empty());
        assert!(format_sort_args(Some(0)).is_empty());
        assert_eq!(format_sort_args(Some(720)), ["-S", "res:720"]);
    }

    #[test]
    fn quality_args_switch_between_video_and_audio() {
        assert_eq!(quality_args(None, None), ["-t", "mp4"]);
        assert_eq!(quality_args(Some(480), None), ["-t", "mp4", "-S", "res:480"]);
        let audio = quality_args(Some(480), Some(AudioFormat::M4a));
        assert!(audio.contains(&"-x".to_owned()) && !audio.contains(&"-S".to_owned()));
        let mp3 = quality_args(None, Some(AudioFormat::Mp3));
        assert!(mp3.windows(2).any(|w| w == ["--audio-format", "mp3"]) && mp3.windows(2).any(|w| w == ["-f", "ba/b"]));
        assert!(!mp3.iter().any(|a| a.contains("m4a")));
    }

    const INFO: &str = r#"{"duration":100,"formats":[
        {"format_id":"sb0","ext":"mhtml","protocol":"mhtml","vcodec":"none","acodec":"none","width":160,"height":90},
        {"format_id":"139","vcodec":"none","acodec":"mp4a.40.5","ext":"m4a","abr":48,"tbr":48,"filesize":600000},
        {"format_id":"140","vcodec":"none","acodec":"mp4a.40.2","ext":"m4a","abr":128,"tbr":128,"filesize":1600000},
        {"format_id":"251","vcodec":"none","acodec":"opus","ext":"webm","abr":160,"tbr":160,"filesize":2000000},
        {"format_id":"137","vcodec":"avc1.640028","acodec":"none","width":1920,"height":960,"tbr":2000,"filesize":25000000,"format_note":"1080p"},
        {"format_id":"248","vcodec":"vp9","acodec":"none","width":1920,"height":960,"tbr":3000,"filesize":37000000,"format_note":"1080p"},
        {"format_id":"270","vcodec":"avc1.640028","acodec":"none","width":1920,"height":960,"tbr":4000,"format_note":null},
        {"format_id":"313","vcodec":"vp9","acodec":"none","width":3840,"height":1920,"tbr":8000,"filesize_approx":100000000,"format_note":"2160p60 HDR"},
        {"format_id":"18","vcodec":"avc1.42001E","acodec":"mp4a.40.2","width":640,"height":320,"tbr":400,"format_note":"360p"}
    ]}"#;

    fn option(height: u32, label: &str, size: Option<u64>) -> FormatOption {
        FormatOption { height, label: label.to_owned(), size_bytes: size }
    }

    #[test]
    fn qualities_are_listed_per_short_side_with_h264_size_plus_audio() {
        assert_eq!(
            parse_qualities(INFO),
            [
                // Hanya VP9: ukurannya + audio M4A terbaik.
                option(1920, "2160p60", Some(101_600_000)),
                // H.264 berukuran pasti didahulukan atas VP9 dan atas H.264 tanpa ukuran.
                option(960, "1080p", Some(26_600_000)),
                // Sudah memuat audio: ukuran dari bitrate (400 kbit/s x 100 s), tanpa tambahan audio.
                option(320, "360p", Some(5_000_000)),
            ]
        );
    }

    #[test]
    fn vertical_video_and_missing_notes_fall_back_to_the_short_side() {
        let info = r#"{"formats":[
            {"vcodec":"h264","width":720,"height":1280},
            {"width":null,"height":480,"format_note":"DASH video"}
        ]}"#;
        assert_eq!(parse_qualities(info), [option(720, "720p", None), option(480, "480p", None)]);
    }

    #[test]
    fn unusable_info_gives_no_qualities() {
        for info in ["", "not json", "{}", r#"{"formats":[]}"#, r#"{"formats":[{"vcodec":"none","height":720}]}"#, r#"{"formats":[{"height":0},{"height":999999}]}"#] {
            assert!(parse_qualities(info).is_empty(), "{info}");
        }
    }

    #[test]
    fn quality_list_is_capped_keeping_the_highest() {
        let formats: Vec<String> = (1..=30).map(|n| format!(r#"{{"vcodec":"h264","height":{}}}"#, n * 100)).collect();
        let list = parse_qualities(&format!(r#"{{"formats":[{}]}}"#, formats.join(",")));
        assert_eq!(list.len(), MAX_QUALITIES);
        assert_eq!((list[0].height, list[MAX_QUALITIES - 1].height), (3000, 1900));
    }

    #[test]
    fn audio_format_parses_and_names_extensions() {
        assert_eq!(AudioFormat::parse("m4a"), Some(AudioFormat::M4a));
        assert_eq!(AudioFormat::parse("mp3"), Some(AudioFormat::Mp3));
        for bad in ["", "MP3", "flac", "m4a ", "mp3;rm"] {
            assert_eq!(AudioFormat::parse(bad), None, "{bad:?}");
        }
        assert_eq!((AudioFormat::M4a.extension(), AudioFormat::Mp3.extension()), ("m4a", "mp3"));
    }

    #[test]
    fn templates_use_the_parsed_prefixes() {
        assert!(progress_template().starts_with("download:odl-p "));
        assert!(final_print_template().starts_with("after_move:odl-final "));
        assert!(title_print_template().starts_with("before_dl:odl-title "));
    }
}
