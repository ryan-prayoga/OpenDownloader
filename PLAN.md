# OpenDownloader — Architecture & Engineering Plan

> **Open-Source, High-Performance Native macOS Download Manager**  
> *Crafted exclusively for macOS with modern 2026 Liquid Glass aesthetics. Zero web-wrappers, zero Electron.*

---

## 1. Executive Summary & Vision

**OpenDownloader** adalah aplikasi download manager modern native macOS yang dirancang dari nol untuk menggantikan downloader legacy (seperti Neat Download Manager, Folx, atau JDownloader) dengan keunggulan:

1. **Pure Native macOS Experience:** Menolak arsitektur web-wrapper (Electron) dan sepenuhnya mengadopsi kontrol sistem asli macOS, integrasi Menu Bar Extra, Dock badges, dan System Notifications.
2. **Desain Liquid Glass 2026:** Antarmuka transparan berbasis optik kaca fotorealistik (*refraction*, *ambient blur*, floating capsule toolbar, dan dynamic spring animations) yang menyatu sempurna dengan estetika macOS modern tanpa mengorbankan keterbacaan (*contrast ratio* \(\ge 4.5:1\)).
3. **High-Throughput Segmented Engine (Rust Core):** Mesin unduhan multi-koneksi paralel berbasis Rust (Tokio + Reqwest) dengan fitur *pre-allocation* disk storage (`F_PREALLOCATE`), *dynamic chunk splitting*, dan *rolling bandwidth throttling*.
4. **Fokus Ekstensi: Google Chrome Extension (Manifest V3):** Prioritas integrasi browser difokuskan secara mendalam pada **Google Chrome** (dan browser berbasis Chromium seperti Brave, Edge, dan Arc) melalui protokol **Native Messaging Host** berkecepatan tinggi tanpa dependensi runtime pihak ketiga. *(Dukungan Safari dan Firefox dialokasikan sebagai milestone lanjutan).*

---

## 2. Platform & Design System: Apple Liquid Glass Era

Mengacu pada prinsip desain native Apple 2026, OpenDownloader menolak mentalitas web-wrapper dan sepenuhnya mengadopsi bahasa visual Apple:

```
┌────────────────────────────────────────────────────────────────────────┐
│  OpenDownloader Window                                                 │
│  ┌──────────────────┬───────────────────────────────────────────────┐  │
│  │ Translucent Glass│ Floating Capsule Glass Toolbar                │  │
│  │ Sidebar          │ [ + URL ] [ ⏸ Pause All ] [ ⚙ Settings ]     │  │
│  │                  ├───────────────────────────────────────────────┤  │
│  │ ▾ Categories     │ Active Downloads List (Glass Cards)           │  │
│  │   • All          │ ┌───────────────────────────────────────────┐ │  │
│  │   • Video        │ │ macOS-15.3-Installer.dmg (Segmented 16x)  │ │  │
│  │   • Audio        │ │ [████████████████░░░░░░] 74% • 38.4 MB/s  │ │  │
│  │   • Compressed   │ │ 3.4 GB of 4.6 GB • 00:00:32 remaining     │ │  │
│  │   • Documents    │ └───────────────────────────────────────────┘ │  │
│  │                  │ ┌───────────────────────────────────────────┐ │  │
│  │ ▾ Status         │ │ 4K_Cinematic_Video.mp4 (HLS Stream)       │ │  │
│  │   • Downloading  │ │ [██████████████████████] Complete         │ │  │
│  │   • Completed    │ └───────────────────────────────────────────┘ │  │
│  │   • Paused       │                                               │  │
│  └──────────────────┴───────────────────────────────────────────────┘  │
└────────────────────────────────────────────────────────────────────────┘
```

### 2.1. Material Visual & Refraksi
- **Window Base:** `NSVisualEffectView` dengan material `.behindWindow` / `.underWindow` yang menyatu dengan wallpaper pengguna, dipadukan dengan SwiftUI `.background(.ultraThinMaterial)`.
- **Floating Glass Ornaments:** Tombol aksi utama (Add URL, Pause, Resume, Clear) berada di dalam floating capsule berbahan glass dengan stroke halus `Color.white.opacity(0.18)` dan drop shadow ambient.
- **Adaptive Luminance Guard:** Teks utama selalu menggunakan semantic tokens (`Color.primary`, `Color.secondary`) dengan rasio kontras terjamin minimal **4.5:1 (WCAG AA)** terhadap elemen latar belakang yang bergerak atau tembus pandang.
- **Spatial Rhythm:** Menggunakan grid 8pt (sub-grid 4pt untuk icon dan label kompak). Tombol dan target interaktif minimal 44 × 44 pt atau 32 × 32 pt untuk toolbar items.
- **Fluid Spring Physics:** Transisi status, pergerakan progress bar, dan expand/collapse card menggunakan pegas native:
  ```swift
  .animation(.spring(response: 0.35, dampingFraction: 0.82), value: downloadState)
  ```

### 2.2. Komponen Antarmuka Sistem
1. **Unified NavigationSplitView:**
   - Sidebar navigasi (All, Downloading, Completed, Paused, Deleted, Categories).
   - Content area menampilkan daftar download card dengan efek hover lift dan detail segmen unduhan.
   - Inspector pane (kanan, opsional) untuk melihat chunk connections, HTTP response headers, socket logs, dan grafik kecepatan realtime.
2. **Menu Bar Extra (`MenuBarExtra`):**
   - Mini glass popover di menu bar macOS yang menampilkan kecepatan unduh realtime, jumlah unduhan aktif, dan drop target untuk drag-and-drop link URL.
3. **Dock & System Notifications:**
   - Badge unduhan aktif di Dock icon.
   - Dock progress bar native (`NSApp.dockTile`).
   - Rich interactive notification saat unduhan selesai ("Buka File", "Tampilkan di Finder").

---

## 3. Pilihan Arsitektur: Hybrid Rust Core + SwiftUI Liquid Glass

Pola ini merupakan arsitektur industri terbukti yang menggabungkan performa mesin jaringan kelas atas dan tampilan native macOS murni:

```
┌────────────────────────────────────────────────────────┐
│             SwiftUI / AppKit Frontend                  │
│       • Liquid Glass Visuals (.ultraThinMaterial)      │
│       • Window & Toolbar Controls                      │
│       • MenuBarExtra & Dock Tile Progress              │
│       • IPC Client / Event Listeners                   │
└───────────────────────────▲────────────────────────────┘
                            │ UniFFI (Zero-overhead C ABI)
┌───────────────────────────▼────────────────────────────┐
│         Rust Core Crate (opendownloader-core)          │
│       • Tokio Async Runtime (Multi-Threaded)           │
│       • Reqwest / Hyper HTTP/2 & HTTP/3 Range Fetcher  │
│       • Pre-Allocation (nix / libc fcntl F_PREALLOCATE)│
│       • Token Bucket Bandwidth Limiter (governor)      │
│       • SQLite Engine (rusqlite / redb)                │
│       • m3u8 / DASH Stream Parser (m3u8-rs, dash-mpd)  │
└───────────────────────────▲────────────────────────────┘
                            │ UNIX Domain Socket (~/Library/Application Support/OpenDownloader/ipc.sock)
┌───────────────────────────▼────────────────────────────┐
│      opendownloader-host (Stand-alone Rust Binary)     │
│       • 1.2 MB single binary (LTO optimized)           │
│       • Chrome Native Messaging Host                   │
│       • stdin/stdout length-prefixed JSON protocol     │
└───────────────────────────▲────────────────────────────┘
                            │ Native Messaging (Standard Input/Output)
┌───────────────────────────▼────────────────────────────┐
│       Google Chrome Extension (Manifest V3)            │
│       • Service Worker (background.js)                 │
│       • Context Menu & Auto-Interception               │
│       • Media Sniffer (content.js)                     │
│       • Glass-themed Quick Popup                       │
└────────────────────────────────────────────────────────┘
```

---

## 4. Arsitektur Core Downloader Engine (Rust)

```
┌───────────────────────────────────────────────────────────────────────────┐
│                    opendownloader-core (Rust Engine)                      │
│                                                                           │
│  ┌───────────────────────┐                     ┌───────────────────────┐  │
│  │  Link/Mime Resolver   ├────────────────────►│    Task Scheduler     │  │
│  │ (Reqwest HEAD/Probe)  │                     │   (Priority Queue)    │  │
│  └───────────────────────┘                     └───────────┬───────────┘  │
│                                                            │              │
│                                                            ▼              │
│                                                ┌───────────────────────┐  │
│                                                │ MultiSegmentEngine    │  │
│                                                │ (Tokio Task JoinSet)  │  │
│                                                └───────────┬───────────┘  │
│                                                            │              │
│            ┌───────────────────────┬───────────────────────┼──────────┐   │
│            ▼                       ▼                       ▼          ▼   │
│     [Chunk Task 1]          [Chunk Task 2]          [Chunk Task 3]   ...  │
│     Range: 0-100MB          Range: 100-200MB        Range: 200-300MB      │
│            │                       │                       │          │   │
│            └───────────────────────┼───────────────────────┘          │   │
│                                    ▼                                      │
│                      ┌───────────────────────────┐                        │
│                      │   PreAllocationManager    │                        │
│                      │ (fcntl F_PREALLOCATE I/O) │                        │
│                      └─────────────┬─────────────┘                        │
│                                    ▼                                      │
│                      ┌───────────────────────────┐                        │
│                      │    Local Disk Storage     │                        │
│                      └───────────────────────────┘                        │
└───────────────────────────────────────────────────────────────────────────┘
```

