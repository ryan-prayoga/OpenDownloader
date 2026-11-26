//! Header permintaan dari pemanggil (cookie, referer, user-agent, dst.) dan pembuatan client HTTP.

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};

use crate::error::{Error, Result};

/// Header yang dikelola engine sendiri. Pemanggil tidak boleh menimpanya karena
/// memengaruhi kebenaran resume (Range, If-Range), isi byte (Accept-Encoding),
/// atau framing (Host, Content-Length, dst.).
const RESERVED: &[&str] = &[
    "range",
    "if-range",
    "accept-encoding",
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "te",
    "upgrade",
];

/// Client HTTP engine: tanpa dekompresi otomatis (byte harus persis seperti di server),
/// batas redirect 10, timeout koneksi 15 dtk, dan timeout baca 30 dtk untuk mendeteksi
/// koneksi macet.
pub fn build_client() -> Result<reqwest::Client> {
    use std::time::Duration;
    reqwest::Client::builder()
        .user_agent(concat!("OpenDownloader/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .map_err(Error::from_reqwest)
}

/// Header kustom yang sudah divalidasi. Nilai (yang bisa berisi cookie atau token)
/// tidak pernah muncul di pesan error atau `Debug`.
#[derive(Clone, Default)]
pub struct RequestHeaders(HeaderMap);

impl std::fmt::Debug for RequestHeaders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.0.keys().map(HeaderName::as_str).collect();
        f.debug_struct("RequestHeaders").field("names", &names).finish()
    }
}

impl RequestHeaders {
    pub fn new(pairs: &[(String, String)]) -> Result<Self> {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            let lowered = name.to_ascii_lowercase();
            if RESERVED.contains(&lowered.as_str()) {
                return Err(Error::InvalidRequest(format!(
                    "header '{lowered}' dikelola engine dan tidak boleh diatur pemanggil"
                )));
            }
            let header_name = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| Error::InvalidRequest(format!("nama header tidak valid: {name:?}")))?;
            let mut header_value = HeaderValue::from_str(value)
                .map_err(|_| Error::InvalidRequest(format!("nilai header '{lowered}' tidak valid")))?;
            header_value.set_sensitive(true);
            map.append(header_name, header_value);
        }
        Ok(RequestHeaders(map))
    }

    pub fn apply(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        builder.headers(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(n: &str, v: &str) -> (String, String) {
        (n.to_owned(), v.to_owned())
    }

    fn invalid(pairs: &[(String, String)]) -> String {
        match RequestHeaders::new(pairs) {
            Err(Error::InvalidRequest(msg)) => msg,
            other => panic!("harusnya InvalidRequest, dapat {other:?}"),
        }
    }

    #[test]
    fn accepts_ordinary_headers() {
        let h = RequestHeaders::new(&[
            pair("Cookie", "session=abc"),
            pair("Referer", "https://example.com/"),
            pair("User-Agent", "Mozilla/5.0"),
        ])
        .unwrap();
        assert_eq!(h.0.len(), 3);
        assert_eq!(h.0.get("cookie").unwrap(), "session=abc");
    }

    #[test]
    fn empty_input_is_fine() {
        assert_eq!(RequestHeaders::new(&[]).unwrap().0.len(), 0);
    }

    #[test]
    fn rejects_reserved_headers_case_insensitively() {
        for name in ["Range", "if-range", "Accept-Encoding", "HOST", "Content-Length", "Transfer-Encoding"] {
            let msg = invalid(&[pair(name, "x")]);
            assert!(msg.to_lowercase().contains(&name.to_lowercase()), "pesan: {msg}");
        }
    }

    #[test]
    fn rejects_malformed_names_and_values() {
        invalid(&[pair("Bad Name", "x")]);
        invalid(&[pair("", "x")]);
        invalid(&[pair("X-Test", "line1\r\nInjected: yes")]);
        invalid(&[pair("X-Test", "nul\0byte")]);
    }

    #[test]
    fn error_messages_never_contain_header_values() {
        let secret = "SECRET-TOKEN-123\r\n";
        let msg = invalid(&[pair("Cookie", secret)]);
        assert!(!msg.contains("SECRET-TOKEN-123"), "pesan membocorkan nilai: {msg}");
    }

    #[test]
    fn debug_output_lists_names_but_not_values() {
        let h = RequestHeaders::new(&[pair("Cookie", "session=SECRET")]).unwrap();
        let dbg = format!("{h:?}");
        assert!(dbg.contains("cookie"));
        assert!(!dbg.contains("SECRET"));
    }

    #[test]
    fn apply_adds_the_headers_to_a_request() {
        let h = RequestHeaders::new(&[pair("X-Test", "1")]).unwrap();
        let client = reqwest::Client::new();
        let req = h.apply(client.get("http://localhost/")).build().unwrap();
        assert_eq!(req.headers().get("x-test").unwrap(), "1");
    }
}
