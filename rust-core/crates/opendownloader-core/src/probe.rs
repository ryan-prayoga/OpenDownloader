//! Probe server: ukuran file, dukungan Range, dan validator (ETag/Last-Modified).

use crate::error::{Error, Result};
use crate::http::RequestHeaders;

/// Hasil probe satu URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeInfo {
    /// URL akhir setelah redirect. Bisa memuat token; jangan dicatat ke log.
    pub final_url: String,
    /// Ukuran penuh berkas, `None` kalau server tidak memberitahu.
    pub total: Option<u64>,
    /// `true` hanya kalau server membalas 206 untuk `Range` (atau 416 untuk berkas kosong).
    pub accepts_ranges: bool,
    /// ETag kuat, atau Last-Modified kalau tidak ada. Dipakai sebagai `If-Range`.
    pub validator: Option<String>,
    /// Header `Content-Type` apa adanya (untuk mengenali playlist HLS tanpa ekstensi).
    pub content_type: Option<String>,
    /// Balasan adalah halaman web (lihat `is_web_page`), bukan berkas yang dikirim untuk disimpan.
    pub is_web_page: bool,
}

/// Kirim `GET Range: bytes=0-0` dan simpulkan kemampuan server. Body tidak dibaca.
pub async fn probe(client: &reqwest::Client, url: &str, headers: &RequestHeaders) -> Result<ProbeInfo> {
    use reqwest::header::{ACCEPT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, RANGE};

    let response = headers
        .apply(client.get(url))
        .header(RANGE, "bytes=0-0")
        .header(ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(Error::from_reqwest)?;

    let final_url = response.url().to_string();
    let validator = validator_of(response.headers());
    let content_range = response
        .headers()
        .get(CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let page = is_web_page(response.headers());
    let content_length = response
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_digits);

    let (total, accepts_ranges) = match response.status().as_u16() {
        206 => {
            let range = content_range
                .as_deref()
                .and_then(parse_content_range)
                .filter(|r| r.start == 0)
                .ok_or_else(|| Error::InvalidResponse("invalid Content-Range in a 206 response".to_owned()))?;
            // Total `*` berarti server tidak tahu ukuran penuh: tidak bisa disegmentasi.
            (range.total, range.total.is_some())
        }
        // Server mengabaikan Range dan akan mengirim seluruh berkas.
        200 => (content_length, false),
        // Berkas kosong: rentang 0-0 tidak terpenuhi.
        416 => {
            let total = content_range
                .as_deref()
                .and_then(parse_unsatisfied_total)
                .ok_or_else(|| Error::InvalidResponse("invalid Content-Range in a 416 response".to_owned()))?;
            (Some(total), true)
        }
        code => return Err(Error::HttpStatus(code)),
    };

    Ok(ProbeInfo { final_url, total, accepts_ranges, validator, content_type, is_web_page: page })
}

/// HTML yang tidak dikirim sebagai lampiran. Server membalasnya (sering dengan status 200) saat
/// tautan unduhan sudah kedaluwarsa, hanya sekali pakai, atau butuh klik/login di browser.
pub fn is_web_page(headers: &reqwest::header::HeaderMap) -> bool {
    use reqwest::header::{CONTENT_DISPOSITION, CONTENT_TYPE};

    let first_token = |name| {
        let value = headers.get(name)?.to_str().ok()?;
        Some(value.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
    };
    matches!(first_token(CONTENT_TYPE).as_deref(), Some("text/html" | "application/xhtml+xml"))
        && first_token(CONTENT_DISPOSITION).as_deref() != Some("attachment")
}

/// ETag kuat (bukan `W/...`), atau Last-Modified kalau tidak ada.
fn validator_of(headers: &reqwest::header::HeaderMap) -> Option<String> {
    use reqwest::header::{ETAG, LAST_MODIFIED};

    let text = |name| headers.get(name).and_then(|v| v.to_str().ok()).map(|s| s.trim().to_owned());
    text(ETAG)
        .filter(|etag| !etag.starts_with("W/") && !etag.is_empty())
        .or_else(|| text(LAST_MODIFIED).filter(|v| !v.is_empty()))
}

/// Hasil parse header `Content-Range: bytes START-END/TOTAL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentRange {
    pub start: u64,
    pub end: u64,
    /// `None` kalau server menulis `*` (total tidak diketahui).
    pub total: Option<u64>,
}

/// Ambil total dari `Content-Range: bytes */TOTAL` (dipakai server pada respons 416).
pub fn parse_unsatisfied_total(value: &str) -> Option<u64> {
    let (unit, rest) = value.trim().split_once(char::is_whitespace)?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    parse_digits(rest.trim().strip_prefix("*/")?)
}

/// Parse nilai `Content-Range` untuk respons 206. Mengembalikan `None` untuk format
/// yang salah, rentang terbalik, total yang tidak masuk akal, dan bentuk `bytes */N`
/// (itu respons 416, bukan rentang terpenuhi).
pub fn parse_content_range(value: &str) -> Option<ContentRange> {
    let (unit, rest) = value.trim().split_once(char::is_whitespace)?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (range, total) = rest.trim().split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let start = parse_digits(start)?;
    let end = parse_digits(end)?;
    let total = match total.trim() {
        "*" => None,
        digits => Some(parse_digits(digits)?),
    };

    if end < start || total.is_some_and(|t| t <= end) {
        return None;
    }
    Some(ContentRange { start, end, total })
}

/// Hanya digit desimal: `u64::from_str` juga menerima awalan `+`.
fn parse_digits(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_html_that_is_not_sent_as_an_attachment() {
        let headers = |content_type: &str, disposition: Option<&str>| {
            let mut map = reqwest::header::HeaderMap::new();
            map.insert(reqwest::header::CONTENT_TYPE, content_type.parse().unwrap());
            if let Some(value) = disposition {
                map.insert(reqwest::header::CONTENT_DISPOSITION, value.parse().unwrap());
            }
            map
        };
        assert!(is_web_page(&headers("text/html", None)));
        assert!(is_web_page(&headers("Text/HTML ; charset=utf-8", Some("inline"))));
        assert!(!is_web_page(&headers("text/html", Some("attachment; filename=a.ipa"))));
        assert!(!is_web_page(&headers("text/html", Some("ATTACHMENT"))));
        assert!(!is_web_page(&headers("application/octet-stream", None)));
        assert!(!is_web_page(&reqwest::header::HeaderMap::new()));
    }

    #[test]
    fn parses_probe_response() {
        assert_eq!(
            parse_content_range("bytes 0-0/1234"),
            Some(ContentRange { start: 0, end: 0, total: Some(1234) })
        );
    }

    #[test]
    fn parses_mid_file_range() {
        assert_eq!(
            parse_content_range("bytes 1048576-2097151/10485760"),
            Some(ContentRange { start: 1_048_576, end: 2_097_151, total: Some(10_485_760) })
        );
    }

    #[test]
    fn unknown_total_is_none_total() {
        assert_eq!(
            parse_content_range("bytes 0-99/*"),
            Some(ContentRange { start: 0, end: 99, total: None })
        );
    }

    #[test]
    fn tolerates_extra_whitespace_and_unit_case() {
        assert_eq!(
            parse_content_range("  Bytes 5-9/20 "),
            Some(ContentRange { start: 5, end: 9, total: Some(20) })
        );
    }

    #[test]
    fn rejects_unsatisfied_range_form() {
        assert_eq!(parse_content_range("bytes */1234"), None);
    }

    #[test]
    fn rejects_inverted_range() {
        assert_eq!(parse_content_range("bytes 10-5/100"), None);
    }

    #[test]
    fn rejects_total_not_greater_than_end() {
        assert_eq!(parse_content_range("bytes 0-99/99"), None);
        assert_eq!(parse_content_range("bytes 0-99/50"), None);
    }

    #[test]
    fn rejects_other_units_and_garbage() {
        for bad in ["", "bytes", "items 0-1/2", "bytes 0-1", "bytes a-b/c", "bytes 0-1/2/3", "bytes -5/10"] {
            assert_eq!(parse_content_range(bad), None, "input: {bad:?}");
        }
    }

    #[test]
    fn unsatisfied_form_yields_total() {
        assert_eq!(parse_unsatisfied_total("bytes */1234"), Some(1234));
        assert_eq!(parse_unsatisfied_total("bytes */0"), Some(0));
        assert_eq!(parse_unsatisfied_total(" Bytes */7 "), Some(7));
    }

    #[test]
    fn unsatisfied_form_rejects_everything_else() {
        for bad in ["", "bytes 0-1/2", "bytes */*", "bytes */", "bytes *1234", "items */5", "bytes */-1", "bytes */+5"] {
            assert_eq!(parse_unsatisfied_total(bad), None, "input: {bad:?}");
        }
    }

    #[test]
    fn rejects_numbers_that_overflow_u64() {
        assert_eq!(parse_content_range("bytes 0-0/99999999999999999999999"), None);
    }
}
