import assert from "node:assert/strict";
import test from "node:test";

import { describeEntry, isEligibleVideo, menuStatus, pickVideo, pillLabel, pillPosition, rankMedia, visibleRect } from "../lib/overlay.js";
import { formatSize } from "../lib/rules.js";

const MB = 1024 * 1024;
const entry = (url, kind, extra = {}) => ({ url, kind, ...extra });

test("formatSize prints compact human sizes", () => {
  assert.equal(formatSize(0), "0 B");
  assert.equal(formatSize(512), "512 B");
  assert.equal(formatSize(409 * 1024), "409 KB");
  assert.equal(formatSize(2.9 * MB), "2.9 MB");
  assert.equal(formatSize(150 * MB), "150 MB");
  assert.equal(formatSize(3.5 * 1024 * MB), "3.5 GB");
});

test("rankMedia puts the element's own source first, then streams, then big videos, then audio", () => {
  const list = [
    entry("a-small.mp3", "file", { type: "audio/mpeg", size: 300 * 1024 }),
    entry("v-small.mp4", "file", { type: "video/mp4", size: 400 * 1024 }),
    entry("stream.m3u8", "hls"),
    entry("v-big.mp4", "file", { type: "video/mp4", size: 3 * MB }),
    entry("a-big.mp3", "file", { type: "audio/mpeg", size: 700 * 1024 }),
    entry("unknown.mp4", "file", { type: "video/mp4" }),
  ];
  assert.deepEqual(
    rankMedia(list, "").map((e) => e.url),
    ["stream.m3u8", "v-big.mp4", "v-small.mp4", "unknown.mp4", "a-big.mp3", "a-small.mp3"],
  );
  assert.equal(rankMedia(list, "a-small.mp3")[0].url, "a-small.mp3", "currentSrc menang atas semuanya");
});

test("rankMedia does not mutate its input and ignores blob/empty currentSrc", () => {
  const list = [entry("b.mp4", "file", { type: "video/mp4", size: 1 }), entry("a.m3u8", "hls")];
  const copy = structuredClone(list);
  const ranked = rankMedia(list, "blob:https://x.com/uuid");
  assert.deepEqual(list, copy);
  assert.deepEqual(ranked.map((e) => e.url), ["a.m3u8", "b.mp4"]);
  assert.deepEqual(rankMedia([], undefined), []);
});

test("isEligibleVideo skips thumbnails and hidden players", () => {
  assert.equal(isEligibleVideo({ width: 640, height: 360 }), true);
  assert.equal(isEligibleVideo({ width: 200, height: 120 }), true);
  assert.equal(isEligibleVideo({ width: 199, height: 400 }), false);
  assert.equal(isEligibleVideo({ width: 400, height: 119 }), false);
  assert.equal(isEligibleVideo({ width: 0, height: 0 }), false);
});

test("visibleRect clips a player to the viewport and rejects off-screen ones", () => {
  const viewport = { width: 1000, height: 700 };
  assert.deepEqual(visibleRect({ left: 100, top: 50, right: 740, bottom: 410 }, viewport), { left: 100, top: 50, right: 740, bottom: 410 });
  assert.deepEqual(visibleRect({ left: -200, top: -300, right: 500, bottom: 900 }, viewport), { left: 0, top: 0, right: 500, bottom: 700 });
  assert.equal(visibleRect({ left: 0, top: 800, right: 300, bottom: 1000 }, viewport), null);
  assert.equal(visibleRect({ left: 1200, top: 0, right: 1500, bottom: 300 }, viewport), null);
});

test("pillPosition anchors to the visible top-right corner and stays inside the viewport", () => {
  const viewport = { width: 1000, height: 700 };
  const pill = { width: 110, height: 32 };
  assert.deepEqual(pillPosition({ left: 100, top: 50, right: 740, bottom: 410 }, viewport, pill), { left: 740 - 110 - 8, top: 58 });
  // Pemutar yang lebih tinggi dari layar: tombol mengikuti bagian yang terlihat.
  assert.deepEqual(pillPosition({ left: 0, top: -300, right: 500, bottom: 900 }, viewport, pill), { left: 500 - 110 - 8, top: 8 });
  // Rect sangat sempit: tidak boleh keluar dari tepi kiri/atas.
  const tiny = pillPosition({ left: 5, top: 5, right: 60, bottom: 40 }, viewport, pill);
  assert.ok(tiny.left >= 0 && tiny.top >= 0);
});

