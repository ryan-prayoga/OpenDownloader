//! Harness profiling I/O engine. Server dan klien sengaja dua proses supaya CPU klien bisa
//! diukur (dan diprofil dengan xctrace/sample) tanpa tercampur CPU server uji.
//!
//!   iobench serve <MiB> [chunk KiB]         cetak "URL <url>" lalu melayani sampai dimatikan
//!   iobench get <url> <segmen> <folder> [ulang]
//!                                           unduh (ulang kali), cetak waktu, throughput, dan CPU proses ini
//!
//! Server loopback tanpa throttle: yang diukur adalah biaya engine, bukan jaringan.
#[path = "../tests/support/mod.rs"]
mod support;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use opendownloader_core::engine::{DownloadRequest, Engine, EngineConfig, Outcome, Progress};
use opendownloader_core::storage::Store;
use support::{ServerConfig, TestServer};
use tokio_util::sync::CancellationToken;

const MIB: usize = 1024 * 1024;

fn cpu_time() -> (Duration, Duration) {
    let mut usage = unsafe { std::mem::zeroed::<libc::rusage>() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) };
    let tv = |t: libc::timeval| Duration::new(t.tv_sec as u64, t.tv_usec as u32 * 1000);
    (tv(usage.ru_utime), tv(usage.ru_stime))
}

fn peak_rss_mib() -> f64 {
    let mut usage = unsafe { std::mem::zeroed::<libc::rusage>() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) };
    usage.ru_maxrss as f64 / MIB as f64 // macOS melaporkan byte
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["serve", mib] | ["serve", mib, _] => {
            let chunk_kib: usize = args.get(2).map_or(64, |c| c.parse().unwrap());
            let mut cfg = ServerConfig::new(support::pattern(mib.parse::<usize>().unwrap() * MIB));
            cfg.chunk_size = chunk_kib * 1024;
            let server = TestServer::start(cfg).await;
            println!("URL {}", server.url("/file.bin"));
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
        ["get", url, segments, dir] | ["get", url, segments, dir, _] => {
            let repeat: usize = args.get(4).map_or(1, |r| r.parse().unwrap());
            let dir = PathBuf::from(dir);
            let store = Arc::new(Store::open(&dir.join("s.db")).unwrap());
            let engine = Engine::new(
                EngineConfig {
                    max_segments: segments.parse().unwrap(),
                    // IOBENCH_CKPT_SECS: ubah interval checkpoint (fsync) untuk mengukur biayanya.
                    checkpoint_interval: std::env::var("IOBENCH_CKPT_SECS")
                        .ok()
                        .and_then(|v| v.parse().ok())
                        .map_or(EngineConfig::default().checkpoint_interval, Duration::from_secs),
                    ..EngineConfig::default()
                },
                store,
            )
            .unwrap();
            let dest = dir.join("out.bin");
            let started = Instant::now();
            for _ in 1..repeat {
                engine
                    .download(
                        DownloadRequest { url: url.to_string(), dest: dest.clone(), headers: Vec::new(), expected_sha256: None, max_height: None, audio: None },
                        Arc::new(Progress::default()),
                        CancellationToken::new(),
                    )
                    .await
                    .unwrap();
                let _ = std::fs::remove_file(&dest);
            }
            let started_last = Instant::now();
            let outcome = engine
                .download(
                    DownloadRequest { url: url.to_string(), dest: dest.clone(), headers: Vec::new(), expected_sha256: None, max_height: None, audio: None },
                    Arc::new(Progress::default()),
                    CancellationToken::new(),
                )
                .await
                .unwrap();
            let wall = started_last.elapsed();
            let _ = started;
            let Outcome::Completed { bytes } = outcome else { panic!("tidak selesai: {outcome:?}") };
            let (user, sys) = cpu_time();
            println!(
                "{} MiB  wall {:.2?}  {:.0} MiB/s  cpu user {:.2?} sys {:.2?}  ({:.1} ms CPU/GiB)  rss puncak {:.0} MiB",
                bytes as usize / MIB,
                wall,
                bytes as f64 / wall.as_secs_f64() / MIB as f64,
                user,
                sys,
                (user + sys).as_secs_f64() * 1000.0 / (bytes as f64 / (1024.0 * MIB as f64)),
                peak_rss_mib(),
            );
            let _ = std::fs::remove_file(dest);
        }
        _ => {
            eprintln!("pakai: iobench serve <MiB> | iobench get <url> <segmen> <folder>");
            std::process::exit(2);
        }
    }
}
