## Highlights

- OpenDownloader now lives in the menu bar and has no Dock icon. To show the main window, click the menu bar icon and choose **Open Window**.
- When installed in Applications, it adds itself to Login Items once so it starts when you log in. You can turn this off in **System Settings > General > Login Items**.
- Completed downloads stay in the list after the app is restarted or updated. Downloads completed in earlier versions were not saved, so they do not appear.
- Completed downloads are shown as compact rows with full file names.
- New file icons show the type and format, such as MKV or PDF.
- Gradient backgrounds in the app and the disk image are now flat colors.

## Install

Apple Silicon Macs with macOS 14 or later.

1. Open the `.dmg` and drag **OpenDownloader** to **Applications**.
2. The app is not notarized by Apple, so macOS blocks the first launch. Open it once, then go to **System Settings > Privacy & Security** and click **Open Anyway** (on macOS 14: right-click the app and choose **Open**).
3. For YouTube and similar sites: `brew install yt-dlp ffmpeg deno`.

**Browser extension:** unzip `OpenDownloader-extension-*.zip`, enable Developer mode on your browser's extensions page, choose **Load unpacked**, then in OpenDownloader open **Settings > Browser Integration > Set Up Browser Connection**.

**Updating:** replace the app in Applications. Replace the extension folder with the new zip's contents and click reload on the extensions page.

Verify downloads with `shasum -a 256 -c SHA256SUMS.txt`.
