// Tombol "Download" melayang di dekat video (seperti pengelola unduhan lain).
//
// Bagian atas: logika murni (dites dengan `node --test`). Bagian bawah: UI di shadow DOM yang
// dijalankan content script lewat `startOverlay()`. Tombol tampil sendiri dan menetap pada video
// terbesar yang terlihat, sampai ditutup. Hanya muncul kalau sniffer sudah menemukan media di tab
// itu. Di layar penuh tombol hanya muncul saat mouse bergerak, supaya tidak menutupi tontonan.

import { DEFAULT_SETTINGS, buildDownloadMediaMessage, formatSize, mediaExtension, menuEntries, parseQualities } from "./rules.js";

// ---------------------------------------------------------------- logika murni

const MIN_VIDEO = { width: 200, height: 120 };

/** Thumbnail, ikon, dan pemutar tersembunyi tidak diberi tombol. */
export function isEligibleVideo({ width, height }) {
  return width >= MIN_VIDEO.width && height >= MIN_VIDEO.height;
}

/** Irisan `rect` dengan viewport, atau `null` kalau tidak ada bagian yang terlihat. */
export function visibleRect(rect, viewport) {
  const left = Math.max(rect.left, 0);
  const top = Math.max(rect.top, 0);
  const right = Math.min(rect.right, viewport.width);
  const bottom = Math.min(rect.bottom, viewport.height);
  return right > left && bottom > top ? { left, top, right, bottom } : null;
}

/** Pojok kanan atas bagian video yang terlihat, tidak pernah keluar dari viewport. */
export function pillPosition(rect, viewport, pill, inset = 8) {
  const area = visibleRect(rect, viewport) ?? rect;
  return {
    left: Math.max(0, Math.min(area.right - pill.width - inset, viewport.width - pill.width)),
    top: Math.max(0, Math.min(area.top + inset, viewport.height - pill.height)),
  };
}

/** Bagian video yang terlihat minimal seluas ini supaya tombol tampil sendiri. */
const MIN_VISIBLE = { width: 200, height: 60 };

/** Indeks video yang diberi tombol otomatis: luas terlihat terbesar di antara yang layak, atau -1. */
export function pickVideo(rects, viewport) {
  let best = -1;
  let bestArea = 0;
  rects.forEach((rect, index) => {
    const area = isEligibleVideo(rect) ? visibleRect(rect, viewport) : null;
    if (!area) return;
    const width = area.right - area.left;
    const height = area.bottom - area.top;
    if (width >= MIN_VISIBLE.width && height >= MIN_VISIBLE.height && width * height > bestArea) {
      best = index;
      bestArea = width * height;
    }
  });
  return best;
}

/** Teks tombol: tipe dan ukuran entri teratas, mis. `Download · MP4 · 135 MB`. */
export function pillLabel(ranked) {
  const top = ranked[0];
  // Halaman video punya banyak kualitas; rinciannya ada di menu.
  return !top || top.kind === "page" ? "Download" : `Download · ${describeEntry(top).replace(" stream", "")}`;
}

const isAudio = (entry) => String(entry.type ?? "").toLowerCase().startsWith("audio/");

/**
 * Urutan tampilan: sumber elemen video itu sendiri, lalu halaman video (yt-dlp), lalu stream
 * (HLS/DASH), lalu video langsung (terbesar dulu, ukuran tak diketahui terakhir), lalu audio.
 * Tidak mengubah `list`.
 */
export function rankMedia(list, currentSrc) {
  const group = (entry) => {
    if (currentSrc && entry.url === currentSrc) return 0;
    if (entry.kind === "page") return 1;
    if (entry.kind !== "file") return 2;
    return isAudio(entry) ? 4 : 3;
  };
  const size = (entry) => (Number.isFinite(entry.size) ? entry.size : -1);
  return [...list].sort((a, b) => group(a) - group(b) || size(b) - size(a));
}

/** Label singkat satu entri di menu: `HLS stream`, `MP4 · 2.9 MB`. */
export function describeEntry(entry) {
  if (entry.kind === "page") {
    if (entry.audio) return `Audio only · ${entry.audio.toUpperCase()}`;
    if (!entry.quality) return "Best quality";
    return entry.sizeBytes ? `${entry.quality} · ~${formatSize(entry.sizeBytes)}` : entry.quality;
  }
  if (entry.kind === "hls") return "HLS stream";
  if (entry.kind === "dash") return "DASH stream";
  const label = mediaExtension(entry.type, entry.url).toUpperCase();
  return Number.isFinite(entry.size) ? `${label} · ${formatSize(entry.size)}` : label;
}

