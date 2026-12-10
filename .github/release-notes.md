## Highlights

- **Choose videos before downloading.** Paste a page URL into Add Download to see the videos OpenDownloader finds. Select one or more, use Select All or Clear Selection, and see the selection count on the Download button.
- **Find embedded videos without the browser extension.** OpenDownloader can fall back to yt-dlp and WebKit for JavaScript-rendered video, cross-site embeds, and AMP players. When a URL fragment points to a section, OpenDownloader can look for the video in that section.
- **Preview duration and size.** The video list shows available metadata before you select anything. The ≈ symbol marks an estimate. When Dailymotion's manifest is unavailable, the app can estimate size using the video's duration and an advertised quality profile.
- **Chrome extension 0.10.3** preserves the Referer Chrome sent for a media request, including requests made from an embedded player.

**Downgrading:** if you update from 0.1.7 or older, this version upgrades the download database (as 0.1.8 did). An older version of the app will refuse to open it.

## Install

Apple Silicon Macs with macOS 14 or later.

1. Open the `.dmg` and drag **OpenDownloader** to **Applications**.
2. The app is not notarized by Apple, so macOS blocks the first launch. Open it once, then go to **System Settings > Privacy & Security** and click **Open Anyway** (on macOS 14: right-click the app and choose **Open**).
3. For YouTube and similar sites: `brew install yt-dlp ffmpeg deno`.

**Browser extension:** unzip `OpenDownloader-extension-*.zip`, enable Developer mode on your browser's extensions page, choose **Load unpacked**, then in OpenDownloader open **Settings > Browser Integration > Set Up Browser Connection**.

**Updating:** replace the app in Applications. Replace the extension folder with the new zip's contents and click reload on the extensions page.

Verify downloads with `shasum -a 256 -c SHA256SUMS.txt`.
