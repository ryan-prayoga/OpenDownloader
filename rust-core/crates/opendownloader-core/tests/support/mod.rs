//! Server HTTP/1.1 minimal untuk uji integrasi: dukungan Range, If-Range, ETag,
//! throttle, dan injeksi putus koneksi. Mencatat setiap request yang masuk.
#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

#[derive(Clone)]
pub struct Cut {
    /// Jumlah byte body yang dikirim sebelum koneksi diputus.
    pub after_bytes: usize,
    /// Berapa respons pertama yang diputus.
    pub times: usize,
}

/// Rute statis yang membalas 206 walau tidak diminta, seperti sebagian CDN video.
#[derive(Clone, Copy)]
pub struct Partial {
    /// Byte maksimum per balasan (`usize::MAX` = seluruh isi dalam satu 206).
    pub cap: usize,
    pub on_range: OnRange,
}

/// Perlakuan server terhadap `Range` lanjutan dari klien.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OnRange {
    /// Balas 206 mulai dari offset yang diminta.
    Honor,
    /// Abaikan dan kirim lagi potongan pertama.
    RepeatFirst,
    /// Abaikan dan kirim seluruh isi sebagai 200.
    FullBody,
}

#[derive(Clone)]
pub struct ServerConfig {
    pub body: Arc<Vec<u8>>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub support_ranges: bool,
    pub chunk_size: usize,
    pub chunk_delay: Duration,
    /// Body dibatasi oleh penutupan koneksi, tanpa Content-Length.
    pub omit_content_length: bool,
    /// Selalu balas dengan status ini (tanpa body).
    pub fail_status: Option<u16>,
    pub cut: Option<Cut>,
    /// Setelah N request pertama, header Range diabaikan (server membalas 200 penuh).
    pub break_ranges_after: Option<usize>,
    /// Rute statis (tanpa Range): path tanpa query -> (isi, Content-Type). Menimpa isi utama.
    pub routes: std::collections::HashMap<String, (Arc<Vec<u8>>, String)>,
    /// Path -> jumlah balasan 503 pertama sebelum sukses (untuk menguji retry).
    pub flaky: std::collections::HashMap<String, usize>,
    /// Rute statis ini membalas 206 (lihat `Partial`).
    pub partial: std::collections::HashMap<String, Partial>,
    /// Jeda sebelum membalas rute statis.
    pub route_delay: Duration,
    /// Rute statis ini hanya berlaku mulai request ke-(N+1): meniru tautan sekali pakai.
    pub routes_after: usize,
    /// Lebih dari ini koneksi aktif sekaligus dibalas 429, seperti host yang membatasi koneksi.
    pub concurrency_limit: Option<usize>,
    /// Detik pada header `Retry-After` di balasan 429 itu.
    pub retry_after: Option<u64>,
}

impl ServerConfig {
    pub fn new(body: Vec<u8>) -> Self {
        ServerConfig {
            body: Arc::new(body),
            etag: Some("\"v1\"".to_owned()),
            last_modified: None,
            support_ranges: true,
            chunk_size: 16 * 1024,
            chunk_delay: Duration::ZERO,
            omit_content_length: false,
            fail_status: None,
            cut: None,
            break_ranges_after: None,
            routes: std::collections::HashMap::new(),
            flaky: std::collections::HashMap::new(),
            partial: std::collections::HashMap::new(),
            route_delay: Duration::ZERO,
            routes_after: 0,
            concurrency_limit: None,
            retry_after: None,
        }
    }

    pub fn with_route(mut self, path: &str, body: impl Into<Vec<u8>>, content_type: &str) -> Self {
        self.routes.insert(path.to_owned(), (Arc::new(body.into()), content_type.to_owned()));
        self
    }
}

#[derive(Debug, Clone)]
pub struct Logged {
    pub method: String,
    pub path: String,
    pub range: Option<String>,
    pub if_range: Option<String>,
    pub accept_encoding: Option<String>,
    pub cookie: Option<String>,
}

impl Logged {
    /// Offset awal dari `Range: bytes=START-...`, kalau ada.
    pub fn range_start(&self) -> Option<u64> {
        let spec = self.range.as_deref()?.strip_prefix("bytes=")?;
        spec.split('-').next()?.parse().ok()
    }
}

struct Shared {
    cfg: Mutex<ServerConfig>,
    log: Mutex<Vec<Logged>>,
    active: AtomicUsize,
    max_active: AtomicUsize,
    rejected: AtomicUsize,
    body_bytes_sent: AtomicU64,
    cuts_left: AtomicUsize,
    flaky_left: Mutex<std::collections::HashMap<String, usize>>,
}

