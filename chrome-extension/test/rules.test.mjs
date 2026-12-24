import assert from "node:assert/strict";
import { test } from "node:test";

import { describeSendFailure,
  DEFAULT_SETTINGS,
  buildAddMessage,
  cookieHeader,
  describeHostError,
  fileExtensions,
  shouldIntercept,
} from "../lib/rules.js";

const on = { ...DEFAULT_SETTINGS };
const item = (over = {}) => ({ url: "https://example.com/files/a.zip", filename: "/Users/me/Downloads/a.zip", incognito: false, ...over });

test("default settings capture archives, disk images, video and audio but not documents", () => {
  assert.equal(DEFAULT_SETTINGS.enabled, true);
  assert.equal(DEFAULT_SETTINGS.captureAll, false);
  for (const ext of ["zip", "dmg", "pkg", "iso", "7z", "mp4", "gz"]) assert.ok(DEFAULT_SETTINGS.extensions.includes(ext), ext);
  assert.ok(!DEFAULT_SETTINGS.extensions.includes("pdf"));
});

test("fileExtensions lists the last extension and, for tar archives, the compound one", () => {
  assert.deepEqual(fileExtensions("/a/b/report.PDF"), ["pdf"]);
  assert.deepEqual(fileExtensions("backup.tar.gz"), ["tar.gz", "gz"]);
  assert.deepEqual(fileExtensions("https://x.com/dl/file.zip?token=1#frag"), ["zip"]);
  assert.deepEqual(fileExtensions("noext"), []);
  assert.deepEqual(fileExtensions(".hidden"), []);
  assert.deepEqual(fileExtensions(""), []);
});

test("known extensions are intercepted, case-insensitively", () => {
  assert.equal(shouldIntercept(item(), on), true);
  assert.equal(shouldIntercept(item({ filename: "/d/Movie.MP4", url: "https://x.com/stream?id=1" }), on), true);
  assert.equal(shouldIntercept(item({ filename: "/d/backup.tar.gz" }), on), true);
});

test("unknown extensions and documents are left to Chrome", () => {
  assert.equal(shouldIntercept(item({ filename: "/d/report.pdf", url: "https://x.com/report.pdf" }), on), false);
  assert.equal(shouldIntercept(item({ filename: "/d/data.bin2", url: "https://x.com/data.bin2" }), on), false);
});

test("the browser's filename wins over the URL, and the URL is used when there is no filename", () => {
  assert.equal(shouldIntercept(item({ filename: "/d/real.zip", url: "https://x.com/download.php" }), on), true);
  assert.equal(shouldIntercept(item({ filename: "", url: "https://x.com/path/real.iso?x=1" }), on), true);
  assert.equal(shouldIntercept(item({ filename: "/d/page.html", url: "https://x.com/archive.zip" }), on), false);
});

// Chrome hanya meneruskan unduhan penyamaran kalau pengguna menyalakan "Allow in Private/Incognito".
test("private-window downloads are intercepted like any other", () => {
  assert.equal(shouldIntercept(item({ incognito: true }), on), true);
  const rar = item({
    incognito: true,
    filename: "Eksibbb.rar",
    url: "https://dns600.userdrive.org:8443/d/token/Eksibbb.rar?ffp=abc",
  });
  assert.equal(shouldIntercept(rar, on), true);
});

test("disabled and non-http downloads are never intercepted", () => {
  assert.equal(shouldIntercept(item(), { ...on, enabled: false }), false);
  for (const url of ["blob:https://x.com/uuid", "data:application/zip;base64,AAAA", "file:///a.zip", "ftp://x.com/a.zip", "javascript:alert(1)"]) {
    assert.equal(shouldIntercept(item({ url }), { ...on, captureAll: true }), false, url);
  }
});

test("captureAll takes everything that is http(s)", () => {
  assert.equal(shouldIntercept(item({ filename: "/d/report.pdf", url: "https://x.com/report.pdf" }), { ...on, captureAll: true }), true);
});

test("downloads started by other extensions are skipped to avoid loops", () => {
  assert.equal(shouldIntercept(item({ byExtensionId: "abcdefghijklmnopabcdefghijklmnop" }), on), false);
});