test("describeEntry gives short readable labels", () => {
  assert.equal(describeEntry(entry("x.m3u8", "hls")), "HLS stream");
  assert.equal(describeEntry(entry("x.mpd", "dash")), "DASH stream");
  assert.equal(describeEntry(entry("https://x.com/a", "file", { type: "video/mp4", size: 2.9 * MB })), "MP4 · 2.9 MB");
  assert.equal(describeEntry(entry("https://x.com/a", "file", { type: "audio/mpeg", size: 376 * 1024 })), "MP3 · 376 KB");
  assert.equal(describeEntry(entry("https://x.com/a.webm", "file", { type: "video/webm" })), "WEBM");
});

test("rankMedia puts the video page right after the element's own source", () => {
  const list = [entry("stream.m3u8", "hls"), entry("https://youtu.be/x", "page"), entry("v.mp4", "file", { type: "video/mp4", size: 3 * MB })];
  assert.deepEqual(rankMedia(list, "").map((e) => e.kind), ["page", "hls", "file"]);
  assert.equal(rankMedia(list, "v.mp4")[0].url, "v.mp4");
});

test("describeEntry labels the page entry without naming the extractor", () => {
  assert.equal(describeEntry(entry("https://youtu.be/x", "page")), "Best quality");
});

test("describeEntry labels the audio-only variant", () => {
  assert.equal(describeEntry({ ...entry("https://youtu.be/x", "page"), audio: "m4a" }), "Audio only · M4A");
  assert.equal(describeEntry({ ...entry("https://youtu.be/x", "page"), audio: "mp3" }), "Audio only · MP3");
});

test("describeEntry shows a real quality with its estimated size", () => {
  const base = entry("https://youtu.be/x", "page");
  assert.equal(describeEntry({ ...base, maxHeight: 960, quality: "1080p", sizeBytes: 281 * MB }), "1080p · ~281 MB");
  assert.equal(describeEntry({ ...base, maxHeight: 960, quality: "1080p" }), "1080p");
});

test("pickVideo chooses the video with the largest visible eligible area", () => {
  const viewport = { width: 1000, height: 600 };
  const rect = (left, top, width, height) => ({ left, top, width, height, right: left + width, bottom: top + height });
  const thumbnail = rect(0, 0, 160, 90);
  const offscreen = rect(0, 900, 900, 500);
  const small = rect(0, 0, 320, 180);
  const main = rect(0, 100, 800, 450);
  assert.equal(pickVideo([thumbnail, offscreen, small, main], viewport), 3);
  assert.equal(pickVideo([thumbnail, offscreen], viewport), -1);
  assert.equal(pickVideo([], viewport), -1);
  // Hampir seluruhnya di luar layar: tidak cukup terlihat untuk diberi tombol.
  assert.equal(pickVideo([rect(0, 580, 800, 450)], viewport), -1);
});

test("pillLabel shows the type and size of the first entry, like other download managers", () => {
  assert.equal(pillLabel([entry("v.mp4", "file", { type: "video/mp4", size: 3 * MB })]), "Download · MP4 · 3 MB");
  assert.equal(pillLabel([entry("v.mp4", "file", { type: "video/mp4" })]), "Download · MP4");
  assert.equal(pillLabel([entry("a.m3u8", "hls")]), "Download · HLS");
  assert.equal(pillLabel([entry("a.mpd", "dash")]), "Download · DASH");
  assert.equal(pillLabel([entry("https://youtu.be/x", "page")]), "Download");
  assert.equal(pillLabel([]), "Download");
});

test("menuStatus locks the menu only while a page's quality list is loading", () => {
  const media = [entry("https://youtu.be/a", "page"), entry("https://x.com/v.mp4", "file")];
  const none = new Set();
  const first = new Set(["https://youtu.be/a"]);
  assert.deepEqual(menuStatus(media, first, none), { hint: "Loading qualities…", busy: true });
  assert.deepEqual(menuStatus(media, none, first), { hint: "Quality list unavailable", busy: false }, "gagal: pilihan lain tetap bisa dipakai");
  assert.deepEqual(menuStatus(media, none, none), { hint: "Choose what to download", busy: false });
  assert.deepEqual(menuStatus(media, new Set(["https://youtu.be/lama"]), none), { hint: "Choose what to download", busy: false }, "video sebelumnya tidak mengunci");
});
