// Logika murni extension: keputusan mencegat unduhan dan penyusunan pesan ke native host.

export const HOST_NAME = "com.opendownloader.chrome_host";

/** Batas yang sama dengan host dan aplikasi (opendownloader-ipc). */
const MAX_COOKIES_BYTES = 64 * 1024;

export const DEFAULT_SETTINGS = {
  enabled: true,
  captureAll: false,
  /** Tombol melayang "Download" di dekat video yang terdeteksi. */
  showOverlay: true,
  extensions: [
    "zip", "rar", "7z", "gz", "tgz", "bz2", "xz", "zst", "tar",
    "dmg", "pkg", "iso",
    "mp4", "mkv", "mov", "avi", "webm",
    "mp3", "flac", "m4a",
  ],
};

const isHttp = (value) => /^https?:\/\//i.test(value ?? "");

function lastPathComponent(nameOrUrl) {
  let path = String(nameOrUrl ?? "");
  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(path)) {
    try {
      path = new URL(path).pathname;
    } catch {
      /* biarkan apa adanya */
    }
  }
  return path.split(/[\\/]/).pop() ?? "";
}

/** Ekstensi terakhir; untuk arsip tar juga bentuk gabungannya ("tar.gz" lalu "gz"). */
export function fileExtensions(nameOrUrl) {
  const name = lastPathComponent(nameOrUrl).toLowerCase();
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return [];
  const last = name.slice(dot + 1);
  return name.slice(0, dot).endsWith(".tar") ? [`tar.${last}`, last] : [last];
}

/**
 * Apakah unduhan ini diambil alih OpenDownloader. Tidak pernah untuk URL non-http (blob:, data:,
 * file:) atau unduhan yang dimulai extension lain. Unduhan jendela penyamaran ikut diambil: browser
 * hanya meneruskannya ke extension kalau pengguna mengizinkannya di jendela penyamaran.
 */
export function shouldIntercept(item, settings) {
  if (!settings.enabled || item.byExtensionId) return false;
  if (!isHttp(item.url)) return false;
  if (settings.captureAll) return true;
  // Nama dari browser (Content-Disposition) lebih tepat daripada URL.
  const source = item.filename ? item.filename : item.url;
  return fileExtensions(source).some((ext) => settings.extensions.includes(ext));
}

/**
 * Alamat yang diminta ulang oleh app: setelah redirect. `item.url` adalah alamat pertama, yang sering
 * hanya penerbit tautan (kadang sekali pakai) dan membalas halaman web kalau diminta lagi.
 */
export function downloadUrl(item) {
  return isHttp(item.finalUrl) ? item.finalUrl : item.url;
}

/**
 * Mengingat alamat yang diminta bukan dengan GET (form POST). App hanya bisa mengulang GET, jadi
 * unduhan seperti itu dibiarkan di browser. `max` membatasi ingatan.
 */
export function createReplayGuard(max = 100) {
  const posted = new Set();
  return {
    note({ method, url }) {
      posted.delete(url);
      if (method === "GET" || method === "HEAD") return;
      posted.add(url);
      if (posted.size > max) posted.delete(posted.values().next().value);
    },
    canReplay: (url) => !posted.has(url),
  };
}

/** Header `Cookie`; `undefined` kalau kosong, tidak aman, atau terlalu besar (tidak dipotong). */
export function cookieHeader(cookies) {
  if (!Array.isArray(cookies) || cookies.length === 0) return undefined;
  const unsafe = /[\x00-\x08\x0a-\x1f\x7f]/;
  for (const { name, value } of cookies) {
    if (unsafe.test(name) || unsafe.test(value)) return undefined;
  }
  const header = cookies.map(({ name, value }) => `${name}=${value}`).join("; ");
  return header.length > MAX_COOKIES_BYTES ? undefined : header;
}