test("custom extension lists are honoured", () => {
  const custom = { ...on, extensions: ["torrent"] };
  assert.equal(shouldIntercept(item({ filename: "/d/a.torrent", url: "https://x.com/a.torrent" }), custom), true);
  assert.equal(shouldIntercept(item(), custom), false);
});

test("cookieHeader joins name=value pairs", () => {
  assert.equal(cookieHeader([{ name: "a", value: "1" }, { name: "b", value: "2" }]), "a=1; b=2");
  assert.equal(cookieHeader([]), undefined);
  assert.equal(cookieHeader(undefined), undefined);
});

test("cookieHeader refuses unsafe or oversized values instead of truncating", () => {
  assert.equal(cookieHeader([{ name: "a", value: "x\r\nInjected: 1" }]), undefined);
  assert.equal(cookieHeader([{ name: "big", value: "v".repeat(70_000) }]), undefined);
});

test("buildAddMessage keeps only defined fields and a bare filename", () => {
  const message = buildAddMessage({
    url: "https://x.com/a.zip", filename: "/Users/me/Downloads/a.zip", referrer: "https://x.com/page",
    cookies: "s=1", userAgent: "UA",
  });
  assert.deepEqual(message, {
    action: "ADD_DOWNLOAD",
    payload: { url: "https://x.com/a.zip", filename: "a.zip", referrer: "https://x.com/page", cookies: "s=1", userAgent: "UA" },
  });
  assert.deepEqual(buildAddMessage({ url: "https://x.com/a.zip" }), { action: "ADD_DOWNLOAD", payload: { url: "https://x.com/a.zip" } });
});

test("buildAddMessage drops non-http referrers and empty values", () => {
  const message = buildAddMessage({ url: "https://x.com/a", referrer: "chrome://newtab", cookies: "", filename: "" });
  assert.deepEqual(message.payload, { url: "https://x.com/a" });
});

test("describeHostError maps Chrome's messages to stable states", () => {
  assert.equal(describeHostError("Specified native messaging host not found."), "HOST_NOT_INSTALLED");
  assert.equal(describeHostError("Access to the specified native messaging host is forbidden."), "HOST_FORBIDDEN");
  assert.equal(describeHostError("Native host has exited."), "HOST_EXITED");
  assert.equal(describeHostError("something else"), "UNKNOWN");
  assert.equal(describeHostError(undefined), "UNKNOWN");
});

// ---------------------------------------------------------------- sniffer

import { MAX_MEDIA_PER_TAB, addMedia, classifyMedia, buildDownloadMediaMessage, headerValue, mediaContentType, mediaFileName, responseSize } from "../lib/rules.js";

test("classifyMedia recognises HLS and DASH manifests by URL or content type", () => {
  assert.equal(classifyMedia({ url: "https://cdn.x.com/v/master.m3u8?token=1", contentType: "text/plain" }), "hls");
  assert.equal(classifyMedia({ url: "https://cdn.x.com/play", contentType: "application/vnd.apple.mpegurl" }), "hls");
  assert.equal(classifyMedia({ url: "https://cdn.x.com/play", contentType: "application/x-mpegURL; charset=utf-8" }), "hls");
  assert.equal(classifyMedia({ url: "https://cdn.x.com/v/manifest.mpd" }), "dash");
  assert.equal(classifyMedia({ url: "https://cdn.x.com/play", contentType: "application/dash+xml" }), "dash");
});

test("classifyMedia ignores segments, ordinary files, and non-http URLs", () => {
  for (const url of ["https://cdn.x.com/v/seg1.ts", "https://cdn.x.com/v/a.m4s", "https://x.com/page.html", "https://x.com/app.js"]) {
    assert.equal(classifyMedia({ url, contentType: "video/mp2t" }), null, url);
  }
  assert.equal(classifyMedia({ url: "blob:https://x.com/uuid.m3u8" }), null);
  assert.equal(classifyMedia({ url: "data:application/vnd.apple.mpegurl,#EXTM3U" }), null);
  assert.equal(classifyMedia({ url: "https://x.com/a/m3u8/file.zip" }), null, "m3u8 di tengah path bukan manifest");
});

