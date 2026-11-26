//! Uji ujung-ke-ujung: jalankan biner host sungguhan lewat pipe seperti Chrome, dengan
//! "aplikasi" palsa di soket UNIX. Tidak membutuhkan Chrome maupun aplikasi sungguhan.

use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use opendownloader_ipc::framing::{read_frame, write_frame};
use opendownloader_ipc::message::{Request, Response};

fn send(stdin: &mut ChildStdin, payload: &[u8]) {
    stdin.write_all(&(payload.len() as u32).to_ne_bytes()).unwrap();
    stdin.write_all(payload).unwrap();
    stdin.flush().unwrap();
}

fn recv(stdout: &mut ChildStdout) -> Response {
    let mut len = [0u8; 4];
    stdout.read_exact(&mut len).unwrap();
    let mut body = vec![0u8; u32::from_ne_bytes(len) as usize];
    stdout.read_exact(&mut body).unwrap();
    Response::from_json(&body).unwrap()
}

fn spawn_host(socket: &str) -> (Child, ChildStdin, ChildStdout) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_opendownloader-host"))
        .env("OPENDOWNLOADER_SOCKET", socket)
        .env("OPENDOWNLOADER_NO_LAUNCH", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("jalankan host");
    let (stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    (child, stdin, stdout)
}

#[test]
fn host_forwards_downloads_to_the_app_over_the_socket() {
    let socket = format!("/tmp/odl-e2e-{}.sock", std::process::id());
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap();
    let app = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let request = Request::decode(&read_frame(&mut stream, 1 << 20).unwrap().unwrap()).unwrap();
            seen.push(request.clone());
            let reply = match request {
                Request::Ping => Response { ok: true, action: Some("PONG".into()), app_version: Some("0.1.0".into()), ..Response::default() },
                Request::AddDownload(_) => Response { ok: true, action: Some("ADD_DOWNLOAD".into()), id: Some(5), ..Response::default() },
                Request::ListFormats(_) => Response::error("REJECTED", "tidak dipakai tes ini"),
            };
            write_frame(&mut stream, &reply.to_json()).unwrap();
        }
        seen
    });

    let (mut child, mut stdin, mut stdout) = spawn_host(&socket);

    send(&mut stdin, br#"{"action":"PING"}"#);
    let pong = recv(&mut stdout);
    assert!(pong.ok);
    assert_eq!(pong.app_running, Some(true));
    assert_eq!(pong.app_version.as_deref(), Some("0.1.0"));

    send(&mut stdin, br#"{"action":"ADD_DOWNLOAD","payload":{"url":"https://example.com/a.zip","filename":"a.zip","cookies":"s=1","userAgent":"UA"}}"#);
    let added = recv(&mut stdout);
    assert!(added.ok, "{added:?}");
    assert_eq!(added.id, Some(5));

    send(&mut stdin, b"bukan json");
    assert_eq!(recv(&mut stdout).error.unwrap().code, "INVALID_JSON");

    drop(stdin);
    assert!(child.wait().unwrap().success(), "host harus keluar bersih saat stdin ditutup");

    let seen = app.join().unwrap();
    assert!(matches!(&seen[1], Request::AddDownload(a) if a.url == "https://example.com/a.zip" && a.cookies.as_deref() == Some("s=1") && a.user_agent.as_deref() == Some("UA")));
    let _ = std::fs::remove_file(&socket);
}

#[test]
fn host_reports_app_unavailable_when_the_app_is_down_and_launching_is_disabled() {
    let (mut child, mut stdin, mut stdout) = spawn_host("/tmp/odl-e2e-nobody.sock");

    send(&mut stdin, br#"{"action":"PING"}"#);
    let pong = recv(&mut stdout);
    assert!(pong.ok);
    assert_eq!(pong.app_running, Some(false));

    send(&mut stdin, br#"{"action":"ADD_DOWNLOAD","payload":{"url":"https://example.com/a.zip"}}"#);
    let err = recv(&mut stdout).error.unwrap();
    assert_eq!(err.code, "APP_UNAVAILABLE");

    drop(stdin);
    assert!(child.wait().unwrap().success());
}
