// Content script tipis: memuat modul tombol melayang (lib/overlay.js) lewat URL dinamis.
// Content script klasik tidak bisa `import` statis, dan logikanya harus bisa dites dengan `node --test`.
(async () => {
  try {
    const { startOverlay } = await import(chrome.runtime.getURL("lib/overlay.js"));
    startOverlay();
  } catch (error) {
    console.debug("[OpenDownloader] tombol melayang tidak aktif:", error);
  }
})();