### 4.1. Spesifikasi Mesin Unduhan
- **Multi-Segment HTTP Range Concurrency:**
  - Melakukan probe HTTP `HEAD` / `GET (Range: bytes=0-0)` untuk memastikan dukungan server (`Accept-Ranges: bytes`).
  - Memecah payload menjadi 2 hingga 32 segmen independen yang diunduh bersamaan melalui HTTP/2 dan HTTP/3 (QUIC) menggunakan `reqwest` dan `tokio`.
  - Menulis chunk secara langsung ke offset file yang sesuai tanpa perlu langkah penggabungan (stitching) sekunder.
- **Zero-Fragmentation Pre-Allocation:**
  - Menggunakan native macOS syscall `fcntl(fd, F_PREALLOCATE, ...)` via crate `nix` untuk memesan ruang disk fisik sebelum mengunduh.
  - Menghindari fragmentasi disk APFS pada unduhan berukuran besar (10GB+).
- **Dynamic Bandwidth Shaper (Token Bucket):**
  - Pembatasan kecepatan unduhan (global dan per-task) yang presisi menggunakan crate `governor`.
- **Stream & HLS Sniffer (Video/Audio Downloader):**
  - Parsing playlist HLS (`.m3u8`) menggunakan `m3u8-rs`, dan DASH (`.mpd`) menggunakan `dash-mpd-core` (crate parser terpisah). Lihat bagian 9.5.
  - Unduhan paralel fragmen `.ts` / `.m4s` dan penggabungan stream ke file `.mp4`.
- **Resume & Fault-Tolerance:**
  - Setiap segmen mencatat offset unduhan terakhir ke database lokal SQLite. Jika koneksi terputus, unduhan dilanjutkan dari byte persis sebelumnya.

---

## 5. Arsitektur Google Chrome Extension (Manifest V3)

Fokus utama integrasi browser adalah **Google Chrome** (dan kompatibel dengan Chromium seperti Brave, Edge, dan Arc).

```
┌──────────────────────────────────────────────────────────────┐
│                  Google Chrome Browser                       │
│                                                              │
│  ┌────────────────────────┐      ┌────────────────────────┐  │
│  │ Content Script         │      │ Background Service     │  │
│  │ (content.js)           │      │ Worker (background.js) │  │
│  │ • DOM Media Scanner    │◄────►│ • Download Interceptor │  │
│  │ • Video Sniffer Badge  │      │ • Context Menu Handler │  │
│  └────────────────────────┘      └───────────┬────────────┘  │
└──────────────────────────────────────────────┼───────────────┘
                                               │ chrome.runtime.sendNativeMessage
                                               ▼
┌──────────────────────────────────────────────────────────────┐
│            Native Messaging Host (opendownloader-host)       │
│            Path: ~/Library/Application Support/Google/       │
│                  Chrome/NativeMessagingHosts/                │
│                  com.opendownloader.chrome_host.json         │
└──────────────────────────────┬───────────────────────────────┘
                               │ UNIX Domain Socket (~/Library/Application Support/OpenDownloader/ipc.sock)
                               ▼
┌──────────────────────────────────────────────────────────────┐
│            OpenDownloader Main macOS Application             │
└──────────────────────────────────────────────────────────────┘
```

### 5.1. File `manifest.json` Chrome Extension (Manifest V3)
```json
{
  "manifest_version": 3,
  "name": "OpenDownloader Integration",
  "version": "1.0.0",
  "description": "Tangkap unduhan dan video web langsung ke OpenDownloader macOS.",
  "permissions": [
    "downloads",
    "contextMenus",
    "nativeMessaging",
    "storage",
    "webRequest"
  ],
  "host_permissions": [
    "<all_urls>"
  ],
  "background": {
    "service_worker": "background.js",
    "type": "module"
  },
  "action": {
    "default_popup": "popup/popup.html",
    "default_icon": {
      "16": "icons/icon16.png",
      "48": "icons/icon48.png",
      "128": "icons/icon128.png"
    }
  },
  "content_scripts": [
    {
      "matches": ["<all_urls>"],
      "js": ["content.js"],
      "run_at": "document_idle"
    }
  ],
  "icons": {
    "16": "icons/icon16.png",
    "48": "icons/icon48.png",
    "128": "icons/icon128.png"
  }
}
```

### 5.2. Registrasi Native Messaging Host di macOS
Chrome membaca konfigurasi host native dari folder aplikasi pengguna di macOS:
* **Lokasi File JSON Manifest Host:**
  `~/Library/Application Support/Google/Chrome/NativeMessagingHosts/com.opendownloader.chrome_host.json`
* **Isi Manifest Host:**
  ```json
  {
    "name": "com.opendownloader.chrome_host",
    "description": "OpenDownloader Chrome Native Messaging Host",
    "path": "/Applications/OpenDownloader.app/Contents/MacOS/opendownloader-host",
    "type": "stdio",
    "allowed_origins": [
      "chrome-extension://<EXTENSION_ID>/"
    ]
  }
  ```

### 5.3. Protokol Komunikasi (Chrome <-> Host)
Chrome Native Messaging menggunakan standar `stdio` biner:
* Setiap paket pesan diawali dengan **4-byte unsigned integer (little-endian)** yang menyatakan panjang data payload JSON dalam bytes.
* Payload pesan berformat JSON:
  ```json
  {
    "action": "ADD_DOWNLOAD",
    "payload": {
      "url": "https://example.com/archive.zip",
      "filename": "archive.zip",
      "referrer": "https://example.com/downloads",
      "cookies": "session=...",
      "userAgent": "Mozilla/5.0..."
    }
  }
  ```

### 5.4. Strategi Auto-Interception di Chrome
1. **Intersepsi Klik Unduhan File:**
   - Menggunakan event listener `chrome.downloads.onDeterminingFilename`:
   - Mengecek ekstensi file target (misal: `.zip`, `.dmg`, `.pkg`, `.iso`, `.tar.gz`, `.mp4`, `.7z`, dll.).
   - Jika cocok, ekstensi membatalkan unduhan bawaan Chrome (`chrome.downloads.cancel`), lalu mengirimkan URL, cookies, dan headers ke OpenDownloader via Native Host.
2. **Context Menu:**
   - Menambahkan opsi klik kanan:
     - *"Download with OpenDownloader"* (pada tautan biasa).
     - *"Download Video with OpenDownloader"* (pada elemen video/audio).
3. **Media Sniffer (Video/Audio Web):**
   - `content.js` memindai tag `<video>` dan `<audio>` di halaman aktif serta mendengarkan request stream `.m3u8` (HLS) / `.mpd` (DASH).
   - Menampilkan badge jumlah media yang terdeteksi di icon ekstensi dan daftar resolusi di menu popup ekstensi.

---

## 6. Struktur Repositori & Modul Proyek

```
OpenDownloader/
├── PLAN.md                               # Dokumen rencana ini
├── README.md                             # Dokumentasi proyek & panduan kontribusi
├── OpenDownloader.xcodeproj              # Xcode Main Project (SwiftUI macOS App)
│
├── rust-core/                            # Cargo Workspace untuk Engine Rust
│   ├── Cargo.toml
│   ├── crates/
│   │   ├── opendownloader-core/          # Core Engine Library
│   │   │   ├── Cargo.toml
│   │   │   ├── src/
│   │   │   │   ├── lib.rs                # UniFFI interface & exports
│   │   │   │   ├── engine.rs             # Tokio Multi-segment Range fetcher
│   │   │   │   ├── preallocate.rs        # fcntl F_PREALLOCATE I/O
│   │   │   │   ├── limiter.rs            # Governor token-bucket rate limiter
│   │   │   │   ├── hls.rs                # m3u8 playlist & stream parser
│   │   │   │   └── storage.rs            # SQLite / Redb persistence
│   │   │   └── uniffi.toml
│   │   │
│   │   └── opendownloader-host/          # Chrome Native Messaging Binary
│   │       ├── Cargo.toml
│   │       └── src/main.rs               # Stand-alone CLI (stdin/stdout JSON RPC)
│
├── App/                                  # Main macOS Application Target (SwiftUI)
│   ├── Sources/
│   │   ├── OpenDownloaderApp.swift       # App Entrypoint & WindowGroup
│   │   ├── AppDelegate.swift             # AppKit lifecycle, Dock, MenuBarExtra, IPC Server
│   │   ├── Bridge/                       # UniFFI generated bindings (Rust -> Swift)
│   │   └── ViewModels/                   # DownloadManager & Queue state
│   └── Resources/
│       ├── Assets.xcassets               # AppIcon, Glass Shaders, System Symbols
│       └── Info.plist
│
├── GlassUI/                              # Liquid Glass Design System (SwiftUI)
│   ├── Materials/                        # UltraThin, Frosted Glass & Refraction
│   ├── Components/
│   │   ├── GlassToolbar.swift            # Floating capsule toolbar
│   │   ├── DownloadCardView.swift        # Card item unduhan interaktif
│   │   ├── SegmentGraphView.swift        # Visualisasi segmen chunk realtime
│   │   └── SpeedGaugeView.swift          # Indikator kecepatan animasi
│   └── Views/
│       ├── MainSplitView.swift           # Layout utama 3-kolom / 2-kolom
│       ├── MenuBarPopoverView.swift      # Glass menu bar popup
│       └── SettingsView.swift            # Tab pengaturan native
│
└── chrome-extension/                     # Google Chrome Extension (Manifest V3)
    ├── manifest.json
    ├── background.js                     # Service worker (Download interception & IPC)
    ├── content.js                        # DOM scanner & Media sniffer
    ├── popup/                            # Extension Popup (Liquid Glass Dark Mode)
    │   ├── popup.html
    │   ├── popup.css
    │   └── popup.js
    └── icons/                            # 16, 48, 128 px icons
```

