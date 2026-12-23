//! Pesan JSON antara extension Chrome, host, dan aplikasi (PLAN.md bagian 5.3).
//!
//! Satu format dipakai di kedua ruas: `{"action": "...", "payload": {...}}` untuk permintaan
//! dan satu struct `Response` datar untuk balasan.

use std::fmt;

use serde::{Deserialize, Serialize};

pub const MAX_URL_BYTES: usize = 32 * 1024;
pub const MAX_FILENAME_BYTES: usize = 1024;
pub const MAX_REFERRER_BYTES: usize = 32 * 1024;
pub const MAX_COOKIES_BYTES: usize = 64 * 1024;
pub const MAX_USER_AGENT_BYTES: usize = 2 * 1024;

pub mod code {
    pub const INVALID_JSON: &str = "INVALID_JSON";
    pub const UNKNOWN_ACTION: &str = "UNKNOWN_ACTION";
    pub const INVALID_PAYLOAD: &str = "INVALID_PAYLOAD";
    pub const APP_UNAVAILABLE: &str = "APP_UNAVAILABLE";
    pub const FRAME_TOO_LARGE: &str = "FRAME_TOO_LARGE";
    pub const REJECTED: &str = "REJECTED";
}

/// Payload `ADD_DOWNLOAD`. `Debug` sengaja menyensor cookie.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddDownload {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub referrer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookies: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    /// Hanya audio dari halaman video (yt-dlp): `"m4a"` atau `"mp3"`. Berkas biasa mengabaikannya.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_format: Option<String>,
    /// Kualitas yang dipilih di menu (sisi pendek video). Kosong = ikut pengaturan aplikasi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_height: Option<u32>,
}

pub const MAX_VIDEO_HEIGHT: u32 = 10_000;

/// Payload `LIST_FORMATS`. `Debug` sengaja menyensor cookie.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListFormats {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookies: Option<String>,
}

impl fmt::Debug for ListFormats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ListFormats")
            .field("url", &self.url)
            .field("cookies", &self.cookies.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl ListFormats {
    /// Aturan URL dan cookie sama dengan `ADD_DOWNLOAD`.
    pub fn validate(&self) -> Result<(), &'static str> {
        AddDownload {
            url: self.url.clone(),
            filename: None,
            referrer: None,
            cookies: self.cookies.clone(),
            user_agent: None,
            audio_format: None,
            max_height: None,
        }
        .validate()
    }
}

impl fmt::Debug for AddDownload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AddDownload")
            .field("url", &self.url)
            .field("filename", &self.filename)
            .field("referrer", &self.referrer)
            .field("cookies", &self.cookies.as_ref().map(|_| "<redacted>"))
            .field("user_agent", &self.user_agent)
            .field("audio_format", &self.audio_format)
            .field("max_height", &self.max_height)
            .finish()
    }
}