const MB = 1024 * 1024;

test("classifyMedia recognises direct video and audio files (progressive MP4, WebM, MP3)", () => {
  assert.equal(classifyMedia({ url: "https://v16.tiktokcdn.com/video/tos/abc/?mime_type=video_mp4", contentType: "video/mp4", size: 3 * MB }), "file");
  assert.equal(classifyMedia({ url: "https://x.com/clip.webm", contentType: "video/webm; codecs=vp9", size: 2 * MB }), "file");
  assert.equal(classifyMedia({ url: "https://x.com/song", contentType: "audio/mpeg", size: 4 * MB }), "file");
  assert.equal(classifyMedia({ url: "https://x.com/v", contentType: "video/mp4" }), "file", "ukuran tidak diketahui: tetap ditampilkan");
});

test("classifyMedia ignores tiny probes, segments, byte-range chunks and non-media types", () => {
  assert.equal(classifyMedia({ url: "https://x.com/v.mp4", contentType: "video/mp4", size: 100 * 1024 }), null, "terlalu kecil");
  for (const [url, contentType] of [
    ["https://cdn.x.com/v/a.m4s", "video/mp4"],
    ["https://cdn.x.com/v/seg.ts", "video/mp4"],
    ["https://cdn.x.com/v/seg-1", "video/iso.segment"],
    ["https://cdn.x.com/v/seg-1", "video/mp2t"],
    ["https://cdn.x.com/v/chunk.cmfv", "video/mp4"],
    ["https://rr.googlevideo.com/videoplayback?id=1&range=0-1048575", "video/mp4"],
    ["https://x.com/a.png", "image/png"],
    ["https://x.com/blob", "application/octet-stream"],
  ]) {
    assert.equal(classifyMedia({ url, contentType, size: 5 * MB }), null, `${url} ${contentType}`);
  }
});

// Pola ViKiNG FiLE: `<video src=".../nama.mkv">` dialihkan ke URL S3 tanpa ekstensi yang dibalas
// sebagai biner umum; nama aslinya hanya ada di Content-Disposition.
test("mediaContentType names generic binary responses after their media file extension", () => {
  const url = "https://s3.example.com/bPLGweRLmS?X-Amz-Signature=abc";
  const disposition = 'attachment; filename="OPLOVERZ PLUS - BLC 179 [1080p].mkv"';
  const type = mediaContentType({ url, contentType: "binary/octet-stream", disposition });
  assert.equal(type, "video/x-matroska");
  assert.equal(classifyMedia({ url, contentType: type, size: 600 * MB }), "file");
  assert.equal(mediaFileName("Episode 179", "file", { contentType: type, url }), "Episode 179.mkv");

  const generic = "application/octet-stream";
  assert.equal(mediaContentType({ url, contentType: generic, disposition: "attachment; filename*=UTF-8''lagu%20baru.mp3" }), "audio/mpeg");
  assert.equal(mediaContentType({ url, contentType: generic, disposition: "attachment; filename=clip.WEBM; size=1" }), "video/webm");
  assert.equal(mediaContentType({ url: "https://x.com/v/film.mp4?t=1", contentType: generic }), "video/mp4");
  assert.equal(mediaContentType({ url: "https://x.com/v/film.mp4" }), "video/mp4", "tanpa Content-Type");
});

test("mediaContentType leaves non-media and specific types alone", () => {
  const generic = "application/octet-stream";
  assert.equal(mediaContentType({ url: "https://x.com/blob", contentType: generic }), generic);
  assert.equal(mediaContentType({ url: "https://x.com/a.mp4", contentType: generic, disposition: 'attachment; filename="a.zip"' }), generic, "nama dari server menang");
  assert.equal(mediaContentType({ url: "https://x.com/seg.ts", contentType: generic }), generic, "potongan stream");
  assert.equal(mediaContentType({ url: "https://x.com/a.mp4", contentType: "text/html" }), "text/html", "halaman error");
  assert.equal(mediaContentType({ url: "bukan url", contentType: generic }), generic);
});