---

## 7. Roadmap Pengembangan Bertahap (Fokus Chrome)

```mermaid
flowchart TD
    M1["Milestone 1: Rust Core Engine & UniFFI Bridge"] --> M2["Milestone 2: Liquid Glass UI & Window Shell"]
    M2 --> M3["Milestone 3: Chrome Extension & Native Host"]
    M3 --> M4["Milestone 4: Media Sniffing & Advanced Features"]
    M4 --> M5["Milestone 5: Hardening, Performance & Release"]
```

### Milestone 1: Rust Core Engine & UniFFI Bridge (Minggu 1–2)
- [x] Inisialisasi crate `opendownloader-core` dengan Tokio, Reqwest, dan libc (POSIX). *(`fcntl` dipanggil lewat `libc` langsung, `nix` tidak dipakai.)*
- [x] Implementasi segmented range download (`bytes=start-end`) dengan pre-allocation disk APFS.
- [x] Setup UniFFI untuk generate Swift bindings dan compile `libopendownloader_core.a`. *(Baru arsitektur arm64; universal butuh `rustup target add x86_64-apple-darwin`, belum diuji.)*
- [x] Unit test throughput, resume byte offset, dan checksum verification (SHA-256). *(Throughput berupa benchmark skala di loopback dengan server yang membatasi laju per koneksi, bukan pengukuran jaringan nyata.)*

**Catatan implementasi Milestone 1** (diverifikasi 25 Nov 2026 di macOS arm64, rustc 1.90):
- Modul di `rust-core/crates/opendownloader-core/src`: `plan` (pembagian segmen), `probe` (Range/ukuran/validator), `preallocate`, `storage` (SQLite, `rusqlite` bundled), `engine`, `manager` (add/pause/resume/cancel/snapshot), `speed`, `checksum`, `http`, `ffi` (UniFFI).
- Data ditulis ke `<tujuan>.odpart`, di-fsync, diverifikasi SHA-256 kalau diminta, lalu di-rename ke tujuan. Tujuan yang sudah ada ditolak.
- Resume hanya jika server memberi ETag kuat atau Last-Modified yang sama persis, ukuran sama, dan berkas parsial masih utuh. Tanpa validator unduhan diulang dari nol agar tidak menghasilkan berkas campuran. Checkpoint disimpan tiap 1 detik setelah `fsync` (`sync_data`, bukan `F_FULLFSYNC`).
- Server tanpa dukungan Range diunduh sebagai satu aliran polos dan tidak bisa di-resume; jeda pada kasus ini membuang data parsial.
- TLS: `reqwest` dengan `rustls` dan `rustls-platform-verifier` (trust store sistem macOS). HTTP/3 tidak diaktifkan (masih eksperimental di reqwest).
- Belum ada di Milestone 1 (sesuai checklist): dynamic chunk splitting, bandwidth limiter (`governor`), HLS/DASH, callback event ke Swift (UI membaca lewat `snapshot()` polling).
- Perintah: `cd rust-core && cargo test --workspace` (148 tes), `scripts/build-core.sh` (`.a` + binding Swift + typecheck), `scripts/smoke-swift-bridge.sh` (program Swift yang di-link ke `.a` dan mengunduh dari server Range lokal), benchmark skala: `cargo test -p opendownloader-core --test throughput -- --ignored --nocapture`.
- Binding Swift (`build/core/swift/opendownloader_core.swift`) bisa berdiri sebagai modul sendiri (semua tipe API-nya `public`, termasuk `EngineError`). Link `libopendownloader_core.a` memerlukan framework `Security`, `CoreFoundation`, dan `SystemConfiguration`.

### Milestone 2: Liquid Glass UI & Window Shell (Minggu 3–4)
- [x] Setup `NavigationSplitView` di SwiftUI dengan sidebar material dan window titlebar transparan (`titleBarAppearsTransparent`). *(Terlihat langsung di app: sidebar dengan badge, detail, inspector kanan.)*
- [x] Pembuatan komponen Liquid Glass: Floating Capsule Toolbar, Glass Download Card, dan Progress Segments Bar. *(Plus `SpeedGaugeView` dan `SegmentGraphView`. Dipakai `glassEffect` di macOS 26+, fallback `ultraThinMaterial` untuk macOS 14-25; fallback hanya diuji compile, bukan tampilan.)*
- [~] Implementasi `MenuBarExtra` dengan mini-dashboard kecepatan dan drag-and-drop link zone. *(Popover terbuka dan tampil benar: kecepatan, zona drop, Open Window, Quit. Drag-and-drop sungguhan belum diuji; parser dan `addLinks` dites unit.)*
- [~] Integrasi Dock progress dan User Notifications saat tugas selesai. *(Kode ada dan logika angka Dock dites unit. Tampilan Dock tile dan pengiriman notifikasi belum terverifikasi; notifikasi butuh izin dari pengguna dan bundel `.app`.)*

**Catatan implementasi Milestone 2** (diverifikasi 25 Nov 2026, macOS 27.2, Command Line Tools tanpa Xcode):
- Struktur: `App/` adalah Swift Package (bukan `.xcodeproj`, karena Xcode tidak ada di mesin pengembangan). Target: `opendownloader_coreFFI` (header C), `CoreBridge` (binding UniFFI, link ke `libopendownloader_core.a`), `GlassUI` (SwiftUI murni, tanpa dependensi engine), `OpenDownloader` (app). `.app` dirakit oleh `scripts/build-app.sh` (Info.plist, ikon dari `scripts/make-icon.swift`, tanda tangan ad-hoc).
- Alur terverifikasi di app berjalan: menu File > Add Download, parser menolak `javascript:` dan menerima tautan http, penamaan bentrok (`file (1).bin`), 8 koneksi paralel tampil per segmen, jeda (`.odpart` 16 MiB + checkpoint di SQLite), lanjut, selesai, SHA-256 hasil identik dengan server, record resume terhapus. Settings tersimpan ke `UserDefaults`.
- Core diubah untuk UI: snapshot membawa progres per segmen dari byte yang *diterima* (bukan yang sudah ditulis, agar tidak melompat tiap 1 MiB).
- Batasan toolchain Command Line Tools: `@State` di SDK macOS 27 adalah makro yang butuh plugin `SwiftUIMacros` (hanya ada di Xcode), jadi kode memakai `@StateObject` dan `@Observable`; `@Entry`, `@Animatable`, dan `#Preview` dihindari. Plugin makro Swift Testing kadang tidak termuat (sekitar separuh build); `scripts/test-app.sh` mengulang hanya untuk kegagalan itu.
- Objek Rust dibangun dengan `MACOSX_DEPLOYMENT_TARGET=14.0` (selaras dengan `platforms: [.macOS(.v14)]`); `strip` dimatikan untuk proc-macro (`build-override`) karena dylib yang di-strip gagal dimuat.
- Beda dari mockup: sidebar tidak punya "Deleted" (unduhan yang dibatalkan langsung disembunyikan) dan menambah kategori "Programs" (dmg, pkg, iso). Daftar unduhan tidak dipersist antar peluncuran; data parsial tetap bisa dilanjutkan dengan menambahkan URL yang sama ke tujuan yang sama. Inspector menampilkan koneksi, kecepatan, dan detail berkas; header HTTP dan log socket belum ada.
- Tes: `cargo test --workspace` (152, 1 benchmark diabaikan), `scripts/test-app.sh` (42 tes app + 27 tes GlassUI). Menjalankan: `scripts/build-app.sh` lalu `open build/OpenDownloader.app`.

### Milestone 3: Chrome Extension (Manifest V3) & Native Host (Minggu 5–6)
- [x] Implementasi `opendownloader-host` di Rust (LTO optimized binary pembaca protokol `stdin`/`stdout`). *(Kini meneruskan ke app lewat soket UNIX dan membuka app otomatis kalau belum berjalan; biner sekitar 500 KB.)*
- [x] Pembuatan script auto-installer manifest JSON host ke `~/Library/Application Support/Google/Chrome/NativeMessagingHosts/`. *(`scripts/install-native-host.sh`; host dibundel di `OpenDownloader.app/Contents/MacOS`.)*
- [x] Pengembangan `chrome-extension/`: `background.js` (intersepsi `chrome.downloads`), context menu klik kanan, dan komunikasi ke host. *(Plus popup status; logika keputusan dites dengan `node --test`. Intersepsi unduhan terbukti di Chrome sungguhan; menu klik kanan belum diuji.)*
- [~] Uji coba integrasi langsung di Google Chrome (dan browser Chromium lain seperti Brave/Edge/Arc). *(Chrome: klik tautan `.zip` dialihkan ke app, app terbuka sendiri, SHA-256 hasil identik, Chrome tidak menyimpan salinan. Brave, Edge, dan Arc belum diuji.)*

