//! Parser dan perencana HLS: playlist master dan media menjadi daftar segmen yang bisa diunduh.
//!
//! Yang didukung: VOD (ada `#EXT-X-ENDLIST`), segmen TS dan fMP4 (`#EXT-X-MAP`), enkripsi AES-128.
//! Ditolak dengan alasan yang jelas (bukan menghasilkan berkas rusak): stream live, SAMPLE-AES dan
//! DRM, `#EXT-X-BYTERANGE`, dan audio terpisah (rendisi `EXT-X-MEDIA` dengan URI).

use std::sync::Arc;

use url::Url;

use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    pub url: Url,
    pub bandwidth: u64,
    pub height: Option<u64>,
    /// Rendisi ini bergantung pada audio di playlist terpisah (`EXT-X-MEDIA` dengan URI).
    pub needs_separate_audio: bool,
}

/// Kunci AES-128. `iv == None` berarti IV diturunkan dari nomor urut segmen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyInfo {
    pub url: Url,
    pub iv: Option<[u8; 16]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HlsSegment {
    pub index: usize,
    /// Nomor urut media (`EXT-X-MEDIA-SEQUENCE` + posisi), dipakai untuk IV bawaan.
    pub sequence: u64,
    pub url: Url,
    pub duration: f64,
    pub key: Option<Arc<KeyInfo>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InitSegment {
    pub url: Url,
    pub key: Option<Arc<KeyInfo>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaPlan {
    /// Segmen inisialisasi fMP4 (`EXT-X-MAP`), kalau ada.
    pub init: Option<InitSegment>,
    pub segments: Vec<HlsSegment>,
    pub duration: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Parsed {
    Master(Vec<Variant>),
    Media(MediaPlan),
}

/// Parse playlist; URI relatif diselesaikan terhadap `base`.
pub fn parse(base: &Url, body: &[u8]) -> Result<Parsed> {
    use m3u8_rs::{AlternativeMediaType, Playlist};

    let invalid = |what: &str| Error::InvalidResponse(format!("playlist HLS: {what}"));
    let playlist = m3u8_rs::parse_playlist_res(body).map_err(|_| invalid("bukan playlist yang valid"))?;

    match playlist {
        Playlist::MasterPlaylist(master) => {
            let audio_groups: std::collections::HashSet<&str> = master
                .alternatives
                .iter()
                .filter(|a| a.media_type == AlternativeMediaType::Audio && a.uri.is_some())
                .map(|a| a.group_id.as_str())
                .collect();
            let variants = master
                .variants
                .iter()
                .filter(|v| !v.is_i_frame)
                .map(|v| {
                    Ok(Variant {
                        url: resolve(base, &v.uri)?,
                        bandwidth: v.bandwidth,
                        height: v.resolution.as_ref().map(|r| r.height),
                        needs_separate_audio: v.audio.as_deref().is_some_and(|g| audio_groups.contains(g)),
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            if variants.is_empty() {
                return Err(invalid("master playlist tanpa rendisi"));
            }
            Ok(Parsed::Master(variants))
        }
        Playlist::MediaPlaylist(media) => {
            if !media.end_list {
                return Err(Error::Unsupported("stream live (tanpa #EXT-X-ENDLIST)".to_owned()));
            }
            let mut current_key: Option<Arc<KeyInfo>> = None;
            let mut init: Option<InitSegment> = None;
            let mut segments = Vec::with_capacity(media.segments.len());
            let mut duration = 0.0f64;

            for (index, segment) in media.segments.iter().enumerate() {
                if segment.byte_range.is_some() {
                    return Err(Error::Unsupported("#EXT-X-BYTERANGE".to_owned()));
                }
                // m3u8-rs menolak `METHOD=NONE` tanpa IV (kondisi terbalik di pustakanya) sehingga tag itu
                // muncul sebagai tag tak dikenal; tanpa ini enkripsi lama akan terus dipakai.
                if segment.unknown_tags.iter().any(is_key_none) {
                    current_key = None;
                }
                if let Some(key) = &segment.key {
                    current_key = key_info(base, key)?;
                }
                if let Some(map) = &segment.map {
                    if map.byte_range.is_some() {
                        return Err(Error::Unsupported("#EXT-X-MAP dengan BYTERANGE".to_owned()));
                    }
                    let url = resolve(base, &map.uri)?;
                    match &init {
                        Some(existing) if existing.url != url => {
                            return Err(Error::Unsupported("beberapa #EXT-X-MAP berbeda".to_owned()));
                        }
                        Some(_) => {}
                        None => init = Some(InitSegment { url, key: current_key.clone() }),
                    }
                }
                duration += f64::from(segment.duration);
                segments.push(HlsSegment {
                    index,
                    sequence: media.media_sequence + index as u64,
                    url: resolve(base, &segment.uri)?,
                    duration: f64::from(segment.duration),
                    key: current_key.clone(),
                });
            }
            if segments.is_empty() {
                return Err(invalid("tidak ada segmen"));
            }
            Ok(Parsed::Media(MediaPlan { init, segments, duration }))
        }
    }
}

fn is_key_none(tag: &m3u8_rs::ExtTag) -> bool {
    tag.tag == "X-KEY" && tag.rest.as_deref().is_some_and(|r| r.replace(' ', "").to_ascii_uppercase().contains("METHOD=NONE"))
}

fn resolve(base: &Url, reference: &str) -> Result<Url> {
    base.join(reference.trim())
        .map_err(|_| Error::InvalidResponse("playlist HLS: URI segmen tidak valid".to_owned()))
}

/// `None` = tanpa enkripsi (METHOD=NONE).
fn key_info(base: &Url, key: &m3u8_rs::Key) -> Result<Option<Arc<KeyInfo>>> {
    use m3u8_rs::KeyMethod;
    match &key.method {
        KeyMethod::None => Ok(None),
        KeyMethod::AES128 => {
            if key.keyformat.as_deref().is_some_and(|f| !f.eq_ignore_ascii_case("identity")) {
                return Err(Error::Unsupported("enkripsi dengan KEYFORMAT non-identity (DRM)".to_owned()));
            }
            let uri = key
                .uri
                .as_deref()
                .ok_or_else(|| Error::InvalidResponse("playlist HLS: AES-128 tanpa URI kunci".to_owned()))?;
            let iv = key.iv.as_deref().map(parse_iv).transpose()?;
            Ok(Some(Arc::new(KeyInfo { url: resolve(base, uri)?, iv })))
        }
        KeyMethod::SampleAES => Err(Error::Unsupported("enkripsi SAMPLE-AES (DRM)".to_owned())),
        KeyMethod::Other(name) => Err(Error::Unsupported(format!("enkripsi {name} (SAMPLE-AES/DRM)"))),
    }
}

fn parse_iv(text: &str) -> Result<[u8; 16]> {
    let invalid = || Error::InvalidResponse("playlist HLS: IV tidak valid".to_owned());
    let digits = text.trim().strip_prefix("0x").or_else(|| text.trim().strip_prefix("0X")).ok_or_else(invalid)?;
    if digits.is_empty() || digits.len() > 32 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid());
    }
    let value = u128::from_str_radix(digits, 16).map_err(|_| invalid())?;
    Ok(value.to_be_bytes())
}

/// Rendisi dengan bandwidth tertinggi, dibatasi `max_height` kalau diberikan.
/// Kalau semua melebihi batas, yang paling rendah dipilih.
pub fn pick_variant(variants: &[Variant], max_height: Option<u64>) -> Option<&Variant> {
    let within = variants
        .iter()
        .filter(|v| max_height.is_none_or(|limit| v.height.is_none_or(|h| h <= limit)))
        .max_by_key(|v| v.bandwidth);
    within.or_else(|| variants.iter().min_by_key(|v| v.bandwidth))
}

/// IV untuk segmen: yang tertulis di playlist, atau nomor urut sebagai integer big-endian 128 bit.
pub fn iv_for(key: &KeyInfo, sequence: u64) -> [u8; 16] {
    key.iv.unwrap_or_else(|| u128::from(sequence).to_be_bytes())
}

pub fn is_hls_url(url: &str) -> bool {
    Url::parse(url).is_ok_and(|u| u.path().to_ascii_lowercase().ends_with(".m3u8"))
}

pub fn is_hls_content_type(content_type: &str) -> bool {
    let essence = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(
        essence.as_str(),
        "application/vnd.apple.mpegurl" | "application/x-mpegurl" | "application/mpegurl" | "audio/mpegurl" | "audio/x-mpegurl"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://cdn.example.com/vod/master.m3u8?token=abc").unwrap()
    }

    fn media(body: &str) -> Result<MediaPlan> {
        match parse(&base(), body.as_bytes())? {
            Parsed::Media(m) => Ok(m),
            other => panic!("harusnya media playlist: {other:?}"),
        }
    }

    const MASTER: &str = "#EXTM3U\n\
#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlow/index.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=2800000,RESOLUTION=1280x720\nhttps://other.example.com/mid.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080\nhigh/index.m3u8\n\
#EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=9000000,RESOLUTION=1920x1080,URI=\"iframe.m3u8\"\n";

    #[test]
    fn master_playlist_lists_variants_with_resolved_urls_and_skips_iframe_streams() {
        let Parsed::Master(v) = parse(&base(), MASTER.as_bytes()).unwrap() else { panic!("bukan master") };
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].url.as_str(), "https://cdn.example.com/vod/low/index.m3u8");
        assert_eq!(v[1].url.as_str(), "https://other.example.com/mid.m3u8");
        assert_eq!((v[2].bandwidth, v[2].height), (5_000_000, Some(1080)));
    }

    #[test]
    fn the_best_variant_is_chosen_within_the_height_limit() {
        let Parsed::Master(v) = parse(&base(), MASTER.as_bytes()).unwrap() else { panic!() };
        assert_eq!(pick_variant(&v, None).unwrap().bandwidth, 5_000_000);
        assert_eq!(pick_variant(&v, Some(720)).unwrap().bandwidth, 2_800_000);
        assert_eq!(pick_variant(&v, Some(100)).unwrap().bandwidth, 800_000, "semua terlalu tinggi: ambil yang terendah");
        assert!(pick_variant(&[], None).is_none());
    }

    const VOD: &str = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:6\n#EXT-X-MEDIA-SEQUENCE:7\n\
#EXTINF:6.0,\nseg0.ts\n#EXTINF:6.0,\n/abs/seg1.ts?x=1\n#EXTINF:3.5,\nhttps://other.example.com/seg2.ts\n#EXT-X-ENDLIST\n";

    #[test]
    fn media_playlist_resolves_segment_urls_and_numbers_them() {
        let plan = media(VOD).unwrap();
        let urls: Vec<_> = plan.segments.iter().map(|s| s.url.as_str().to_owned()).collect();
        assert_eq!(urls, [
            "https://cdn.example.com/vod/seg0.ts",
            "https://cdn.example.com/abs/seg1.ts?x=1",
            "https://other.example.com/seg2.ts",
        ]);
        assert_eq!(plan.segments.iter().map(|s| s.sequence).collect::<Vec<_>>(), [7, 8, 9]);
        assert_eq!(plan.segments.iter().map(|s| s.index).collect::<Vec<_>>(), [0, 1, 2]);
        assert!((plan.duration - 15.5).abs() < 0.01);
        assert!(plan.init.is_none());
    }

    #[test]
    fn fmp4_playlists_expose_the_init_segment() {
        let plan = media("#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:4,\na.m4s\n#EXTINF:4,\nb.m4s\n#EXT-X-ENDLIST\n").unwrap();
        assert_eq!(plan.init.unwrap().url.as_str(), "https://cdn.example.com/vod/init.mp4");
        assert_eq!(plan.segments.len(), 2);
    }

    #[test]
    fn aes128_keys_apply_to_every_following_segment_until_changed_or_cleared() {
        let plan = media("#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:0\n\
#EXT-X-KEY:METHOD=AES-128,URI=\"k1.key\",IV=0x000102030405060708090A0B0C0D0E0F\n#EXTINF:4,\na.ts\n#EXTINF:4,\nb.ts\n\
#EXT-X-KEY:METHOD=AES-128,URI=\"https://keys.example.com/k2\"\n#EXTINF:4,\nc.ts\n\
#EXT-X-KEY:METHOD=NONE\n#EXTINF:4,\nd.ts\n#EXT-X-ENDLIST\n").unwrap();
        let k: Vec<_> = plan.segments.iter().map(|s| s.key.as_deref().cloned()).collect();
        assert_eq!(k[0].as_ref().unwrap().url.as_str(), "https://cdn.example.com/vod/k1.key");
        assert_eq!(k[0].as_ref().unwrap().iv, Some([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]));
        assert_eq!(k[1], k[0], "segmen kedua tetap memakai kunci yang sama");
        assert_eq!(k[2].as_ref().unwrap().url.as_str(), "https://keys.example.com/k2");
        assert_eq!(k[2].as_ref().unwrap().iv, None);
        assert!(k[3].is_none(), "METHOD=NONE mematikan enkripsi");
    }

    #[test]
    fn default_iv_is_the_big_endian_media_sequence() {
        let key = KeyInfo { url: base(), iv: None };
        assert_eq!(iv_for(&key, 0x0102), [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2]);
        let explicit = KeyInfo { url: base(), iv: Some([9; 16]) };
        assert_eq!(iv_for(&explicit, 5), [9; 16]);
    }

    fn unsupported(body: &str) -> String {
        match parse(&base(), body.as_bytes()) {
            Err(Error::Unsupported(reason)) => reason,
            other => panic!("harusnya Unsupported: {other:?}"),
        }
    }

    #[test]
    fn live_streams_are_refused() {
        assert!(unsupported("#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\na.ts\n").to_lowercase().contains("live"));
    }

    #[test]
    fn sample_aes_and_other_encryption_are_refused() {
        for method in ["SAMPLE-AES", "SAMPLE-AES-CTR"] {
            let body = format!("#EXTM3U\n#EXT-X-KEY:METHOD={method},URI=\"k\"\n#EXTINF:4,\na.ts\n#EXT-X-ENDLIST\n");
            assert!(unsupported(&body).contains("SAMPLE-AES") || unsupported(&body).to_lowercase().contains("enkripsi"), "{method}");
        }
    }

    #[test]
    fn aes128_without_a_key_uri_is_invalid() {
        let r = parse(&base(), b"#EXTM3U\n#EXT-X-KEY:METHOD=AES-128\n#EXTINF:4,\na.ts\n#EXT-X-ENDLIST\n");
        assert!(matches!(r, Err(Error::InvalidResponse(_))), "{r:?}");
    }

    #[test]
    fn byte_ranges_are_refused() {
        assert!(unsupported("#EXTM3U\n#EXTINF:4,\n#EXT-X-BYTERANGE:1000@0\nall.ts\n#EXT-X-ENDLIST\n").to_lowercase().contains("byterange"));
    }

    #[test]
    fn separate_audio_renditions_are_refused_for_the_chosen_variant() {
        let body = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"en\",URI=\"audio.m3u8\"\n\
#EXT-X-STREAM-INF:BANDWIDTH=1000000,AUDIO=\"aud\"\nvideo.m3u8\n";
        // Master tetap bisa di-parse; penolakan terjadi saat varian dipilih lewat `Variant::needs_separate_audio`.
        let Parsed::Master(v) = parse(&base(), body.as_bytes()).unwrap() else { panic!() };
        assert!(v[0].needs_separate_audio);
    }

    #[test]
    fn garbage_and_empty_playlists_are_invalid() {
        assert!(matches!(parse(&base(), b"<html>not a playlist</html>"), Err(Error::InvalidResponse(_))));
        assert!(matches!(parse(&base(), b""), Err(Error::InvalidResponse(_))));
        assert!(matches!(parse(&base(), b"#EXTM3U\n#EXT-X-ENDLIST\n"), Err(Error::InvalidResponse(_))), "tanpa segmen");
    }

    #[test]
    fn hls_is_recognised_from_the_url_path_and_content_type() {
        assert!(is_hls_url("https://x.com/a/b.m3u8"));
        assert!(is_hls_url("https://x.com/a/B.M3U8?token=1#f"));
        assert!(!is_hls_url("https://x.com/a/b.mp4"));
        assert!(!is_hls_url("https://x.com/m3u8/file.zip"));
        for ct in ["application/vnd.apple.mpegurl", "application/x-mpegURL", "audio/mpegurl; charset=utf-8"] {
            assert!(is_hls_content_type(ct), "{ct}");
        }
        assert!(!is_hls_content_type("video/mp4"));
        assert!(!is_hls_content_type("text/html"));
    }
}
