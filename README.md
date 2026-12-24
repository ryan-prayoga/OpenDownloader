# OpenDownloader

A download manager for macOS: a Rust engine, a SwiftUI app, and an extension for Chromium browsers.

## Features

- Segmented, resumable downloads for ordinary files; HLS and DASH streams.
- YouTube and other video sites through [yt-dlp](https://github.com/yt-dlp/yt-dlp), with the real quality list per video and audio-only (M4A, MP3).
- Browser extension (Chrome, Brave, Edge, Chromium): takes over downloads and shows a download button on videos.
- New downloads are sorted into folders by type (Video, Audio, Compressed, Programs, Documents, Other); this can be turned off.
- Runs from the menu bar without a Dock icon; choose **Open Window** there to show the main window.
- A small window per download, a history of completed downloads, scheduling, search and sorting, and removal with confirmation (optionally moving files to the Trash).

## Requirements

- Apple Silicon Mac, macOS 14 or later.
- For video sites: `brew install yt-dlp ffmpeg deno`. These tools are not bundled; keep yt-dlp up to date, because video sites change often.

## Install

1. Download the `.dmg` from [Releases](https://github.com/ryan-prayoga/OpenDownloader/releases) and drag **OpenDownloader** to **Applications**.
2. The app is not notarized by Apple, so macOS blocks the first launch. Open it once, then go to **System Settings > Privacy & Security** and click **Open Anyway** (on macOS 14: right-click the app and choose **Open**).

### Browser extension

1. Download `OpenDownloader-extension-<version>.zip` from the same release and unzip it somewhere permanent.
2. Open your browser's extensions page (`chrome://extensions`, `brave://extensions`, `edge://extensions`), turn on **Developer mode**, choose **Load unpacked**, and select the unzipped folder.
3. In OpenDownloader, open **Settings > Browser Integration** and click **Set Up Browser Connection**.

## Updates

OpenDownloader asks GitHub for the latest release at most once a day and tells you when there is a newer one. It does not download or install anything by itself. You can turn the check off in **Settings > Updates**, or run it from the app menu with **Check for Updates…**.

To update, replace the app in Applications. For the extension, replace the folder's contents with the new zip and click reload on the extensions page.

## Privacy

- No analytics. Apart from your downloads (and the tools above fetching them), the app's only request of its own is the update check to `api.github.com`.
- To download things that need your login, the extension sends that site's cookies to the app on your Mac. For video sites they are written to a private temporary file for yt-dlp and removed when it finishes. Downloads from private (incognito) windows are captured only if you allow the extension in them. They send no cookies, so one that needs a sign-in can fail in the app, and they appear in the app's download history like any other.

## Limitations

- Unfinished downloads come back paused when you reopen the app. Browser sign-ins are not saved, so a download that needs one has to be started again from the browser.
- DRM-protected video is not supported.
- Not signed with an Apple Developer ID, and there is no Intel build.

Only download content you have the right to download.

## Build from source

You need a Swift 6.2 or newer toolchain with the macOS 26 SDK or newer (developed with Command Line Tools, Swift 6.4), and Rust 1.90 or later.

```bash
scripts/build-app.sh
```

```bash
open build/OpenDownloader.app
```

Tests:

```bash
cargo test --workspace --manifest-path rust-core/Cargo.toml
```

```bash
scripts/test-app.sh
```

```bash
node --test chrome-extension/test/*.test.mjs
```

`scripts/test-app.sh` needs the Rust core built first (`scripts/build-core.sh`).

## Releasing

1. Set `version` under `[workspace.package]` in `rust-core/Cargo.toml` (and bump `chrome-extension/manifest.json` if the extension changed).
2. Commit and push.
3. Tag it with the same version and push the tag:

```bash
git tag v0.1.0
```

```bash
git push origin v0.1.0
```

The **Release** workflow runs the tests, builds the disk image and the extension zip, and publishes a GitHub release. Installed apps then see the new version.

Notes for contributors are in [PLAN.md](PLAN.md) (in Indonesian), as are most code comments.

## License

[MIT](LICENSE). Rust dependencies keep their own licenses; [UniFFI](https://github.com/mozilla/uniffi-rs) is under MPL-2.0.