**Catatan implementasi Milestone 3** (diverifikasi 25 Nov 2026):
- Rantai: Chrome -> `chrome.runtime.sendNativeMessage` -> `opendownloader-host` -> soket UNIX `~/Library/Application Support/OpenDownloader/ipc.sock` -> server IPC di core Rust -> callback ke Swift (`HostIpcHandler`) -> `DownloadStore.addFromHost`. Crate baru `opendownloader-ipc` memuat framing, pesan JSON, dan klien sinkron yang dipakai host dan server.
- Keamanan soket: folder induk harus milik pengguna dan tidak bisa ditulis pihak lain (ditolak tanpa mengubah izinnya, jadi `/tmp` tidak pernah di-`chmod`), lalu dibatasi 0700; soket 0600; UID peer harus sama dengan UID proses (kode ada, tidak bisa dites dengan UID lain); instance kedua ditolak; soket basi diganti; frame, koneksi, dan waktu diam dibatasi; app memvalidasi ulang setiap permintaan (host tidak dipercaya). Cookie disensor di `Debug` dan tidak pernah dipantulkan di balasan.
- Cookie, Referer, dan User-Agent dari browser diteruskan sebagai header unduhan supaya URL berotorisasi bisa diunduh ulang. Nama berkas dari browser disanitasi dan tidak bisa keluar dari folder unduhan.
- Perilaku ekstensi: kalau host atau app tidak bisa dihubungi, unduhan dibiarkan lanjut di Chrome (tidak pernah hilang). Mode penyamaran, URL non-http (blob:, data:, file:), dan unduhan dari ekstensi lain tidak dicegat. Default hanya arsip, disk image, video, dan audio; PDF dan dokumen tidak.
- Terverifikasi di Chrome sungguhan (25 Nov 2026): popup menampilkan status dari host; klik tautan `test.zip` di halaman lokal dialihkan ke OpenDownloader (app mati, dibuka otomatis), file 16 MiB dengan SHA-256 identik, tidak ada `.crdownload` atau salinan di `~/Downloads`. Opsi "Capture every file type" sedang aktif saat uji.
- Terverifikasi sungguhan tanpa Chrome: biner host (dari bundel `.app`) dipanggil dengan pesan native messaging saat app mati: PING melapor `appRunning:false`, `ADD_DOWNLOAD` membuka app (1,2 dtk) dan dijawab `id:1`, unduhan muncul di UI, hasilnya identik (SHA-256) dengan server.
- Tes: `cargo test --workspace` (191), `node --test chrome-extension/test` (14), `scripts/test-app.sh` (47 + 27).
- Batasan yang diketahui: satu ADD per koneksi host (`sendNativeMessage` memulai proses host baru tiap unduhan); host hanya dibangun untuk arm64; ekstensi memakai ID tetap dari field `key` (lepas saat publikasi ke Web Store).

### Milestone 4: Media Sniffing & Advanced Features (Minggu 7–8)
- [~] Deteksi otomatis request video/audio streaming (HLS `.m3u8` dan DASH `.mpd`) di dalam Chrome `content.js`. *(Dikerjakan di service worker lewat `webRequest.onHeadersReceived` (bukan `content.js`): daftar per tab di `storage.session`, badge jumlah, dan daftar "Detected media" di popup dengan tombol Download untuk HLS. DASH VOD kini juga bisa diunduh (lihat catatan DASH di bawah). Logikanya dites dengan `node --test`; diuji ujung-ke-ujung di Chrome 158 terpisah (headless, profil sementara) lewat `scripts/chrome-sniffer-e2e.mjs`: playlist terdeteksi, badge "1", `download-media` → host → app terbuka otomatis → MP4 H.264+AAC 8,03 dtk. Belum diuji: tampilan popup/badge secara visual, situs streaming nyata (hls.js dengan header/cookie), Brave/Edge/Arc.)*
- [x] Download parallel HLS stream chunks di Rust engine dan auto-assembly menjadi `.mp4`. *(Segmen paralel ke `<tujuan>.odparts/` dengan resume per segmen, AES-128 (RFC 8216), pemilihan rendisi terbaik. fMP4 digabung langsung menjadi MP4; TS diubah ke MP4 dengan ffmpeg kalau ada (dicari otomatis, termasuk lokasi Homebrew), kalau tidak hasilnya `<nama>.ts`. Terbukti dengan media nyata: stream TS 8 detik dari ffmpeg menjadi MP4 H.264+AAC 8,03 detik lewat jalur Chrome-host-app.)*
- [x] Batch URL Downloader (unduh daftar link dari text/clipboard). *(Tempel banyak tautan atau "Import…" dari berkas teks, maksimal 5 MB; duplikat dan skema selain http(s) dibuang.)*
- [~] Scheduler (jadwalkan unduhan di jam tertentu, otomatis shutdown/sleep Mac saat selesai). *(Jadwal mulai ("Start at" di sheet, tersimpan dan jalan otomatis, termasuk yang terlewat saat app mati) dan aksi setelah semua selesai (sleep, shut down, quit) dengan hitung mundur 60 detik yang bisa dibatalkan. Logika dites dengan pelaksana palsu; sleep/shut down sungguhan sengaja tidak dijalankan dalam tes, dan banner hitung mundur serta daftar terjadwal belum dilihat langsung.)*

**Catatan implementasi Milestone 4** (diverifikasi 25 Nov 2026):
- HLS yang ditolak dengan alasan jelas (bukan menghasilkan berkas rusak): stream live (tanpa `#EXT-X-ENDLIST`), SAMPLE-AES dan DRM (`KEYFORMAT` non-identity), `#EXT-X-BYTERANGE`, dan rendisi dengan audio terpisah (`EXT-X-MEDIA` ber-URI). DASH ditangani terpisah (catatan DASH di bawah).
- Playlist HLS dikenali dari ekstensi `.m3u8` atau `Content-Type` playlist. URL `.m3u8` diberi nama `.mp4` dari nama stream (nama folder induk untuk `index`/`master`/`playlist`); judul kartu mengikuti path akhir dari engine.
- Temuan: `m3u8-rs` 6.0.1 punya kondisi IV terbalik sehingga `METHOD=NONE` tanpa IV ditolak parsernya (jadi tag tak dikenal); ditangani lewat `unknown_tags`, ada tesnya. Key dan map hanya ditempel pustaka itu ke segmen berikutnya, jadi pewarisan dilakukan sendiri.
- Ukuran total saat berjalan adalah perkiraan dari rata-rata segmen yang sudah selesai; saat selesai disetel ke ukuran berkas akhir.
- Playlist yang berubah antar-sesi membuang folder segmen lama (sidik jari SHA-256), jadi resume tidak mencampur isi.
- Tes: `cargo test --workspace` (228, termasuk 3 tes dengan ffmpeg nyata yang dilewati otomatis kalau ffmpeg tidak ada), `node --test chrome-extension/test` (20), `scripts/test-app.sh` (70 + 27).

**Catatan DASH** (diverifikasi 25 Nov 2026):
- Didukung: VOD (`type="static"`), satu Period, segmen fMP4, `SegmentTemplate` (`$Number$`, `$Time$`, `$RepresentationID$`, `$Bandwidth$`, format `%0Nd`; dengan atau tanpa `SegmentTimeline`, termasuk `r="-1"`), `SegmentList` tanpa rentang byte, representasi berkas tunggal (`BaseURL` + `SegmentBase`), rantai `BaseURL` MPD/Period/AdaptationSet/Representation. Video dipilih dengan bandwidth tertinggi dalam `hls_max_height` (nama konfigurasi dipakai bersama HLS), audio dengan bandwidth tertinggi.
- Ditolak dengan alasan jelas: stream live (`type="dynamic"`), lebih dari satu Period, `ContentProtection` di level mana pun pada track terpilih (CENC/DRM), WebM, `mediaRange`/`Initialization range`, template tanpa durasi total, dan lebih dari 100 ribu segmen per track.
- Video + audio digabung ffmpeg (`-c copy`, tanpa transcode); ffmpeg dicek sebelum satu byte pun diunduh. Satu track saja menjadi MP4 tanpa ffmpeg. Segmen, resume, retry, dan pembersihan memakai mesin yang sama dengan HLS (`download_segments`, `finish_assembled`).
- Keterbatasan yang diketahui: `SegmentTemplate` di level Representation menggantikan yang di level atasnya sepenuhnya (tidak digabung per atribut seperti spesifikasi); pemilihan audio tidak memperhatikan bahasa; URL segmen tidak mewarisi query token manifest; perkiraan ukuran total saat berjalan memakai rata-rata semua segmen sehingga kasar saat video dan audio bercampur.
- Tes: 16 tes unit parser (`dash.rs`), 7 tes integrasi (`tests/dash.rs`, termasuk DASH nyata dari ffmpeg dengan video + audio terpisah), dan e2e Chrome (`E2E_KIND=dash node scripts/chrome-sniffer-e2e.mjs <port>`): manifest terdeteksi, `download-media` → host → app → MP4 H.264 + AAC 8,000 dtk. Belum diuji: situs DASH nyata (CDN dengan token, multi-bitrate, template di level atas), dan DASH di Brave/Edge/Arc.
- Catatan crate: `dash-mpd-core` 0.1.0 tidak bisa dikompilasi dengan `default-features = false` (impor `tracing` tanpa guard), jadi fitur default (`log`, `scte35`) dipakai.