impl AddDownload {
    /// Validasi ringan yang dipakai di host dan di aplikasi (aplikasi tidak mempercayai host).
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.url.len() > MAX_URL_BYTES {
            return Err("the url is too long");
        }
        let prefix = self.url.get(..8).unwrap_or(&self.url).to_ascii_lowercase();
        let scheme_len = if prefix.starts_with("https://") {
            8
        } else if prefix.starts_with("http://") {
            7
        } else {
            return Err("the url must start with http:// or https://");
        };
        if self.url.len() == scheme_len || self.url[scheme_len..].starts_with('/') {
            return Err("the url has no host");
        }
        if self.url.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err("the url contains spaces or control characters");
        }

        if self.audio_format.as_deref().is_some_and(|v| !matches!(v, "m4a" | "mp3")) {
            return Err("audioFormat must be m4a or mp3");
        }
        if self.max_height.is_some_and(|h| h == 0 || h > MAX_VIDEO_HEIGHT) {
            return Err("maxHeight is out of range");
        }
        if self.filename.as_deref().is_some_and(|v| v.len() > MAX_FILENAME_BYTES) {
            return Err("the filename is too long");
        }
        for (value, max, name) in [
            (&self.referrer, MAX_REFERRER_BYTES, "referrer"),
            (&self.cookies, MAX_COOKIES_BYTES, "cookies"),
            (&self.user_agent, MAX_USER_AGENT_BYTES, "userAgent"),
        ] {
            let Some(value) = value else { continue };
            if value.len() > max {
                return Err(match name {
                    "referrer" => "the referrer is too long",
                    "cookies" => "the cookies are too long",
                    _ => "the userAgent is too long",
                });
            }
            // Nilai ini menjadi header HTTP: CR/LF akan menyelundupkan header lain.
            if value.chars().any(|c| c.is_control() && c != '\t') {
                return Err(match name {
                    "referrer" => "the referrer contains control characters",
                    "cookies" => "the cookies contain control characters",
                    _ => "the userAgent contains control characters",
                });
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Ping,
    AddDownload(AddDownload),
    ListFormats(ListFormats),
}

impl Request {
    /// Parse satu frame JSON. Galat membawa kode yang siap dibalas ke pengirim.
    pub fn decode(frame: &[u8]) -> Result<Request, ErrorBody> {
        #[derive(Deserialize)]
        struct Envelope {
            action: String,
            #[serde(default)]
            payload: Option<serde_json::Value>,
        }
        let fail = |code: &str, message: String| ErrorBody { code: code.to_owned(), message };

        let envelope: Envelope =
            serde_json::from_slice(frame).map_err(|e| fail(code::INVALID_JSON, e.to_string()))?;
        match envelope.action.as_str() {
            "PING" => Ok(Request::Ping),
            "ADD_DOWNLOAD" => {
                let payload = envelope
                    .payload
                    .ok_or_else(|| fail(code::INVALID_PAYLOAD, "payload is required".to_owned()))?;
                let add: AddDownload = serde_json::from_value(payload)
                    .map_err(|e| fail(code::INVALID_PAYLOAD, e.to_string()))?;
                add.validate().map_err(|m| fail(code::INVALID_PAYLOAD, m.to_owned()))?;
                Ok(Request::AddDownload(add))
            }
            "LIST_FORMATS" => {
                let payload = envelope
                    .payload
                    .ok_or_else(|| fail(code::INVALID_PAYLOAD, "payload is required".to_owned()))?;
                let list: ListFormats = serde_json::from_value(payload)
                    .map_err(|e| fail(code::INVALID_PAYLOAD, e.to_string()))?;
                list.validate().map_err(|m| fail(code::INVALID_PAYLOAD, m.to_owned()))?;
                Ok(Request::ListFormats(list))
            }
            _ => Err(fail(code::UNKNOWN_ACTION, "unknown action".to_owned())),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let value = match self {
            Request::Ping => serde_json::json!({"action": "PING"}),
            Request::AddDownload(add) => serde_json::json!({"action": "ADD_DOWNLOAD", "payload": add}),
            Request::ListFormats(list) => serde_json::json!({"action": "LIST_FORMATS", "payload": list}),
        };
        serde_json::to_vec(&value).expect("serialisasi Request")
    }
}

/// Satu pilihan kualitas video untuk sebuah halaman (balasan `LIST_FORMATS`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormatOption {
    /// Sisi pendek video dalam piksel: nilai `-S res:N`, dikirim balik sebagai `maxHeight`.
    pub height: u32,
    /// Label untuk menu, mis. `1080p60`.
    pub label: String,
    /// Perkiraan ukuran video + audio; kosong kalau tidak bisa dihitung.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
}

/// Balasan datar; field yang tidak relevan dihilangkan dari JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Response {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_running: Option<bool>,
    /// ID unduhan di aplikasi.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    /// Pilihan kualitas (balasan `LIST_FORMATS`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formats: Option<Vec<FormatOption>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

impl Response {
    pub fn error(code: &str, message: impl Into<String>) -> Response {
        Response {
            ok: false,
            error: Some(ErrorBody { code: code.to_owned(), message: message.into() }),
            ..Response::default()
        }
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("serialisasi Response")
    }

    pub fn from_json(frame: &[u8]) -> Result<Response, serde_json::Error> {
        serde_json::from_slice(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(url: &str) -> AddDownload {
        AddDownload { url: url.into(), filename: None, referrer: None, cookies: None, user_agent: None, audio_format: None, max_height: None }
    }

    fn decode_err(frame: &[u8]) -> String {
        Request::decode(frame).unwrap_err().code
    }

    #[test]
    fn decodes_ping() {
        assert_eq!(Request::decode(br#"{"action":"PING"}"#).unwrap(), Request::Ping);
    }

    #[test]
    fn decodes_add_download_with_every_field() {
        let frame = br#"{"action":"ADD_DOWNLOAD","payload":{"url":"https://x.com/a.zip","filename":"a.zip",
            "referrer":"https://x.com/","cookies":"s=1","userAgent":"UA"}}"#;
        let expected = AddDownload {
            url: "https://x.com/a.zip".into(),
            filename: Some("a.zip".into()),
            referrer: Some("https://x.com/".into()),
            cookies: Some("s=1".into()),
            user_agent: Some("UA".into()),
            audio_format: None,
            max_height: None,
        };
        assert_eq!(Request::decode(frame).unwrap(), Request::AddDownload(expected));
    }

    #[test]
    fn max_height_is_optional_and_range_checked() {
        let decode = |value: &str| Request::decode(format!(r#"{{"action":"ADD_DOWNLOAD","payload":{{"url":"https://x.com/a","maxHeight":{value}}}}}"#).as_bytes());
        let Ok(Request::AddDownload(add_720)) = decode("720") else { panic!("720 harus diterima") };
        assert_eq!(add_720.max_height, Some(720));
        assert!(String::from_utf8(Request::AddDownload(add_720).encode()).unwrap().contains(r#""maxHeight":720"#));
        assert!(!String::from_utf8(Request::AddDownload(add("https://x.com/a")).encode()).unwrap().contains("maxHeight"));
        for bad in ["0", "10001", "-1", "\"720\"", "1.5"] {
            assert_eq!(decode(bad).unwrap_err().code, code::INVALID_PAYLOAD, "{bad}");
        }
    }

    #[test]
    fn list_formats_roundtrips_validates_and_hides_cookies() {
        let frame = br#"{"action":"LIST_FORMATS","payload":{"url":"https://youtu.be/x","cookies":"SID=secret"}}"#;
        let Ok(request @ Request::ListFormats(_)) = Request::decode(frame) else { panic!("LIST_FORMATS harus dikenal") };
        assert_eq!(Request::decode(&request.encode()).unwrap(), request);
        assert!(!format!("{request:?}").contains("secret"));
        for bad in [
            r#"{"action":"LIST_FORMATS"}"#,
            r#"{"action":"LIST_FORMATS","payload":{"url":"file:///etc/passwd"}}"#,
            r#"{"action":"LIST_FORMATS","payload":{"url":"https://youtu.be/x","cookies":"a=1\r\nX: y"}}"#,
        ] {
            assert_eq!(decode_err(bad.as_bytes()), code::INVALID_PAYLOAD, "{bad}");
        }
    }

    #[test]
    fn audio_format_is_optional_validated_and_only_serialized_when_set() {
        let plain = Request::decode(br#"{"action":"ADD_DOWNLOAD","payload":{"url":"https://x.com/a"}}"#).unwrap();
        assert_eq!(plain, Request::AddDownload(add("https://x.com/a")));
        assert!(!String::from_utf8(plain.encode()).unwrap().contains("audioFormat"));

        for format in ["m4a", "mp3"] {
            let frame = format!(r#"{{"action":"ADD_DOWNLOAD","payload":{{"url":"https://x.com/a","audioFormat":"{format}"}}}}"#);
            let Request::AddDownload(audio) = Request::decode(frame.as_bytes()).unwrap() else { panic!() };
            assert_eq!(audio.audio_format.as_deref(), Some(format));
            assert!(String::from_utf8(Request::AddDownload(audio).encode()).unwrap().contains(&format!(r#""audioFormat":"{format}""#)));
        }
    }

    #[test]
    fn unknown_audio_format_is_rejected() {
        for bad in ["flac", "MP3", "", "mp3 "] {
            let frame = format!(r#"{{"action":"ADD_DOWNLOAD","payload":{{"url":"https://x.com/a","audioFormat":"{bad}"}}}}"#);
            assert_eq!(decode_err(frame.as_bytes()), code::INVALID_PAYLOAD, "{bad:?}");
        }
    }

    #[test]
    fn optional_fields_may_be_missing_or_null() {
        let r = Request::decode(br#"{"action":"ADD_DOWNLOAD","payload":{"url":"https://x.com/a","cookies":null}}"#).unwrap();
        assert_eq!(r, Request::AddDownload(add("https://x.com/a")));
    }

    #[test]
    fn error_codes_are_precise() {
        assert_eq!(decode_err(b"garbage"), code::INVALID_JSON);
        assert_eq!(decode_err(b""), code::INVALID_JSON);
        assert_eq!(decode_err(br#"{"payload":{}}"#), code::INVALID_JSON);
        assert_eq!(decode_err(br#"{"action":"NOPE"}"#), code::UNKNOWN_ACTION);
        assert_eq!(decode_err(br#"{"action":"ping"}"#), code::UNKNOWN_ACTION);
        assert_eq!(decode_err(br#"{"action":"ADD_DOWNLOAD"}"#), code::INVALID_PAYLOAD);
        assert_eq!(decode_err(br#"{"action":"ADD_DOWNLOAD","payload":{"filename":"a"}}"#), code::INVALID_PAYLOAD);
    }

    #[test]
    fn decode_validates_the_payload() {
        assert_eq!(decode_err(br#"{"action":"ADD_DOWNLOAD","payload":{"url":"file:///etc/passwd"}}"#), code::INVALID_PAYLOAD);
    }

    #[test]
    fn encode_then_decode_roundtrips() {
        let mut a = add("https://x.com/a.zip");
        a.cookies = Some("s=1".into());
        a.user_agent = Some("UA".into());
        for request in [Request::Ping, Request::AddDownload(a)] {
            assert_eq!(Request::decode(&request.encode()).unwrap(), request);
        }
    }

    #[test]
    fn urls_must_be_http_or_https() {
        for bad in ["javascript:alert(1)", "file:///etc/passwd", "ftp://x/y", "", "http", "https://"] {
            assert!(add(bad).validate().is_err(), "{bad:?}");
        }
        for good in ["http://a.com/x", "HTTPS://a.com/x?y=1#z"] {
            assert!(add(good).validate().is_ok(), "{good:?}");
        }
    }

    #[test]
    fn urls_reject_whitespace_control_characters_and_excess_length() {
        assert!(add("https://a.com/x y").validate().is_err());
        assert!(add("https://a.com/x\u{0}").validate().is_err());
        assert!(add(&format!("https://a.com/{}", "x".repeat(MAX_URL_BYTES))).validate().is_err());
    }

    #[test]
    fn header_values_cannot_smuggle_new_headers() {
        for field in 0..3 {
            let mut a = add("https://a.com/x");
            let bad = "v\r\nInjected: yes".to_string();
            match field {
                0 => a.cookies = Some(bad),
                1 => a.referrer = Some(bad),
                _ => a.user_agent = Some(bad),
            }
            assert!(a.validate().is_err(), "field {field}");
        }
    }

    #[test]
    fn field_lengths_are_bounded() {
        let mut a = add("https://a.com/x");
        a.cookies = Some("c".repeat(MAX_COOKIES_BYTES + 1));
        assert!(a.validate().is_err());
        let mut a = add("https://a.com/x");
        a.filename = Some("f".repeat(MAX_FILENAME_BYTES + 1));
        assert!(a.validate().is_err());
        let mut a = add("https://a.com/x");
        a.user_agent = Some("u".repeat(MAX_USER_AGENT_BYTES + 1));
        assert!(a.validate().is_err());
    }

    #[test]
    fn debug_output_never_contains_cookies() {
        let mut a = add("https://a.com/x");
        a.cookies = Some("session=SECRET".into());
        let text = format!("{a:?} {:?}", Request::AddDownload(a.clone()));
        assert!(!text.contains("SECRET"), "{text}");
    }

    #[test]
    fn response_json_omits_unset_fields_and_roundtrips() {
        let r = Response { ok: true, action: Some("ADD_DOWNLOAD".into()), id: Some(7), ..Response::default() };
        let json = String::from_utf8(r.to_json()).unwrap();
        assert_eq!(json, r#"{"ok":true,"action":"ADD_DOWNLOAD","id":7}"#);
        assert_eq!(Response::from_json(json.as_bytes()).unwrap(), r);
    }

    #[test]
    fn error_responses_carry_code_and_message() {
        let r = Response::error(code::APP_UNAVAILABLE, "app tidak berjalan");
        assert!(!r.ok);
        let back = Response::from_json(&r.to_json()).unwrap();
        assert_eq!(back.error.unwrap(), ErrorBody { code: "APP_UNAVAILABLE".into(), message: "app tidak berjalan".into() });
    }
}