test("mediaFileName does not repeat an extension the title already has", () => {
  const title = "OPLOVERZ PLUS - BLC 179 [1080p].mkv";
  assert.equal(mediaFileName(title, "file", { contentType: "video/x-matroska" }), title);
  assert.equal(mediaFileName("Klip.MP4", "file", { contentType: "video/mp4" }), "Klip.mp4");
  assert.equal(mediaFileName("Rekaman.mkv", "hls"), "Rekaman.mkv.mp4", "ekstensi lain tidak dibuang");
});

test("manifests still win over the file rule", () => {
  assert.equal(classifyMedia({ url: "https://x.com/a.m3u8", contentType: "video/mp4", size: 5 * MB }), "hls");
});

test("responseSize prefers the total from Content-Range, then Content-Length", () => {
  const h = (...pairs) => pairs.map(([name, value]) => ({ name, value }));
  assert.equal(responseSize(h(["Content-Range", "bytes 0-99/5000"], ["Content-Length", "100"])), 5000);
  assert.equal(responseSize(h(["content-length", "1234"])), 1234);
  assert.equal(responseSize(h(["Content-Range", "bytes 0-1/*"], ["Content-Length", "2"])), 2);
  assert.equal(responseSize(h(["Content-Length", "abc"])), undefined);
  assert.equal(responseSize(undefined), undefined);
});

test("addMedia puts new entries first and removes duplicates by URL", () => {
  let list = [];
  list = addMedia(list, { url: "https://x.com/a.m3u8", kind: "hls" });
  list = addMedia(list, { url: "https://x.com/b.m3u8", kind: "hls" });
  list = addMedia(list, { url: "https://x.com/a.m3u8", kind: "hls" });
  assert.deepEqual(list.map((e) => e.url), ["https://x.com/a.m3u8", "https://x.com/b.m3u8"]);
});

test("addMedia caps the list and does not mutate its input", () => {
  const original = [];
  let list = original;
  for (let i = 0; i < MAX_MEDIA_PER_TAB + 5; i += 1) list = addMedia(list, { url: `https://x.com/${i}.m3u8`, kind: "hls" });
  assert.equal(list.length, MAX_MEDIA_PER_TAB);
  assert.equal(list[0].url, `https://x.com/${MAX_MEDIA_PER_TAB + 4}.m3u8`);
  assert.equal(original.length, 0);
});

test("mediaFileName builds a safe .mp4 name from the page title", () => {
  assert.equal(mediaFileName("My Video", "hls"), "My Video.mp4");
  assert.equal(mediaFileName('Part 1: "Intro" / <Live>?', "hls"), "Part 1 Intro Live.mp4");
  assert.equal(mediaFileName("  many   spaces \n here ", "hls"), "many spaces here.mp4");
  assert.equal(mediaFileName("", "hls"), "video.mp4");
  assert.equal(mediaFileName(undefined, "hls"), "video.mp4");
  assert.equal(mediaFileName("../../etc/passwd", "hls").includes("/"), false);
  assert.ok(mediaFileName("x".repeat(500), "hls").length <= 124);
  assert.ok(mediaFileName("x".repeat(500), "hls").endsWith(".mp4"));
});

test("headerValue reads response headers case-insensitively", () => {
  const headers = [{ name: "Content-Type", value: "video/mp4" }, { name: "X-Other", value: "1" }];
  assert.equal(headerValue(headers, "content-type"), "video/mp4");
  assert.equal(headerValue(headers, "CONTENT-TYPE"), "video/mp4");
  assert.equal(headerValue(headers, "missing"), undefined);
  assert.equal(headerValue(undefined, "content-type"), undefined);
});