**Catatan sniffer file langsung** (25 Nov 2026): sniffer awalnya hanya mengenali manifest HLS/DASH, sehingga situs yang memutar MP4 progresif lewat `<video>` (mis. TikTok web) tidak muncul di popup, padahal ekstensi lain menangkapnya. Sekarang respons `Content-Type: video/*` atau `audio/*` dicatat sebagai `file`. Disaring: probe kecil (< 256 KiB, ukuran dari `Content-Range` atau `Content-Length`), potongan stream (`.ts`, `.m4s`, `.m4f`, `.cmfv/a/t`, tipe `video/mp2t`/`video/iso.segment`), dan permintaan per-rentang lewat query (`range=`, `bytestart=`), supaya DASH/YouTube tidak membanjiri daftar. Nama berkas mengikuti tipe (`mp4`, `webm`, `mp3`, `m4a`, ...). Tes: 25 tes node; e2e Chrome terpisah (`E2E_KIND=file`) dengan `<video>` MP4 1,9 MB: terdeteksi, diunduh, identik dengan sumber. Belum diverifikasi: TikTok sungguhan (URL bertanda tangan dan kebutuhan Referer/cookie di CDN-nya belum dicoba) dan situs lain dengan pemutar yang memotong per rentang.

**Catatan tombol melayang** (25 Nov 2026): content script (`content.js` memuat `lib/overlay.js`, semua frame http/https) menampilkan tombol "Download" di pojok kanan atas bagian video yang terlihat saat mouse di atasnya, hanya kalau sniffer sudah menemukan media di tab itu. Satu entri: langsung terkirim; beberapa: menu (sumber elemen itu sendiri dulu, lalu stream, video terbesar, audio). UI di shadow DOM, ikut pindah ke elemen layar-penuh, hilang 1,4 dtk setelah mouse pergi, bisa dimatikan dari popup ("Show download button on videos"). Pencarian video memakai `elementsFromPoint`, jadi tetap jalan walau ada lapisan UI di atas `<video>` (seperti TikTok). Tes: 33 tes node (ranking, posisi, kelayakan, pesan unduhan), e2e Chrome terpisah: mouse di atas `<video>` → tombol muncul → klik → app mengunduh berkas identik dengan sumber.
- Temuan: `use_dynamic_url` pada `web_accessible_resources` merusak impor antar-modul (URL relatif jatuh ke ID statis dan ditolak), jadi tidak dipakai; konsekuensinya halaman web bisa mendeteksi bahwa ekstensi ini terpasang.
- Bug yang tertangkap: pesan `download-media` dari popup sempat memakai kunci `type` ganda (tipe pesan tertimpa tipe isi) dan tidak akan pernah cocok; sekarang lewat `buildDownloadMediaMessage` (tipe isi = `contentType`), ada tes regresinya.
- **Batas yang diketahui, tidak ditutup oleh pendekatan ini:** YouTube (SABR/DASH per potongan dengan URL bertanda tangan dan parameter `range=`), Instagram/Facebook (potongan `bytestart/byteend`), dan DRM (Netflix, dll.) tidak bisa diunduh dari lalu lintas mentah. Situs yang memutar MP4 langsung, HLS, atau DASH tanpa DRM (TikTok, banyak situs video, X/Twitter) masuk jangkauan. Mendukung YouTube butuh ekstraktor tersendiri (mis. yt-dlp) yang menerjemahkan URL halaman menjadi URL media.

### Milestone 5: Hardening, Performance Tuning & Release (Minggu 9–10)
- [x] Zero-copy I/O profiling menggunakan Apple Instruments & `cargo flamegraph`. *(Dikerjakan dengan `sample` bawaan macOS, bukan Instruments/flamegraph: Xcode penuh tidak terpasang sehingga `xctrace` tidak jalan, dan `cargo-flamegraph` tidak terpasang. Hasil di catatan M5. Zero-copy murni tidak mungkin di macOS tanpa `splice`; salinan userland sudah kecil.)*
- [~] Setup Notarization workflow via `xcrun notarytool` dan Developer ID signing. *(Alur lengkap ada di `scripts/release.sh`: tanda tangan biner bersarang lalu bundel dengan hardened runtime + `scripts/release/OpenDownloader.entitlements`, tanda tangan DMG, `notarytool submit --wait`, `stapler staple/validate`, `spctl`. Dikendalikan env `SIGN_IDENTITY` dan `NOTARY_PROFILE`. Bagian notarization belum pernah dijalankan: belum ada sertifikat Developer ID dan profil notarytool di mesin ini.)*
- [x] Build release package (`.dmg` bergambar dengan drag-to-Applications shortcut). *(`scripts/release.sh` → `build/release/OpenDownloader-<versi>.dmg` dengan latar bergambar, ikon app, dan tautan Applications; `--no-layout` untuk DMG polos tanpa Finder. Diverifikasi: `hdiutil verify` valid, `codesign --verify --strict` lulus di dalam DMG, flag `runtime` aktif di app dan host, entitlement apple-events tertanam; e2e sniffer→host→app→MP4 lulus terhadap app hardened.)*
- [ ] *(Backlog Pasca-Rilis: Porting ekstensi ke Safari App Extension dan Firefox)*.


**Rilis publik dan update** (26 Nov 2026):
- Model: GitHub Releases (`ryan-prayoga/OpenDownloader`) + notifikasi di app; tidak ada pemasangan otomatis. `UpdateChecker` membaca `releases/latest` paling sering sekali sehari (bisa dimatikan), hanya menerima tautan halaman rilis repo itu.
- Tag `vX.Y.Z` memicu `.github/workflows/release.yml`: tes (ci.yml, `macos-26`), `release.sh --no-layout`, `package-extension.sh`, `SHA256SUMS.txt`, `gh release create`. Versi tag wajib sama dengan `rust-core/Cargo.toml`.
- `NativeHostInstaller` (Settings > Browser Integration) menggantikan `install-native-host.sh` untuk pengguna DMG; menolak jalan dari image disk atau salinan translocated.
- Belum: Developer ID + notarisasi, build Intel, auto-update, ekstensi di Web Store. `CLAUDE.md` sengaja tidak masuk repo (`.gitignore`).

**Catatan implementasi Milestone 5** (parsial, 25 Nov 2026):
- Tanda tangan ad-hoc + hardened runtime sudah diuji; ad-hoc tidak bisa dinotarisasi, jadi `release.sh` menolak `NOTARY_PROFILE` tanpa `SIGN_IDENTITY` Developer ID. Aplikasi tidak di-sandbox. Satu-satunya entitlement: `automation.apple-events` (aksi Shut down lewat System Events; tanpa ini gagal pada build hardened).
- Setup notarization sekali jalan: `xcrun notarytool store-credentials <profil> --apple-id … --team-id … --password <app-specific>`, lalu `SIGN_IDENTITY="Developer ID Application: …" NOTARY_PROFILE=<profil> scripts/release.sh`.
- **Profiling I/O** (25 Nov 2026, M-series, loopback tanpa throttle, 1 GiB, server di proses terpisah; harness: `cargo build --release -p opendownloader-core --example iobench`, lalu `iobench serve 1024` dan `iobench get <url> <segmen> <folder>`):
  - Engine menyerap ±2 GiB/s pada 1 segmen. CPU ±375–500 ms/GiB, hampir semuanya **sys** (±330 ms) dan hanya ±50–70 ms user. Pada 1 Gbps (125 MB/s) itu ±5% satu core; jaringan jauh lebih lambat dari engine. RSS puncak 26–61 MiB.
  - Isi sampel aktif (`sample`, 1 ms): `pwrite` dan `recvfrom` (salinan kernel) mendominasi; `memmove` userland (chunk → buffer 1 MiB) hanya sekitar 1/7 dari `pwrite`. Salinan userland itu bukan hotspot, dan menghilangkannya butuh `pwritev` per chunk (lebih banyak syscall) atau mmap; tidak dikerjakan.
  - Perubahan: buffer tulis 1 MiB dipakai ulang (`write_at` mengembalikan buffer kosong) alih-alih alokasi baru tiap flush. CPU user turun ±25% (1 segmen) dan ±12% (8 segmen); sys dan wall tidak berubah di luar noise. 228 tes Rust lulus, clippy bersih, tes engine+manager 20× berturut-turut tanpa gagal.
  - Checkpoint (`sync_data` = `F_FULLFSYNC` di macOS, tiap 1 dtk) diukur dengan mematikannya: tidak ada beda CPU di luar noise. Durabilitas tidak diubah.
  - 8 segmen memakai CPU/GiB ±2× lebih besar daripada 1 segmen (sys ±650 vs ±330 ms), dan penyebabnya sudah diukur (instrumentasi sementara, sudah dicabut): bukan kontensi `pwrite` (CPU di dalam `pwrite` ±130–190 ms/GiB di 1/2/4/8 segmen, waktu dinding ≈ waktu CPU, tidak ada tunggu kunci) dan bukan checkpoint. Yang naik adalah jumlah panggilan `recv`: ±7 ribu chunk/GiB (1 segmen, ~145 KiB) → ±22 ribu (8 segmen, ~47 KiB), dan biaya per chunk sama (±21–29 µs). Server mengirim 1 MiB per tulis: 1 segmen ±3,4 ribu chunk (375 ms/GiB), 8 segmen ±17 ribu (670 ms/GiB). Server 16 KiB per tulis: 1 segmen ±31 ribu chunk (600 ms/GiB). Jadi CPU mengikuti jumlah wakeup/`recv`, yang bertambah ketika banyak koneksi dibatasi pemasok (tiap koneksi membaca potongan kecil begitu data tiba). Itu sifat membaca paralel, bukan cacat engine, dan pada 1 Gbps hanya ±9% satu core (vs ±5%). Tidak ada perubahan. Catatan: reqwest tidak mengekspos ukuran buffer baca hyper, jadi tidak ada tuas murah untuk menggabungkan bacaan.
  - Belum diukur: HTTPS (biaya TLS/dekripsi, yang di dunia nyata biasanya lebih besar dari semua angka di atas), disk fisik di luar page cache (data 1 GiB muat di cache), dan app SwiftUI saat memperbarui UI selama unduhan.
