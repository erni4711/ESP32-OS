const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

function editorHelpers() {
  const html = fs.readFileSync(path.join(__dirname, "..", "src", "hati_admin.html"), "utf8");
  const script = html.match(/<script>([\s\S]*?)<\/script>/)[1]
    .replace("})();", "globalThis.helpers = { gridRanges, folderRanges, patchObject, clockEditorFields, tileChanges, selectTile, readTileFields, setVisual: value => { visual = value; }, initial: () => initialFields }; })();");
  const elements = new Map();
  const element = () => ({ value: "", dataset: {}, options: [], addEventListener() {}, append(option) { this.options.push(option); }, replaceChildren() { this.options = []; } });
  const context = {
    document: {
      getElementById(id) {
        if (!elements.has(id)) elements.set(id, element());
        return elements.get(id);
      },
      createElement: element
    },
    fetch: async () => ({ json: async () => ({ version: "test", certificate_sha256: "test" }) })
  };
  vm.runInNewContext(script, context);
  return { ...context.helpers, elements };
}

test("settings tiles are visually editable and retain unknown fields", () => {
  const { gridRanges, patchObject, tileChanges, selectTile, setVisual, initial, elements } = editorHelpers();
  const source = '[{"type":7,"title":"Settings","future":18446744073709551616}]';
  const grid = gridRanges(source);
  setVisual(grid);
  elements.get("tile-list").value = "0";
  selectTile();
  assert.equal(elements.get("tile-editor").hidden, false);
  assert.equal(elements.get("tile-type").value, "7");
  const fields = { ...initial(), title: "Panel" };
  assert.equal(patchObject(source, grid.ranges[0], tileChanges(grid.tiles[0], initial(), fields)),
    '[{"type":7,"title":"Panel","future":18446744073709551616}]');
});

test("tile icon names round-trip without changing unrelated fields", () => {
  const { gridRanges, patchObject, tileChanges, selectTile, readTileFields, setVisual, initial, elements } = editorHelpers();
  const source = '[{"type":4,"title":"Room","icon_name":"mdi:bed","future":18446744073709551616}]';
  const grid = gridRanges(source);
  setVisual(grid);
  elements.get("tile-list").value = "0";
  selectTile();
  assert.equal(elements.get("tile-icon").value, "mdi:bed");
  assert.equal(patchObject(source, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields())), source);
  elements.get("tile-icon").value = "none";
  const changed = patchObject(source, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields()));
  assert.equal(JSON.parse(changed)[0].icon_name, "none");
  assert.match(changed, /"future":18446744073709551616/);
});

test("visual edits preserve wrapper, unknown fields, escaped strings and large numbers", () => {
  const { gridRanges, patchObject } = editorHelpers();
  const source = '{"future":18446744073709551616,"tiles":[{"type":10,"text_value":"old",'
    + '"other":{"quoted":"a }, \\" [ b","large":18446744073709551616}},{"type":1}]}';
  const grid = gridRanges(source);
  const changed = patchObject(source, grid.ranges[0], { text_value: "new", span_w: 2 });
  assert.equal(changed, source.replace('"text_value":"old"', '"text_value":"new"')
    .replace('"large":18446744073709551616}}', '"large":18446744073709551616},"span_w":2}'));
  assert.equal(gridRanges(changed).tiles.length, 2);
});

test("visual editor rejects invalid grid shapes and oversized tile lists", () => {
  const { gridRanges } = editorHelpers();
  assert.throws(() => gridRanges('{"tiles":{}}'));
  assert.throws(() => gridRanges('[null]'));
  assert.throws(() => gridRanges(JSON.stringify(Array.from({ length: 36 }, () => ({})))));
});

test("folder edits preserve both document shapes, unknown fields and large numbers", () => {
  const { folderRanges, patchObject } = editorHelpers();
  for (const source of [
    '[{"id":0,"name":"Old","future":18446744073709551616}]',
    '{"success":true,"future":18446744073709551616,"folders":[{"id":0,"name":"Old","future":18446744073709551616}]}'
  ]) {
    const folders = folderRanges(source);
    const changed = patchObject(source, folders.ranges[0], { name: "New", icon_name: "home" });
    assert.equal(changed, source.replace('"name":"Old"', '"name":"New"')
      .replace('"future":18446744073709551616}', '"future":18446744073709551616,"icon_name":"home"}'));
    assert.equal(folderRanges(changed).entries[0].name, "New");
  }
});