/** Pesan `ADD_DOWNLOAD` (PLAN.md 5.3); field kosong dihilangkan dan nama berkas hanya nama dasarnya. */
export function buildAddMessage({ url, filename, referrer, cookies, userAgent, audioFormat, maxHeight }) {
  const payload = { url };
  if (isVideoHeight(maxHeight)) payload.maxHeight = maxHeight;
  if (AUDIO_FORMATS.includes(audioFormat)) payload.audioFormat = audioFormat;
  const name = lastPathComponent(filename);
  if (name) payload.filename = name;
  if (isHttp(referrer)) payload.referrer = referrer;
  if (cookies) payload.cookies = cookies;
  if (userAgent) payload.userAgent = userAgent;
  return { action: "ADD_DOWNLOAD", payload };
}

/** Batas `maxHeight`, sama dengan validasi di app (`MAX_VIDEO_HEIGHT`). */
function isVideoHeight(value) {
  return Number.isInteger(value) && value > 0 && value <= 10_000;
}

/** Pesan `LIST_FORMATS`: minta daftar kualitas satu halaman video tanpa mengunduh. */
export function buildListMessage({ url, cookies }) {
  return { action: "LIST_FORMATS", payload: cookies ? { url, cookies } : { url } };
}

/** Kualitas dari balasan host; baris cacat dibuang, balasan gagal menjadi daftar kosong. */
export function parseQualities(reply) {
  if (reply?.ok !== true || !Array.isArray(reply.formats)) return [];
  return reply.formats.flatMap((row) => {
    if (!isVideoHeight(row?.height) || typeof row.label !== "string" || !row.label) return [];
    const quality = { height: row.height, label: row.label };
    if (Number.isFinite(row.sizeBytes) && row.sizeBytes > 0) quality.sizeBytes = row.sizeBytes;
    return [quality];
  });
}

/** Salinan entri halaman yang meminta satu kualitas dari `parseQualities`. */
export function qualityVariant(entry, { height, label, sizeBytes }) {
  const variant = { ...entry, maxHeight: height, quality: label };
  if (sizeBytes) variant.sizeBytes = sizeBytes;
  return variant;
}

/**
 * Isi menu: tiap entri (halaman diikuti varian audio), lalu kualitas asli halaman (kalau sudah
 * diketahui, per URL di `qualities`). Kualitas ditaruh terakhir karena datang belakangan: pilihan
 * lain tidak boleh bergeser saat hendak diklik. Tidak mengubah `list`.
 */
export function menuEntries(list, qualities) {
  const pages = list.filter((entry) => entry.kind === "page");
  return [
    ...withAudioVariants(list),
    ...pages.flatMap((entry) => (qualities.get(entry.url) ?? []).map((q) => qualityVariant(entry, q))),
  ];
}

/** Pesan error Chrome untuk native messaging menjadi status yang stabil. */
export function describeHostError(message) {
  const text = String(message ?? "").toLowerCase();
  if (text.includes("not found")) return "HOST_NOT_INSTALLED";
  if (text.includes("forbidden")) return "HOST_FORBIDDEN";
  if (text.includes("has exited")) return "HOST_EXITED";
  return "UNKNOWN";
}

// ---------------------------------------------------------------- sniffer media

export const MAX_MEDIA_PER_TAB = 20;

const HLS_TYPES = new Set([
  "application/vnd.apple.mpegurl", "application/x-mpegurl", "application/mpegurl", "audio/mpegurl", "audio/x-mpegurl",
]);

/** Di bawah ini dianggap probe/potongan kecil, bukan berkas yang layak diunduh. */
export const MIN_FILE_BYTES = 256 * 1024;

// Potongan stream (HLS/DASH/CMAF) bukan berkas utuh; manifest-nyalah yang diunduh.
const SEGMENT_EXTENSIONS = [".ts", ".m4s", ".m4f", ".cmfv", ".cmfa", ".cmft"];
const SEGMENT_TYPES = new Set(["video/mp2t", "audio/mp2t", "video/iso.segment", "audio/iso.segment", "video/vnd.dlna.mpeg-tts"]);

