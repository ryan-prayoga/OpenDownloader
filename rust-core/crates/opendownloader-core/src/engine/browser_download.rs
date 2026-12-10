//! Fallback halaman video setelah extractor gagal. Browser menemukan sumber, engine tetap
//! mengunduh dan menerbitkan berkas dengan jalur HTTP/HLS/DASH yang sama.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use super::hls_download::{parts_dir, HlsJob};
use super::{dest_key, probe, Engine, Job, Outcome, Progress, RequestHeaders};
use crate::error::{Error, Result};

#[derive(uniffi::Record)]
pub struct BrowserMedia {
    // URL media, atau URL player yang ditemukan dalam iframe saat sumber media tidak terlihat.
    pub url: String,
    pub user_agent: String,
}

#[uniffi::export(with_foreign)]
#[async_trait::async_trait]
pub trait BrowserMediaResolver: Send + Sync {
    async fn resolve(&self, page_url: String) -> Option<BrowserMedia>;
}

impl Engine {
    pub(super) async fn download_page(
        &self, job: HlsJob, progress: Arc<Progress>, cancel: CancellationToken, known: bool,
    ) -> Result<Option<Outcome>> {
        // yt-dlp tidak membatasi extractor generik ke heading yang ditunjuk fragmen HTML.
        if let Some(browser) = self.browser.as_ref().filter(|_| {
            !known && job.request.audio.is_none() && has_page_anchor(&job.request.url)
        }) {
            let media = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Ok(Some(Outcome::Stopped)),
                media = browser.resolve(job.request.url.clone()) => media,
            };
            let media = media.ok_or_else(|| Error::Unsupported("tidak ada video pada bagian halaman yang dituju".to_owned()))?;
            return self.download_browser_media(job, media, progress, cancel).await.map(Some);
        }
        let extraction = if known || self.can_fallback_to_ytdlp() {
            self.download_ytdlp(
                HlsJob::new(job.request.clone(), job.dest_key.clone(), job.headers.clone(), job.expected_sha256.clone()),
                parts_dir(&job.request.dest), Arc::clone(&progress), cancel.clone(),
            ).await
        } else {
            Err(Error::WebPage)
        };
        let error = match extraction {
            Ok(outcome) => return Ok(Some(outcome)),
            Err(error @ (Error::WebPage | Error::Extractor(_) | Error::Unsupported(_))) => error,
            Err(error) => return Err(error),
        };
        // Resolusi sumber video tidak dapat menggantikan pilihan unduhan audio.
        if let Some(browser) = self.browser.as_ref().filter(|_| job.request.audio.is_none()) {
            let media = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Ok(Some(Outcome::Stopped)),
                media = browser.resolve(job.request.url.clone()) => media,
            };
            if let Some(media) = media {
                progress.take_final_path();
                progress.set_total(None);
                progress.set_downloaded(0);
                progress.clear_segments();
                return self.download_browser_media(job, media, progress, cancel).await.map(Some);
            }
            if let Error::Extractor(message) = error {
                return Err(Error::Extractor(format!("{message}; browser tidak menemukan sumber video")));
            }
        }
        match error {
            Error::WebPage if !known => Ok(None),
            error => Err(error),
        }
    }

    async fn download_browser_media(
        &self, mut job: HlsJob, media: BrowserMedia, progress: Arc<Progress>, cancel: CancellationToken,
    ) -> Result<Outcome> {
        let source = url::Url::parse(&media.url).map_err(|_| Error::InvalidResponse("URL media tidak valid".to_owned()))?;
        if !matches!(source.scheme(), "http" | "https") {
            return Err(Error::InvalidResponse("skema URL media tidak didukung".to_owned()));
        }
        if let Some((provider, id)) = crate::ytdlp::embed_player_id(&source) {
            let work = parts_dir(&job.request.dest).join(format!("{provider}-{id}"));
            job.request.url = media.url;
            job.request.headers.clear();
            job.headers = RequestHeaders::default();
            return self.download_ytdlp(job, work, progress, cancel).await;
        }
        let HlsJob { mut request, expected_sha256, .. } = job;
        let source_title = has_page_anchor(&request.url)
            .then(|| std::path::Path::new(source.path()).file_stem()?.to_str().and_then(crate::ytdlp::sanitize_title))
            .flatten();
        // Header dan cookie halaman asal tidak boleh ikut ke host CDN yang ditemukan browser.
        let headers = RequestHeaders::new(&[("User-Agent".to_owned(), media.user_agent)])?;
        let info = tokio::select! {
            _ = cancel.cancelled() => return Ok(Outcome::Stopped),
            result = probe(&self.client, source.as_str(), &headers) => result?,
        };
        let content_type = info.content_type.as_deref().unwrap_or("");
        let hls = crate::hls::is_hls_url(source.as_str()) || crate::hls::is_hls_content_type(content_type);
        let dash = crate::dash::is_dash_url(source.as_str()) || crate::dash::is_dash_content_type(content_type);
        if info.is_web_page {
            return Err(Error::WebPage);
        }
        let extension = if hls || dash { "mp4" } else { media_extension(content_type, source.path())? };
        let original_dest = request.dest.clone();
        let work = parts_dir(&original_dest).join("browser");
        std::fs::create_dir_all(&work)?;
        request.url = media.url;
        request.dest = work.join("video").with_extension(extension);
        let staged = request.dest.clone();
        if staged.try_exists()? {
            std::fs::remove_file(&staged)?;
        }
        let key = dest_key(&staged)?;
        let outcome = if hls || dash {
            let job = HlsJob::new(request, key, headers, expected_sha256);
            if hls {
                self.download_hls(job, Arc::clone(&progress), cancel.clone()).await
            } else {
                self.download_dash(job, Arc::clone(&progress), cancel.clone()).await
            }
        } else {
            let job = Job { url: request.url, dest: request.dest, dest_key: key, headers, expected_sha256, info };
            self.download_file(&job, Arc::clone(&progress), cancel.clone()).await
        };
        let produced = progress.take_final_path().unwrap_or_else(|| staged.clone());
        if !matches!(outcome, Ok(Outcome::Completed { .. })) || cancel.is_cancelled() {
            let _ = self.discard(&staged);
            let _ = std::fs::remove_file(produced);
            let _ = std::fs::remove_dir(&work);
            return if cancel.is_cancelled() { Ok(Outcome::Stopped) } else { outcome };
        }
        // Tautkan berkas yang sudah lengkap secara atomik tanpa menimpa unduhan lain.
        let parent = original_dest.parent().unwrap_or_else(|| std::path::Path::new(""));
        let stem = source_title.as_deref()
            .or_else(|| original_dest.file_stem().and_then(|s| s.to_str()))
            .unwrap_or("video");
        let ext = produced.extension().and_then(|s| s.to_str()).unwrap_or(extension);
        let name = crate::ytdlp::unique_file_name(stem, ext, |name| parent.join(name).exists());
        let final_dest = parent.join(name);
        let published = std::fs::hard_link(&produced, &final_dest);
        let _ = std::fs::remove_dir_all(parts_dir(&original_dest));
        published?;
        progress.set_final_path(final_dest);
        outcome
    }
}

fn has_page_anchor(url: &str) -> bool {
    url::Url::parse(url).ok().is_some_and(|url| {
        url.fragment().is_some_and(|fragment| !fragment.is_empty() && !fragment.starts_with(":~:"))
    })
}

fn media_extension(content_type: &str, path: &str) -> Result<&'static str> {
    let mime = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if !mime.is_empty() && !mime.starts_with("video/") && !matches!(mime.as_str(), "application/octet-stream" | "binary/octet-stream") {
        return Err(Error::InvalidResponse("sumber browser tidak menyajikan video yang didukung".to_owned()));
    }
    let suffix = path.rsplit('/').next().and_then(|name| name.rsplit_once('.')).map(|(_, ext)| ext.to_ascii_lowercase());
    let extension = match mime.as_str() {
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "video/x-matroska" => "mkv",
        "video/ogg" => "ogv",
        _ => match suffix.as_deref() {
            Some("mp4" | "m4v") => "mp4",
            Some("webm") => "webm",
            Some("mov") => "mov",
            Some("mkv") => "mkv",
            Some("ogv") => "ogv",
            _ => return Err(Error::InvalidResponse("sumber browser tidak menyajikan video yang didukung".to_owned())),
        },
    };
    Ok(extension)
}