- Belum diuji di build hardened: unduhan HTTPS (verifikasi sertifikat via Security.framework), aksi Shut down, dan notifikasi.

---

## 8. Rekomendasi Langkah Awal Eksekusi

1. **Inisialisasi Cargo Workspace:** Buat workspace `rust-core` dengan crate `opendownloader-core` dan `opendownloader-host`.
2. **Setup Folder Chrome Extension:** Siapkan folder `chrome-extension/` dengan `manifest.json` V3 sehingga bisa langsung di-load via *Load Unpacked* di `chrome://extensions`.
3. **Uji Coba Native Host:** Buat dummy Rust CLI yang merespons pesan JSON sederhana dari Chrome untuk memvalidasi saluran IPC.

---

## 9. Riset Referensi: Media Sniffer (Milestone 4)

Dua extension open-source dibaca langsung kode sumbernya pada 25 Nov 2026 (via `gh api`, tidak di-clone, tidak dijalankan). Fakta di bagian ini berasal dari kode yang dibaca; yang belum diuji ditandai eksplisit.

### 9.1. Sumber yang dibaca

| Repo | Versi manifest | Lisensi (API GitHub) | Status | File yang dibaca |
|---|---|---|---|---|
| [riponcm/media-grabber](https://github.com/riponcm/media-grabber) | 1.2.0 (MV3) | MIT | Aktif, push terakhir 2 Agu 2026 | `manifest.json`, `src/background.js`, `src/content.js`, `src/inject-hook.js` (sebagian), `src/stream-download.js` (hanya grep), `README.md` (hanya grep) |
| [54ac/stream-detector](https://github.com/54ac/stream-detector) | 2.11.7 (MV3 Chrome, ada manifest Firefox terpisah) | MPL-2.0 (copyleft per file) | Diarsipkan, push terakhir 13 Jul 2023 | `src/manifest-chrome.json`, `src/js/background.js`, `src/js/components/supported.js` |

Referensi tambahan (belum dibaca kodenya): [aclap-dev/vdhcoapp](https://github.com/aclap-dev/vdhcoapp), companion app Video DownloadHelper, tidak lagi dikembangkan, lisensi di sumber sekunder bertentangan (GPL-2.0 vs GPL-3.0). Hanya dipakai sebagai acuan pola native messaging, jangan salin kodenya.

Aturan pakai: kedua repo dipakai sebagai **referensi desain**. Kode tidak disalin. Kalau nanti ada yang disalin, cek dulu kecocokan dengan lisensi OpenDownloader (MIT cukup longgar, MPL-2.0 mewajibkan file turunan tetap MPL).

### 9.2. Cara deteksi yang dipakai kedua extension

**Lapis 1, jaringan (`chrome.webRequest`), dipakai keduanya.**
- Listener `onHeadersReceived` dengan filter `<all_urls>`. Stream-detector memakai opsi `["responseHeaders", "extraHeaders"]` di Chrome; media-grabber memakai `["responseHeaders"]` saja.
- Klasifikasi dari dua sinyal: ekstensi di `pathname` URL, dan header `Content-Type`.
- Stream-detector menyimpan tabel `supported.js` yang bisa dipakai ulang sebagai daftar awal:

| Jenis | Ekstensi | Content-Type |
|---|---|---|
| HLS | `m3u8` | `application/x-mpegurl`, `application/vnd.apple.mpegurl`, `audio/vnd.apple.mpegurl` |
| DASH | `mpd` | `application/dash+xml` |
| HDS | `f4m` | `application/f4m` |
| MSS | `ism/manifest` | (kosong) |
| File | `mp4 m4v m4s ts m2t aac m4a mp3 ogg ogv oga opus weba webm` | `video/mp4`, `video/mp2t`, `audio/mpeg`, `video/webm`, dst. |
| Subtitle | `vtt srt ttml dfxp` | `text/vtt`, `application/x-subrip`, dst. |

- Stream-detector juga memasang `onBeforeSendHeaders` (dengan `extraHeaders`) untuk menangkap `Referer`, `User-Agent`, dan `Cookie` dari request. Ini penting bagi OpenDownloader karena engine Rust perlu header yang sama untuk mengunduh ulang URL berotorisasi.
- Event bisa datang berulang untuk `requestId` yang sama (redirect, auth). Keduanya melakukan dedup: stream-detector per `requestId` dan URL, media-grabber per URL dalam `Map` per tab.

**Lapis 2, penyaring false positive (media-grabber).**
- Abaikan segmen stream: `.ts`, `.m4s`, path `videoplayback`, `googlevideo.com`, pola nama `seg/segment/chunk/frag` + angka, dan `Content-Type` yang memuat "segment". Yang ditampilkan ke user adalah manifest-nya, bukan segmennya.
- Abaikan "file" kecil: ambang 100 KB (`MIN_FILE_BYTES`) untuk membuang thumbnail dan klip preview.
- Abaikan gambar yang dilayani dengan `video/*` (CDN sosial media): cek ekstensi gambar dan pola `/p320x320/`.
- Request ber-range (`bytestart`, `byteend`, `range`, `rn`, `rbuf`) dinormalkan: parameter dibuang supaya banyak request parsial menjadi satu URL file utuh. Ukuran asli diambil dari `Content-Range: bytes a-b/TOTAL`.

**Lapis 3, enumerasi kualitas dari manifest (media-grabber).**
- Saat manifest terdeteksi, background melakukan `fetch(url, {credentials: "include"})` lalu mem-parse dengan regex: HLS lewat `#EXT-X-STREAM-INF` (RESOLUTION, BANDWIDTH), DASH lewat `<Representation>` yang punya `<BaseURL>`.
- Tujuannya agar user tidak terjebak di rendition rendah yang kebetulan diminta player.
- Keterbatasan yang terlihat di kodenya: representasi DASH berbasis `SegmentTemplate` dilewati (komentar kode: "aren't directly downloadable"), dan manifest yang butuh auth lintas-origin gagal diam-diam.

**Lapis 4, hook di halaman (media-grabber, `world: "MAIN"`, `document_start`).**
- Membungkus `fetch` dan `XMLHttpRequest` untuk memeriksa isi respons: mendeteksi manifest dari isi (`#EXTM3U`, `</mpd>`) walau URL dan `Content-Type`-nya tidak informatif.
- Membungkus `MediaSource.addSourceBuffer` dan `appendBuffer` untuk menangkap byte MSE. Ini satu-satunya cara untuk stream `blob:` yang tidak terlihat oleh webRequest. Hasilnya diekspor di sisi halaman dan tidak bisa diunduh ulang lewat URL.
- Ada parser khusus API Facebook/Instagram (field `playable_url`, dll.) di `inject-hook.js` dan `extractors/facebook.js`. Untuk OpenDownloader ini bukan prioritas karena rapuh terhadap perubahan situs.
- Content script (`content.js`) memindai elemen `audio/video/source` (`currentSrc`, `src`), memakai `MutationObserver` yang di-throttle 800 ms, dan menerima pesan dari hook lewat `window.postMessage`.

### 9.3. Pola manajemen state yang terlihat

| Aspek | media-grabber | stream-detector |
|---|---|---|
| Penyimpanan hasil | `Map` di memori, kunci `tabId` lalu URL. Tidak dipersist. | Array `urlStorage`, ditulis ke storage dengan debounce 100 ms |
| Reset | `tabs.onUpdated` saat `status=loading` dengan `url` baru, dan `tabs.onRemoved` | Manual atau saat restart, entri lama dipindah ke `urlStorageRestore` |
| Badge | per tab (`setBadgeText({tabId})`) | global, dihitung dengan `Number(badgeText) + 1` |
| Registrasi listener | di top-level skrip | di dalam IIFE async setelah beberapa `await` |

Catatan yang relevan untuk MV3 (dari kode di atas, perilaku runtime belum diuji):
- State `Map` di memori hilang kalau service worker dimatikan Chrome. Daftar media per tab perlu dipersist di `chrome.storage.session`.
- Listener webRequest sebaiknya didaftarkan sinkron di top-level skrip, tidak setelah `await`. Registrasi stream-detector terjadi setelah `await init()`, yang berisiko melewatkan event saat worker dibangunkan. Ini analisis dari kode, belum dibuktikan dengan tes.
- Apakah event webRequest membangunkan worker yang sudah mati belum terverifikasi dan harus dites di build nyata (lihat 9.6).

### 9.4. Cara kedua extension mengunduh stream

- Media-grabber: file langsung lewat `chrome.downloads.download`. HLS diunduh oleh extension sendiri (`fetch` tiap segmen lalu digabung; tersimpan sebagai `.ts` kalau tanpa FFmpeg). DASH tidak diunduh sendiri, hanya dibuatkan perintah FFmpeg untuk disalin user. Konten DRM tidak didukung dan tidak dilewati (tertulis di README).
- Stream-detector: dari `background.js` terlihat ia mendeteksi dan, untuk kategori file, memanggil `chrome.downloads.download`. Tidak ada kode unduh segmen stream di file yang dibaca. Fitur salin URL hanya disimpulkan dari permission `clipboardWrite`; `popup.js` tidak dibaca.
- Artinya bagian terberat (parse playlist, unduh paralel segmen, remux) memang harus ada di engine Rust OpenDownloader dan tidak ada contoh siap pakai di kedua repo.

### 9.5. Keputusan desain untuk OpenDownloader

1. **Pembagian tugas:** extension hanya mendeteksi dan mengirim metadata; Rust yang mem-parse manifest dan mengunduh. Dengan begitu regex parser ala media-grabber tidak perlu dibawa ke JavaScript.
2. **Deteksi jaringan (wajib, Milestone 4):** `onHeadersReceived` dengan `responseHeaders`, tabel klasifikasi seperti 9.2, dedup per `requestId`, penyaring segmen/gambar/file kecil seperti Lapis 2.
3. **Header unduhan:** tangkap `Referer`, `User-Agent`, `Cookie` untuk tiap item. Opsi `extraHeaders` diperlukan di Chrome agar `Cookie` terbaca; verifikasi di build nyata. Cookie sebaiknya diambil lewat `chrome.cookies` saat user menekan Download, bukan disimpan di state sniffer, agar tidak menaruh kredensial di storage lebih lama dari perlu.
4. **State:** `chrome.storage.session` per tab, reset saat navigasi top-level, listener didaftarkan di top-level skrip.
5. **Hook MAIN world (opsional, setelah jaringan stabil):** deteksi manifest dari isi respons dan penangkapan MSE. Menambah permukaan serangan dan beban di setiap halaman, jadi diaktifkan setelah deteksi jaringan terbukti kurang. Jangan masukkan parser API sosial media.
6. **Daftar kualitas:** pindahkan ke Rust. `m3u8-rs` untuk HLS (master vs media playlist). `m3u8-rs` tidak mem-parse `.mpd`, jadi DASH memakai crate `dash-mpd-core` (parser saja; crate `dash-mpd` membawa seluruh pengunduh dan dependensinya walau `default-features = false`), seperti yang sudah dikoreksi di bagian 3 dan 4.1. Parser DASH perlu menangani `SegmentTemplate` karena itulah kasus yang dilewati media-grabber.
7. **DRM:** di luar cakupan. Deteksi tanda enkripsi (misalnya `#EXT-X-KEY` dengan metode selain `NONE`, atau elemen `ContentProtection` di MPD) lalu tampilkan status "terproteksi" alih-alih gagal diam-diam.
8. **Permission:** `host_permissions: <all_urls>` dan content script di semua halaman diperlukan oleh sniffer, tapi akan jadi sorotan saat review Chrome Web Store. Siapkan justifikasi tertulis.

### 9.6. Hal yang belum terverifikasi (harus dites sebelum bergantung padanya)

- Apakah `onHeadersReceived` membangunkan service worker yang sudah dimatikan, dan berapa event yang hilang saat bangun.
- Apakah `Cookie` dan `Referer` terbaca di `onBeforeSendHeaders` pada Chrome terbaru dengan `extraHeaders`.
- Perilaku `webRequest` untuk request yang berasal dari service worker halaman atau iframe lintas-origin (`tabId = -1` diabaikan oleh stream-detector).
- Kode kedua repo belum dijalankan. Klaim fungsionalnya (misalnya akurasi deteksi) berasal dari bacaan kode dan README, bukan dari uji.
- Isi lengkap `inject-hook.js`, `stream-download.js`, `popup.js`, dan `README.md` media-grabber hanya dibaca sebagian (grep). Kode stream-detector `popup.js`, `storage.js`, `options.js` tidak dibaca.

### 9.7. Langkah verifikasi tercepat

1. Muat extension prototipe minimal (hanya `onHeadersReceived` + badge) lewat Load Unpacked.
2. Buka satu halaman dengan HLS publik dan satu dengan DASH publik, lihat apakah manifest tertangkap.
3. Matikan service worker manual (`chrome://serviceworker-internals` atau tombol Stop di `chrome://extensions`), muat ulang video, lalu cek apakah event tetap tertangkap dan state per tab bertahan.

### yt-dlp untuk YouTube dan situs video lain (M6, selesai sebagian)

- **Pendekatan:** yt-dlp mengunduh sendiri sebagai subprocess (bukan hanya mengekstrak URL), karena URL YouTube bertanda tangan, berumur pendek, dan aturannya berubah-ubah. Mesin kita memegang proses, progres, jeda/batal (SIGTERM ke grup proses), folder sementara `<dest>.odparts/`, dan penyelesaian berkas (fsync, SHA-256, rename) lewat jalur yang sama dengan HLS/DASH.
- **Routing:** `ytdlp::is_extractor_url` (core, satu sumber; diekspor ke Swift sebagai `isPageUrl`). Hanya halaman satu video di situs terdaftar; berkas/stream langsung (ada ekstensi) tetap ke mesin biasa. Di YouTube hanya `/watch?v=`, `/shorts/`, `/live/`, `/embed/`, `/v/`, dan `youtu.be/<id>`; kanal, playlist, dan beranda ditolak. `--no-playlist --playlist-items 1` sebagai cadangan.
- **Ekstensi (v0.5.0):** entri `page` di daftar media tab (popup "VIDEO", overlay "Best quality · yt-dlp"). Daftar situs di `lib/rules.js` adalah cermin `ytdlp.rs`; kasus uji sama di kedua sisi.
- **Prasyarat di mesin pengguna:** `yt-dlp` dan `ffmpeg` (dicari lewat env `OPENDOWNLOADER_YTDLP`, PATH, lalu `/opt/homebrew/bin`, `/usr/local/bin`); `deno` dipakai bila ada untuk tantangan JS YouTube. Tidak ada yang dibundel.
- **Cookie:** header `Cookie` sesi browser (sudah dikirim ekstensi untuk URL halaman) ditulis sebagai berkas Netscape `cookies.txt` (0600) di `<dest>.odparts/`, dipakai lewat `--cookies`, dan dihapus di semua jalur keluar (selesai, gagal, batal). Hanya untuk situs terdaftar, domain `.<situs>`. Menandai video privat, berbatas usia, dan khusus anggota seharusnya terbuka; **belum diuji dengan akun sungguhan**.
- **Kualitas:** batas tinggi video per unduhan (`DownloadRequest::max_height`, di Swift `DownloadSpec.maxHeight`) diisi dari Settings > Maximum video quality (Best, 2160p, 1440p, 1080p, 720p, 480p, 360p) dan berlaku langsung untuk unduhan baru. Dipakai HLS (`pick_variant`), DASH (`pick_video`), dan yt-dlp (`-S res:N`); mengalahkan `EngineConfig::hls_max_height`. Berkas biasa tidak terpengaruh. Pilihan kualitas masih global (belum per unduhan).
- **Audio saja:** `AudioFormat` (`M4a`, `Mp3`) per unduhan (IPC `audioFormat: "m4a"|"mp3"` divalidasi di host dan app, `DownloadRequest.audio`, `DownloadSpec.audioFormat`). M4A: `-f ba[ext=m4a]/ba/b -x --audio-format m4a`, sumber AAC (YouTube) disalin tanpa encode ulang. MP3: `-f ba/b -x --audio-format mp3 --audio-quality 0` (VBR V0), selalu encode ulang dari audio terbaik (lossy ke lossy). Hasil `Judul.<ext>`. Hanya halaman video; berkas biasa mengabaikannya. Ekstensi 0.7.0: tombol "M4A" dan "MP3" di popup, item "Audio only" di menu overlay; app: pemilih Video/M4A/MP3 di sheet Add Download (nonaktif saat menjadwal).
- **Pilihan kualitas per video (ekstensi v0.8.0):** saat menu atau popup dibuka, ekstensi mengirim `LIST_FORMATS {url, cookies?}`. Host tidak pernah membuka app untuk ini dan menunggu sampai 45 detik. Server IPC di core menjawab sendiri (tanpa Swift) dengan `yt-dlp -J` (20 detik per percobaan, fallback cookie yang sama): `formats: [{height, label, sizeBytes?}]`, `height` = sisi pendek (arti `res` yt-dlp), label dari `format_note`, maksimal 12. Pilihan dikirim sebagai `maxHeight` di `ADD_DOWNLOAD` dan mengalahkan Settings > Maximum video quality; "Best quality" tetap ikut Settings. Ukuran hanya perkiraan.
- **Jendela per unduhan:** setiap unduhan yang diterima engine (UI, extension, jadwal) membuka jendela kecilnya sendiri di depan app lain (`DownloadWindowView`, `DownloadWindowPresenter`, dipanggil lewat `DownloadStore.onStarted`): progres, kecepatan, sisa waktu, Pause/Resume/Retry, Cancel, Open, Show in Finder. Menutup jendela tidak menghentikan unduhan. Unduhan yang masuk sebelum UI siap diantrekan. Sengaja tanpa tombol default karena jendela merebut fokus. ID unduhan dipakai ulang tiap app dibuka, jadi nilai jendela membawa penanda sesi (`DownloadWindowRef`); jendela yang dipulihkan SwiftUI ditutup lewat `NSWindow.close()` (`isRestorable = false` dan `dismiss()` terbukti tidak mempan). Memakai `activate(ignoringOtherApps:)`. Belum ada opsi mematikannya, dan banyak tautan sekaligus membuka banyak jendela.
- **Tombol melayang menetap (ekstensi v0.9.0):** tidak perlu hover lagi. Tiap detik dipilih `<video>` dengan luas terlihat terbesar (minimal 200x60 terlihat, elemen minimal 200x120); kalau tab punya media terdeteksi, tombol tampil di kanan atas video dengan label tipe dan ukuran, dan menetap sampai ditutup (✕, berlaku sampai URL berubah). Layar penuh: hanya saat mouse bergerak. Batas: video di dalam shadow DOM tidak ikut dipindai.
- **Hapus unduhan:** semua jalur hapus (✕ kartu, klik kanan, toolbar *Delete All* dan *Delete* di bar pilihan, klik kanan *Delete All Completed…*, *Cancel Download…* di jendela unduhan, tautan terjadwal) lewat satu dialog konfirmasi (`DeletionRequest` + `DeleteConfirmationView`) tanpa tombol default. *Delete All* mengikuti filter sidebar; tautan terjadwal hanya di *All Downloads*. Pilihan berkas hanya untuk unduhan selesai, bawaan mati, dan memindahkan ke Trash (bukan hapus permanen); gagal dipindah = tetap di daftar dengan pesan galat. Unduhan belum selesai selalu dibatalkan dan data parsialnya dibuang. Riwayat unduhan selesai disimpan di `completed-downloads.json` dalam folder data aplikasi.
- **Halaman web bukan berkas** (26 Nov 2026): unduhan `.ipa` pernah tersimpan 90 KB berisi HTML dan ditandai selesai. Engine kini gagal dengan `Error::WebPage` kalau balasannya HTML tanpa `Content-Disposition: attachment` sementara nama tujuan bukan halaman (dicek di probe dan di aliran polos). Ekstensi (v0.10.0) menyerahkan `finalUrl` (setelah redirect), bukan `url`, dan membiarkan unduhan dari POST di browser. Batas: ekstensi masih membatalkan unduhan browser sebelum app terbukti bisa mengambil berkasnya.
- **Toolchain Rust dikunci** di `rust-core/rust-toolchain.toml` (1.90.0): CI pertama gagal karena clippy versi baru menandai `fetch_update` usang, sementara penggantinya belum ada di 1.90.
- **Progres polos** (26 Nov 2026, permintaan pengguna): bar per koneksi, badge `8×`, dan panel *Connections* dihapus; semua tempat memakai `ProgressBarView` (progress bar bawaan macOS). Engine tetap bersegmen, hanya tampilannya yang disederhanakan. Semua grafik kecepatan juga dihapus (sidebar, inspector, jendela unduhan, popover); kecepatan tampil sekali per tampilan sebagai teks (header kartu, baris keterangan di jendela unduhan, label menu bar). Teks lama di dokumen ini soal grafik segmen sudah tidak berlaku.
- **Jendela unduhan, tambahan** (26 Nov 2026): sebelum selesai tombol kiri adalah *Hide* (bukan *Show in Finder*); klik dua kali kartu atau *Show Download Window* memunculkannya lagi. Checkbox *Show this window when the download completes* per unduhan, bawaannya dari Settings > Download Window (nyala); kalau mati, jendela ditutup saat selesai. Keterangan satu baris (*Resume supported* / *No resume · pausing starts over*, detail di tooltip) berasal dari engine (`Progress::resumable`): berkas biasa butuh Range, ukuran, dan validator (syarat `prepare_segments`); HLS, DASH, dan yt-dlp menyimpan potongan.
- **Jendela unduhan, susunan ulang** (29 Nov 2026, permintaan pengguna): urutannya identitas (nama, host, folder) > satu blok progres (persen, status, sisa waktu; bar; ukuran dan kecepatan; pesan galat tepat di bawah bar) > checkbox > tombol. *Cancel Download…* sendirian di kiri; *Hide* dan *Pause*/*Resume*/*Retry* di kanan. Keterangan resume sekarang hanya tampil untuk *No resume · pausing starts over*; status lengkapnya tetap di inspector.
- **Pilih banyak** (29 Nov 2026, permintaan pengguna): tombol *Select* (ikon `checklist`) di toolbar, menggantikan tombol *Clear Finished* (hapus semua yang selesai tetap ada di klik kanan, *Delete All Completed…*), menampilkan centang di tiap kartu dan mengganti toolbar dengan *N selected · Select All · Delete · Done*; kalau semua yang tampil sudah bertanda, *Select All* menjadi *Deselect All* (⇧⌘A). ⌘-klik dan ⇧-klik juga memilih; saat bar pilihan tampil, ⌘A, ⌫, dan Esc berlaku. Hapus lewat dialog konfirmasi yang sama, hanya untuk yang bertanda **dan** sedang tampil menurut sidebar. Tautan terjadwal tidak ikut dipilih.
- **Folder per kategori** (26 Nov 2026, bawaan nyala, Settings > *Sort into folders by type*): unduhan baru disimpan di `<folder unduhan>/<Video|Audio|Compressed|Programs|Documents|Other>`, klasifikasi sama dengan sidebar (dari ekstensi nama saat ditambahkan). Folder dibuat saat pertama dibutuhkan; yang sudah ada dipakai tanpa menimpa isinya; kalau ada berkas biasa bernama sama, dipakai folder utama. Batas: berkas tidak dipindah kalau ekstensi akhirnya ternyata lain. Jendela Settings dibuat setinggi 640 dan bisa digulir.
- **Fallback cookie:** kalau percobaan bercookie gagal dengan `The page needs to be reloaded`, engine menghapus berkas cookie dan mengulang sekali tanpa cookie. Galat lain tidak diulang. Kalau ulangan juga gagal, kedua pesan ditampilkan. Video privat/berbatas usia/khusus anggota tetap bisa gagal.
- **Info video dipakai ulang** (23 Des 2026): hasil `yt-dlp -J` dari `LIST_FORMATS` disimpan di memori 10 menit (maksimal 8, dipisah menurut ada tidaknya cookie). Unduhan memakainya lewat `--load-info-json`, atau menunggu ekstraksi yang masih berjalan; kalau ditolak, ekstraksi diulang dari URL. Karena itu pilihan di menu tidak lagi dikunci selama daftar kualitas dimuat, dan kualitas tampil di bawah pilihan lain supaya tidak menggeser. Pemuatan dimulai saat tombol ditunjuk.
- **Tahap unduhan** (23 Des 2026): `Progress::phase` membedakan *Preparing…*, transfer audio sumber (MP3: ukuran akhirnya lain karena di-encode ulang), dan *Converting to MP3…* / *Finishing…*. Awal pascaproses dibaca dari `--print post_process:`, karena `--progress-template postprocess:` keluar di stderr saat `--quiet`.
- **Batas yang diketahui:** total gabungan video dan audio diketahui sejak awal hanya kalau yt-dlp tahu ukuran semua stream; yt-dlp perlu diperbarui pengguna sendiri saat YouTube berubah.
- **Nama berkas:** dari judul asli video (`--print before_dl:` di proses yang sama, tanpa ekstraksi ekstra), disanitasi dan dibuat unik (`judul (1).mp4`). Nama dipublikasikan lewat `Progress::final_path` begitu yt-dlp melapor, jadi daftar unduhan berganti dari `youtube-<id>.mp4` ke judul saat unduhan berjalan. Nama dari ekstensi (judul tab) tidak dipakai untuk halaman video.
