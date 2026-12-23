## Highlights

- **YouTube downloads start sooner.** A download picked from the quality menu reuses the video details the menu already loaded, instead of reading them from YouTube a second time.
- **No more waiting for the quality list.** Best quality, M4A, and MP3 can be clicked right away while the other qualities load below them.
- **Clear progress for every stage.** The app shows when it is preparing a download and when it is converting to MP3, instead of "0 bytes" or a bar stuck at 100%.
- **Sizes that make sense.** MP3 downloads are labeled as source audio while they download, because the converted file has a different size. For video, the total includes both video and audio from the start when the site reports their sizes.
- **Chrome extension 0.10.5** has the new quality menu. Update it together with the app.

**Downgrading:** if you update from 0.1.7 or older, this version upgrades the download database (as 0.1.8 did). An older version of the app will refuse to open it.

## Install

Apple Silicon Macs with macOS 14 or later.

1. Open the `.dmg` and drag **OpenDownloader** to **Applications**.
2. The app is not notarized by Apple, so macOS blocks the first launch. Open it once, then go to **System Settings > Privacy & Security** and click **Open Anyway** (on macOS 14: right-click the app and choose **Open**).
3. For YouTube and similar sites: `brew install yt-dlp ffmpeg deno`.

**Browser extension:** unzip `OpenDownloader-extension-*.zip`, enable Developer mode on your browser's extensions page, choose **Load unpacked**, then in OpenDownloader open **Settings > Browser Integration > Set Up Browser Connection**.

**Updating:** replace the app in Applications. Replace the extension folder with the new zip's contents and click reload on the extensions page.

Verify downloads with `shasum -a 256 -c SHA256SUMS.txt`.
