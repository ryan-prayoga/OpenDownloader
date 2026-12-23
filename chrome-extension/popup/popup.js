import { AUDIO_FORMATS, DEFAULT_SETTINGS, audioVariant, buildDownloadMediaMessage, describeSendFailure, formatSize, mediaExtension, parseQualities, qualityVariant } from "../lib/rules.js";

const $ = (id) => document.getElementById(id);

// Langkah yang sama dengan panduan di README dan tombol di Settings aplikasi.
const SETUP = "Open OpenDownloader, go to Settings > Browser Integration and click “Set Up Browser Connection”.";

const STATES = {
  CONNECTED: { tone: "ok", title: "Connected", detail: (r) => `OpenDownloader ${r.appVersion ?? ""} is running.` },
  APP_NOT_RUNNING: { tone: "warn", title: "OpenDownloader is not running", detail: () => "It will be opened automatically when a download is captured." },
  HOST_NOT_INSTALLED: { tone: "bad", title: "Browser not connected yet", detail: () => `${SETUP} Then check again.` },
  HOST_FORBIDDEN: { tone: "bad", title: "OpenDownloader refused this extension", detail: () => `Use the extension from the OpenDownloader releases page. ${SETUP}` },
  HOST_EXITED: { tone: "bad", title: "The connection stopped unexpectedly", detail: () => `${SETUP} Then check again.` },
  UNKNOWN: { tone: "bad", title: "Cannot reach OpenDownloader", detail: (r) => r.detail ?? "Unknown error." },
};

function render(response) {
  const state = STATES[response?.state] ?? STATES.UNKNOWN;
  $("dot").className = `dot ${state.tone}`;
  $("status-title").textContent = state.title;
  $("status-detail").textContent = state.detail(response ?? {});
}

async function refresh() {
  $("status-title").textContent = "Checking…";
  $("status-detail").textContent = "";
  $("dot").className = "dot";
  render(await chrome.runtime.sendMessage({ type: "status" }));
}

function shortUrl(raw) {
  try {
    const url = new URL(raw);
    return `${url.hostname}${url.pathname}`;
  } catch {
    return raw;
  }
}

function renderMedia(tab, media) {
  const section = $("media");
  const list = $("media-list");
  list.replaceChildren();
  section.hidden = media.length === 0;
  for (const entry of media) {
    const item = document.createElement("li");
    const kind = document.createElement("span");
    kind.className = `kind ${entry.kind}`;
    kind.textContent = entry.kind === "file" ? mediaExtension(entry.type, entry.url).toUpperCase() : entry.kind === "page" ? "VIDEO" : entry.kind.toUpperCase();
    const url = document.createElement("span");
    url.className = "url";
    url.textContent = entry.kind === "page" ? `Best quality · ${shortUrl(entry.url)}` : entry.size ? `${formatSize(entry.size)} · ${shortUrl(entry.url)}` : shortUrl(entry.url);
    url.title = entry.url;
    // Alasan kegagalan terakhir, di bawah tombol; kosong selama tidak ada masalah.
    const failure = document.createElement("p");
    failure.className = "failure";
    failure.setAttribute("role", "alert");
    const makeButton = (label, target) => {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = label;
      button.addEventListener("click", async () => {
        button.disabled = true;
        button.textContent = "Sending…";
        failure.textContent = "";
        const message = buildDownloadMediaMessage({ tabId: tab.id, entry: target, title: tab.title });
        const reply = await chrome.runtime.sendMessage(message).catch((error) => ({ ok: false, error: error?.message }));
        if (reply?.ok) {
          button.textContent = "Sent ✓";
          return;
        }
        button.disabled = false;
        button.textContent = label;
        failure.textContent = `Not sent: ${describeSendFailure(reply?.error)}`;
      });
      return button;
    };
    const buttons = [makeButton("Download", entry)];
    const actions = document.createElement("div");
    actions.className = "actions";
    item.append(kind, url, actions);
    // Halaman video juga bisa diunduh sebagai audio saja.
    if (entry.kind === "page") {
      for (const format of AUDIO_FORMATS) buttons.push(makeButton(format.toUpperCase(), audioVariant(entry, format)));
      item.classList.add("page");
      const qualities = document.createElement("div");
      qualities.className = "qualities loading";
      qualities.setAttribute("role", "status");
      qualities.textContent = "Loading qualities…";
      item.append(qualities);
      // Dikunci sampai daftar kualitas datang (atau gagal), supaya jelas masih memuat.
      for (const button of buttons) button.disabled = true;
      loadQualities(tab, entry, qualities, makeButton).finally(() => {
        for (const button of buttons) button.disabled = false;
      });
    }
    actions.append(...buttons);
    item.append(failure);
    list.append(item);
  }
}

async function loadQualities(tab, entry, container, makeButton) {
  const reply = await chrome.runtime.sendMessage({ type: "formats", tabId: tab.id, url: entry.url }).catch(() => undefined);
  const list = parseQualities({ ok: true, formats: reply?.formats });
  container.classList.remove("loading");
  if (list.length === 0) {
    container.textContent = "Quality list unavailable";
    return;
  }
  container.replaceChildren(
    ...list.map((q) => makeButton(q.sizeBytes ? `${q.label} · ~${formatSize(q.sizeBytes)}` : q.label, qualityVariant(entry, q))),
  );
}

async function loadMedia() {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  if (!tab?.id) return;
  const reply = await chrome.runtime.sendMessage({ type: "media", tabId: tab.id });
  renderMedia(tab, reply?.media ?? []);
}

async function init() {
  const settings = { ...DEFAULT_SETTINGS, ...(await chrome.storage.sync.get(DEFAULT_SETTINGS)) };
  for (const key of ["enabled", "captureAll", "showOverlay"]) {
    const box = $(key);
    box.checked = settings[key];
    box.addEventListener("change", () => chrome.storage.sync.set({ [key]: box.checked }));
  }
  $("recheck").addEventListener("click", refresh);
  refresh();
  loadMedia();
}

init();
