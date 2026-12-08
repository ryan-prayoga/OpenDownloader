// Content script tipis: memasang perisai klik, lalu memuat tombol melayang (lib/overlay.js) lewat URL
// dinamis. Content script klasik tidak bisa `import` statis, dan logikanya harus bisa dites dengan `node --test`.

// Perisai klik. Skrip iklan (pop-under) menangkap klik di `window`/`document` lalu membuka tab baru.
// Perisai ini harus terdaftar sinkron di `document_start`, sebelum skrip halaman, supaya klik pada
// tombol kita berhenti di sini dan tidak pernah sampai ke mereka. Karena event tidak diteruskan,
// aksinya dijalankan dari sini; klik buatan skrip halaman (`isTrusted` palsu) tidak diteruskan.
(() => {
  const shield = (globalThis.opendownloaderShield = { host: null, activate: null });
  const guard = (event) => {
    if (!shield.host) return;
    const path = event.composedPath();
    if (!path.includes(shield.host)) return;
    event.stopImmediatePropagation();
    if (event.type !== "click") return;
    event.preventDefault();
    if (event.isTrusted) shield.activate?.(path);
  };
  const types = ["pointerdown", "pointerup", "mousedown", "mouseup", "click", "dblclick", "auxclick", "contextmenu", "touchstart", "touchend"];
  for (const type of types) window.addEventListener(type, guard, { capture: true, passive: type.startsWith("touch") });
})();

// Di tab berkas media yang dibuka langsung (mis. URL `.mp4`), Chrome membangun halaman pemutarnya
// sendiri dan membatalkan muatan yang dimulai saat `document_start`, termasuk import ini. Kalau gagal,
// tunggu halaman selesai dimuat lalu coba sekali lagi lewat URL lain: browser boleh menyimpan impor
// yang gagal untuk URL yang sama.
async function loadOverlay(importModule, pageLoaded) {
  const url = chrome.runtime.getURL("lib/overlay.js");
  try {
    return await importModule(url);
  } catch {
    await pageLoaded();
    return importModule(`${url}?retry`);
  }
}

function pageLoaded() {
  if (document.readyState === "complete") return Promise.resolve();
  return new Promise((resolve) => window.addEventListener("load", resolve, { once: true }));
}

(async () => {
  try {
    const { startOverlay } = await loadOverlay((url) => import(url), pageLoaded);
    startOverlay();
  } catch (error) {
    console.debug("[OpenDownloader] tombol melayang tidak aktif:", error);
  }
})();