test("folder editor rejects invalid metadata and duplicate IDs", () => {
  const { folderRanges } = editorHelpers();
  for (const input of [
    '{"success":false,"folders":[]}', '[{"id":0},{"id":0}]', '[{"id":10}]',
    '[{"id":0,"parent_id":-1}]', '[{"id":0,"name":null}]', '[{"id":0,"pin_enabled":1}]'
  ]) assert.throws(() => folderRanges(input));
});

test("clock controls load legacy settings and match preview defaults", () => {
  const { clockEditorFields } = editorHelpers();
  const legacy = clockEditorFields({
    sensor_decimals: "3", sensor_gauge_min: "2", sensor_gauge_max: "3",
    clock_shadow: "1", clock_show_battery: true, key_code: 48, key_modifier: "24"
  });
  assert.equal(legacy.clock_show_time, true);
  assert.equal(legacy.clock_show_date, true);
  assert.equal(legacy.clock_time_format, 2);
  assert.equal(legacy.clock_date_format, 3);
  assert.equal(legacy.clock_shadow, true);
  assert.equal(legacy.clock_show_battery, true);
  assert.equal(legacy.key_code, 48);
  assert.equal(legacy.key_modifier, 24);
  const fallback = clockEditorFields({ clock_flags: 0, clock_show_date: true, clock_time_format: " 2" });
  assert.equal(fallback.clock_show_time, false);
  assert.equal(fallback.clock_show_date, true);
  assert.equal(fallback.clock_time_format, 0);
});

test("clock edits synchronize existing legacy format fields without changing unrelated data", () => {
  const { gridRanges, patchObject, clockEditorFields, tileChanges } = editorHelpers();
  const source = '[{"type":9,"sensor_gauge_min":"0","sensor_gauge_max":1,"future":18446744073709551616}]';
  const grid = gridRanges(source);
  const tile = grid.tiles[0];
  const initial = { type: 9, ...clockEditorFields(tile) };
  const fields = { ...initial, clock_time_format: 2, clock_date_format: 3, clock_show_battery: true };
  const changed = patchObject(source, grid.ranges[0], tileChanges(tile, initial, fields));
  assert.equal(changed, '[{"type":9,"sensor_gauge_min":2,"sensor_gauge_max":3,"future":18446744073709551616,"clock_show_battery":true,"clock_time_format":2,"clock_date_format":3}]');
  assert.equal(patchObject(source, grid.ranges[0], tileChanges(tile, initial, initial)), source);
});

test("sensor editor reads legacy entities and preserves unknown data", () => {
  const { gridRanges, patchObject, tileChanges, selectTile, readTileFields, setVisual, initial, elements } = editorHelpers();
  const source = '[{"type":1,"sensor_entity":"sensor.room","sensor_unit":"C","sensor_decimals":1,"future":18446744073709551616}]';
  const grid = gridRanges(source);
  setVisual(grid);
  elements.get("tile-list").value = "0";
  selectTile();
  assert.equal(elements.get("tile-entity").value, "sensor.room");
  assert.equal(patchObject(source, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields())), source);
  elements.get("tile-entity").value = "sensor.other";
  elements.get("tile-sensor-mode").value = "1";
  elements.get("tile-sensor-min").value = "-10";
  elements.get("tile-sensor-max").value = "50";
  const changed = patchObject(source, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields()));
  assert.equal(JSON.parse(changed)[0].entity_id, "sensor.other");
  assert.match(changed, /"future":18446744073709551616/);
  elements.get("tile-sensor-max").value = "-11";
  assert.throws(() => readTileFields(), /Gauge maximum/);
});

test("switch editor validates controllable entities", () => {
  const { gridRanges, selectTile, readTileFields, setVisual, elements } = editorHelpers();
  setVisual(gridRanges('[{"type":5,"switch_entity":"light.room"}]'));
  elements.get("tile-list").value = "0";
  selectTile();
  assert.equal(readTileFields().entity_id, "light.room");
  elements.get("tile-entity").value = "sensor.room";
  assert.throws(() => readTileFields(), /switch or light/);
});

test("scene editor reads legacy scene aliases, preserves unknown fields and validates entities", () => {
  const { gridRanges, patchObject, tileChanges, selectTile, readTileFields, setVisual, initial, elements } = editorHelpers();
  const source = '[{"type":2,"scene_alias":"scene.evening","future":18446744073709551616}]';
  const grid = gridRanges(source);
  setVisual(grid);
  elements.get("tile-list").value = "0";
  selectTile();
  assert.equal(elements.get("tile-entity").value, "scene.evening");
  assert.equal(patchObject(source, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields())), source);
  elements.get("tile-entity").value = "script.goodnight";
  const changed = patchObject(source, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields()));
  assert.equal(JSON.parse(changed)[0].entity_id, "script.goodnight");
  assert.match(changed, /"future":18446744073709551616/);
  elements.get("tile-entity").value = "light.room";
  assert.throws(() => readTileFields(), /require a scene or script entity/);
});