/**
 * `"hls"`, `"dash"`, `"file"` (video/audio langsung, mis. MP4 progresif), atau `null`.
 * `size` (byte, opsional) menyaring probe kecil; ukuran tak diketahui tetap diterima.
 */
export function classifyMedia({ url, contentType, size }) {
  if (!isHttp(url)) return null;
  let parsed;
  try {
    parsed = new URL(url);
  } catch {
    return null;
  }
  const path = parsed.pathname.toLowerCase();
  const type = String(contentType ?? "").split(";")[0].trim().toLowerCase();
  if (path.endsWith(".m3u8") || HLS_TYPES.has(type)) return "hls";
  if (path.endsWith(".mpd") || type === "application/dash+xml") return "dash";

  if (!type.startsWith("video/") && !type.startsWith("audio/")) return null;
  if (SEGMENT_TYPES.has(type) || SEGMENT_EXTENSIONS.some((ext) => path.endsWith(ext))) return null;
  // Pemutar yang mengambil video per potongan lewat parameter rentang (mis. `range=0-1048575`).
  if (["range", "bytestart", "byteend"].some((key) => parsed.searchParams.has(key))) return null;
  if (Number.isFinite(size) && size < MIN_FILE_BYTES) return null;
  return "file";
}

/** Tipe "biner apa saja": server penyimpanan (S3 dll.) memakainya juga untuk video. */
const GENERIC_TYPES = new Set(["", "application/octet-stream", "binary/octet-stream", "application/force-download"]);

const TYPE_BY_EXTENSION = {
  mp4: "video/mp4", m4v: "video/mp4", webm: "video/webm", mov: "video/quicktime", mkv: "video/x-matroska", ogv: "video/ogg",
  mp3: "audio/mpeg", m4a: "audio/mp4", aac: "audio/aac", ogg: "audio/ogg", weba: "audio/webm", wav: "audio/wav", flac: "audio/flac",
};

/** Nama berkas di `Content-Disposition`; hanya ekstensinya yang dipakai, jadi tanpa decode. */
function dispositionName(disposition) {
  const match = /filename\*?\s*=\s*(?:"([^"]*)"|([^;]+))/i.exec(String(disposition ?? ""));
  return (match?.[1] ?? match?.[2])?.trim();
}

/**
 * Tipe isi yang dipakai sniffer: tipe biner umum diganti tipe media menurut ekstensi nama berkas
 * (`Content-Disposition`, kalau tidak ada path URL). Selain itu `contentType` dikembalikan apa adanya.
 */
export function mediaContentType({ url, contentType, disposition }) {
  const type = String(contentType ?? "").split(";")[0].trim().toLowerCase();
  if (!GENERIC_TYPES.has(type)) return contentType;
  const extension = fileExtensions(dispositionName(disposition) || url).at(-1);
  return TYPE_BY_EXTENSION[extension] ?? contentType;
}

/** Ukuran penuh berkas dari header respons: total di `Content-Range`, kalau tidak ada `Content-Length`. */
export function responseSize(headers) {
  const range = /^bytes\s+\d+-\d+\/(\d+)$/i.exec(String(headerValue(headers, "content-range") ?? "").trim());
  if (range) return Number(range[1]);
  const length = String(headerValue(headers, "content-length") ?? "").trim();
  return /^\d+$/.test(length) ? Number(length) : undefined;
}

/** Daftar media satu tab: entri baru di depan, unik menurut URL, dibatasi `max`. Tidak mengubah `list`. */
export function addMedia(list, entry, max = MAX_MEDIA_PER_TAB) {
  return [entry, ...list.filter((existing) => existing.url !== entry.url)].slice(0, max);
}