/**
 * Teks status menu, dan apakah pilihannya dikunci. Terkunci hanya selama daftar kualitas salah satu
 * halaman video di `media` masih dimuat; host membatasi permintaan itu, jadi kunci selalu lepas.
 */
export function menuStatus(media, loading, failed) {
  const pages = media.filter((entry) => entry.kind === "page");
  if (pages.some((entry) => loading.has(entry.url))) return { hint: "Loading qualities…", busy: true };
  if (pages.some((entry) => failed.has(entry.url))) return { hint: "Quality list unavailable", busy: false };
  return { hint: "Choose what to download", busy: false };
}

/**
 * Naruh `host` di top layer browser (di atas semua elemen, berapa pun `z-index`-nya). Di antara
 * elemen top layer yang terakhir tampil menang, jadi kalau `point` (titik pada tombol) tertutup,
 * tombol ditampilkan ulang. Tanpa dukungan popover, `z-index` saja yang berlaku.
 */
export function keepOnTop(host, point, doc) {
  if (!host.showPopover) return;
  if (host.matches(":popover-open")) {
    if (doc.elementFromPoint(point.x, point.y) === host) return;
    host.hidePopover();
  }
  host.showPopover();
}

// ---------------------------------------------------------------- UI

const HOST_TAG = "opendownloader-overlay";
const PILL = { width: 112, height: 32 };
const HIDE_DELAY_MS = 1400;
const REFRESH_MS = 3000;
const SCAN_MS = 1000;

const STYLE = `
:host { all: initial; position: fixed; z-index: 2147483647; display: none; font: 13px/1.2 -apple-system, BlinkMacSystemFont, "SF Pro Text", system-ui, sans-serif; }
:host([data-open]) { display: block; }
.bar { display: flex; align-items: center; gap: 4px; }
.pill { display: flex; align-items: center; justify-content: center; gap: 6px; min-width: ${PILL.width}px; height: ${PILL.height}px; padding: 0 14px; white-space: nowrap;
  border: 0; border-radius: 16px; background: rgba(20, 20, 22, .82); color: #fff; font: inherit; font-weight: 600; cursor: pointer;
  -webkit-backdrop-filter: blur(14px); backdrop-filter: blur(14px); box-shadow: 0 2px 10px rgba(0, 0, 0, .35); }
.pill:hover { background: #0a84ff; }
.pill[data-state="ok"] { background: #30a46c; }
.pill[data-state="bad"] { background: #d93a3a; }
.dismiss { width: 22px; height: 22px; padding: 0; border: 0; border-radius: 11px; background: rgba(20, 20, 22, .82); color: #fff; font: inherit; cursor: pointer; }
.dismiss:hover { background: #d93a3a; }
.menu { position: absolute; top: ${PILL.height + 6}px; right: 0; min-width: 190px; padding: 4px; border-radius: 12px; background: rgba(28, 28, 30, .94);
  -webkit-backdrop-filter: blur(14px); backdrop-filter: blur(14px); box-shadow: 0 6px 24px rgba(0, 0, 0, .45); }
.menu[hidden] { display: none; }
.menu { max-height: min(380px, 60vh); overflow-y: auto; overscroll-behavior: contain; }
.menu button { display: flex; justify-content: space-between; gap: 12px; width: 100%; padding: 8px 10px; border: 0; border-radius: 8px; background: transparent;
  color: #fff; font: inherit; text-align: left; cursor: pointer; }
.menu button:hover { background: #0a84ff; }
.menu button[aria-disabled="true"] { opacity: .35; cursor: default; background: transparent; }
.menu .hint { padding: 4px 10px 2px; color: #98989d; font-size: 11px; }
.menu .hint[data-busy] { display: flex; align-items: center; gap: 8px; padding: 8px 10px; color: #fff; font-size: 13px; font-weight: 600; }
.menu .hint[data-busy]::before { content: ""; width: 12px; height: 12px; flex: none; border: 2px solid rgba(255, 255, 255, .25); border-top-color: #fff; border-radius: 50%; animation: spin .8s linear infinite; }
@keyframes spin { to { transform: rotate(360deg); } }
`;

