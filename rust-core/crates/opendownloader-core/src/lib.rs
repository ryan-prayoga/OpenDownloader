//! opendownloader-core: mesin unduhan OpenDownloader (Milestone 1).

uniffi::setup_scaffolding!();

pub mod checksum;
pub mod crypto;
pub mod dash;
pub mod engine;
pub mod error;
pub mod ffi;
pub mod hls;
pub mod http;
pub mod ipc_server;
mod limiter;
pub mod manager;
pub mod plan;
pub mod preallocate;
pub mod probe;
pub mod speed;
pub mod storage;
pub mod ytdlp;

/// Versi crate, diambil dari Cargo.toml workspace.
pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_semver_like() {
        let parts: Vec<&str> = CORE_VERSION.split('.').collect();
        assert_eq!(parts.len(), 3, "versi harus MAJOR.MINOR.PATCH: {CORE_VERSION}");
        assert!(parts.iter().all(|p| p.parse::<u32>().is_ok()));
    }
}