pub struct TestServer {
    pub addr: SocketAddr,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl TestServer {
    pub async fn start(cfg: ServerConfig) -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().unwrap();
        let shared = Arc::new(Shared {
            cuts_left: AtomicUsize::new(cfg.cut.as_ref().map_or(0, |c| c.times)),
            flaky_left: Mutex::new(cfg.flaky.clone()),
            cfg: Mutex::new(cfg),
            log: Mutex::new(Vec::new()),
            active: AtomicUsize::new(0),
            max_active: AtomicUsize::new(0),
            rejected: AtomicUsize::new(0),
            body_bytes_sent: AtomicU64::new(0),
        });
        let accept_shared = Arc::clone(&shared);
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { return };
                tokio::spawn(handle(stream, Arc::clone(&accept_shared)));
            }
        });
        TestServer { addr, shared, task }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    pub fn requests(&self) -> Vec<Logged> {
        self.shared.log.lock().unwrap().clone()
    }

    pub fn clear_requests(&self) {
        self.shared.log.lock().unwrap().clear();
        self.shared.max_active.store(0, Ordering::SeqCst);
        self.shared.body_bytes_sent.store(0, Ordering::SeqCst);
    }

    /// Jumlah koneksi bersamaan tertinggi sejak start / `clear_requests`.
    pub fn max_concurrent(&self) -> usize {
        self.shared.max_active.load(Ordering::SeqCst)
    }

    /// Berapa request yang ditolak 429 karena melewati `concurrency_limit`.
    pub fn rejected(&self) -> usize {
        self.shared.rejected.load(Ordering::SeqCst)
    }

    pub fn body_bytes_sent(&self) -> u64 {
        self.shared.body_bytes_sent.load(Ordering::SeqCst)
    }

    pub fn active_connections(&self) -> usize {
        self.shared.active.load(Ordering::SeqCst)
    }

    pub fn update(&self, f: impl FnOnce(&mut ServerConfig)) {
        f(&mut self.shared.cfg.lock().unwrap());
    }
}

struct ActiveGuard<'a>(&'a Shared);

impl<'a> ActiveGuard<'a> {
    fn enter(shared: &'a Shared) -> Self {
        let now = shared.active.fetch_add(1, Ordering::SeqCst) + 1;
        shared.max_active.fetch_max(now, Ordering::SeqCst);
        ActiveGuard(shared)
    }
}

impl Drop for ActiveGuard<'_> {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::SeqCst);
    }
}

async fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        if buf.len() > 64 * 1024 {
            return None;
        }
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    String::from_utf8(buf).ok()
}

fn header_of(head: &str, name: &str) -> Option<String> {
    head.lines().skip(1).find_map(|line| {
        let (n, v) = line.split_once(':')?;
        n.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_owned())
    })
}

/// "bytes=a-b" atau "bytes=a-" -> (a, b opsional).
fn parse_range(spec: &str) -> Option<(u64, Option<u64>)> {
    let spec = spec.strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    let start = a.parse().ok()?;
    let end = if b.is_empty() { None } else { Some(b.parse().ok()?) };
    Some((start, end))
}

