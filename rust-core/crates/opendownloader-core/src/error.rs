//! Error engine. Pesan sengaja tidak memuat URL penuh, cookie, atau header,
//! karena bisa berisi token dan akan sampai ke log dan UI.

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Invalid request: {0}")]
    InvalidRequest(String),

    #[error("Not enough disk space: {needed} bytes needed")]
    NoSpace { needed: u64 },

    #[error("File error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Database error: {0}")]
    Storage(String),

    #[error("Network error: {0}")]
    Network(String),

    #[error("{}", http_status_message(*.0))]
    HttpStatus(u16),

    #[error("Invalid server response: {0}")]
    InvalidResponse(String),

    #[error("The destination already exists: {0}")]
    DestinationExists(String),

    #[error("Unknown download #{0}")]
    UnknownTask(u64),

    #[error("Not possible right now: {0}")]
    InvalidState(String),

    #[error("Not supported: {0}")]
    Unsupported(String),

    #[error("Another copy of OpenDownloader is already connected to the browser")]
    IpcAlreadyRunning,

    #[error("The server sent a web page instead of the file. The link may be single-use, expired, or need a login; download it from your browser")]
    WebPage,

    #[error("yt-dlp failed: {0}")]
    Extractor(String),

    #[error("The file on the server changed during the download")]
    RemoteChanged,

    #[error("Checksum mismatch: expected {expected}, got {actual}")]
    ChecksumMismatch { expected: String, actual: String },
}

impl Error {
    /// Gangguan sementara yang layak dicoba ulang: kegagalan jaringan, HTTP 5xx, 429, 408.
    /// Error lain (4xx, protokol, disk, validasi) tidak akan membaik dengan mengulang.
    pub fn is_retryable(&self) -> bool {
        match self {
            Error::Network(_) => true,
            Error::HttpStatus(code) => *code >= 500 || matches!(*code, 429 | 408),
            _ => false,
        }
    }

    /// Pesan error reqwest memuat URL lengkap (bisa berisi token), jadi dibuang dulu.
    pub fn from_reqwest(e: reqwest::Error) -> Self {
        Error::Network(e.without_url().to_string())
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Storage(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Kalimat untuk status HTTP yang gagal; yang umum disertai kemungkinan sebabnya.
fn http_status_message(status: u16) -> String {
    let hint = match status {
        401 | 403 => " (access denied; the link may have expired or need a login)",
        404 | 410 => " (the file was not found)",
        429 => " (too many requests; try again later)",
        500..=599 => " (the server has a problem; try again later)",
        _ => "",
    };
    format!("The server responded with HTTP {status}{hint}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_status_messages_name_the_code_and_a_likely_cause() {
        assert_eq!(Error::HttpStatus(404).to_string(), "The server responded with HTTP 404 (the file was not found)");
        assert!(Error::HttpStatus(403).to_string().contains("login"));
        assert_eq!(Error::HttpStatus(418).to_string(), "The server responded with HTTP 418");
    }

    #[test]
    fn network_failures_and_transient_http_statuses_are_retryable() {
        assert!(Error::Network("reset".into()).is_retryable());
        for code in [500, 502, 503, 504, 429, 408] {
            assert!(Error::HttpStatus(code).is_retryable(), "{code}");
        }
    }

    #[test]
    fn permanent_failures_are_not_retryable() {
        for code in [400, 401, 403, 404, 410, 416] {
            assert!(!Error::HttpStatus(code).is_retryable(), "{code}");
        }
        assert!(!Error::InvalidRequest("x".into()).is_retryable());
        assert!(!Error::InvalidResponse("x".into()).is_retryable());
        assert!(!Error::RemoteChanged.is_retryable());
        assert!(!Error::NoSpace { needed: 1 }.is_retryable());
        assert!(!Error::Storage("x".into()).is_retryable());
        assert!(!Error::Io(std::io::Error::other("disk")).is_retryable());
        assert!(!Error::DestinationExists("x".into()).is_retryable());
        assert!(!Error::ChecksumMismatch { expected: "a".into(), actual: "b".into() }.is_retryable());
    }
}