test("mediaFileName gives direct files an extension that matches their type", () => {
  assert.equal(mediaFileName("Clip", "file", { contentType: "video/webm; codecs=vp9" }), "Clip.webm");
  assert.equal(mediaFileName("Song", "file", { contentType: "audio/mpeg" }), "Song.mp3");
  assert.equal(mediaFileName("Song", "file", { contentType: "audio/mp4" }), "Song.m4a");
  assert.equal(mediaFileName("Clip", "file", { contentType: "video/mp4" }), "Clip.mp4");
  assert.equal(mediaFileName("Clip", "file", { contentType: "video/x-unknown", url: "https://x.com/a/movie.mkv?t=1" }), "Clip.mkv", "dari URL kalau tipe tak dikenal");
  assert.equal(mediaFileName("Clip", "file", {}), "Clip.mp4");
  assert.equal(mediaFileName("Live", "hls", { contentType: "video/webm" }), "Live.mp4", "stream selalu dirakit jadi MP4");
});

test("buildDownloadMediaMessage keeps the message type intact and carries the content type separately", () => {
  const message = buildDownloadMediaMessage({ tabId: 7, entry: { url: "https://x.com/a.mp4", kind: "file", type: "video/mp4", size: 5 }, title: "T" });
  assert.deepEqual(message, { type: "download-media", tabId: 7, url: "https://x.com/a.mp4", kind: "file", contentType: "video/mp4", title: "T" });
  // Dari content script tab dan judul tidak diketahui: kuncinya tidak boleh ada (bukan undefined) supaya sender.tab dipakai.
  const fromPage = buildDownloadMediaMessage({ entry: { url: "https://x.com/s.m3u8", kind: "hls" } });
  assert.equal(fromPage.type, "download-media");
  assert.equal("tabId" in fromPage, false);
  assert.equal("title" in fromPage, false);
  assert.equal("contentType" in fromPage, false);
});

// ---- halaman video (yt-dlp): kasus yang sama dengan `ytdlp.rs` supaya dua daftar situs tidak menyimpang

import { isPageUrl, mediaFileName as nameFor, pageEntry, withPageEntry } from "../lib/rules.js";

test("isPageUrl accepts single-video pages and subdomains", () => {
  for (const url of [
    "https://www.youtube.com/watch?v=jNQXAC9IVRw",
    "https://youtube.com/shorts/abc",
    "https://www.youtube.com/live/abc123",
    "https://www.youtube.com/embed/abc123",
    "https://m.youtube.com/watch?v=x",
    "https://youtu.be/jNQXAC9IVRw",
    "https://vimeo.com/76979871",
    "https://x.com/user/status/1",
    "https://www.instagram.com/reel/abc/",
    "HTTPS://WWW.TikTok.com/@u/video/1",
    "https://old.reddit.com/r/x/comments/1/",
  ]) assert.equal(isPageUrl(url), true, url);
});

test("isPageUrl rejects CDNs, lookalikes, channels, roots, and direct files", () => {
  for (const url of [
    "https://rr1---sn-abc.googlevideo.com/videoplayback?id=1",
    "https://scontent.cdninstagram.com/v/t50/1.mp4",
    "https://notyoutube.com/watch?v=1",
    "https://youtube.com.evil.example/watch?v=1",
    "https://example.com/video",
    "ftp://youtube.com/watch",
    "bukan url",
    "https://www.youtube.com/",
    "https://www.youtube.com/@channel",
    "https://www.youtube.com/playlist?list=PL1",
    "https://www.youtube.com/feed/subscriptions",
    "https://www.youtube.com/watch",
    "https://vimeo.com/",
    "https://player.vimeo.com/video/1/master.m3u8",
    "https://www.reddit.com/clip.MP4",
    "https://x.com/a.bin",
    "https://www.youtube.com/doc/report.pdf",
  ]) assert.equal(isPageUrl(url), false, url);
});

test("withPageEntry puts the page first, replaces the old one, and drops it off video pages", () => {
  const sniffed = { url: "https://cdn.example/a.m3u8", kind: "hls" };
  const first = withPageEntry([sniffed], "https://www.youtube.com/watch?v=a", 1);
  assert.deepEqual(first, [pageEntry("https://www.youtube.com/watch?v=a", 1), sniffed]);
  const next = withPageEntry(first, "https://www.youtube.com/watch?v=b", 2);
  assert.deepEqual(next.map((e) => e.url), ["https://www.youtube.com/watch?v=b", sniffed.url]);
  assert.deepEqual(withPageEntry(next, "https://www.youtube.com/"), [sniffed]);
  assert.deepEqual(withPageEntry([], "https://example.com/x"), []);
});