async fn handle(mut stream: TcpStream, shared: Arc<Shared>) {
    let _guard = ActiveGuard::enter(&shared);
    let Some(head) = read_head(&mut stream).await else { return };
    let mut first = head.lines().next().unwrap_or("").split_whitespace();
    let method = first.next().unwrap_or("").to_owned();
    let path = first.next().unwrap_or("").to_owned();

    let log_path = path.clone();
    let seen = {
        let mut log = shared.log.lock().unwrap();
        log.push(Logged {
            method: method.clone(),
            path,
            range: header_of(&head, "range"),
            if_range: header_of(&head, "if-range"),
            accept_encoding: header_of(&head, "accept-encoding"),
            cookie: header_of(&head, "cookie"),
        });
        log.len()
    };

    let mut cfg = shared.cfg.lock().unwrap().clone();
    if cfg.concurrency_limit.is_some_and(|limit| shared.active.load(Ordering::SeqCst) > limit) {
        shared.rejected.fetch_add(1, Ordering::SeqCst);
        let retry_after = cfg.retry_after.map(|s| format!("Retry-After: {s}\r\n")).unwrap_or_default();
        let resp = format!("HTTP/1.1 429 Too Many Requests\r\n{retry_after}Content-Length: 0\r\nConnection: close\r\n\r\n");
        let _ = stream.write_all(resp.as_bytes()).await;
        return;
    }
    if cfg.break_ranges_after.is_some_and(|n| seen > n) {
        cfg.support_ranges = false;
    }
    let total = cfg.body.len() as u64;

    let route_key = log_path.split('?').next().unwrap_or("").to_owned();
    let fail_now = {
        let mut flaky = shared.flaky_left.lock().unwrap();
        match flaky.get_mut(&route_key) {
            Some(left) if *left > 0 => {
                *left -= 1;
                true
            }
            _ => false,
        }
    };
    if fail_now {
        let resp = "HTTP/1.1 503 Test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(resp.as_bytes()).await;
        return;
    }
    if let Some((body, content_type)) = cfg.routes.get(&route_key).filter(|_| {
        shared.log.lock().unwrap().len() > cfg.routes_after
    }) {
        if !cfg.route_delay.is_zero() {
            tokio::time::sleep(cfg.route_delay).await;
        }
        let asked = header_of(&head, "range").as_deref().and_then(parse_range).map(|(start, _)| start as usize);
        let mut status = "200 OK";
        let mut content_range = String::new();
        let mut body: &[u8] = body;
        if let Some(partial) = cfg.partial.get(&route_key) {
            if !(asked.is_some() && partial.on_range == OnRange::FullBody) {
                let start = match partial.on_range {
                    OnRange::Honor => asked.unwrap_or(0).min(body.len() - 1),
                    _ => 0,
                };
                let end = start.saturating_add(partial.cap).min(body.len());
                status = "206 Partial Content";
                content_range = format!("Content-Range: bytes {start}-{}/{}\r\n", end - 1, body.len());
                body = &body[start..end];
            }
        }
        let head = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\n{content_range}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        if stream.write_all(head.as_bytes()).await.is_ok() && method != "HEAD" && stream.write_all(body).await.is_ok() {
            shared.body_bytes_sent.fetch_add(body.len() as u64, Ordering::SeqCst);
        }
        let _ = stream.shutdown().await;
        return;
    }

    if let Some(code) = cfg.fail_status {
        let resp = format!("HTTP/1.1 {code} Test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let _ = stream.write_all(resp.as_bytes()).await;
        return;
    }

    let mut status = "200 OK";
    let mut slice_start = 0u64;
    let mut slice_end = total; // eksklusif
    let mut content_range = None;

    if cfg.support_ranges && method == "GET" {
        if let Some((start, end)) = header_of(&head, "range").as_deref().and_then(parse_range) {
            let validator_ok = match header_of(&head, "if-range") {
                None => true,
                Some(v) => cfg.etag.as_deref() == Some(v.as_str()) || cfg.last_modified.as_deref() == Some(v.as_str()),
            };
            if validator_ok {
                if start >= total {
                    let resp = format!(
                        "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    return;
                }
                let last = end.map_or(total - 1, |e| e.min(total - 1));
                status = "206 Partial Content";
                slice_start = start;
                slice_end = last + 1;
                content_range = Some(format!("bytes {start}-{last}/{total}"));
            }
        }
    }

    let body = &cfg.body[slice_start as usize..slice_end as usize];
    let mut resp = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
    if cfg.support_ranges {
        resp.push_str("Accept-Ranges: bytes\r\n");
    }
    if let Some(etag) = &cfg.etag {
        resp.push_str(&format!("ETag: {etag}\r\n"));
    }
    if let Some(lm) = &cfg.last_modified {
        resp.push_str(&format!("Last-Modified: {lm}\r\n"));
    }
    if let Some(cr) = &content_range {
        resp.push_str(&format!("Content-Range: {cr}\r\n"));
    }
    if !cfg.omit_content_length {
        resp.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    resp.push_str("\r\n");
    if stream.write_all(resp.as_bytes()).await.is_err() || method == "HEAD" {
        return;
    }

    // Putus koneksi di tengah body untuk menguji retry/resume.
    let mut limit = body.len();
    if let Some(cut) = &cfg.cut {
        if body.len() > cut.after_bytes
            && shared
                .cuts_left
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok()
        {
            limit = cut.after_bytes;
        }
    }

    let chunks: Vec<&[u8]> = body[..limit].chunks(cfg.chunk_size.max(1)).collect();
    for (index, chunk) in chunks.iter().enumerate() {
        if stream.write_all(chunk).await.is_err() {
            return;
        }
        shared.body_bytes_sent.fetch_add(chunk.len() as u64, Ordering::SeqCst);
        // Tidak tidur setelah chunk terakhir: klien sudah menerima semuanya, dan koneksi yang
        // masih terhitung aktif akan menipu tes batas koneksi.
        if !cfg.chunk_delay.is_zero() && index + 1 < chunks.len() {
            tokio::time::sleep(cfg.chunk_delay).await;
        }
    }
    let _ = stream.shutdown().await;
}

/// Isi berkas deterministik yang tidak berulang pada batas segmen, supaya salah
/// offset terdeteksi oleh perbandingan byte.
pub fn pattern(len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| {
            let x = (i as u64).wrapping_mul(2_654_435_761).rotate_left(13) ^ (i as u64 >> 7);
            (x >> 3) as u8
        })
        .collect()
}
