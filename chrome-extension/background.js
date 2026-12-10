// Service worker OpenDownloader (MV3): mengambil alih unduhan yang cocok, menu konteks, dan
// status koneksi untuk popup. Semua keputusan ada di lib/rules.js (dites dengan `node --test`).
//
// Alur: Chrome -> onDeterminingFilename -> sendNativeMessage -> opendownloader-host -> soket UNIX -> app.
// Kalau host atau app tidak bisa dihubungi, unduhan dibiarkan lanjut di Chrome (tidak pernah hilang).

import {
  DEFAULT_SETTINGS, HOST_NAME, addMedia, buildAddMessage, buildListMessage, classifyMedia, cookieHeader, createReplayGuard,
  describeHostError, downloadUrl,
  headerValue, isPageUrl, mediaContentType, mediaFileName, parseQualities, responseSize, shouldIntercept, withPageEntry,
} from "./lib/rules.js";

const MENU_LINK = "opendownloader-link";
const MENU_MEDIA = "opendownloader-media";

async function loadSettings() {
  return { ...DEFAULT_SETTINGS, ...(await chrome.storage.sync.get(DEFAULT_SETTINGS)) };
}

/** Kirim satu pesan ke host dan tunggu satu balasan. Tidak pernah melempar. */
async function sendToHost(message) {
  try {
    const reply = await chrome.runtime.sendNativeMessage(HOST_NAME, message);
    return { ok: reply?.ok === true, reply };
  } catch (error) {
    return { ok: false, error: describeHostError(error?.message), detail: error?.message };
  }
}

async function sessionCookies(url, incognito) {
  if (incognito) return undefined;
  try {
    return cookieHeader(await chrome.cookies.getAll({ url }));
  } catch {
    return undefined; // tanpa cookie: unduhan publik tetap jalan
  }
}

async function handOff({ url, filename, referrer, incognito, audioFormat, maxHeight }) {
  const cookies = await sessionCookies(url, incognito);
  return sendToHost(buildAddMessage({ url, filename, referrer, cookies, userAgent: navigator.userAgent, audioFormat, maxHeight }));
}

const FORMATS_TTL_MS = 10 * 60 * 1000;
const formatCache = new Map();

/** Kualitas asli satu halaman video. Hanya hasil berisi yang disimpan sementara. */
async function listQualities(url, incognito) {
  const key = `${incognito ? "private" : "normal"} ${url}`;
  const cached = formatCache.get(key);
  if (cached && Date.now() - cached.time < FORMATS_TTL_MS) return cached.formats;
  const result = await sendToHost(buildListMessage({ url, cookies: await sessionCookies(url, incognito) }));
  const formats = parseQualities(result.reply);
  if (formats.length > 0) formatCache.set(key, { formats, time: Date.now() });
  else console.warn("[OpenDownloader] daftar kualitas tidak tersedia:", result.error ?? result.reply?.error);
  return formats;
}

function flash(text, color, tabId) {
  const scope = tabId === undefined ? {} : { tabId };
  chrome.action.setBadgeBackgroundColor({ color, ...scope });
  chrome.action.setBadgeText({ text, ...scope });
  if (tabId === undefined) setTimeout(() => chrome.action.setBadgeText({ text: "" }), 3000);
}

// ---------------------------------------------------------------- unduhan

const replayGuard = createReplayGuard();
chrome.webRequest.onBeforeRequest.addListener(
  (details) => {
    replayGuard.note(details);
  },
  { urls: ["<all_urls>"], types: ["main_frame", "sub_frame", "xmlhttprequest", "other"] },
);

chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
  (async () => {
    if (!shouldIntercept(item, await loadSettings())) return suggest();
    const url = downloadUrl(item);
    if (!replayGuard.canReplay(url)) return suggest();

    const result = await handOff({ url, filename: item.filename, referrer: item.referrer, incognito: item.incognito });
    if (!result.ok) {
      console.warn("[OpenDownloader] gagal mengalihkan, Chrome yang mengunduh:", result.error ?? result.reply?.error);
      flash("!", "#c62828");
      return suggest();
    }
    await chrome.downloads.cancel(item.id);
    await chrome.downloads.erase({ id: item.id });
    flash("OK", "#2e7d32");
  })().catch((error) => {
    console.error("[OpenDownloader]", error);
    suggest();
  });
  return true; // suggest() dipanggil secara asinkron
});

// ---------------------------------------------------------------- menu konteks

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({ id: MENU_LINK, title: "Download with OpenDownloader", contexts: ["link"] });
    chrome.contextMenus.create({ id: MENU_MEDIA, title: "Download Media with OpenDownloader", contexts: ["video", "audio"] });
  });
});

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const url = info.menuItemId === MENU_MEDIA ? info.srcUrl : info.linkUrl;
  if (!/^https?:\/\//i.test(url ?? "")) return flash("!", "#c62828", tab?.id); // mis. blob: tidak bisa diunduh ulang
  const result = await handOff({ url, referrer: info.pageUrl ?? tab?.url, incognito: tab?.incognito });
  result.ok ? flash("OK", "#2e7d32", tab?.id) : flash("!", "#c62828", tab?.id);
});

// ---------------------------------------------------------------- status untuk popup

chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  if (message?.type !== "status") return false;
  (async () => {
    const result = await sendToHost({ action: "PING" });
    if (!result.ok) return sendResponse({ state: result.error ?? "UNKNOWN", detail: result.detail });
    const { appRunning, appVersion, hostVersion } = result.reply;
    sendResponse({ state: appRunning ? "CONNECTED" : "APP_NOT_RUNNING", appVersion, hostVersion });
  })();
  return true;
});