test("page file names drop notification counts and the site name", () => {
  assert.equal(nameFor("(3) Me at the zoo - YouTube", "page"), "Me at the zoo.mp4");
  assert.equal(nameFor("Clip | Vimeo", "page"), "Clip.mp4");
  assert.equal(nameFor("A - B", "page"), "A - B.mp4");
  assert.equal(nameFor("", "page"), "video.mp4");
  assert.equal(nameFor("Plain - YouTube", "file", { contentType: "video/mp4" }), "Plain - YouTube.mp4", "hanya untuk entri halaman");
});

// ---- audio saja (halaman video)

import { audioVariant, buildDownloadMediaMessage as buildMedia, buildAddMessage as buildAdd, withAudioVariants } from "../lib/rules.js";
import { buildListMessage, menuEntries, parseQualities } from "../lib/rules.js";

test("withAudioVariants adds M4A and MP3 copies right after each page entry and leaves the rest", () => {
  const page = pageEntry("https://youtu.be/x", 1);
  const hls = { url: "a.m3u8", kind: "hls" };
  const list = [page, hls];
  assert.deepEqual(withAudioVariants(list), [page, { ...page, audio: "m4a" }, { ...page, audio: "mp3" }, hls]);
  assert.deepEqual(list, [page, hls], "tidak mengubah input");
  assert.equal(audioVariant(page, "mp3").audio, "mp3");
  assert.equal(page.audio, undefined);
});

test("the audio format flows into download-media and ADD_DOWNLOAD only when it is a known one", () => {
  const page = pageEntry("https://youtu.be/x", 1);
  assert.equal("audioFormat" in buildMedia({ tabId: 1, entry: page }), false);
  assert.equal(buildMedia({ tabId: 1, entry: audioVariant(page, "mp3") }).audioFormat, "mp3");
  assert.equal("audioFormat" in buildMedia({ tabId: 1, entry: audioVariant(page, "flac") }), false);
  assert.equal("audioFormat" in buildAdd({ url: "https://youtu.be/x" }).payload, false);
  assert.equal(buildAdd({ url: "https://youtu.be/x", audioFormat: "m4a" }).payload.audioFormat, "m4a");
  for (const bad of ["MP3", "flac", true, "", "mp3;x"]) {
    assert.equal("audioFormat" in buildAdd({ url: "https://youtu.be/x", audioFormat: bad }).payload, false, String(bad));
  }
});

test("audio page names take the audio extension, video pages .mp4, files keep their own", () => {
  assert.equal(nameFor("Me at the zoo - YouTube", "page", { audioFormat: "m4a" }), "Me at the zoo.m4a");
  assert.equal(nameFor("Me at the zoo - YouTube", "page", { audioFormat: "mp3" }), "Me at the zoo.mp3");
  assert.equal(nameFor("Me at the zoo - YouTube", "page"), "Me at the zoo.mp4");
  assert.equal(nameFor("Me at the zoo - YouTube", "page", { audioFormat: "flac" }), "Me at the zoo.mp4");
  assert.equal(nameFor("Clip", "file", { contentType: "video/webm", audioFormat: "mp3" }), "Clip.webm");
});

// ---- pilihan kualitas asli per video

const QUALITIES = [{ height: 1920, label: "2160p", sizeBytes: 1_071_604_538 }, { height: 960, label: "1080p" }];

test("menuEntries puts the real qualities last, so the other choices never move when they arrive", () => {
  const page = pageEntry("https://youtu.be/x", 1);
  const list = menuEntries([page], new Map([[page.url, QUALITIES]]));
  assert.deepEqual(list.map((e) => [e.maxHeight, e.quality, e.audio]), [
    [undefined, undefined, undefined], [undefined, undefined, "m4a"], [undefined, undefined, "mp3"], [1920, "2160p", undefined], [960, "1080p", undefined],
  ]);
  assert.equal(list[3].sizeBytes, 1_071_604_538);
  assert.equal("maxHeight" in page, false);
});