test("climate editor preserves legacy fields and validates the entity", () => {
  const { gridRanges, patchObject, tileChanges, selectTile, readTileFields, setVisual, initial, elements } = editorHelpers();
  const source = '[{"type":17,"climate_entity":"climate.room","future":18446744073709551616}]';
  const grid = gridRanges(source);
  setVisual(grid);
  elements.get("tile-list").value = "0";
  selectTile();
  assert.equal(elements.get("tile-entity").value, "climate.room");
  assert.equal(patchObject(source, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields())), source);
  elements.get("tile-entity").value = "climate.other";
  const changed = patchObject(source, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields()));
  assert.equal(JSON.parse(changed)[0].entity_id, "climate.other");
  assert.match(changed, /"future":18446744073709551616/);
  elements.get("tile-entity").value = "sensor.room";
  assert.throws(() => readTileFields(), /require a climate entity/);
});

async function adminPage(pinRequired) {
  const html = fs.readFileSync(path.join(__dirname, "..", "src", "hati_admin.html"), "utf8");
  const script = html.match(/<script>([\s\S]*?)<\/script>/)[1];
  const elements = new Map(), requests = [];
  let required = pinRequired, acceptedPin = "0123", confirmResult = true, confirmations = 0;
  const element = () => ({
    value: "", dataset: {}, options: [], events: {}, hidden: false,
    addEventListener(type, handler) { this.events[type] = handler; },
    append(option) { this.options.push(option); if (!this.value) this.value = option.value; },
    replaceChildren() { this.options = []; this.value = ""; }
  });
  const context = {
    Headers,
    document: {
      getElementById(id) { if (!elements.has(id)) elements.set(id, element()); return elements.get(id); },
      createElement: element
    },
    window: { confirm: () => { confirmations++; return confirmResult; } },
    fetch: async (url, options = {}) => {
      requests.push({ url, options });
      if (url === "/admin/status") return { ok: true, json: async () => ({ pin_required: required, version: "test", certificate_sha256: "test" }) };
      const authorized = !required || options.headers.get("Authorization") === `Bearer ${acceptedPin}`;
      if (!authorized) return { ok: false, status: 401, text: async () => '{"error":"Incorrect admin PIN"}' };
      const body = url.startsWith("/admin/tiles") || url === "/admin/folders" ? "[]" : "{}";
      return { ok: true, status: 200, text: async () => body };
    }
  };
  vm.runInNewContext(script, context);
  await new Promise(resolve => setImmediate(resolve));
  return {
    elements, requests,
    setPin(value) { required = value !== null; acceptedPin = value; },
    setConfirm(value) { confirmResult = value; },
    confirmations() { return confirmations; }
  };
}

test("HTTP Home Assistant settings require warning confirmation", async () => {
  const page = await adminPage(false);
  const { elements, requests } = page;
  elements.get("ha-url").value = "http://ha.example:8123";
  page.setConfirm(false);
  await elements.get("ha-settings-form").events.submit({ preventDefault() {} });
  assert.equal(page.confirmations(), 1);
  assert.equal(requests.filter(request => request.options.method === "PUT").length, 0);
  page.setConfirm(true);
  await elements.get("ha-settings-form").events.submit({ preventDefault() {} });
  assert.equal(page.confirmations(), 2);
  assert.equal(requests.filter(request => request.options.method === "PUT").length, 1);
});

test("admin opens without a PIN and adds the anti-CSRF header on writes", async () => {
  const { elements, requests } = await adminPage(false);
  assert.equal(elements.get("editor").hidden, false);
  assert.match(elements.get("status").textContent, /PIN disabled/);
  await elements.get("save-tiles").events.click();
  const write = requests.find(request => request.options.method === "PUT");
  assert.equal(write.options.headers.get("X-HATi-Admin"), "1");
});

test("admin requires the PIN and returns to login after a PIN change", async () => {
  const { elements, requests, setPin } = await adminPage(true);
  assert.equal(elements.get("login").hidden, false);
  assert.equal(requests.length, 1);
  if (!elements.has("token")) elements.set("token", { value: "" });
  elements.get("token").value = "0123";
  await elements.get("login-form").events.submit({ preventDefault() {} });
  assert.equal(elements.get("editor").hidden, false);
  assert.equal(requests[1].options.headers.get("Authorization"), "Bearer 0123");
  setPin("9999");
  await elements.get("save-tiles").events.click();
  assert.equal(elements.get("login").hidden, false);
  assert.equal(elements.get("editor").hidden, true);
});
