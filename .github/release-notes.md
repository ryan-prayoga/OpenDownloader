## Highlights

- **Unfinished downloads come back.** Quit or restart, and they return to the list paused, ready to resume. If the app is force quit, a download may go back by about 1 MB per connection. Browser sign-ins are not saved, so a download that needs one may have to be started again from the browser.
- **Your Mac stays awake while downloading.** The display can still turn off, and closing the lid still puts the Mac to sleep.
- **Drag a finished file where you want it.** Drag its icon from the download window or the list to a folder in Finder. OpenDownloader keeps track of the new location when the folder is on the same disk.
- **New look.** The app uses Liquid Glass on macOS 26 and later, with search and sorting in the toolbar, smoother animations, and a redesigned download window that has a Copy Link button.
- **Fewer interruptions.** Quitting asks first only while something is downloading, and adding several links at once no longer opens a window for each one.
- **Lower CPU use** while downloads are running, most noticeably with a long history.
- **Chrome extension 0.10.4** explains why a download could not be sent to the app. Error messages from the app are now in English.

**Downgrading:** if you update from 0.1.7 or older, this version upgrades the download database (as 0.1.8 did). An older version of the app will refuse to open it.

## Install

Apple Silicon Macs with macOS 14 or later.

1. Open the `.dmg` and drag **OpenDownloader** to **Applications**.
2. The app is not notarized by Apple, so macOS blocks the first launch. Open it once, then go to **System Settings > Privacy & Security** and click **Open Anyway** (on macOS 14: right-click the app and choose **Open**).
3. For YouTube and similar sites: `brew install yt-dlp ffmpeg deno`.

**Browser extension:** unzip `OpenDownloader-extension-*.zip`, enable Developer mode on your browser's extensions page, choose **Load unpacked**, then in OpenDownloader open **Settings > Browser Integration > Set Up Browser Connection**.

**Updating:** replace the app in Applications. Replace the extension folder with the new zip's contents and click reload on the extensions page.

Verify downloads with `shasum -a 256 -c SHA256SUMS.txt`.