test("menuEntries without known qualities keeps best and audio, and leaves files alone", () => {
  const page = pageEntry("https://youtu.be/x", 1);
  const file = { url: "https://x.com/v.mp4", kind: "file", time: 1 };
  assert.deepEqual(menuEntries([page, file], new Map()).map((e) => e.audio ?? e.kind), ["page", "m4a", "mp3", "file"]);
});

test("parseQualities drops malformed rows from the host reply", () => {
  const reply = { ok: true, formats: [...QUALITIES, { height: 0, label: "x" }, { height: 720 }, { height: "480", label: "480p" }, null, { height: 360, label: "360p", sizeBytes: -1 }] };
  assert.deepEqual(parseQualities(reply), [...QUALITIES, { height: 360, label: "360p" }]);
  for (const bad of [undefined, { ok: false, formats: QUALITIES }, { ok: true }, { ok: true, formats: "x" }]) assert.deepEqual(parseQualities(bad), []);
});

test("the picked quality travels from menu entry to ADD_DOWNLOAD", () => {
  const entry = { ...pageEntry("https://youtu.be/x", 1), maxHeight: 960, quality: "1080p" };
  assert.equal(buildMedia({ tabId: 1, entry }).maxHeight, 960);
  assert.equal("maxHeight" in buildMedia({ tabId: 1, entry: pageEntry("https://youtu.be/x", 1) }), false);
  assert.equal(buildAdd({ url: "https://youtu.be/x", maxHeight: 960 }).payload.maxHeight, 960);
  for (const bad of [0, -1, 1.5, 10001, "960", undefined]) {
    assert.equal("maxHeight" in buildAdd({ url: "https://youtu.be/x", maxHeight: bad }).payload, false, String(bad));
  }
});

test("buildListMessage omits empty cookies", () => {
  assert.deepEqual(buildListMessage({ url: "https://youtu.be/x" }), { action: "LIST_FORMATS", payload: { url: "https://youtu.be/x" } });
  assert.equal(buildListMessage({ url: "https://youtu.be/x", cookies: "a=1" }).payload.cookies, "a=1");
});

// ---- alamat yang diserahkan ke app

import { createReplayGuard, downloadUrl } from "../lib/rules.js";

test("the app gets the URL after redirects, falling back to the original", () => {
  assert.equal(downloadUrl({ url: "https://x.com/get", finalUrl: "https://cdn.x.com/a.ipa?t=1" }), "https://cdn.x.com/a.ipa?t=1");
  for (const finalUrl of [undefined, "", "blob:https://x.com/1", "data:text/plain,a"]) {
    assert.equal(downloadUrl({ url: "https://x.com/a.zip", finalUrl }), "https://x.com/a.zip", String(finalUrl));
  }
});

test("a download that came from a POST cannot be replayed by the app", () => {
  const guard = createReplayGuard();
  guard.note({ method: "POST", url: "https://x.com/dl" });
  guard.note({ method: "GET", url: "https://x.com/other" });
  assert.equal(guard.canReplay("https://x.com/dl"), false);
  assert.equal(guard.canReplay("https://x.com/other"), true);
  // GET sesudahnya ke alamat yang sama (mis. redirect 303) bisa diulang.
  guard.note({ method: "GET", url: "https://x.com/dl" });
  assert.equal(guard.canReplay("https://x.com/dl"), true);
});

test("the replay guard stays bounded, forgetting the oldest first", () => {
  const guard = createReplayGuard(3);
  for (let i = 0; i < 5; i += 1) guard.note({ method: "POST", url: `https://x.com/${i}` });
  assert.deepEqual([0, 1, 2, 3, 4].map((i) => guard.canReplay(`https://x.com/${i}`)), [true, true, false, false, false]);
});

test("a failed send is explained in words, never as a bare status code", () => {
  for (const code of ["HOST_NOT_INSTALLED", "HOST_FORBIDDEN", "HOST_EXITED", "UNKNOWN"]) {
    assert.ok(!describeSendFailure(code).includes(code), code);
  }
  assert.equal(describeSendFailure("the url has no host"), "the url has no host");
  assert.equal(describeSendFailure(undefined), describeSendFailure("UNKNOWN"));
});
