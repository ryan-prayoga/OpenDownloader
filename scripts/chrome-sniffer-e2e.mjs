// Uji ujung-ke-ujung sniffer HLS di Chrome TERPISAH (headless, profil sementara) lewat DevTools Protocol
// pada pipe. Tidak menyentuh Chrome yang sedang Anda pakai.
//
// Pakai: [E2E_KIND=hls|dash|file|page|iframe] node scripts/chrome-sniffer-e2e.mjs <port-server-uji> [<folder-ekstensi>]
//   page: tidak butuh server luar. Skrip menyajikan halaman `streamable.com/e2e` sendiri (nama
//   itu dipetakan ke 127.0.0.1 hanya di Chrome sementara) dan memeriksa entri halaman yt-dlp.
//   Argumen port diabaikan; tombol tidak diklik supaya tidak ada unduhan yt-dlp ke app Anda.
//   iframe: server dan native host uji disediakan skrip. Tidak menghubungi aplikasi terpasang.
//
// Server uji harus menyajikan halaman uji yang memuat manifest lewat fetch:
//   hls  (default): /test.html     -> /index.m3u8
//   dash:           /test-dash.html -> /manifest.mpd
//   file:           /test-file.html -> /clip.mp4 (elemen <video>, MP4 progresif seperti TikTok)
// Skrip memeriksa: (1) playlist terdeteksi dan masuk daftar tab, (2) badge jumlah, (3) status host
// dari popup, (4) tombol Download (pesan `download-media`) benar-benar menyampaikan ke app.
import { spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const EXPECTED_ID = "jolkcoggmnijojigdpimplhfplkiifno";
const kind = process.env.E2E_KIND ?? "hls";
if (!["hls", "dash", "file", "page", "iframe"].includes(kind)) {
  console.error("E2E_KIND harus hls, dash, file, page, atau iframe");
  process.exit(2);
}
const PAGE = { hls: "/test.html", dash: "/test-dash.html", file: "/test-file.html", page: "/e2e" }[kind];
const MANIFEST = { hls: "/index.m3u8", dash: "/manifest.mpd", file: "/clip.mp4", page: "/e2e" }[kind];
let port = process.argv[2];
let pageServer;
if (kind === "page" || kind === "iframe") {
  const { createServer } = await import("node:http");
  pageServer = createServer((req, res) => {
    if (kind === "iframe") {
      const iframeOrigin = "http://player.test:" + pageServer.address().port;
      if (req.url === "/embed") {
        res.setHeader("content-type", "text/html");
        return res.end(`<script>
          fetch("/video.m3u8").then(r => r.text());
          fetch("/private.m3u8", { referrerPolicy: "no-referrer" }).then(r => r.text());
        </script>`);
      }
      if (req.url.endsWith(".m3u8")) {
        const expected = req.url === "/video.m3u8" ? iframeOrigin + "/embed" : undefined;
        res.statusCode = req.headers.referer === expected ? 200 : 403;
        res.setHeader("content-type", "application/vnd.apple.mpegurl");
        return res.end("#EXTM3U\n#EXT-X-ENDLIST\n");
      }
      res.setHeader("content-type", "text/html");
      return res.end('<iframe src="' + iframeOrigin + '/embed"></iframe>');
    }
    res.setHeader("content-type", "text/html");
    res.end('<!doctype html><title>Me at the zoo - Streamable</title><body style="margin:0"><video id="v" style="width:640px;height:360px;background:#222"></video><div id="out">ready</div>');
  });
  await new Promise((r) => pageServer.listen(0, "127.0.0.1", r));
  port = String(pageServer.address().port);
}
if (!port) {
  console.error("pakai: node scripts/chrome-sniffer-e2e.mjs <port-server-uji> [<folder-ekstensi>]");
  process.exit(2);
}
const extensionDir = resolve(process.argv[3] ?? join(dirname(fileURLToPath(import.meta.url)), "..", "chrome-extension"));
const profile = mkdtempSync(join(tmpdir(), "odl-chrome-e2e-"));

// Profil sementara tidak mewarisi manifest native messaging host; salin yang dipasang install-native-host.sh.
const hostManifest = join(homedir(), "Library/Application Support/Google/Chrome/NativeMessagingHosts/com.opendownloader.chrome_host.json");
if (kind === "iframe") {
  const host = join(profile, "test-host");
  const hostDirectory = join(profile, "NativeMessagingHosts");
  mkdirSync(hostDirectory, { recursive: true });
  // Host lokal membaca pesan ADD_DOWNLOAD sungguhan dan mencoba ulang request ke server uji.
  writeFileSync(host, "#!" + process.execPath + "\n" + `
    const fs = require("node:fs");
    function read(size) {
      const data = Buffer.alloc(size);
      for (let offset = 0; offset < size;) {
        const count = fs.readSync(0, data, offset, size - offset);
        if (!count) throw new Error("pesan tidak lengkap");
        offset += count;
      }
      return data;
    }
    async function run() {
      const message = JSON.parse(read(read(4).readUInt32LE()));
      if (message.action === "PING") return { ok: true, appVersion: "test" };
      const { url, referrer } = message.payload;
      const media = new URL(url);
      if (message.action !== "ADD_DOWNLOAD" || media.origin !== "http://player.test:${port}") {
        throw new Error("permintaan di luar server uji");
      }
      const response = await fetch("http://127.0.0.1:${port}" + media.pathname, {
        headers: referrer ? { Referer: referrer } : {},
      });
      await response.text();
      return { ok: response.ok, error: response.ok ? undefined : { message: "HTTP " + response.status } };
    }
    run().catch(error => ({ ok: false, error: { message: error.message } })).then(reply => {
      const body = Buffer.from(JSON.stringify(reply));
      const size = Buffer.alloc(4);
      size.writeUInt32LE(body.length);
      fs.writeSync(1, Buffer.concat([size, body]));
    });
  `, { mode: 0o700 });
  writeFileSync(join(hostDirectory, "com.opendownloader.chrome_host.json"), JSON.stringify({
    name: "com.opendownloader.chrome_host", description: "OpenDownloader test host", path: host,
    type: "stdio", allowed_origins: ["chrome-extension://" + EXPECTED_ID + "/"],
  }));
} else if (existsSync(hostManifest)) {
  mkdirSync(join(profile, "NativeMessagingHosts"), { recursive: true });
  copyFileSync(hostManifest, join(profile, "NativeMessagingHosts", "com.opendownloader.chrome_host.json"));
} else {
  console.warn("PERINGATAN manifest host belum terpasang; jalankan scripts/install-native-host.sh");
}

const chrome = spawn(
  CHROME,
  [
    `--user-data-dir=${profile}`, "--headless=new", "--remote-debugging-pipe", "--enable-unsafe-extension-debugging",
    "--no-first-run", "--no-default-browser-check", "--disable-sync",
    ...(kind === "page" ? ["--host-resolver-rules=MAP streamable.com 127.0.0.1"] : []),
    ...(kind === "iframe" ? ["--host-resolver-rules=MAP player.test 127.0.0.1", "--no-proxy-server"] : []),
    "about:blank",
  ],
  { stdio: ["ignore", "ignore", "ignore", "pipe", "pipe"] },
);
const [toChrome, fromChrome] = [chrome.stdio[3], chrome.stdio[4]];

let nextId = 1;
const pending = new Map();
let buffer = "";
fromChrome.on("data", (chunk) => {
  buffer += chunk.toString("utf8");
  let end;
  while ((end = buffer.indexOf("\0")) >= 0) {
    const message = JSON.parse(buffer.slice(0, end));
    buffer = buffer.slice(end + 1);
    if (message.id) pending.get(message.id)?.(message);
    else if (process.env.E2E_DEBUG && /^(Runtime\.(consoleAPICalled|exceptionThrown)|Log\.entryAdded)$/.test(message.method)) {
      console.log("EVENT", message.method, JSON.stringify(message.params).slice(0, 400));
    }
  }
});

function send(method, params = {}, sessionId) {
  const id = nextId++;
  return new Promise((resolveCall, reject) => {
    const timer = setTimeout(() => reject(new Error(`timeout: ${method}`)), 20000);
    pending.set(id, (message) => {
      clearTimeout(timer);
      message.error ? reject(new Error(`${method}: ${message.error.message}`)) : resolveCall(message.result);
    });
    toChrome.write(`${JSON.stringify({ id, method, params, sessionId })}\0`);
  });
}

class SkipRest extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
const check = (ok, what, detail) => {
  console.log(`${ok ? "OK  " : "GAGAL"} ${what}${detail === undefined ? "" : `: ${JSON.stringify(detail)}`}`);
  if (!ok) failures.push(what);
};

async function attach(targetId) {
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  return sessionId;
}

async function evaluate(sessionId, expression) {
  const result = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true }, sessionId);
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? "evaluate gagal");
  return result.result.value;
}

