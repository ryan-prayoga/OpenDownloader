//! Error engine. Pesan sengaja tidak memuat URL penuh, cookie, atau header,
//! karena bisa berisi token dan akan sampai ke log dan UI.

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("permintaan tidak valid: {0}")]
    InvalidRequest(String),

    #[error("ruang disk tidak cukup untuk {needed} byte")]
    NoSpace { needed: u64 },

    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),

    #[error("database: {0}")]
    Storage(String),

    #[error("jaringan: {0}")]
    Network(String),

    #[error("server membalas HTTP {0}")]
    HttpStatus(u16),

    #[error("respons server tidak valid: {0}")]
    InvalidResponse(String),

    #[error("tujuan sudah ada: {0}")]
    DestinationExists(String),

    #[error("unduhan #{0} tidak dikenal")]
    UnknownTask(u64),

    #[error("operasi tidak valid pada status saat ini: {0}")]
    InvalidState(String),

    #[error("tidak didukung: {0}")]
    Unsupported(String),

    #[error("instance OpenDownloader lain sudah memakai soket IPC")]
    IpcAlreadyRunning,

    #[error("server mengirim halaman web, bukan berkasnya. Tautannya mungkin sekali pakai, kedaluwarsa, atau butuh login; unduh lewat browser")]
    WebPage,

    #[error("yt-dlp gagal: {0}")]
    Extractor(String),

    #[error("isi berkas di server berubah selama unduhan")]
    RemoteChanged,

    #[error("checksum tidak cocok: diharapkan {expected}, didapat {actual}")]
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

#[cfg(test)]
mod tests {
    use super::*;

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