// ---------------------------------------------------------------- sniffer media (HLS/DASH/file langsung)

const mediaKey = (tabId) => `media:${tabId}`;
const queues = new Map();

/** Baca-ubah-tulis daftar media satu tab secara berurutan supaya update bersamaan tidak saling menimpa. */
function withMedia(tabId, update) {
  const previous = queues.get(tabId) ?? Promise.resolve();
  const next = previous.then(async () => {
    const stored = (await chrome.storage.session.get(mediaKey(tabId)))[mediaKey(tabId)] ?? [];
    const list = update(stored);
    if (list === undefined) return stored;
    if (list.length === 0) await chrome.storage.session.remove(mediaKey(tabId));
    else await chrome.storage.session.set({ [mediaKey(tabId)]: list });
    chrome.action.setBadgeBackgroundColor({ color: "#0a84ff", tabId }).catch(() => {});
    chrome.action.setBadgeText({ text: list.length ? String(list.length) : "", tabId }).catch(() => {});
    return list;
  });
  queues.set(tabId, next.catch(() => {}));
  return next;
}

const mediaRequests = { urls: ["<all_urls>"], types: ["xmlhttprequest", "media", "other"] };
const requestReferrers = new Map();

chrome.webRequest.onSendHeaders.addListener((details) => {
  if (details.tabId < 0) return;
  // null berarti Chrome memang tidak mengirim Referer, misalnya karena Referrer-Policy.
  requestReferrers.set(details.requestId, headerValue(details.requestHeaders, "referer") ?? null);
}, mediaRequests, ["requestHeaders", "extraHeaders"]);

function forgetReferrer({ requestId }) {
  requestReferrers.delete(requestId);
}
chrome.webRequest.onBeforeRedirect.addListener(forgetReferrer, mediaRequests);
chrome.webRequest.onCompleted.addListener(forgetReferrer, mediaRequests);
chrome.webRequest.onErrorOccurred.addListener(forgetReferrer, mediaRequests);

chrome.webRequest.onHeadersReceived.addListener(
  (details) => {
    if (details.tabId < 0) return;
    const referrer = requestReferrers.get(details.requestId);
    forgetReferrer(details);
    if (details.statusCode < 200 || details.statusCode >= 300) return;
    const contentType = mediaContentType({
      url: details.url,
      contentType: headerValue(details.responseHeaders, "content-type"),
      disposition: headerValue(details.responseHeaders, "content-disposition"),
    });
    const size = responseSize(details.responseHeaders);
    const kind = classifyMedia({ url: details.url, contentType, size });
    if (kind) withMedia(details.tabId, (list) => {
      const previous = list.find((entry) => entry.url === details.url);
      const entry = { url: details.url, kind, time: Date.now(), size, type: contentType };
      // Respons dari cache bisa terlihat tanpa event request yang bersesuaian.
      const observed = referrer === undefined ? previous?.referrer : referrer;
      if (observed !== undefined) entry.referrer = observed;
      return addMedia(list, entry);
    });
  },
  mediaRequests,
  ["responseHeaders"],
);

// Halaman video (YouTube dll.) masuk daftar sebagai entri `page` yang diunduh yt-dlp. Navigasi penuh
// mengosongkan daftar; pindah video di dalam situs (SPA) hanya mengganti entri halamannya.
chrome.tabs.onUpdated.addListener((tabId, changeInfo) => {
  if (!changeInfo.url) return;
  const fresh = changeInfo.status === "loading";
  withMedia(tabId, (list) => withPageEntry(fresh ? [] : list, changeInfo.url));
});
chrome.tabs.onRemoved.addListener((tabId) => {
  withMedia(tabId, () => []).finally(() => queues.delete(tabId));
});

// Popup mengirim `tabId` sendiri; content script (tombol melayang) tidak tahu tab-nya, jadi dipakai `sender.tab`.
chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  const tabId = message?.tabId ?? sender?.tab?.id;
  if (message?.type === "media" && tabId !== undefined) {
    // Tab yang dibuka sebelum ekstensi aktif belum punya entri halaman; lengkapi dari URL tab sekarang.
    chrome.tabs
      .get(tabId)
      .catch(() => undefined)
      .then((tab) => withMedia(tabId, (list) => (tab?.url ? withPageEntry(list, tab.url) : undefined)))
      .then((media) => sendResponse({ media }));
    return true;
  }
  if (message?.type === "formats" && tabId !== undefined && isPageUrl(message.url ?? "")) {
    (async () => {
      const tab = await chrome.tabs.get(tabId).catch(() => undefined);
      sendResponse({ formats: await listQualities(message.url, tab?.incognito ?? true) });
    })();
    return true;
  }
  if (message?.type === "download-media" && tabId !== undefined) {
    (async () => {
      const tab = await chrome.tabs.get(tabId).catch(() => undefined);
      const media = await withMedia(tabId, () => undefined);
      const observed = media.find((entry) => entry.url === message.url && entry.kind !== "page")?.referrer;
      const result = await handOff({
        url: message.url,
        filename: mediaFileName(message.title ?? tab?.title, message.kind, {
          contentType: message.contentType, url: message.url, audioFormat: message.audioFormat,
        }),
        referrer: observed === undefined ? (sender.tab ? sender.url ?? tab?.url : tab?.url) : observed,
        incognito: tab?.incognito,
        audioFormat: message.kind === "page" ? message.audioFormat : undefined,
        maxHeight: message.kind === "page" ? message.maxHeight : undefined,
      });
      result.ok ? flash("OK", "#2e7d32", tabId) : flash("!", "#c62828", tabId);
      sendResponse({ ok: result.ok, error: result.error ?? result.reply?.error?.message });
    })();
    return true;
  }
  return false;
});
