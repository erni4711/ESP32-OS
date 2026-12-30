const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const script = fs.readFileSync(path.join(__dirname, "..", "src", "hati_admin_remote.js"), "utf8");

test("remote signs in, draws a frame, sends ordered input, and returns to login on PIN failure", async () => {
  const elements = new Map(), events = new Map(), requests = [];
  let firstStep, resolveStep, drawn;
  const image = {
    createImageData: (w, h) => ({ data: new Uint8ClampedArray(w * h * 4) }),
    putImageData: value => { drawn = [...value.data]; },
    clearRect() {}
  };
  function element() {
    return {
      hidden: true, value: "", textContent: "", width: 0, height: 0,
      addEventListener(name, callback) { this[name] = callback; },
      getContext() { return image; }, setSelectionRange() {}, setPointerCapture() {}, focus() {},
      getBoundingClientRect() { return { left: 0, top: 0, width: 2, height: 2 }; }
    };
  }
  const id = "0123456789abcdef0123456789abcdef";
  const binary = Uint8Array.from([1, 0,0, 0,0, 1,0, 1,0, 0x80, 0,0xf8]).buffer;
  const ok = data => ({ ok: true, status: 200, headers: { get: () => "application/json" }, json: async () => data });
  const context = {
    document: { getElementById(name) { if (!elements.has(name)) elements.set(name, element()); return elements.get(name); } },
    fetch: async (url, options) => {
      requests.push({ url, options });
      if (url === "/admin/status") return ok({ pin_required: true });
      if (url === "/admin/remote/start") return ok({ id, width: 2, height: 2 });
      if (url === "/admin/remote/step" && !firstStep) {
        firstStep = true;
        return new Promise(resolve => { resolveStep = resolve; });
      }
      if (url === "/admin/remote/step") return { ok: false, status: 401 };
      throw new Error(`unexpected ${url}`);
    },
    addEventListener(name, callback) { events.set(name, callback); },
    performance: { now: () => 100 }, setTimeout, console,
    Uint8Array, Uint16Array, Uint32Array, DataView, Set
  };
  vm.runInNewContext(script, context);
  const wait = async predicate => {
    for (let i = 0; i < 100 && !predicate(); i++) await new Promise(resolve => setImmediate(resolve));
    assert.ok(predicate(), "async remote operation completed");
  };
  await wait(() => !elements.get("login").hidden);
  context.document.getElementById("pin").value = "1234";
  elements.get("login").onsubmit({ preventDefault() {} });
  await wait(() => !!resolveStep);
  assert.equal(elements.get("pin").value, "");
  const canvas = elements.get("canvas");
  canvas.onpointerdown({ button: 0, pointerType: "mouse", pointerId: 7, clientX: 1, clientY: 1, preventDefault() {} });
  canvas.onpointerup({ type: "pointerup", button: 0, pointerId: 7 });
  events.get("keydown")({ key: "x", target: canvas, preventDefault() {} });
  resolveStep({ ok: true, arrayBuffer: async () => binary });
  await wait(() => requests.filter(item => item.url === "/admin/remote/step").length === 2);
  await wait(() => !elements.get("login").hidden);
  assert.deepEqual(drawn, [255, 0, 0, 255]);
  const writes = requests.filter(item => item.url.startsWith("/admin/remote/"));
  assert.ok(writes.every(item => item.options.headers.Authorization === "Bearer 1234"));
  assert.ok(writes.every(item => !item.url.includes("1234") && !item.options.body.includes("Bearer")));
  assert.equal(writes[2].options.body, `${id},2\nd1,1\nu\ntx`);
  assert.match(elements.get("status").textContent, /401/);
  assert.equal(canvas.hidden, true);
});

test("remote accepts a hardware JPEG frame", async () => {
  const elements = new Map(), events = new Map();
  let bitmapClosed = false, drawn = 0;
  const bitmap = { close() { bitmapClosed = true; } };
  const image = {
    drawImage(value, x, y, width, height) { drawn++; assert.equal(value, bitmap); assert.deepEqual([x,y,width,height], [0,0,2,2]); },
    clearRect() {}
  };
  function element() {
    return {
      hidden: true, value: "", textContent: "", width: 2, height: 2,
      addEventListener(name, callback) { this[name] = callback; },
      getContext() { return image; }, setSelectionRange() {}, setPointerCapture() {}, focus() {},
      getBoundingClientRect() { return { left: 0, top: 0, width: 2, height: 2 }; }
    };
  }
  const id = "0123456789abcdef0123456789abcdef";
  let steps = 0;
  const context = {
    document: { getElementById(name) { if (!elements.has(name)) elements.set(name, element()); return elements.get(name); } },
    fetch: async (url) => {
      if (url === "/admin/status") return { ok: true, status: 200, json: async () => ({ pin_required: false }) };
      if (url === "/admin/remote/start") return { ok: true, status: 200, headers: { get: () => "application/json" },
        json: async () => ({ id, width: 2, height: 2 }) };
      if (url === "/admin/remote/step") {
        if (steps++ === 0) return { ok: true, status: 200, headers: { get: () => "image/jpeg" }, blob: async () => ({}) };
        throw { ok: false, status: 401 };
      }
      if (url === "/admin/remote/close") return { ok: true, status: 200 };
      throw new Error(`unexpected ${url}`);
    },
    createImageBitmap: async () => bitmap,
    addEventListener(name, callback) { events.set(name, callback); },
    performance: { now: () => 0 }, setTimeout, console,
    Uint8Array, Uint16Array, Uint32Array, DataView, Set
  };
  vm.runInNewContext(script, context);
  for (let i = 0; i < 100 && drawn < 1; i++) await new Promise(resolve => setImmediate(resolve));
  assert.equal(drawn, 1);
  assert.equal(bitmapClosed, true);
});
