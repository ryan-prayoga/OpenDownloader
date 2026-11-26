//! Parser dan perencana DASH: MPD menjadi daftar track (video, audio) berisi URL segmen.
//!
//! Yang didukung: VOD (`type="static"`), satu Period, segmen ISO-BMFF (fMP4), `SegmentTemplate`
//! (`$Number$`/`$Time$`, dengan atau tanpa `SegmentTimeline`), `SegmentList` tanpa rentang byte, dan
//! representasi berkas tunggal (`BaseURL` + `SegmentBase`). Ditolak dengan alasan yang jelas
//! (bukan menghasilkan berkas rusak): stream live, banyak Period, `ContentProtection` (DRM/CENC),
//! WebM, dan segmen dengan rentang byte.

use url::Url;

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Video,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DashTrack {
    pub kind: TrackKind,
    pub bandwidth: u64,
    pub height: Option<u64>,
    /// Segmen inisialisasi; `None` untuk berkas tunggal yang sudah lengkap.
    pub init: Option<Url>,
    pub segments: Vec<Url>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DashPlan {
    /// Video dulu (kalau ada), lalu audio.
    pub tracks: Vec<DashTrack>,
    /// Durasi presentasi dalam detik, kalau manifest menyebutnya.
    pub duration: Option<f64>,
}

/// Batas jumlah segmen per track; manifest yang melebihinya dianggap tidak masuk akal.
pub const MAX_SEGMENTS: usize = 100_000;

/// Parse MPD; URL relatif diselesaikan terhadap `base`. `max_height` membatasi rendisi video.
pub fn parse(base: &Url, body: &[u8], max_height: Option<u64>) -> Result<DashPlan> {
    let text = std::str::from_utf8(body).map_err(|_| invalid("bukan teks UTF-8"))?;
    let mpd = dash_mpd_core::parse(text).map_err(|_| invalid("bukan MPD yang valid"))?;

    if mpd.mpdtype.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("dynamic")) {
        return Err(Error::Unsupported("stream live (MPD dinamis)".to_owned()));
    }
    let period = match mpd.periods.as_slice() {
        [] => return Err(invalid("tidak ada Period")),
        [only] => only,
        _ => return Err(Error::Unsupported("lebih dari satu Period".to_owned())),
    };
    let total = period.duration.or(mpd.mediaPresentationDuration).map(|d| d.as_secs_f64());

    let mut root = base.clone();
    if let Some(b) = mpd.base_url.first() {
        root = join(&root, &b.base)?;
    }
    if let Some(b) = period.BaseURL.first() {
        root = join(&root, &b.base)?;
    }

    let mut videos: Vec<Candidate> = Vec::new();
    let mut audios: Vec<Candidate> = Vec::new();
    for set in &period.adaptations {
        for rep in &set.representations {
            let candidate = Candidate { mpd: &mpd, period, set, rep };
            match candidate.kind() {
                Some(TrackKind::Video) => videos.push(candidate),
                Some(TrackKind::Audio) => audios.push(candidate),
                None => {}
            }
        }
    }

    let video = pick_video(&videos, max_height);
    let audio = first_best(&audios, |c| c.bandwidth());
    let mut tracks = Vec::new();
    for (kind, chosen) in [(TrackKind::Video, video), (TrackKind::Audio, audio)] {
        if let Some(c) = chosen {
            tracks.push(c.build(kind, &root, total)?);
        }
    }
    if tracks.is_empty() {
        return Err(invalid("tidak ada track video atau audio"));
    }
    Ok(DashPlan { tracks, duration: total })
}

fn invalid(what: &str) -> Error {
    Error::InvalidResponse(format!("MPD DASH: {what}"))
}

fn join(base: &Url, reference: &str) -> Result<Url> {
    base.join(reference.trim()).map_err(|_| invalid("URL tidak valid"))
}

