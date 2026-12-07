## Highlights

- Gofile links now download directly, without opening a browser. OpenDownloader signs in to the share page in the background and hands the session to the download engine.
- You get a notification when a download fails.
- The menu bar popover can clear finished downloads. Each completed row has a remove button, and **Clear All** empties the list. This only hides them from the popover; the main window and your files are untouched.
- The main window toolbar switches to icon-only buttons when the window is narrow, instead of wrapping labels letter by letter.

## Install

Apple Silicon Macs with macOS 14 or later.

1. Open the `.dmg` and drag **OpenDownloader** to **Applications**.
2. The app is not notarized by Apple, so macOS blocks the first launch. Open it once, then go to **System Settings > Privacy & Security** and click **Open Anyway** (on macOS 14: right-click the app and choose **Open**).
3. For YouTube and similar sites: `brew install yt-dlp ffmpeg deno`.

**Browser extension:** unzip `OpenDownloader-extension-*.zip`, enable Developer mode on your browser's extensions page, choose **Load unpacked**, then in OpenDownloader open **Settings > Browser Integration > Set Up Browser Connection**.

**Updating:** replace the app in Applications. Replace the extension folder with the new zip's contents and click reload on the extensions page.

Verify downloads with `shasum -a 256 -c SHA256SUMS.txt`.