async function serviceWorkerSession(extensionId) {
  for (let i = 0; i < 40; i += 1) {
    const { targetInfos } = await send("Target.getTargets");
    const sw = targetInfos.find((t) => t.type === "service_worker" && t.url.startsWith(`chrome-extension://${extensionId}/`));
    if (sw) return attach(sw.targetId);
    await sleep(250);
  }
  throw new Error("service worker ekstensi tidak ditemukan");
}

try {
  const { id } = await send("Extensions.loadUnpacked", { path: extensionDir });
  check(id === EXPECTED_ID, "ID ekstensi sama dengan ID di manifest host", id);

  // Service worker harus sudah hidup dan listener-nya terpasang sebelum halaman memuat playlist.
  const sw = await serviceWorkerSession(id);
  console.log("INFO service worker aktif:", await evaluate(sw, "chrome.runtime.id + ' ' + chrome.runtime.getManifest().version"));

  // 1. Halaman uji memuat playlist lewat fetch, seperti hls.js.
  const { targetId: pageTarget } = await send("Target.createTarget", { url: "about:blank" });
  const page = await attach(pageTarget);
  await send("Page.enable", {}, page);
  if (process.env.E2E_DEBUG) {
    await send("Runtime.enable", {}, page);
    await send("Log.enable", {}, page);
  }
  const origin = kind === "page" ? `http://streamable.com:${port}` : `http://127.0.0.1:${port}`;
  if (kind === "iframe") {
    await send("Page.navigate", { url: origin }, page);
    let media;
    let tabId;
    for (let i = 0; i < 20; i += 1) {
      const stored = await evaluate(sw, "chrome.storage.session.get(null)");
      const [key, list] = Object.entries(stored).find(([k]) => k.startsWith("media:")) ?? [];
      if (list?.length === 2) {
        media = list;
        tabId = Number(key.split(":")[1]);
        break;
      }
      await sleep(250);
    }
    if (!media) throw new Error("dua manifest dari iframe tidak terdeteksi");

    const player = "http://player.test:" + port;
    const popup = await attach((await send("Target.createTarget", {
      url: `chrome-extension://${id}/popup/popup.html`,
    })).targetId);
    for (let i = 0; i < 20; i += 1) {
      if (await evaluate(popup, "typeof chrome.runtime?.sendMessage === 'function'")) break;
      await sleep(250);
    }
    for (const [path, referrer] of [["/video.m3u8", player + "/embed"], ["/private.m3u8", null]]) {
      const url = player + path;
      check(media.find((entry) => entry.url === url)?.referrer === referrer, "Referer asli " + path);
      const message = { type: "download-media", tabId, url, kind: "hls" };
      const result = await evaluate(popup, "chrome.runtime.sendMessage(" + JSON.stringify(message) + ")");
      check(result?.ok === true, "host memuat ulang " + path, result);
    }
    throw new SkipRest();
  }
  await send("Page.navigate", { url: `${origin}${PAGE}` }, page);
  await sleep(2500);
  const out = await evaluate(page, "document.getElementById('out').textContent");
  check(kind === "page" ? out === "ready" : out.startsWith("playlist loaded"), "halaman uji dimuat", out);

  // 2. Sniffer menyimpan playlist untuk tab itu dan memasang badge.
  const stored = await evaluate(sw, "chrome.storage.session.get(null)");
  console.log("INFO isi storage.session:", JSON.stringify(stored));
  const [key, list] = Object.entries(stored).find(([k]) => k.startsWith("media:")) ?? [];
  check(Boolean(key), "daftar media tersimpan untuk tab", key);
  check(list?.some((e) => e.url === `${origin}${MANIFEST}` && e.kind === kind), `entri ${kind.toUpperCase()} terdeteksi`, list);
  const tabId = Number(key?.split(":")[1]);
  if (!Number.isInteger(tabId)) throw new Error("tab id tidak ditemukan; sniffer tidak menyimpan apa pun");
  check(await evaluate(sw, `chrome.action.getBadgeText({ tabId: ${tabId} })`) === "1", "badge menampilkan 1");

  // 2b. Tombol melayang (mode file dan page: halaman uji punya elemen <video>).
  if (kind === "file" || kind === "page") {
    const box = await evaluate(page, "(() => { const r = document.getElementById('v').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()");
    const overlayState = "(() => { const h = document.querySelector('opendownloader-overlay'); return h ? { open: h.hasAttribute('data-open'), label: h.shadowRoot.querySelector('.label').textContent } : null; })()";
    let state = null;
    for (let i = 0; i < 20 && !state?.open; i += 1) {
      await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: box.x + (i % 2), y: box.y }, page);
      await sleep(250);
      state = await evaluate(page, overlayState);
    }
    check(state?.open === true && state.label.startsWith("Download"), "tombol melayang muncul saat mouse di atas video", state);
    if (kind === "page") {
      // Tidak diklik di sini (akan memulai yt-dlp di app Anda); cukup pastikan isi menunya benar.
      const items = await evaluate(page, "[...document.querySelector('opendownloader-overlay').shadowRoot.querySelectorAll('.menu button')].map((b) => b.textContent)");
      check(items.join("|") === "Best quality|Audio only · M4A|Audio only · MP3", "menu overlay berisi video, M4A, dan MP3", items);
    } else {
      // Harus klik asli: perisai klik menolak `.click()` buatan skrip halaman.
      const pill = await evaluate(page, "(() => { const r = document.querySelector('opendownloader-overlay').shadowRoot.querySelector('.pill').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()");
      for (const type of ["mousePressed", "mouseReleased"]) {
        await send("Input.dispatchMouseEvent", { type, x: pill.x, y: pill.y, button: "left", clickCount: 1 }, page);
      }
      let sent = null;
      for (let i = 0; i < 20 && sent?.label !== "Sent ✓"; i += 1) {
        await sleep(250);
        sent = await evaluate(page, overlayState);
      }
      check(sent?.label === "Sent ✓", "klik tombol melayang mengirim unduhan ke app", sent);
    }
  }

  // 3. Popup (dibuka sebagai halaman ekstensi) bisa berbicara ke host. PING tidak membuka app, jadi "not running" juga sah.
  const { targetId: popupTarget } = await send("Target.createTarget", { url: `chrome-extension://${id}/popup/popup.html` });
  const popup = await attach(popupTarget);
  await sleep(2500);
  const status = await evaluate(popup, "document.getElementById('status-title').textContent");
  check(["Connected", "OpenDownloader is not running"].includes(status), "popup menampilkan status host", status);

  if (kind === "page") {
    const label = await evaluate(popup, `(async () => { const tab = await chrome.tabs.get(${tabId}); const { media } = await chrome.runtime.sendMessage({ type: "media", tabId: ${tabId} }); return { kinds: media.map((m) => m.kind), title: tab.title }; })()`);
    check(label.kinds.join() === "page", "popup melihat satu entri halaman", label);
    throw new SkipRest();
  }

  // 4. Pesan yang sama dengan tombol Download di popup.
  const reply = await evaluate(popup, `(async () => {
    const { media } = await chrome.runtime.sendMessage({ type: "media", tabId: ${tabId} });
    const tab = await chrome.tabs.get(${tabId});
    return { media: media.length, result: await chrome.runtime.sendMessage({ type: "download-media", tabId: ${tabId}, url: media[0].url, kind: media[0].kind, title: tab.title }) };
  })()`);
  check(reply.media === 1, "popup melihat satu media", reply.media);
  check(reply.result?.ok === true, "download-media diterima app", reply.result);
} catch (error) {
  if (!(error instanceof SkipRest)) {
    failures.push(error.message);
    console.error(`GAGAL ${error.message}`);
  }
} finally {
  pageServer?.close();
  try { await send("Browser.close"); } catch { /* sudah tutup */ }
  const exited = new Promise((r) => chrome.once("exit", r));
  chrome.kill();
  await Promise.race([exited, sleep(5000)]);
  rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 });
}

console.log(failures.length === 0 ? "SEMUA OK" : `${failures.length} pemeriksaan gagal`);
process.exit(failures.length === 0 ? 0 : 1);
