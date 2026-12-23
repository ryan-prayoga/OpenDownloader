//! Klien sinkron untuk soket UNIX aplikasi: satu permintaan, satu balasan per koneksi.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::framing::{FrameError, MAX_OUTGOING_BYTES};
use crate::message::{Request, Response};

/// Batas panjang `sun_path` di macOS adalah 104 byte termasuk NUL.
pub const MAX_SOCKET_PATH_BYTES: usize = 103;

/// Balasan dari aplikasi dibatasi sama seperti pesan host ke Chrome.
const MAX_REPLY_BYTES: u32 = MAX_OUTGOING_BYTES as u32;

#[derive(Debug)]
pub enum ClientError {
    /// Tidak bisa tersambung: aplikasi tidak berjalan atau soket basi.
    Connect(io::Error),
    Frame(FrameError),
    /// Aplikasi menutup koneksi tanpa membalas, atau balasannya bukan JSON yang valid.
    Protocol(String),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClientError::Connect(e) => write!(f, "could not connect to the app: {e}"),
            ClientError::Frame(e) => write!(f, "{e}"),
            ClientError::Protocol(m) => write!(f, "protocol: {m}"),
        }
    }
}

impl std::error::Error for ClientError {}

/// `<home>/Library/Application Support/OpenDownloader/ipc.sock`
pub fn socket_path_in(home: &Path) -> PathBuf {
    home.join("Library/Application Support/OpenDownloader/ipc.sock")
}

/// Soket harus muat di `sun_path`; path terlalu panjang akan gagal `bind`/`connect` secara membingungkan.
pub fn validate_socket_path(path: &Path) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;
    let len = path.as_os_str().as_bytes().len();
    if len > MAX_SOCKET_PATH_BYTES {
        return Err(format!("the socket path of {len} bytes exceeds the limit of {MAX_SOCKET_PATH_BYTES} bytes"));
    }
    Ok(())
}

/// Kirim `request` dan tunggu satu balasan, dengan batas waktu baca/tulis `timeout`.
pub fn request(socket: &Path, request: &Request, timeout: Duration) -> Result<Response, ClientError> {
    use crate::framing::{read_frame, write_frame};
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(socket).map_err(ClientError::Connect)?;
    stream.set_read_timeout(Some(timeout)).map_err(|e| ClientError::Frame(e.into()))?;
    stream.set_write_timeout(Some(timeout)).map_err(|e| ClientError::Frame(e.into()))?;

    write_frame(&mut stream, &request.encode()).map_err(ClientError::Frame)?;
    let frame = read_frame(&mut stream, MAX_REPLY_BYTES)
        .map_err(ClientError::Frame)?
        .ok_or_else(|| ClientError::Protocol("the app closed the connection without replying".to_owned()))?;
    Response::from_json(&frame).map_err(|e| ClientError::Protocol(format!("the reply is not valid JSON: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::framing::{read_frame, write_frame};
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    fn socket_path() -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        PathBuf::from(format!("/tmp/odl-ipc-{}-{}.sock", std::process::id(), N.fetch_add(1, Ordering::SeqCst)))
    }

    struct TempSocket(PathBuf);
    impl Drop for TempSocket {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn default_path_lives_in_application_support() {
        let p = socket_path_in(Path::new("/Users/me"));
        assert_eq!(p, PathBuf::from("/Users/me/Library/Application Support/OpenDownloader/ipc.sock"));
    }

    #[test]
    fn overlong_socket_paths_are_rejected() {
        assert!(validate_socket_path(Path::new("/tmp/a.sock")).is_ok());
        let long = format!("/tmp/{}", "x".repeat(MAX_SOCKET_PATH_BYTES));
        assert!(validate_socket_path(Path::new(&long)).is_err());
    }

    #[test]
    fn roundtrips_one_request_and_reply() {
        let guard = TempSocket(socket_path());
        let listener = UnixListener::bind(&guard.0).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let frame = read_frame(&mut stream, 1024).unwrap().unwrap();
            assert_eq!(Request::decode(&frame).unwrap(), Request::Ping);
            let reply = Response { ok: true, action: Some("PONG".into()), app_version: Some("9.9".into()), ..Response::default() };
            write_frame(&mut stream, &reply.to_json()).unwrap();
        });

        let response = request(&guard.0, &Request::Ping, Duration::from_secs(2)).unwrap();
        server.join().unwrap();
        assert!(response.ok);
        assert_eq!(response.app_version.as_deref(), Some("9.9"));
    }

    #[test]
    fn missing_socket_is_a_connect_error() {
        let err = request(Path::new("/tmp/odl-ipc-does-not-exist.sock"), &Request::Ping, Duration::from_secs(1)).unwrap_err();
        assert!(matches!(err, ClientError::Connect(_)), "{err:?}");
    }

    #[test]
    fn a_silent_server_times_out_instead_of_hanging() {
        let guard = TempSocket(socket_path());
        let listener = UnixListener::bind(&guard.0).unwrap();
        let server = std::thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_millis(1500));
        });
        let started = Instant::now();
        let err = request(&guard.0, &Request::Ping, Duration::from_millis(200)).unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
        assert!(matches!(err, ClientError::Frame(_) | ClientError::Protocol(_)), "{err:?}");
        server.join().unwrap();
    }

    #[test]
    fn server_closing_without_a_reply_is_a_protocol_error() {
        let guard = TempSocket(socket_path());
        let listener = UnixListener::bind(&guard.0).unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            drop(stream);
        });
        let err = request(&guard.0, &Request::Ping, Duration::from_secs(1)).unwrap_err();
        server.join().unwrap();
        assert!(matches!(err, ClientError::Protocol(_) | ClientError::Frame(_)), "{err:?}");
    }

    #[test]
    fn oversized_replies_are_refused() {
        let guard = TempSocket(socket_path());
        let listener = UnixListener::bind(&guard.0).unwrap();
        let server = std::thread::spawn(move || {
            use std::io::Write;
            let (mut stream, _) = listener.accept().unwrap();
            let _ = read_frame(&mut stream, 1024);
            let _ = stream.write_all(&u32::MAX.to_ne_bytes());
        });
        let err = request(&guard.0, &Request::Ping, Duration::from_secs(1)).unwrap_err();
        server.join().unwrap();
        assert!(matches!(err, ClientError::Frame(FrameError::TooLarge { .. })), "{err:?}");
    }

    #[test]
    fn garbage_replies_are_a_protocol_error() {
        let guard = TempSocket(socket_path());
        let listener = UnixListener::bind(&guard.0).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = read_frame(&mut stream, 1024);
            write_frame(&mut stream, b"not json").unwrap();
        });
        let err = request(&guard.0, &Request::Ping, Duration::from_secs(1)).unwrap_err();
        server.join().unwrap();
        assert!(matches!(err, ClientError::Protocol(_)), "{err:?}");
    }
}
