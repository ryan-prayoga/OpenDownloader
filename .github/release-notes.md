## Highlights

- The app now uses the current macOS design. Earlier builds were drawn in the older style on recent versions of macOS.
- The menu bar popover is simpler. You can drag links anywhere onto it.
- The sidebar and the details panel no longer make the window jump. The sidebar now stays open, and the details panel has a fixed width.
- Dialogs and Settings share the same buttons and spacing.
- Select several downloads with the new **Select** button, Command-click or Shift-click, then delete just those.
- A single click on a download now selects it without a delay.
- The download window shows its information in a clearer order, and several download windows open side by side when there is room.
- Fixed HLS and DASH downloads that failed on servers replying with HTTP 206.
- Extension: the download button stays above page ads, and clicking it no longer lets the page open an ad.
- Extension: finds videos that a server sends as a generic binary file.
- Extension: quality choices are locked while the list is loading.

## Install

Apple Silicon Macs with macOS 14 or later.

1. Open the `.dmg` and drag **OpenDownloader** to **Applications**.
2. The app is not notarized by Apple, so macOS blocks the first launch. Open it once, then go to **System Settings > Privacy & Security** and click **Open Anyway** (on macOS 14: right-click the app and choose **Open**).
3. For YouTube and similar sites: `brew install yt-dlp ffmpeg deno`.

**Browser extension:** unzip `OpenDownloader-extension-*.zip`, enable Developer mode on your browser's extensions page, choose **Load unpacked**, then in OpenDownloader open **Settings > Browser Integration > Set Up Browser Connection**.

**Updating:** replace the app in Applications. Replace the extension folder with the new zip's contents and click reload on the extensions page.

Verify downloads with `shasum -a 256 -c SHA256SUMS.txt`.