/// Rendisi dengan bandwidth tertinggi (yang pertama kalau seri).
fn first_best<'a, 'b>(items: &'b [Candidate<'a>], key: impl Fn(&Candidate<'a>) -> u64) -> Option<&'b Candidate<'a>> {
    items.iter().reduce(|best, next| if key(next) > key(best) { next } else { best })
}

/// Video dengan bandwidth tertinggi dalam batas tinggi; kalau semua melebihi batas, yang terendah.
fn pick_video<'a, 'b>(videos: &'b [Candidate<'a>], max_height: Option<u64>) -> Option<&'b Candidate<'a>> {
    videos
        .iter()
        .filter(|c| max_height.is_none_or(|limit| c.height().is_none_or(|h| h <= limit)))
        .reduce(|best, next| if next.bandwidth() > best.bandwidth() { next } else { best })
        .or_else(|| videos.iter().reduce(|low, next| if next.bandwidth() < low.bandwidth() { next } else { low }))
}

#[derive(Clone, Copy)]
struct Candidate<'a> {
    mpd: &'a dash_mpd_core::MPD,
    period: &'a dash_mpd_core::Period,
    set: &'a dash_mpd_core::AdaptationSet,
    rep: &'a dash_mpd_core::Representation,
}

impl<'a> Candidate<'a> {
    fn mime(&self) -> Option<&'a str> {
        self.rep.mimeType.as_deref().or(self.set.mimeType.as_deref())
    }

    fn kind(&self) -> Option<TrackKind> {
        let hint = self
            .rep
            .contentType
            .as_deref()
            .or(self.set.contentType.as_deref())
            .or(self.mime())?
            .to_ascii_lowercase();
        if hint.starts_with("video") {
            Some(TrackKind::Video)
        } else if hint.starts_with("audio") {
            Some(TrackKind::Audio)
        } else {
            None
        }
    }

    fn bandwidth(&self) -> u64 {
        self.rep.bandwidth.unwrap_or(0)
    }

    fn height(&self) -> Option<u64> {
        self.rep.height.or(self.set.height)
    }

    fn is_protected(&self) -> bool {
        !self.mpd.ContentProtection.is_empty()
            || !self.period.ContentProtection.is_empty()
            || !self.set.ContentProtection.is_empty()
            || !self.rep.ContentProtection.is_empty()
    }

    fn build(&self, kind: TrackKind, root: &Url, total: Option<f64>) -> Result<DashTrack> {
        if self.is_protected() {
            return Err(Error::Unsupported("terproteksi (ContentProtection/DRM)".to_owned()));
        }
        if self.mime().is_some_and(|m| m.to_ascii_lowercase().contains("webm")) {
            return Err(Error::Unsupported("segmen WebM (hanya MP4/fMP4 yang didukung)".to_owned()));
        }

        let mut url = root.clone();
        if let Some(b) = self.set.BaseURL.first() {
            url = join(&url, &b.base)?;
        }
        let rep_has_base = if let Some(b) = self.rep.BaseURL.first() {
            url = join(&url, &b.base)?;
            true
        } else {
            false
        };
        let any_base = rep_has_base
            || !self.set.BaseURL.is_empty()
            || !self.period.BaseURL.is_empty()
            || !self.mpd.base_url.is_empty();

        let template = self.rep.SegmentTemplate.as_ref().or(self.set.SegmentTemplate.as_ref()).or(self.period.SegmentTemplate.as_ref());
        let list = self.rep.SegmentList.as_ref().or(self.set.SegmentList.as_ref()).or(self.period.SegmentList.as_ref());
        let has_segment_base = self.rep.SegmentBase.is_some() || self.set.SegmentBase.is_some() || self.period.SegmentBase.is_some();

        let (init, segments) = if let Some(t) = template {
            self.template_segments(t, &url, total)?
        } else if let Some(l) = list {
            from_list(l, &url)?
        } else if rep_has_base || (has_segment_base && any_base) {
            (None, vec![url])
        } else {
            return Err(invalid("representasi tanpa informasi segmen"));
        };
        if segments.is_empty() || segments.len() > MAX_SEGMENTS {
            return Err(invalid("jumlah segmen tidak masuk akal"));
        }
        Ok(DashTrack { kind, bandwidth: self.bandwidth(), height: self.height(), init, segments })
    }

    fn template_segments(
        &self,
        t: &dash_mpd_core::SegmentTemplate,
        url: &Url,
        total: Option<f64>,
    ) -> Result<(Option<Url>, Vec<Url>)> {
        let id = self.rep.id.as_deref().unwrap_or_default();
        let bandwidth = self.bandwidth();
        let media = t.media.as_deref().ok_or_else(|| invalid("SegmentTemplate tanpa atribut media"))?;
        let init = t
            .initialization
            .as_deref()
            .or_else(|| t.Initialization.as_ref().and_then(|i| i.sourceURL.as_deref()))
            .map(|template| join(url, &expand(template, id, bandwidth, None, None)?))
            .transpose()?;

        let timescale = t.timescale.unwrap_or(1).max(1);
        let start_number = t.startNumber.unwrap_or(1);
        let total_ticks = total.map(|secs| secs * timescale as f64);

        // (waktu, nomor) tiap segmen.
        let mut slots: Vec<(u64, u64)> = Vec::new();
        if let Some(timeline) = &t.SegmentTimeline {
            let (mut time, mut number) = (0u64, start_number);
            for s in &timeline.segments {
                if s.d == 0 {
                    return Err(invalid("segmen dengan durasi 0"));
                }
                if let Some(at) = s.t {
                    time = at;
                }
                if let Some(n) = s.n {
                    number = n;
                }
                let repeats = match s.r.unwrap_or(0) {
                    r if r >= 0 => r as u64 + 1,
                    _ => {
                        let end = total_ticks.ok_or_else(|| invalid("pengulangan tanpa akhir butuh durasi total"))?;
                        let remaining = (end - time as f64).max(0.0);
                        ((remaining / s.d as f64).ceil() as u64).max(1)
                    }
                };
                if slots.len() as u64 + repeats > MAX_SEGMENTS as u64 {
                    return Err(invalid("jumlah segmen tidak masuk akal"));
                }
                for _ in 0..repeats {
                    slots.push((time, number));
                    time += s.d;
                    number += 1;
                }
            }
        } else {
            let duration = t.duration.filter(|d| *d > 0.0).ok_or_else(|| invalid("SegmentTemplate tanpa durasi segmen"))?;
            let end = total_ticks.ok_or_else(|| invalid("SegmentTemplate berdurasi tetap butuh durasi total"))?;
            let count = (end / duration).ceil();
            if !count.is_finite() || count < 1.0 || count > MAX_SEGMENTS as f64 {
                return Err(invalid("jumlah segmen tidak masuk akal"));
            }
            for i in 0..count as u64 {
                slots.push(((i as f64 * duration) as u64, start_number + i));
            }
        }
        if let Some(last) = t.endNumber {
            slots.retain(|(_, number)| *number <= last);
        }

        let segments = slots
            .into_iter()
            .map(|(time, number)| join(url, &expand(media, id, bandwidth, Some(number), Some(time))?))
            .collect::<Result<Vec<_>>>()?;
        Ok((init, segments))
    }
}