function createUi(onPick, loadQualities, onDismiss) {
  const host = document.createElement(HOST_TAG);
  host.popover = "manual";
  const root = host.attachShadow({ mode: "open" });
  root.innerHTML = `<style>${STYLE}</style><div class="bar"><button class="pill" type="button"><span aria-hidden="true">⬇</span><span class="label">Download</span></button><button class="dismiss" type="button" title="Hide on this video" aria-label="Hide download button">✕</button></div><div class="menu" hidden></div>`;
  const pill = root.querySelector(".pill");
  const label = root.querySelector(".label");
  const menu = root.querySelector(".menu");
  let entries = [];
  let media = [];
  root.querySelector(".dismiss").odActivate = () => onDismiss();
  // Per URL halaman. Hasil kosong tidak disimpan, jadi membuka menu lagi mencoba ulang.
  const qualities = new Map();
  const loading = new Set();
  const failed = new Set();

  function render() {
    entries = menuEntries(media, qualities);
    const status = menuStatus(media, loading, failed);
    const hint = document.createElement("div");
    hint.className = "hint";
    hint.setAttribute("role", "status");
    if (status.busy) hint.dataset.busy = "";
    hint.textContent = status.hint;
    menu.replaceChildren(hint);
    for (const entry of entries) {
      const item = document.createElement("button");
      item.type = "button";
      const kind = document.createElement("span");
      kind.textContent = describeEntry(entry);
      item.append(kind);
      // `aria-disabled`, bukan `disabled`: klik pada tombol `disabled` tidak menjadi event `click`,
      // jadi perisai tidak bisa menahannya dari skrip iklan.
      if (status.busy) item.setAttribute("aria-disabled", "true");
      else item.odActivate = () => pick(entry);
      menu.append(item);
    }
  }

  // Hanya saat menu dibuka: tiap permintaan menjalankan pengambilan info video di app.
  function requestQualities() {
    for (const { url, kind } of media) {
      if (kind !== "page" || qualities.has(url) || loading.has(url)) continue;
      loading.add(url);
      failed.delete(url);
      loadQualities(url)
        .catch(() => [])
        .then((list) => {
          loading.delete(url);
          if (list.length > 0) qualities.set(url, list);
          else failed.add(url);
          render();
        });
    }
    render();
  }

  const closeMenu = () => {
    menu.hidden = true;
  };
  let flashTimer = 0;
  const flash = (text, state) => {
    clearTimeout(flashTimer);
    label.textContent = text;
    pill.dataset.state = state ?? "";
    if (state) {
      flashTimer = setTimeout(() => {
        label.textContent = pillLabel(media);
        delete pill.dataset.state;
        flashTimer = 0;
      }, 2200);
    }
  };

  async function pick(entry) {
    closeMenu();
    flash("Sending…");
    const ok = await onPick(entry).catch(() => false);
    flash(ok ? "Sent ✓" : "Failed", ok ? "ok" : "bad");
  }

  pill.odActivate = () => {
    if (entries.length === 1) return pick(entries[0]);
    menu.hidden = !menu.hidden;
    if (!menu.hidden) requestQualities();
  };

  return {
    host,
    close: closeMenu,
    get menuOpen() {
      return !menu.hidden;
    },
    /** Lebar tombol saat tampil, untuk menaruhnya rata kanan di video. */
    get width() {
      return root.querySelector(".bar").offsetWidth || PILL.width;
    },
    setEntries(ranked) {
      media = ranked;
      // Teks status ("Sending…", "Sent ✓") tidak ditimpa sampai selesai.
      if (!pill.dataset.state && label.textContent !== "Sending…") label.textContent = pillLabel(media);
      render();
      if (!menu.hidden) requestQualities();
    },
  };
}