const EXTENSION_BY_TYPE = {
  "video/mp4": "mp4", "video/webm": "webm", "video/quicktime": "mov", "video/x-matroska": "mkv", "video/ogg": "ogv",
  "audio/mpeg": "mp3", "audio/mp4": "m4a", "audio/aac": "aac", "audio/ogg": "ogg", "audio/webm": "weba",
  "audio/wav": "wav", "audio/x-wav": "wav", "audio/flac": "flac",
};

/** Ekstensi untuk berkas langsung: dari tipe, lalu dari path URL, lalu `mp4`. */
export function mediaExtension(contentType, url) {
  const type = String(contentType ?? "").split(";")[0].trim().toLowerCase();
  if (EXTENSION_BY_TYPE[type]) return EXTENSION_BY_TYPE[type];
  try {
    const ext = /\.([a-z0-9]{2,5})$/i.exec(new URL(url).pathname)?.[1]?.toLowerCase();
    if (ext && Object.values(EXTENSION_BY_TYPE).includes(ext)) return ext;
  } catch {
    /* URL tidak valid: pakai bawaan */
  }
  return "mp4";
}

/** Judul tab video: buang hitungan notifikasi "(3) " di depan dan nama situs di belakang. */
function stripSiteName(title) {
  return String(title ?? "").replace(/^\(\d+\)\s*/, "").replace(SITE_SUFFIX, "");
}

/** Nama berkas aman dari judul halaman. Stream (hls/dash) dirakit menjadi MP4; berkas langsung mengikuti tipenya. */
const SITE_SUFFIX = /\s*[-–—|]\s*(YouTube|Vimeo|Twitch|Dailymotion|Reddit|Facebook|Instagram|TikTok|X|Twitter|Bilibili|SoundCloud)\s*$/i;

