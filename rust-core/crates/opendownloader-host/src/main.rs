//! opendownloader-host: Chrome Native Messaging host. Menerjemahkan pesan extension ke soket
//! UNIX aplikasi OpenDownloader (dan membuka aplikasi kalau belum berjalan).
//!
//! stdout hanya boleh berisi frame protokol. Semua log ke stderr.
//!
//! Variabel lingkungan (untuk pengembangan dan tes):
//! - `OPENDOWNLOADER_SOCKET`: path soket pengganti.
//! - `OPENDOWNLOADER_NO_LAUNCH=1`: jangan pernah membuka aplikasi.

mod forwarder;

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use forwarder::{app_bundle_from_exe, Forwarder, Launcher, OpenCommandLauncher, Timeouts};
use opendownloader_ipc::client::{socket_path_in, validate_socket_path};
use opendownloader_ipc::framing::{read_frame, write_frame, FrameError, MAX_INCOMING_BYTES};
use opendownloader_ipc::message::{code, Response};

/// Loop request/response sampai Chrome menutup stdin.
fn run<R: Read, W: Write, L: Launcher>(reader: &mut R, writer: &mut W, forwarder: &Forwarder<L>) -> Result<(), FrameError> {
    loop {
        let frame = match read_frame(reader, MAX_INCOMING_BYTES) {
            Ok(Some(f)) => f,
            Ok(None) => return Ok(()),
            Err(e @ FrameError::TooLarge { .. }) => {
                // Body belum dibaca, stream tidak bisa disinkronkan: balas lalu berhenti.
                let _ = write_frame(writer, &Response::error(code::FRAME_TOO_LARGE, e.to_string()).to_json());
                return Err(e);
            }
            Err(e) => return Err(e),
        };
        write_frame(writer, &forwarder.handle(&frame).to_json())?;
    }
}

struct NoLaunch;

impl Launcher for NoLaunch {
    fn launch(&self) -> io::Result<()> {
        Err(io::Error::other("peluncuran aplikasi dimatikan (OPENDOWNLOADER_NO_LAUNCH)"))
    }
}

enum AnyLauncher {
    Open(OpenCommandLauncher),
    Disabled(NoLaunch),
}

impl Launcher for AnyLauncher {
    fn launch(&self) -> io::Result<()> {
        match self {
            AnyLauncher::Open(l) => l.launch(),
            AnyLauncher::Disabled(l) => l.launch(),
        }
    }
}

fn socket_path() -> Result<PathBuf, String> {
    let path = match std::env::var_os("OPENDOWNLOADER_SOCKET") {
        Some(p) => PathBuf::from(p),
        None => socket_path_in(&PathBuf::from(std::env::var_os("HOME").ok_or("HOME tidak diatur")?)),
    };
    validate_socket_path(&path)?;
    Ok(path)
}

fn main() -> ExitCode {
    let socket = match socket_path() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("opendownloader-host: {e}");
            return ExitCode::FAILURE;
        }
    };
    let launcher = if std::env::var_os("OPENDOWNLOADER_NO_LAUNCH").is_some_and(|v| v == "1") {
        AnyLauncher::Disabled(NoLaunch)
    } else {
        let bundle = std::env::current_exe().ok().and_then(|exe| app_bundle_from_exe(&exe));
        AnyLauncher::Open(OpenCommandLauncher { bundle })
    };
    let forwarder = Forwarder { socket, launcher, timeouts: Timeouts::default() };

    let stdin = io::stdin();
    let stdout = io::stdout();
    match run(&mut stdin.lock(), &mut stdout.lock(), &forwarder) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("opendownloader-host: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::path::Path;

    fn forwarder() -> Forwarder<NoLaunch> {
        Forwarder { socket: Path::new("/tmp/odl-host-main-nobody.sock").to_owned(), launcher: NoLaunch, timeouts: Timeouts::default() }
    }

    fn frame(payload: &[u8]) -> Vec<u8> {
        let mut v = (payload.len() as u32).to_ne_bytes().to_vec();
        v.extend_from_slice(payload);
        v
    }

    fn replies(out: Vec<u8>) -> Vec<Response> {
        let mut cur = Cursor::new(out);
        let mut v = Vec::new();
        while let Some(f) = read_frame(&mut cur, u32::MAX).unwrap() {
            v.push(Response::from_json(&f).unwrap());
        }
        v
    }

    #[test]
    fn answers_each_frame_then_exits_cleanly_on_eof() {
        let mut input = frame(br#"{"action":"PING"}"#);
        input.extend(frame(br#"{"action":"NOPE"}"#));
        let mut out = Vec::new();
        run(&mut Cursor::new(input), &mut out, &forwarder()).unwrap();
        let r = replies(out);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].action.as_deref(), Some("PONG"));
        assert_eq!(r[1].error.as_ref().unwrap().code, code::UNKNOWN_ACTION);
    }

    #[test]
    fn bad_json_does_not_end_the_session() {
        let mut input = frame(b"garbage");
        input.extend(frame(br#"{"action":"PING"}"#));
        let mut out = Vec::new();
        run(&mut Cursor::new(input), &mut out, &forwarder()).unwrap();
        let r = replies(out);
        assert_eq!(r[0].error.as_ref().unwrap().code, code::INVALID_JSON);
        assert_eq!(r[1].action.as_deref(), Some("PONG"));
    }

    #[test]
    fn truncated_stream_is_an_error() {
        let mut input = frame(br#"{"action":"PING"}"#);
        input.truncate(input.len() - 1);
        let mut out = Vec::new();
        assert!(matches!(run(&mut Cursor::new(input), &mut out, &forwarder()), Err(FrameError::Truncated)));
        assert!(out.is_empty());
    }

    #[test]
    fn oversized_frame_gets_error_reply_then_session_ends() {
        let mut out = Vec::new();
        let result = run(&mut Cursor::new(u32::MAX.to_ne_bytes().to_vec()), &mut out, &forwarder());
        assert!(matches!(result, Err(FrameError::TooLarge { .. })));
        assert_eq!(replies(out)[0].error.as_ref().unwrap().code, code::FRAME_TOO_LARGE);
    }
}
