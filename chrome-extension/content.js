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

(async () => {
  try {
    const { startOverlay } = await import(chrome.runtime.getURL("lib/overlay.js"));
    startOverlay();
  } catch (error) {
    console.debug("[OpenDownloader] tombol melayang tidak aktif:", error);
  }
})();