/** Jalankan tombol melayang di frame ini. Aman dipanggil sekali per frame. */
export function startOverlay() {
  if (window[Symbol.for("opendownloader.overlay")]) return;
  window[Symbol.for("opendownloader.overlay")] = true;

  let enabled = DEFAULT_SETTINGS.showOverlay;
  chrome.storage.sync.get({ showOverlay: DEFAULT_SETTINGS.showOverlay }).then((s) => {
    enabled = s.showOverlay;
  });
  chrome.storage.onChanged.addListener((changes) => {
    if (changes.showOverlay) {
      enabled = changes.showOverlay.newValue ?? DEFAULT_SETTINGS.showOverlay;
      if (!enabled) hide();
    }
  });

  let ui;
  let video = null;
  let ranked = [];
  let signature = "";
  let lastFetch = 0;
  let hideTimer = 0;
  let overHost = false;
  // Tombol yang ditutup tetap tersembunyi sampai pindah halaman/video (URL berubah).
  let dismissedAt = null;

  const viewport = () => ({ width: document.documentElement.clientWidth || innerWidth, height: document.documentElement.clientHeight || innerHeight });
  const isDismissed = () => dismissedAt === location.href;

  function ensureUi() {
    if (ui) return ui;
    ui = createUi(async (entry) => {
      const reply = await chrome.runtime.sendMessage(buildDownloadMediaMessage({ entry }));
      return reply?.ok === true;
    }, async (url) => {
      const reply = await chrome.runtime.sendMessage({ type: "formats", url });
      return parseQualities({ ok: true, formats: reply?.formats });
    }, () => {
      dismissedAt = location.href;
      overHost = false;
      hide();
    });
    // Diisi content.js; klik pada tombol hanya sampai lewat sana.
    const shield = globalThis.opendownloaderShield;
    shield.host = ui.host;
    shield.activate = (path) => path.find((node) => node.odActivate)?.odActivate();
    ui.host.addEventListener("mouseenter", () => {
      overHost = true;
      clearTimeout(hideTimer);
    });
    ui.host.addEventListener("mouseleave", () => {
      overHost = false;
      if (document.fullscreenElement) scheduleHide();
    });
    return ui;
  }

  function place() {
    if (!video || !ui) return;
    const rect = video.getBoundingClientRect();
    if (!isEligibleVideo(rect) || !visibleRect(rect, viewport())) return hide();
    // Layar penuh: elemen di luar elemen layar-penuh tidak tampil, jadi tombol ikut masuk ke sana.
    const parent = document.fullscreenElement ?? document.documentElement;
    if (ui.host.parentNode !== parent) parent.append(ui.host);
    // Ditampilkan dulu supaya lebarnya (mengikuti teks) bisa diukur.
    ui.host.dataset.open = "";
    const { left, top } = pillPosition(rect, viewport(), { width: ui.width, height: PILL.height });
    ui.host.style.left = `${left}px`;
    ui.host.style.top = `${top}px`;
    keepOnTop(ui.host, { x: left + ui.width / 2, y: top + PILL.height / 2 }, document);
  }

  function hide() {
    clearTimeout(hideTimer);
    video = null;
    if (ui) {
      ui.close();
      delete ui.host.dataset.open;
      if (ui.host.matches(":popover-open")) ui.host.hidePopover();
    }
  }

  function scheduleHide() {
    clearTimeout(hideTimer);
    hideTimer = setTimeout(() => {
      if (!overHost && !(ui && ui.menuOpen)) hide();
    }, HIDE_DELAY_MS);
  }

  async function refreshMedia(target) {
    if (Date.now() - lastFetch < REFRESH_MS && ranked.length > 0) return;
    lastFetch = Date.now();
    const reply = await chrome.runtime.sendMessage({ type: "media" }).catch(() => undefined);
    ranked = rankMedia(reply?.media ?? [], target.currentSrc);
  }

  /** Menu hanya digambar ulang kalau isinya berubah, supaya klik tidak hilang saat disegarkan. */
  function syncEntries() {
    const next = JSON.stringify(ranked.map((e) => [e.url, e.kind, e.size, e.type]));
    if (next === signature) return;
    signature = next;
    ensureUi().setEntries(ranked);
  }

  async function show(target) {
    if (isDismissed()) return;
    clearTimeout(hideTimer);
    video = target;
    await refreshMedia(target);
    if (video !== target || isDismissed()) return;
    if (ranked.length === 0) return hide();
    syncEntries();
    place();
  }

  const isShown = (element) => getComputedStyle(element).visibility !== "hidden";

  /** Tampilkan tombol tanpa menunggu mouse. Video yang dipilih lewat mouse dipertahankan. */
  function scan() {
    if (!enabled || document.visibilityState !== "visible" || document.fullscreenElement) return;
    if (ui?.menuOpen || overHost) return;
    if (isDismissed()) return;
    const videos = [...document.querySelectorAll("video")].filter(isShown);
    const rects = videos.map((element) => element.getBoundingClientRect());
    const current = videos.indexOf(video);
    const index = current >= 0 && pickVideo([rects[current]], viewport()) === 0 ? current : pickVideo(rects, viewport());
    if (index < 0) return hide();
    show(videos[index]);
  }
  setInterval(() => {
    // Ekstensi dimuat ulang: konteks lama tidak bisa lagi bicara ke service worker.
    if (chrome.runtime?.id) scan();
  }, SCAN_MS);

  let pending = false;
  document.addEventListener(
    "mousemove",
    (event) => {
      if (!enabled || pending) return;
      pending = true;
      requestAnimationFrame(() => {
        pending = false;
        const under = document.elementsFromPoint(event.clientX, event.clientY).find((el) => el instanceof HTMLVideoElement);
        if (under && isEligibleVideo(under.getBoundingClientRect())) {
          show(under);
          if (document.fullscreenElement) scheduleHide();
        }
      });
    },
    { capture: true, passive: true },
  );
  addEventListener("scroll", () => video && place(), { capture: true, passive: true });
  addEventListener("resize", () => video && place(), { passive: true });
  document.addEventListener("fullscreenchange", () => (document.fullscreenElement ? hide() : scan()));
  document.addEventListener(
    "mousedown",
    (event) => {
      if (ui?.menuOpen && !event.composedPath().includes(ui.host)) ui.close();
    },
    { capture: true },
  );
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && ui?.menuOpen) ui.close();
  });
}
