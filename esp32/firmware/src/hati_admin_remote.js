"use strict";
(() => {
  const $ = id => document.getElementById(id);
  const canvas = $("canvas"), ctx = canvas.getContext("2d", { alpha: false }), keyboard = $("keyboard-input");
  let pin = "", id = "", sequence = 0, running = false, down = false, pointer = 0, pressedAt = 0, pending = [];
  const colors = new Uint32Array(65536);
  for (let i = 0; i < colors.length; i++) {
    const r = i >> 11, g = i >> 5 & 63, b = i & 31;
    colors[i] = (255 << 24 | (b << 3 | b >> 2) << 16 | (g << 2 | g >> 4) << 8 | (r << 3 | r >> 2)) >>> 0;
  }
  function status(text) { $("status").textContent = text; }
  async function request(path, body, keepalive = false) {
    const response = await fetch(path, {
      method: "PUT", cache: "no-store", keepalive,
      headers: { Authorization: `Bearer ${pin}`, "X-HATi-Admin": "1", "Content-Type": "text/plain" }, body
    });
    if (!response.ok) {
      if (response.status === 401) {
        pin = ""; $("login").hidden = false; canvas.hidden = true; $("keyboard").hidden = true;
        ctx.clearRect(0, 0, canvas.width, canvas.height);
      }
      throw new Error(`Remote request failed (${response.status})`);
    }
    return response;
  }
  function enqueue(message) {
    if (!running) return;
    if (message[0] === "m" && pending.at(-1)?.[0] === "m") pending[pending.length - 1] = message;
    else if (pending.length < 512) pending.push(message);
    else { running = false; status("Input queue full; reconnect."); $("reconnect").hidden = false; }
  }
  function draw(buffer) {
    const data = new Uint8Array(buffer), view = new DataView(buffer);
    if (data[0] !== 1) throw new Error("Invalid remote frame");
    let i = 1;
    while (i < data.length) {
      if (i + 8 > data.length) throw new Error("Truncated remote frame");
      const x = view.getUint16(i, true), y = view.getUint16(i + 2, true);
      const width = view.getUint16(i + 4, true), height = view.getUint16(i + 6, true);
      i += 8;
      if (!width || !height || x + width > canvas.width || y + height > canvas.height) throw new Error("Invalid remote rectangle");
      const pixels = new Uint16Array(width * height);
      let n = 0, last = 0;
      while (n < pixels.length) {
        if (i >= data.length) throw new Error("Truncated remote pixels");
        const code = data[i++];
        let kind = code >> 6, count;
        if (kind === 3) {
          if (i >= data.length) throw new Error("Truncated remote run");
          count = ((code & 31) << 8 | data[i++]) + 1; kind = code >> 5 & 1;
        } else count = (code & 63) + 1;
        if (n + count > pixels.length || kind === 1 && n < width) throw new Error("Invalid remote run");
        while (count--) {
          if (kind === 1) last = pixels[n - width];
          else if (kind === 2) {
            if (i + 2 > data.length) throw new Error("Truncated remote pixel");
            last = data[i] | data[i + 1] << 8; i += 2;
          }
          pixels[n++] = last;
        }
      }
      const image = ctx.createImageData(width, height), converted = new Uint32Array(image.data.buffer);
      for (let n = 0; n < pixels.length; n++) converted[n] = colors[pixels[n]];
      ctx.putImageData(image, x, y);
    }
  }
  async function drawFrame(response) {
    const type = response.headers?.get?.("Content-Type")?.toLowerCase() || "";
    if (type.startsWith("image/jpeg")) {
      const blob = await response.blob();
      const bitmap = await createImageBitmap(blob, { imageOrientation: "from-image" });
      try { ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height); }
      finally { bitmap.close?.(); }
      return 1;
    }
    const buffer = await response.arrayBuffer();
    draw(buffer);
    return buffer.byteLength;
  }
  async function loop() {
    while (running) {
      const messages = pending.splice(0, 64);
      const body = `${id},${sequence + 1}\n${messages.join("\n")}`;
      let response;
      try {
        try { response = await request("/admin/remote/step", body); }
        catch (error) {
          if (!running || error.message.startsWith("Remote request failed")) throw error;
          await new Promise(resolve => setTimeout(resolve, 300));
          response = await request("/admin/remote/step", body);
        }
        const bytes = await drawFrame(response);
        sequence++;
        if (bytes === 1 && pending.length === 0) await new Promise(resolve => setTimeout(resolve, 40));
      } catch (error) {
        running = false; down = false; canvas.hidden = true; $("keyboard").hidden = true;
        status(error.message); $("reconnect").hidden = false;
      }
    }
  }
  async function connect() {
    running = false; pending = []; down = false; id = ""; sequence = 0;
    canvas.hidden = true; $("keyboard").hidden = true;
    $("reconnect").hidden = true; status("Connecting...");
    try {
      const response = await request("/admin/remote/start", "");
      if (!response.headers.get("Content-Type")?.toLowerCase().startsWith("application/json"))
        throw new Error("Remote requires updated firmware.");
      const session = await response.json();
      if (typeof session.id !== "string" || !/^[0-9a-f]{32}$/.test(session.id) || !Number.isInteger(session.width) ||
          !Number.isInteger(session.height) || session.width <= 0 || session.height <= 0 ||
          session.width > 4096 || session.height > 4096 || session.width * session.height > 4194304)
        throw new Error("Invalid remote session");
      id = session.id; canvas.width = session.width; canvas.height = session.height;
      $("login").hidden = true; canvas.hidden = false; $("keyboard").hidden = false;
      running = true; status("Connected"); void loop();
    } catch (error) { status(error.message); $("reconnect").hidden = false; }
  }
  function point(event) {
    const r = canvas.getBoundingClientRect();
    const clamp = (v, max) => Math.max(0, Math.min(max - 1, Math.floor(v * max)));
    return `${clamp((event.clientX - r.left) / r.width, canvas.width)},${clamp((event.clientY - r.top) / r.height, canvas.height)}`;
  }
  canvas.onpointerdown = event => {
    if (!running || down || event.button === 1) return;
    event.preventDefault(); canvas.setPointerCapture(event.pointerId);
    down = true; pointer = event.pointerId; pressedAt = performance.now(); enqueue(`d${point(event)}`);
    if (event.pointerType === "mouse") keyboard.focus({ preventScroll: true });
  };
  canvas.onpointermove = event => { if (down && event.pointerId === pointer && event.buttons) enqueue(`m${point(event)}`); };
  canvas.onpointerup = canvas.onpointercancel = event => {
    if (down && event.pointerId === pointer) {
      const owner = id, heldPointer = pointer;
      const release = () => {
        if (id === owner && down && pointer === heldPointer) { down = false; enqueue("u"); }
      };
      if (event.type === "pointerup" && event.button === 2) setTimeout(release, Math.max(0, 700 - (performance.now() - pressedAt)));
      else release();
    }
  };
  canvas.oncontextmenu = event => event.preventDefault();
  let wheel = 0;
  canvas.addEventListener("wheel", event => {
    event.preventDefault(); wheel += event.deltaMode ? event.deltaY * 40 : event.deltaY;
    for (let i = 0; i < 5 && Math.abs(wheel) >= 80; i++) {
      const direction = Math.sign(wheel); enqueue(`w${point(event)},${direction}`); wheel -= direction * 80;
    }
  }, { passive: false });
  const keys = new Set(["Enter", "Backspace", "Tab", "Escape", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "Delete", "PageUp", "PageDown"]);
  addEventListener("keydown", event => {
    if (!running || event.isComposing || event.key === "Unidentified" || event.ctrlKey && !event.altKey || event.metaKey) return;
    if (keys.has(event.key)) { enqueue(`k${event.key}`); event.preventDefault(); }
    else if ([...event.key].length === 1 && event.target !== keyboard) { enqueue(`t${event.key}`); event.preventDefault(); }
  });
  function clearKeyboard() { keyboard.value = " "; keyboard.setSelectionRange(1, 1); }
  function typeKeyboard() {
    const value = keyboard.value;
    if (!value) enqueue("kBackspace");
    else for (const char of value[0] === " " ? value.slice(1) : value) enqueue(`t${char}`);
    clearKeyboard();
  }
  keyboard.addEventListener("input", event => { if (!event.isComposing) typeKeyboard(); });
  keyboard.addEventListener("compositionend", typeKeyboard);
  addEventListener("paste", event => {
    if (!running) return;
    const text = event.clipboardData.getData("text");
    if (text.length > 500) status("Only the first 500 characters were pasted.");
    for (const char of text.slice(0, 500)) if (char !== "\r") enqueue(char === "\n" ? "kEnter" : char === "\t" ? "kTab" : `t${char}`);
    event.preventDefault();
  });
  $("keyboard").onclick = () => keyboard.focus();
  $("reconnect").onclick = () => void connect();
  $("login").onsubmit = event => { event.preventDefault(); pin = $("pin").value; $("pin").value = ""; void connect(); };
  addEventListener("pagehide", () => {
    if (id) void request("/admin/remote/close", id, true).catch(error => console.warn("Remote close failed:", error.message));
  });
  clearKeyboard();
  fetch("/admin/status", { cache: "no-store" }).then(async response => {
    if (!response.ok) throw new Error(`Status request failed (${response.status})`);
    const device = await response.json();
    if (typeof device.pin_required !== "boolean") throw new Error("Invalid device status");
    if (device.pin_required) { $("login").hidden = false; status("Enter the Admin PIN."); }
    else void connect();
  }).catch(error => { status(error.message); $("reconnect").hidden = false; });
})();
