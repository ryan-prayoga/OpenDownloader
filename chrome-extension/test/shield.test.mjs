import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

import { keepOnTop } from "../lib/overlay.js";

/** Jalankan content.js seperti Chrome (skrip klasik) dengan `window` tiruan. */
function loadContentScript() {
  const listeners = [];
  const context = {
    window: { addEventListener: (type, fn, options) => listeners.push({ type, fn, options }) },
    chrome: { runtime: { getURL: (path) => path } },
    console: { debug() {} },
  };
  context.globalThis = context;
  vm.runInNewContext(readFileSync(new URL("../content.js", import.meta.url), "utf8"), context);
  const dispatch = (type, path, { isTrusted = true } = {}) => {
    const calls = { stopped: false, prevented: false };
    const event = {
      type, isTrusted, composedPath: () => path,
      stopImmediatePropagation: () => { calls.stopped = true; },
      preventDefault: () => { calls.prevented = true; },
    };
    for (const l of listeners) if (l.type === type) l.fn(event);
    return calls;
  };
  return { listeners, dispatch, shield: context.opendownloaderShield, loadOverlay: context.loadOverlay };
}

const CLICKS = ["pointerdown", "pointerup", "mousedown", "mouseup", "click", "auxclick", "touchstart", "touchend"];

test("the click shield is installed synchronously on window in the capture phase", () => {
  const { listeners } = loadContentScript();
  for (const type of CLICKS) {
    assert.ok(listeners.some((l) => l.type === type && l.options.capture === true), type);
  }
});

test("events on the button never reach the page's own click handlers, and a real click activates it", () => {
  const { dispatch, shield } = loadContentScript();
  const host = {};
  const activated = [];
  shield.host = host;
  shield.activate = (path) => activated.push(path);
  const path = ["button", "shadow-root", host];
  for (const type of CLICKS) assert.equal(dispatch(type, path).stopped, true, type);
  assert.deepEqual(activated, [path], "hanya `click` yang menjalankan aksi, sekali");
  assert.equal(dispatch("click", path).prevented, true);
});

test("clicks synthesised by page scripts are swallowed without starting a download", () => {
  const { dispatch, shield } = loadContentScript();
  const host = {};
  let activated = 0;
  shield.host = host;
  shield.activate = () => { activated += 1; };
  dispatch("click", [host], { isTrusted: false });
  assert.equal(activated, 0);
});

test("events elsewhere on the page are left alone", () => {
  const { dispatch, shield } = loadContentScript();
  assert.deepEqual(dispatch("click", ["video"]), { stopped: false, prevented: false }, "belum ada tombol");
  shield.host = {};
  assert.deepEqual(dispatch("click", ["video"]), { stopped: false, prevented: false });
});

// ---------------------------------------------------------------- memuat tombol melayang

test("the overlay module is imported once, without waiting for the page, when the first import works", async () => {
  const { loadOverlay } = loadContentScript();
  const urls = [];
  let waited = false;
  const module = await loadOverlay(async (url) => (urls.push(url), "overlay"), async () => { waited = true; });
  assert.equal(module, "overlay");
  assert.deepEqual(urls, ["lib/overlay.js"]);
  assert.equal(waited, false);
});

test("a cancelled import (media file opened in a tab) is retried after the page loads, at another URL", async () => {
  const { loadOverlay } = loadContentScript();
  const steps = [];
  const module = await loadOverlay(
    async (url) => {
      steps.push(url);
      if (steps.length === 1) throw new TypeError("Failed to fetch dynamically imported module");
      return "overlay";
    },
    async () => { steps.push("load"); },
  );
  assert.equal(module, "overlay");
  assert.deepEqual(steps, ["lib/overlay.js", "load", "lib/overlay.js?retry"]);
});

test("the overlay is retried only once", async () => {
  const { loadOverlay } = loadContentScript();
  let imports = 0;
  await assert.rejects(loadOverlay(async () => { imports += 1; throw new TypeError("fail"); }, async () => {}), TypeError);
  assert.equal(imports, 2);
});

test("the content script runs before any page script", () => {
  const manifest = JSON.parse(readFileSync(new URL("../manifest.json", import.meta.url), "utf8"));
  assert.equal(manifest.content_scripts[0].run_at, "document_start");
});

// ---------------------------------------------------------------- top layer

function fakeHost() {
  const log = [];
  let open = false;
  return {
    log,
    matches: (selector) => selector === ":popover-open" && open,
    showPopover() { open = true; log.push("show"); },
    hidePopover() { open = false; log.push("hide"); },
  };
}

test("keepOnTop puts the button in the top layer and leaves it alone while uncovered", () => {
  const host = fakeHost();
  const doc = { elementFromPoint: () => host };
  keepOnTop(host, { x: 5, y: 5 }, doc);
  keepOnTop(host, { x: 5, y: 5 }, doc);
  assert.deepEqual(host.log, ["show"]);
});

test("keepOnTop re-raises the button when something covers it", () => {
  const host = fakeHost();
  keepOnTop(host, { x: 5, y: 5 }, { elementFromPoint: () => host });
  keepOnTop(host, { x: 5, y: 5 }, { elementFromPoint: () => ({ tagName: "DIALOG" }) });
  assert.deepEqual(host.log, ["show", "hide", "show"]);
});

test("keepOnTop does nothing harmful without popover support", () => {
  assert.doesNotThrow(() => keepOnTop({}, { x: 0, y: 0 }, { elementFromPoint: () => null }));
});
