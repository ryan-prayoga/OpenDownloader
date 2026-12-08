## Highlights

- **Download button on videos opened in their own tab.** When a video file link (for example a `.mp4` link) is opened directly, the floating Download button now appears on the video. Before, the browser cancelled loading the button on these pages, so the video was only listed in the extension's popup.
- Only the browser extension changed, to version 0.10.2. Update it to get the fix; the app has no other changes since 0.1.8.

**Downgrading:** if you update from 0.1.7 or older, this version upgrades the download database (as 0.1.8 did). An older version of the app will refuse to open it.

## Install

Apple Silicon Macs with macOS 14 or later.

1. Open the `.dmg` and drag **OpenDownloader** to **Applications**.
2. The app is not notarized by Apple, so macOS blocks the first launch. Open it once, then go to **System Settings > Privacy & Security** and click **Open Anyway** (on macOS 14: right-click the app and choose **Open**).
3. For YouTube and similar sites: `brew install yt-dlp ffmpeg deno`.

**Browser extension:** unzip `OpenDownloader-extension-*.zip`, enable Developer mode on your browser's extensions page, choose **Load unpacked**, then in OpenDownloader open **Settings > Browser Integration > Set Up Browser Connection**.

**Updating:** replace the app in Applications. Replace the extension folder with the new zip's contents and click reload on the extensions page.

Verify downloads with `shasum -a 256 -c SHA256SUMS.txt`.