export function mediaFileName(title, kind, { contentType, url, audioFormat } = {}) {
  const cleaned = String(kind === "page" ? stripSiteName(title) : title ?? "")
    .replace(/[\u0000-\u001f\u007f]/g, " ")
    .replace(/[\\/:*?"<>|]/g, " ")
    .replace(/\s+/g, " ")
    .trim()
    .replace(/^\.+/, "")
    .slice(0, 120)
    .trim();
  const extension = kind === "page" && AUDIO_FORMATS.includes(audioFormat) ? audioFormat : kind === "file" ? mediaExtension(contentType, url) : "mp4";
  // Judul situs berbagi berkas sering sudah berupa nama berkas.
  const stem = cleaned.toLowerCase().endsWith(`.${extension}`) ? cleaned.slice(0, -(extension.length + 1)) : cleaned;
  return `${stem || "video"}.${extension}`;
}

// ---------------------------------------------------------------- halaman video (yt-dlp)

// Cermin `rust-core/.../src/ytdlp.rs` (daftar situs dan aturannya). Dua tempat ini harus sama:
// kasus uji yang sama ada di `ytdlp.rs` dan `test/rules.test.mjs`.
const PAGE_HOSTS = [
  "youtube.com", "youtu.be", "youtube-nocookie.com", "vimeo.com", "twitter.com", "x.com", "instagram.com", "facebook.com",
  "fb.watch", "tiktok.com", "twitch.tv", "reddit.com", "dailymotion.com", "bilibili.com", "soundcloud.com", "streamable.com",
];
const YOUTUBE_HOSTS = ["youtube.com", "youtube-nocookie.com"];
const hostIs = (host, names) => names.some((name) => host === name || host.endsWith(`.${name}`));

/** `true` untuk halaman satu video di situs yang diunduh lewat yt-dlp (bukan berkas/stream langsung). */
export function isPageUrl(url) {
  let parsed;
  try {
    parsed = new URL(url);
  } catch {
    return false;
  }
  if (!["http:", "https:"].includes(parsed.protocol)) return false;
  const host = parsed.hostname.replace(/\.$/, "").toLowerCase();
  if (!hostIs(host, PAGE_HOSTS)) return false;
  const path = parsed.pathname;
  if (path.replace(/^\/+|\/+$/g, "") === "") return false;
  const last = path.split("/").pop() ?? "";
  const dot = last.lastIndexOf(".");
  if (dot > 0 && /^[a-z0-9]{1,5}$/i.test(last.slice(dot + 1))) return false; // clip.mp4, index.m3u8
  if (!hostIs(host, YOUTUBE_HOSTS)) return true;
  if (path === "/watch") return Boolean(parsed.searchParams.get("v"));
  return ["/shorts/", "/live/", "/embed/", "/v/"].some((prefix) => path.startsWith(prefix) && path.slice(prefix.length).replace(/\/+$/, "") !== "");
}

/** Entri daftar media untuk halaman video itu sendiri (diunduh yt-dlp). */
export function pageEntry(url, time = Date.now()) {
  return { url, kind: "page", time };
}

/** Format audio yang dikenal app (`audioFormat` di ADD_DOWNLOAD). */
export const AUDIO_FORMATS = ["m4a", "mp3"];

/** Salinan entri halaman yang hanya meminta audio dalam `format` (`"m4a"` atau `"mp3"`). */
export function audioVariant(entry, format) {
  return { ...entry, audio: format };
}

/** Untuk menu: tiap entri halaman diikuti varian audionya (M4A, MP3). Tidak mengubah `list`. */
export function withAudioVariants(list) {
  return list.flatMap((entry) => (entry.kind === "page" ? [entry, ...AUDIO_FORMATS.map((f) => audioVariant(entry, f))] : [entry]));
}

/** Daftar media dengan entri halaman diganti sesuai `url` tab sekarang (hilang kalau bukan halaman video). */
export function withPageEntry(list, url, time = Date.now()) {
  const rest = list.filter((entry) => entry.kind !== "page");
  return isPageUrl(url) ? [pageEntry(url, time), ...rest] : rest;
}

/** Ukuran ringkas untuk manusia: `409 KB`, `2.9 MB`. */
export function formatSize(bytes) {
  const units = ["B", "KB", "MB", "GB"];
  let value = Number(bytes) || 0;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value >= 100 || unit === 0 ? Math.round(value) : Number(value.toFixed(1))} ${units[unit]}`;
}

/**
 * Pesan `download-media` ke service worker. Tipe isi dikirim sebagai `contentType`, bukan `type`:
 * `type` milik pesan, dan kunci ganda dalam satu objek membuat yang belakangan menimpa yang depan.
 * Kunci yang tidak diketahui dihilangkan (bukan `undefined`) supaya `sender.tab` dipakai sebagai cadangan.
 */
export function buildDownloadMediaMessage({ tabId, entry, title }) {
  const message = { type: "download-media", url: entry.url, kind: entry.kind };
  if (tabId !== undefined) message.tabId = tabId;
  if (entry.type) message.contentType = entry.type;
  if (AUDIO_FORMATS.includes(entry.audio)) message.audioFormat = entry.audio;
  if (isVideoHeight(entry.maxHeight)) message.maxHeight = entry.maxHeight;
  if (title) message.title = title;
  return message;
}

export function headerValue(headers, name) {
  const wanted = name.toLowerCase();
  return headers?.find((h) => h.name.toLowerCase() === wanted)?.value;
}

const SEND_FAILURES = {
  HOST_NOT_INSTALLED: "this browser is not connected to OpenDownloader yet. See the status above.",
  HOST_FORBIDDEN: "OpenDownloader refused this extension. See the status above.",
  HOST_EXITED: "the connection to OpenDownloader stopped. Try again.",
  UNKNOWN: "OpenDownloader could not be reached. Try again.",
};

/** Alasan pengiriman gagal untuk popup: kode status diterjemahkan, pesan dari aplikasi apa adanya. */
export function describeSendFailure(error) {
  return SEND_FAILURES[error] ?? (error || SEND_FAILURES.UNKNOWN);
}