fn from_list(list: &dash_mpd_core::SegmentList, url: &Url) -> Result<(Option<Url>, Vec<Url>)> {
    let init = match &list.Initialization {
        Some(i) if i.range.is_some() => return Err(Error::Unsupported("Initialization dengan rentang byte".to_owned())),
        Some(i) => i.sourceURL.as_deref().map(|u| join(url, u)).transpose()?,
        None => None,
    };
    let mut segments = Vec::with_capacity(list.segment_urls.len().min(MAX_SEGMENTS));
    for entry in &list.segment_urls {
        if entry.mediaRange.is_some() {
            return Err(Error::Unsupported("segmen dengan rentang byte (mediaRange)".to_owned()));
        }
        let media = entry.media.as_deref().ok_or_else(|| invalid("SegmentURL tanpa media"))?;
        segments.push(join(url, media)?);
        if segments.len() > MAX_SEGMENTS {
            return Err(invalid("jumlah segmen tidak masuk akal"));
        }
    }
    Ok((init, segments))
}

/// Isi `$RepresentationID$`, `$Bandwidth$`, `$Number$`, `$Time$` (dengan format `%0Nd`) dan `$$`.
fn expand(template: &str, id: &str, bandwidth: u64, number: Option<u64>, time: Option<u64>) -> Result<String> {
    let mut out = String::with_capacity(template.len() + 16);
    for (i, part) in template.split('$').enumerate() {
        if i % 2 == 0 {
            out.push_str(part);
            continue;
        }
        if part.is_empty() {
            out.push('$'); // "$$"
            continue;
        }
        let (name, width) = match part.split_once('%') {
            None => (part, 0usize),
            Some((name, fmt)) => {
                let digits = fmt
                    .strip_prefix('0')
                    .and_then(|f| f.strip_suffix('d'))
                    .filter(|d| !d.is_empty() && d.len() <= 2 && d.bytes().all(|b| b.is_ascii_digit()))
                    .ok_or_else(|| invalid("format placeholder tidak didukung"))?;
                (name, digits.parse().unwrap_or(0))
            }
        };
        let value = match name {
            "RepresentationID" => id.to_owned(),
            "Bandwidth" => format!("{bandwidth:0width$}"),
            "Number" => format!("{:0width$}", number.ok_or_else(|| invalid("$Number$ tidak berlaku di sini"))?),
            "Time" => format!("{:0width$}", time.ok_or_else(|| invalid("$Time$ tidak berlaku di sini"))?),
            _ => return Err(invalid("placeholder template tidak dikenal")),
        };
        out.push_str(&value);
    }
    if !template.matches('$').count().is_multiple_of(2) {
        return Err(invalid("tanda $ pada template tidak berpasangan"));
    }
    Ok(out)
}

