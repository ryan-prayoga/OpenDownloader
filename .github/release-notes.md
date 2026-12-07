## Highlights

- **Connection limits are learned per host.** Some hosts refuse too many simultaneous connections with HTTP 429. OpenDownloader now starts with 4 connections and adds one every few seconds until the host pushes back, then settles on the exact limit (gofile allows 5). Hosts without a limit still get the full number of connections.
- Learned limits are remembered for 24 hours, including across app restarts, and a server's `Retry-After` is honoured. A 429 no longer uses up a segment's retries.
- This replaces the fixed 4-connection cap for gofile from 0.1.7.

**Downgrading:** this version upgrades the download database. An older version of the app will refuse to open it.

## Install

Apple Silicon Macs with macOS 14 or later.

1. Open the `.dmg` and drag **OpenDownloader** to **Applications**.
2. The app is not notarized by Apple, so macOS blocks the first launch. Open it once, then go to **System Settings > Privacy & Security** and click **Open Anyway** (on macOS 14: right-click the app and choose **Open**).
3. For YouTube and similar sites: `brew install yt-dlp ffmpeg deno`.

**Browser extension:** unzip `OpenDownloader-extension-*.zip`, enable Developer mode on your browser's extensions page, choose **Load unpacked**, then in OpenDownloader open **Settings > Browser Integration > Set Up Browser Connection**.

**Updating:** replace the app in Applications. Replace the extension folder with the new zip's contents and click reload on the extensions page.

Verify downloads with `shasum -a 256 -c SHA256SUMS.txt`.
