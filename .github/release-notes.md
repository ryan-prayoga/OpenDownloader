## Highlights

- **Gofile links download on their own.** Paste a `store*.gofile.io/download/...` link and OpenDownloader opens the page in a hidden web view to get the session gofile requires, then downloads the file. Before, these links failed because the server answered with a web page.
- **No more HTTP 429 on gofile.** Gofile allows only a few simultaneous connections, so downloads from it now use at most 4 at a time, including downloads resumed from an older plan.
- Toolbar buttons fall back to icons when the window is too narrow, instead of wrapping their labels.

## Install

Apple Silicon Macs with macOS 14 or later.

1. Open the `.dmg` and drag **OpenDownloader** to **Applications**.
2. The app is not notarized by Apple, so macOS blocks the first launch. Open it once, then go to **System Settings > Privacy & Security** and click **Open Anyway** (on macOS 14: right-click the app and choose **Open**).
3. For YouTube and similar sites: `brew install yt-dlp ffmpeg deno`.

**Browser extension:** unzip `OpenDownloader-extension-*.zip`, enable Developer mode on your browser's extensions page, choose **Load unpacked**, then in OpenDownloader open **Settings > Browser Integration > Set Up Browser Connection**.

**Updating:** replace the app in Applications. Replace the extension folder with the new zip's contents and click reload on the extensions page.

Verify downloads with `shasum -a 256 -c SHA256SUMS.txt`.