pub fn is_dash_url(url: &str) -> bool {
    Url::parse(url).is_ok_and(|u| u.path().to_ascii_lowercase().ends_with(".mpd"))
}

pub fn is_dash_content_type(content_type: &str) -> bool {
    content_type.split(';').next().is_some_and(|m| m.trim().eq_ignore_ascii_case("application/dash+xml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://cdn.example.com/video/manifest.mpd?token=abc").unwrap()
    }

    fn mpd(attrs: &str, body: &str) -> String {
        format!(r#"<?xml version="1.0"?><MPD xmlns="urn:mpeg:dash:schema:mpd:2011" {attrs}>{body}</MPD>"#)
    }

    fn two_track() -> String {
        mpd(
            r#"type="static" mediaPresentationDuration="PT10S" minBufferTime="PT2S""#,
            r#"<Period>
  <AdaptationSet contentType="video" mimeType="video/mp4" segmentAlignment="true">
    <SegmentTemplate timescale="1000" duration="4000" startNumber="1"
        initialization="v/$RepresentationID$/init.mp4" media="v/$RepresentationID$/seg-$Number%05d$.m4s"/>
    <Representation id="v360" bandwidth="500000" width="640" height="360" codecs="avc1.4d401e"/>
    <Representation id="v720" bandwidth="2500000" width="1280" height="720" codecs="avc1.4d401f"/>
    <Representation id="v1080" bandwidth="5000000" width="1920" height="1080" codecs="avc1.640028"/>
  </AdaptationSet>
  <AdaptationSet contentType="audio" mimeType="audio/mp4" lang="en">
    <SegmentTemplate timescale="48000" duration="192000" startNumber="1"
        initialization="a/init.mp4" media="a/seg-$Number$.m4s"/>
    <Representation id="a64" bandwidth="64000" codecs="mp4a.40.2"/>
    <Representation id="a128" bandwidth="128000" codecs="mp4a.40.2"/>
  </AdaptationSet>
</Period>"#,
        )
    }

    fn urls(track: &DashTrack) -> Vec<String> {
        track.segments.iter().map(|u| u.to_string()).collect()
    }

    #[test]
    fn number_template_yields_video_and_audio_tracks() {
        let plan = parse(&base(), two_track().as_bytes(), None).unwrap();
        assert_eq!(plan.tracks.len(), 2);
        assert_eq!(plan.duration, Some(10.0));

        let video = &plan.tracks[0];
        assert_eq!((video.kind, video.bandwidth, video.height), (TrackKind::Video, 5_000_000, Some(1080)));
        assert_eq!(video.init.as_ref().unwrap().as_str(), "https://cdn.example.com/video/v/v1080/init.mp4");
        // 10 dtk / 4 dtk = 3 segmen (yang terakhir pendek), nomor mulai dari 1 dengan lebar 5 digit.
        assert_eq!(
            urls(video),
            [
                "https://cdn.example.com/video/v/v1080/seg-00001.m4s",
                "https://cdn.example.com/video/v/v1080/seg-00002.m4s",
                "https://cdn.example.com/video/v/v1080/seg-00003.m4s",
            ]
        );

        let audio = &plan.tracks[1];
        assert_eq!((audio.kind, audio.bandwidth), (TrackKind::Audio, 128_000));
        // 192000 / 48000 = 4 dtk per segmen -> 3 segmen untuk 10 dtk.
        assert_eq!(audio.segments.len(), 3);
        assert_eq!(audio.segments[0].as_str(), "https://cdn.example.com/video/a/seg-1.m4s");
    }

    #[test]
    fn max_height_picks_best_video_within_limit() {
        let plan = parse(&base(), two_track().as_bytes(), Some(720)).unwrap();
        assert_eq!(plan.tracks[0].height, Some(720));
        assert!(plan.tracks[0].init.as_ref().unwrap().path().contains("v720"));
    }

    #[test]
    fn max_height_below_every_rendition_picks_the_lowest() {
        let plan = parse(&base(), two_track().as_bytes(), Some(100)).unwrap();
        assert_eq!(plan.tracks[0].height, Some(360));
    }

    #[test]
    fn timeline_with_repeats_and_time_substitution() {
        let xml = mpd(
            r#"type="static" mediaPresentationDuration="PT14S""#,
            r#"<Period><AdaptationSet mimeType="video/mp4">
  <SegmentTemplate timescale="90000" initialization="init.mp4" media="t$Time$.m4s">
    <SegmentTimeline><S t="0" d="360000" r="2"/><S d="180000"/></SegmentTimeline>
  </SegmentTemplate>
  <Representation id="v" bandwidth="1000" height="480"/>
</AdaptationSet></Period>"#,
        );
        let plan = parse(&base(), xml.as_bytes(), None).unwrap();
        // 3 segmen @ 4 dtk (r=2 berarti diulang 2 kali lagi), lalu satu @ 2 dtk mulai di 1_080_000.
        assert_eq!(
            urls(&plan.tracks[0]),
            [
                "https://cdn.example.com/video/t0.m4s",
                "https://cdn.example.com/video/t360000.m4s",
                "https://cdn.example.com/video/t720000.m4s",
                "https://cdn.example.com/video/t1080000.m4s",
            ]
        );
    }

    #[test]
    fn negative_repeat_runs_to_the_end_of_the_presentation() {
        let xml = mpd(
            r#"type="static" mediaPresentationDuration="PT10S""#,
            r#"<Period><AdaptationSet mimeType="video/mp4">
  <SegmentTemplate timescale="1000" media="$Number$.m4s" startNumber="0">
    <SegmentTimeline><S t="0" d="2000" r="-1"/></SegmentTimeline>
  </SegmentTemplate>
  <Representation id="v" bandwidth="1000"/>
</AdaptationSet></Period>"#,
        );
        let plan = parse(&base(), xml.as_bytes(), None).unwrap();
        assert_eq!(plan.tracks[0].segments.len(), 5);
        assert_eq!(plan.tracks[0].init, None);
        assert_eq!(plan.tracks[0].segments[4].as_str(), "https://cdn.example.com/video/4.m4s");
    }

    #[test]
    fn duration_template_without_any_total_duration_is_rejected() {
        let xml = mpd(
            r#"type="static""#,
            r#"<Period><AdaptationSet mimeType="video/mp4">
  <SegmentTemplate timescale="1000" duration="2000" media="$Number$.m4s"/>
  <Representation id="v" bandwidth="1000"/>
</AdaptationSet></Period>"#,
        );
        assert!(matches!(parse(&base(), xml.as_bytes(), None), Err(Error::InvalidResponse(_))));
    }

    #[test]
    fn period_duration_is_used_when_the_presentation_duration_is_missing() {
        let xml = mpd(
            r#"type="static""#,
            r#"<Period duration="PT6S"><AdaptationSet mimeType="video/mp4">
  <SegmentTemplate timescale="1000" duration="2000" media="$Number$.m4s"/>
  <Representation id="v" bandwidth="1000"/>
</AdaptationSet></Period>"#,
        );
        let plan = parse(&base(), xml.as_bytes(), None).unwrap();
        assert_eq!(plan.tracks[0].segments.len(), 3);
        assert_eq!(plan.duration, Some(6.0));
    }

    #[test]
    fn base_urls_chain_from_manifest_to_representation() {
        let xml = mpd(
            r#"type="static" mediaPresentationDuration="PT4S""#,
            r#"<BaseURL>https://origin.example.org/root/</BaseURL>
<Period><BaseURL>p1/</BaseURL><AdaptationSet mimeType="video/mp4"><BaseURL>as/</BaseURL>
  <Representation id="v" bandwidth="1000"><BaseURL>rep/</BaseURL>
    <SegmentTemplate timescale="1000" duration="4000" media="s$Number$.m4s" initialization="i.mp4"/>
  </Representation>
</AdaptationSet></Period>"#,
        );
        let plan = parse(&base(), xml.as_bytes(), None).unwrap();
        assert_eq!(plan.tracks[0].init.as_ref().unwrap().as_str(), "https://origin.example.org/root/p1/as/rep/i.mp4");
        assert_eq!(plan.tracks[0].segments[0].as_str(), "https://origin.example.org/root/p1/as/rep/s1.m4s");
    }

    #[test]
    fn segment_list_without_byte_ranges() {
        let xml = mpd(
            r#"type="static" mediaPresentationDuration="PT8S""#,
            r#"<Period><AdaptationSet mimeType="audio/mp4"><Representation id="a" bandwidth="64000">
  <SegmentList duration="4"><Initialization sourceURL="init.mp4"/>
    <SegmentURL media="a1.m4s"/><SegmentURL media="a2.m4s"/></SegmentList>
</Representation></AdaptationSet></Period>"#,
        );
        let plan = parse(&base(), xml.as_bytes(), None).unwrap();
        assert_eq!(plan.tracks[0].kind, TrackKind::Audio);
        assert_eq!(plan.tracks[0].init.as_ref().unwrap().as_str(), "https://cdn.example.com/video/init.mp4");
        assert_eq!(urls(&plan.tracks[0]), ["https://cdn.example.com/video/a1.m4s", "https://cdn.example.com/video/a2.m4s"]);
    }

    #[test]
    fn segment_list_with_media_range_is_unsupported() {
        let xml = mpd(
            r#"type="static" mediaPresentationDuration="PT8S""#,
            r#"<Period><AdaptationSet mimeType="audio/mp4"><Representation id="a" bandwidth="64000"><BaseURL>a.mp4</BaseURL>
  <SegmentList><SegmentURL mediaRange="0-999"/></SegmentList>
</Representation></AdaptationSet></Period>"#,
        );
        assert!(matches!(parse(&base(), xml.as_bytes(), None), Err(Error::Unsupported(_))));
    }

    #[test]
    fn single_file_representation_downloads_the_whole_file() {
        let xml = mpd(
            r#"type="static" mediaPresentationDuration="PT8S" profiles="urn:mpeg:dash:profile:isoff-on-demand:2011""#,
            r#"<Period><AdaptationSet mimeType="video/mp4"><Representation id="v" bandwidth="900000" height="360">
  <BaseURL>video-360.mp4</BaseURL><SegmentBase indexRange="800-1500"><Initialization range="0-799"/></SegmentBase>
</Representation></AdaptationSet></Period>"#,
        );
        let plan = parse(&base(), xml.as_bytes(), None).unwrap();
        assert_eq!(plan.tracks[0].init, None);
        assert_eq!(urls(&plan.tracks[0]), ["https://cdn.example.com/video/video-360.mp4"]);
    }

    #[test]
    fn representation_without_any_segment_information_is_invalid() {
        let xml = mpd(
            r#"type="static" mediaPresentationDuration="PT8S""#,
            r#"<Period><AdaptationSet mimeType="video/mp4"><Representation id="v" bandwidth="1"/></AdaptationSet></Period>"#,
        );
        assert!(matches!(parse(&base(), xml.as_bytes(), None), Err(Error::InvalidResponse(_))));
    }

    #[test]
    fn rejects_what_it_cannot_download_faithfully() {
        let live = two_track().replace(r#"type="static""#, r#"type="dynamic""#);
        let two_periods = two_track().replace("</Period>", "</Period><Period/>");
        let drm_audio = two_track().replace(
            r#"<Representation id="a64""#,
            r#"<ContentProtection schemeIdUri="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"/><Representation id="a64""#,
        );
        let drm_video = two_track().replacen(
            "<SegmentTemplate",
            r#"<ContentProtection schemeIdUri="urn:mpeg:dash:mp4protection:2011" value="cenc"/><SegmentTemplate"#,
            1,
        );
        let webm = two_track().replace("video/mp4", "video/webm");
        for (name, xml) in [("live", live), ("dua Period", two_periods), ("DRM audio", drm_audio), ("DRM video", drm_video), ("webm", webm)] {
            let result = parse(&base(), xml.as_bytes(), None);
            assert!(matches!(result, Err(Error::Unsupported(_))), "{name}: {result:?}");
        }
    }

    #[test]
    fn rejects_garbage_and_manifests_without_media() {
        assert!(matches!(parse(&base(), b"not xml", None), Err(Error::InvalidResponse(_))));
        let empty = mpd(r#"type="static" mediaPresentationDuration="PT1S""#, "<Period/>");
        assert!(matches!(parse(&base(), empty.as_bytes(), None), Err(Error::InvalidResponse(_))));
    }

    #[test]
    fn absurd_segment_counts_are_rejected() {
        let xml = mpd(
            r#"type="static" mediaPresentationDuration="PT100000H""#,
            r#"<Period><AdaptationSet mimeType="video/mp4">
  <SegmentTemplate timescale="1000" duration="1000" media="$Number$.m4s"/>
  <Representation id="v" bandwidth="1"/>
</AdaptationSet></Period>"#,
        );
        assert!(matches!(parse(&base(), xml.as_bytes(), None), Err(Error::InvalidResponse(_))));
    }

    #[test]
    fn recognises_manifest_urls_and_content_types() {
        assert!(is_dash_url("https://x.com/a/b.mpd"));
        assert!(is_dash_url("https://x.com/a/B.MPD?token=1#f"));
        assert!(!is_dash_url("https://x.com/a/b.mp4"));
        assert!(!is_dash_url("https://x.com/mpd/file.zip"));
        assert!(is_dash_content_type("application/dash+xml"));
        assert!(is_dash_content_type("Application/DASH+XML; charset=utf-8"));
        assert!(!is_dash_content_type("video/mp4"));
    }
}
