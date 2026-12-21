const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

test("embedded admin assets fit the 64 KiB HTTPS response limit", () => {
  for (const name of ["hati_admin.html", "hati_admin.js"]) {
    const size = fs.statSync(path.join(__dirname, "..", "src", name)).size;
    assert.ok(size <= 64 * 1024, `${name} is ${size} bytes`);
  }
});

function editorHelpers() {
  const script = fs.readFileSync(path.join(__dirname, "..", "src", "hati_admin.js"), "utf8")
    .replace("})();", "globalThis.helpers = { gridRanges, folderRanges, patchObject, clockEditorFields, tileChanges, tileColor, tileIcon, selectTile, readTileFields, refreshVisual, moveTile, chooseGridCell, applyTile, setVisual: value => { visual = value; }, initial: () => initialFields }; })();");
  const elements = new Map();
  const element = () => ({ value: "", dataset: {}, style: {}, options: [], addEventListener() {}, setAttribute() {}, querySelectorAll() { return []; }, remove() {}, append(option) { this.options.push(option); }, replaceChildren() { this.options = []; } });
  const context = {
    TextEncoder,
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

test("grid preview uses configured colors and icons with safe fallbacks", () => {
  const { tileColor, tileIcon } = editorHelpers();
  assert.equal(tileColor({ type: 1, bg_color: 0x123456 }), 0x123456);
  assert.equal(tileColor({ type: 1, bg_color: 0x1123456 }), 0x123456);
  assert.equal(tileColor({ type: 1, bg_color: 0x1000000 }), 0);
  assert.equal(tileColor({ type: 1, bg_color: 0 }), 0x1e3a5f);
  assert.equal(tileIcon({ type: 1, icon_name: "mdi:lightbulb" }).name, "lightbulb");
  assert.equal(tileIcon({ type: 1, icon_name: "none" }), null);
  assert.equal(tileIcon({ type: 1, icon_name: "mdi:unknown-icon" }).approximate, true);
});

test("editing another field preserves an imported encoded background color", () => {
  const { gridRanges, patchObject, tileChanges, selectTile, readTileFields, setVisual, initial, elements } = editorHelpers();
  const source = '[{"type":10,"title":"Old","bg_color":17970262}]';
  const grid = gridRanges(source);
  setVisual(grid);
  elements.get("tile-list").value = "0";
  selectTile();
  assert.equal(elements.get("tile-color").value, "#123456");
  assert.match(elements.get("tile-hint").textContent, /does not yet render/);
  elements.get("tile-title").value = "New";
  const changed = patchObject(source, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields()));
  assert.equal(JSON.parse(changed)[0].bg_color, 17970262);
});

test("visual grid moves tiles without losing unknown fields or document wrappers", () => {
  const { refreshVisual, moveTile, elements } = editorHelpers();
  const source = '{"future":18446744073709551616,"tiles":[{"type":10,"col":0,"row":0,"span_w":2,"title":"A","extra":18446744073709551616},{"type":21,"col":4,"row":2}]}';
  elements.get("tiles").value = source;
  refreshVisual();
  assert.equal(elements.get("tile-grid").options.length, 37);
  moveTile(0, 1, 1);
  const saved = elements.get("tiles").value;
  assert.match(saved, /"future":18446744073709551616/);
  assert.match(saved, /"extra":18446744073709551616/);
  assert.deepEqual(JSON.parse(saved).tiles[0].col, 1);
  assert.deepEqual(JSON.parse(saved).tiles[0].row, 1);
  moveTile(1, 5, 3);
  assert.equal(JSON.parse(elements.get("tiles").value).tiles[1].col, 5);
});

test("visual grid rejects moves outside the grid or over occupied tiles", () => {
  const { refreshVisual, moveTile, elements } = editorHelpers();
  const source = '[{"type":10,"col":0,"row":0,"span_w":2},{"type":1,"col":4,"row":2}]';
  elements.get("tiles").value = source;
  refreshVisual();
  assert.throws(() => moveTile(0, 6, 0), /beyond/);
  assert.throws(() => moveTile(0, 3, 2), /overlaps/);
  assert.equal(elements.get("tiles").value, source);
});

test("invalid replacement JSON clears the previous layout", () => {
  const { refreshVisual, elements } = editorHelpers();
  elements.get("tiles").value = '[{"type":10}]';
  refreshVisual();
  assert.equal(elements.get("tile-grid").options.length, 36);
  elements.get("tiles").value = "{";
  assert.throws(() => refreshVisual());
  assert.equal(elements.get("tile-grid").options.length, 0);
  assert.equal(elements.get("tile-editor").hidden, true);
});

test("selecting an empty cell creates no tile until the form is applied", () => {
  const { refreshVisual, chooseGridCell, applyTile, elements } = editorHelpers();
  const source = '{"future":18446744073709551616,"tiles":[]}';
  elements.get("tiles").value = source;
  refreshVisual();
  chooseGridCell(4, 3);
  assert.equal(elements.get("tiles").value, source);
  assert.equal(elements.get("tile-col").value, "4");
  assert.equal(elements.get("tile-row").value, "3");
  applyTile();
  assert.equal(elements.get("tiles").value, source);
  elements.get("tile-type").value = "10";
  elements.get("tile-title").value = "New tile";
  applyTile();
  const result = elements.get("tiles").value;
  assert.match(result, /"future":18446744073709551616/);
  assert.deepEqual(JSON.parse(result).tiles[0], { type: 10, col: 4, row: 3, title: "New tile" });
});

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

test("grid selection edits common fields of other and future tile types without losing their data", () => {
  const { gridRanges, patchObject, tileChanges, selectTile, readTileFields, setVisual, initial, elements } = editorHelpers();
  for (const type of [21, 99]) {
    const source = `[{"type":${type},"title":"Old","future":18446744073709551616}]`;
    const grid = gridRanges(source);
    setVisual(grid);
    elements.get("tile-list").value = "0";
    selectTile();
    assert.equal(elements.get("tile-editor").hidden, false);
    assert.match(elements.get("tile-hint").textContent, /Type-specific settings/);
    elements.get("tile-title").value = "New";
    const changed = patchObject(source, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields()));
    assert.equal(JSON.parse(changed)[0].type, type);
    assert.match(changed, /"future":18446744073709551616/);
  }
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
  setVisual(gridRanges('[{"type":2,"scene_entity":"scene.legacy"}]'));
  selectTile();
  assert.equal(elements.get("tile-entity").value, "scene.legacy");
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

test("weather, media, camera and WLED editors preserve legacy data and validate entity changes", () => {
  const cases = [
    [12, "weather_entity", "weather.home", "weather.other", "weather"],
    [15, "media_entity", "media_player.room", "media_player.other", "media_player"],
    [18, "camera_entity", "camera.front", "camera.back", "camera"],
    [21, "wled_entity", "light.strip", "light.other", "light"]
  ];
  for (const [type, key, original, replacement, domain] of cases) {
    const { gridRanges, patchObject, tileChanges, selectTile, readTileFields, setVisual, initial, elements } = editorHelpers();
    const source = `[{"type":${type},"${key}":"${original}","future":18446744073709551616}]`;
    const grid = gridRanges(source);
    setVisual(grid);
    elements.get("tile-list").value = "0";
    selectTile();
    assert.equal(elements.get("tile-entity-fields").hidden, false);
    assert.equal(elements.get("tile-entity").value, original);
    assert.equal(patchObject(source, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields())), source);
    elements.get("tile-entity").value = replacement;
    const changed = patchObject(source, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields()));
    assert.equal(JSON.parse(changed)[0].entity_id, replacement);
    assert.match(changed, /"future":18446744073709551616/);
    elements.get("tile-entity").value = "sensor.wrong";
    assert.throws(() => readTileFields(), new RegExp(`requires a ${domain} entity`));
    elements.get("tile-entity").value = "";
    assert.throws(() => readTileFields(), /valid Home Assistant entity ID/);
    setVisual(gridRanges(`[{"type":${type},"entity_id":"${replacement}","${key}":"${original}"}]`));
    selectTile();
    assert.equal(elements.get("tile-entity").value, replacement);
  }
});

test("editing common fields does not require repairing an unchanged legacy entity", () => {
  const { gridRanges, patchObject, tileChanges, selectTile, readTileFields, setVisual, initial, elements } = editorHelpers();
  for (const entity of ["", "legacy invalid "]) {
    const source = JSON.stringify([{ type: 12, weather_entity: entity, title: "Old" }]);
    const grid = gridRanges(source);
    setVisual(grid);
    elements.get("tile-list").value = "0";
    selectTile();
    elements.get("tile-title").value = "New";
    assert.equal(patchObject(source, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields())),
      source.replace('"Old"', '"New"'));
  }
});

test("gallery settings load all sources and preserve unrelated and inactive fields", () => {
  const { gridRanges, patchObject, tileChanges, selectTile, readTileFields, setVisual, initial, elements } = editorHelpers();
  for (const [source, entityVisible, sdVisible, mediaVisible] of [[0, false, true, false], [1, true, false, false], [2, false, false, true]]) {
    const text = `{"future":18446744073709551616,"tiles":[{"type":22,"gallery_source":${source},"gallery_path":"photos","gallery_entity":"camera.front","gallery_media_folder":"media-source://media_source/local/photos","gallery_interval":20,"other":18446744073709551616}]}`;
    const grid = gridRanges(text);
    setVisual(grid);
    elements.get("tile-list").value = "0";
    selectTile();
    assert.equal(elements.get("tile-gallery-fields").hidden, false);
    assert.equal(elements.get("tile-entity-fields").hidden, !entityVisible);
    assert.equal(elements.get("tile-gallery-sd-fields").hidden, !sdVisible);
    assert.equal(elements.get("tile-gallery-media-fields").hidden, !mediaVisible);
    assert.equal(elements.get("tile-entity").value, "camera.front");
    assert.equal(patchObject(text, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields())), text);
    elements.get("tile-gallery-interval").value = "30";
    const changed = patchObject(text, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields()));
    assert.equal(changed, text.replace('"gallery_interval":20', '"gallery_interval":30'));
  }
});

test("gallery source changes validate and persist SD, image entity, and Media settings", () => {
  const { gridRanges, patchObject, tileChanges, selectTile, readTileFields, setVisual, initial, elements } = editorHelpers();
  const text = '[{"type":22,"gallery_path":"photos","future":18446744073709551616}]';
  const grid = gridRanges(text);
  setVisual(grid);
  elements.get("tile-list").value = "0";
  selectTile();
  elements.get("tile-gallery-path").value = "../private";
  assert.throws(() => readTileFields(), /valid SD folder/);
  elements.get("tile-gallery-path").value = "photos/holiday";
  elements.get("tile-gallery-interval").value = "0";
  assert.throws(() => readTileFields(), /interval/);
  elements.get("tile-gallery-interval").value = "86401";
  assert.throws(() => readTileFields(), /interval/);
  elements.get("tile-gallery-interval").value = "15";
  elements.get("tile-gallery-source").value = "2";
  assert.throws(() => readTileFields(), /media-source/);
  elements.get("tile-gallery-media").value = "https://example.test/photos";
  assert.throws(() => readTileFields(), /media-source/);
  elements.get("tile-gallery-media").value = `media-source://${"é".repeat(506)}`;
  assert.throws(() => readTileFields(), /media-source/);
  elements.get("tile-gallery-media").value = "media-source://media_source/local/photos";
  const changed = patchObject(text, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields()));
  const result = JSON.parse(changed)[0];
  assert.equal(result.gallery_source, 2);
  assert.equal(result.gallery_path, "photos/holiday");
  assert.equal(result.gallery_media_folder, "media-source://media_source/local/photos");
  assert.equal(result.gallery_interval, 15);
  assert.match(changed, /"future":18446744073709551616/);
  elements.get("tile-gallery-source").value = "1";
  assert.throws(() => readTileFields(), /valid Home Assistant entity/);
  elements.get("tile-entity").value = "camera.front";
  assert.equal(readTileFields().entity_id, "camera.front");
});

test("gallery preserves invalid unchanged legacy settings when editing unrelated fields", () => {
  const { gridRanges, patchObject, tileChanges, selectTile, readTileFields, setVisual, initial, elements } = editorHelpers();
  const text = '[{"type":22,"gallery_source":2,"gallery_media_folder":"","gallery_interval":0,"title":"Old"}]';
  const grid = gridRanges(text);
  setVisual(grid);
  elements.get("tile-list").value = "0";
  selectTile();
  elements.get("tile-title").value = "New";
  assert.equal(patchObject(text, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields())),
    text.replace('"Old"', '"New"'));
});

test("gallery preserves an edited image entity when switching sources before applying", () => {
  const { gridRanges, patchObject, tileChanges, selectTile, readTileFields, setVisual, initial, elements } = editorHelpers();
  const text = '[{"type":22,"gallery_source":1,"sensor_entity":"image.legacy"}]';
  const grid = gridRanges(text);
  setVisual(grid);
  elements.get("tile-list").value = "0";
  selectTile();
  assert.equal(elements.get("tile-entity").value, "image.legacy");
  elements.get("tile-entity").value = "camera.front";
  elements.get("tile-gallery-source").value = "0";
  const changed = patchObject(text, grid.ranges[0], tileChanges(grid.tiles[0], initial(), readTileFields()));
  assert.equal(JSON.parse(changed)[0].entity_id, "camera.front");
  assert.equal(JSON.parse(changed)[0].gallery_source, 0);
});

async function adminPage(pinRequired, fixtures = {}) {
  const script = fs.readFileSync(path.join(__dirname, "..", "src", "hati_admin.js"), "utf8");
  const elements = new Map(), requests = [];
  let required = pinRequired, acceptedPin = "0123", confirmResult = true, confirmations = 0;
  const element = () => ({
    value: "", dataset: {}, style: {}, options: [], events: {}, attributes: {}, hidden: false, disabled: false,
    addEventListener(type, handler) { this.events[type] = handler; },
    setAttribute(name, value) { this.attributes[name] = value; },
    querySelector() { return this.options.find(child => child.className === "grid-tile" && child.attributes["aria-pressed"] === "true") || null; },
    querySelectorAll() { return []; },
    append(option) { this.options.push(option); if (!this.value) this.value = option.value; },
    replaceChildren() { this.options = []; this.value = ""; }
  });
  const context = {
    Headers, URLSearchParams, TextEncoder, setTimeout,
    document: {
      getElementById(id) {
        if (!elements.has(id)) {
          const item = element();
          elements.set(id, item);
          if (id === "tile-color-default") item.type = "checkbox";
          if (id === "tile-editor") item.querySelectorAll = () =>
            ["tile-type", "tile-title", "tile-color", "tile-color-default", "tile-target", "tile-gallery-source",
              "tile-gallery-path", "tile-gallery-media"].map(key => context.document.getElementById(key));
        }
        return elements.get(id);
      },
      createElement: element
    },
    window: { confirm: () => { confirmations++; return confirmResult; } },
    fetch: async (url, options = {}) => {
      requests.push({ url, options });
      if (url === "/admin/status") return { ok: true, json: async () => ({ pin_required: required, version: "test", certificate_sha256: "test" }) };
      const authorized = !required || options.headers.get("Authorization") === `Bearer ${acceptedPin}`;
      if (!authorized) return { ok: false, status: 401, text: async () => '{"error":"Incorrect admin PIN"}' };
      if (url === "/admin/gallery/browse" && fixtures.gallery) {
        const result = await fixtures.gallery(JSON.parse(options.body));
        return { ok: !result.status || result.status === 200, status: result.status || 200,
          text: async () => JSON.stringify(result.body) };
      }
      if (fixtures.failedFolder && url.startsWith(`/admin/tiles?folder=${fixtures.failedFolder}&`))
        return { ok: false, status: 503, text: async () => '{"error":"folder unavailable"}' };
      const body = url.startsWith("/admin/tiles") ? (fixtures.tiles?.[new URLSearchParams(url.split("?")[1]).get("folder")] || "[]")
        : url === "/admin/folders" ? (fixtures.folders || "[]") : "{}";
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

test("editing tile background updates its grid preview without changing saved JSON", async () => {
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":10,"title":"Test","bg_color":1193046}]' }
  });
  const color = elements.get("tile-color");
  const grid = elements.get("tile-grid");
  const tile = grid.querySelector(".grid-tile[aria-pressed=\"true\"]");
  assert.equal(color.value, "#123456");
  assert.equal(tile.style.backgroundColor, "#123456");
  color.value = "#e54a44";
  assert.equal(typeof color.events.input, "function", "color input must update the preview");
  color.events.input();
  assert.equal(tile.style.backgroundColor, "#e54a44");
  assert.equal(JSON.parse(elements.get("tiles").value)[0].bg_color, 1193046);
  assert.equal(elements.get("save-tiles").disabled, false);
});

test("choosing a color replaces the default and reverting restores the preview", async () => {
  const { elements } = await adminPage(false, { tiles: { 0: '[{"type":10,"title":"Test"}]' } });
  const color = elements.get("tile-color");
  const useDefault = elements.get("tile-color-default");
  const tile = elements.get("tile-grid").querySelector(".grid-tile[aria-pressed=\"true\"]");
  assert.equal(useDefault.checked, true);
  assert.equal(color.disabled, false);
  color.value = "#e54a44";
  color.events.input();
  assert.equal(useDefault.checked, false);
  assert.equal(tile.style.backgroundColor, "#e54a44");
  useDefault.checked = true;
  useDefault.events.change();
  assert.equal(color.value, "#353535");
  assert.equal(tile.style.backgroundColor, "#353535");
  assert.equal(elements.get("save-tiles").disabled, true);
});

test("HTTP Home Assistant settings require warning confirmation", async () => {
  const page = await adminPage(false);
  const { elements, requests } = page;
  elements.get("ha-url").value = "http://ha.example:8123";
  elements.get("ha-settings-form").events.input();
  page.setConfirm(false);
  await elements.get("ha-settings-form").events.submit({ preventDefault() {} });
  assert.equal(page.confirmations(), 1);
  assert.equal(requests.filter(request => request.options.method === "PUT").length, 0);
  page.setConfirm(true);
  await elements.get("ha-settings-form").events.submit({ preventDefault() {} });
  assert.equal(page.confirmations(), 2);
  assert.equal(requests.filter(request => request.options.method === "PUT").length, 1);
});

const flushGallery = () => new Promise(resolve => setImmediate(resolve));

test("SD gallery browser navigates and applies a folder without losing tile data", async () => {
  const { elements, requests } = await adminPage(false, {
    tiles: { 0: '[{"type":22,"title":"Photos","future":18446744073709551616}]' },
    gallery: async request => ({ body: { children: request.path === "" ? ["Pictures"] : ["Family"] } })
  });
  elements.get("gallery-browse-sd").events.click();
  await flushGallery();
  assert.equal(elements.get("gallery-browser-use").disabled, true);
  elements.get("gallery-browser-list").options[0].events.click();
  await flushGallery();
  elements.get("gallery-browser-list").options[0].events.click();
  await flushGallery();
  elements.get("gallery-browser-back").events.click();
  await flushGallery();
  elements.get("gallery-browser-list").options[0].events.click();
  await flushGallery();
  elements.get("gallery-browser-use").events.click();
  await flushGallery();
  assert.equal(elements.get("tile-gallery-path").value, "Pictures/Family");
  assert.equal(elements.get("save-tiles").disabled, false);
  assert.doesNotMatch(elements.get("tiles").value, /gallery_path/);
  elements.get("apply-tile").events.click();
  assert.match(elements.get("tiles").value, /"gallery_path":"Pictures\/Family"/);
  assert.match(elements.get("tiles").value, /"future":18446744073709551616/);
  assert.ok(requests.filter(r => r.url === "/admin/gallery/browse")
    .every(r => r.options.headers.get("X-HATi-Admin") === "1"));
});

test("Media gallery browser navigates sources and selects the actual media ID", async () => {
  let depth = 0;
  const calls = [];
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":22,"gallery_source":2,"title":"Photos"}]' },
    gallery: async request => {
      calls.push(request.action);
      if (request.action === "start") return { body: { token: 42 } };
      if (request.action === "status") return { body: { pending: false, children: depth < 2
        ? [{ id: depth + 1, name: depth ? "<Family>" : "Synology" }] : [] } };
      if (request.action === "enter") depth++;
      if (request.action === "up") depth--;
      if (request.action === "select") return { body: { path: "media-source://synology/photos" } };
      return { body: { pending: true } };
    }
  });
  elements.get("gallery-browse-media").events.click();
  await flushGallery();
  assert.equal(elements.get("gallery-browse-media").attributes["aria-expanded"], "true");
  assert.equal(elements.get("gallery-browse-sd").attributes["aria-expanded"], "false");
  elements.get("gallery-browser-list").options[0].events.click();
  await flushGallery();
  assert.equal(elements.get("gallery-browser-list").options[0].textContent, "📁 <Family>");
  elements.get("gallery-browser-list").options[0].events.click();
  await flushGallery();
  elements.get("gallery-browser-sources").events.click();
  await flushGallery();
  assert.equal(depth, 0);
  elements.get("gallery-browser-list").options[0].events.click();
  await flushGallery();
  elements.get("gallery-browser-use").events.click();
  await flushGallery();
  assert.equal(elements.get("tile-gallery-media").value, "media-source://synology/photos");
  assert.equal(elements.get("gallery-browser").hidden, true);
  assert.equal(elements.get("gallery-browse-media").attributes["aria-expanded"], "false");
  assert.equal(elements.get("save-tiles").disabled, false);
  assert.equal(calls.filter(action => action === "up").length, 2);
  assert.equal(calls.at(-1), "select");
});

test("closing a pending Media browser releases a late lease and never changes the tile", async () => {
  let finishStart;
  const calls = [];
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":22,"gallery_source":2,"gallery_media_folder":"media-source://original"}]' },
    gallery: async request => {
      calls.push(request.action);
      if (request.action === "start") return await new Promise(resolve => { finishStart = resolve; });
      return { body: { closed: true } };
    }
  });
  elements.get("gallery-browse-media").events.click();
  await flushGallery();
  elements.get("gallery-browser-close").events.click();
  finishStart({ body: { token: 42 } });
  await flushGallery();
  assert.deepEqual(calls, ["start", "close"]);
  assert.equal(elements.get("tile-gallery-media").value, "media-source://original");
  assert.equal(elements.get("gallery-browser").hidden, true);
});

test("gallery browser displays backend failures without modifying the tile", async () => {
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":22,"gallery_source":2}]' },
    gallery: async () => ({ status: 503, body: { error: "Media browsing unavailable" } })
  });
  elements.get("gallery-browse-media").events.click();
  await flushGallery();
  assert.equal(elements.get("gallery-browser-status").textContent, "Media browsing unavailable");
  assert.equal(elements.get("gallery-browser-use").disabled, true);
  assert.equal(elements.get("save-tiles").disabled, true);
});

test("folder names and automatic loading preserve unsaved edits on cancel or failure", async () => {
  const { elements, requests, setConfirm } = await adminPage(false, {
    folders: '[{"id":0,"name":"Home"},{"id":1,"name":"Kitchen"}]',
    tiles: { 0: '[{"type":10,"title":"Home tile"}]', 1: '[{"type":10,"title":"Kitchen tile"}]' },
    failedFolder: "2"
  });
  assert.equal(elements.get("folder").options[1].textContent, "Kitchen (1)");
  assert.equal(elements.get("save-tiles").disabled, true);
  elements.get("folder").value = "1";
  await elements.get("folder").events.change();
  assert.equal(elements.get("tile-title").value, "Kitchen tile");
  assert.ok(requests.some(request => request.url === "/admin/tiles?folder=1&document=1"));
  elements.get("tiles").value = '[{"type":10,"title":"Unsaved"}]';
  elements.get("tiles").events.input();
  assert.equal(elements.get("save-tiles").disabled, false);
  setConfirm(false);
  elements.get("folder").value = "0";
  await elements.get("folder").events.change();
  assert.equal(elements.get("folder").value, "1");
  assert.match(elements.get("tiles").value, /Unsaved/);
  setConfirm(true);
  elements.get("folder").value = "2";
  await elements.get("folder").events.change();
  assert.equal(elements.get("folder").value, "1");
  assert.match(elements.get("tiles").value, /Unsaved/);
  assert.match(elements.get("message").textContent, /folder unavailable/);
});

test("navigation targets list folder names, preserve selections and save numeric IDs", async () => {
  const { elements } = await adminPage(false, {
    folders: '[{"id":0,"name":"Home"},{"id":1,"name":"Kitchen"},{"id":4,"name":"Garden"}]',
    tiles: { 0: '[{"type":4,"title":"Outside","navigate_target":4,"future":18446744073709551616}]' }
  });
  const target = elements.get("tile-target");
  assert.equal(target.options.length, 10);
  assert.equal(target.options[1].textContent, "Kitchen (1)");
  assert.equal(target.options[4].textContent, "Garden (4)");
  assert.equal(target.options[2].textContent, "Folder 2 (2)");
  assert.equal(target.value, "4");
  assert.equal(elements.get("save-tiles").disabled, true);

  target.value = "1";
  elements.get("tile-editor").events.change();
  assert.equal(elements.get("save-tiles").disabled, false);
  elements.get("folder-list").value = "1";
  elements.get("folder-list").events.change();
  elements.get("folder-name").value = "Cooking";
  elements.get("folder-editor").events.input();
  elements.get("apply-folder").events.click();
  assert.equal(target.options[1].textContent, "Cooking (1)");
  assert.equal(target.value, "1");
  assert.equal(elements.get("save-tiles").disabled, false);

  elements.get("apply-tile").events.click();
  const json = elements.get("tiles").value;
  assert.equal(JSON.parse(json)[0].navigate_target, 1);
  assert.match(json, /"future":18446744073709551616/);
});

test("folder and Home Assistant saves track edits and reset after saving", async () => {
  const { elements, requests } = await adminPage(false, { folders: '[{"id":0,"name":"Home"}]' });
  assert.equal(elements.get("save-folders").disabled, true);
  elements.get("folder-name").value = "Room";
  elements.get("folder-editor").events.input();
  assert.equal(elements.get("save-folders").disabled, false);
  elements.get("folder-name").value = "Home";
  elements.get("folder-editor").events.input();
  assert.equal(elements.get("save-folders").disabled, true);
  elements.get("folder-name").value = "Room";
  elements.get("folder-editor").events.input();
  await elements.get("save-folders").events.click();
  assert.equal(elements.get("save-folders").disabled, true);
  assert.equal(JSON.parse(requests.find(request => request.url === "/admin/folders" && request.options.method === "PUT").options.body)[0].name, "Room");
  assert.equal(elements.get("save-ha").disabled, true);
  elements.get("ha-url").value = "https://ha.example";
  elements.get("ha-settings-form").events.input();
  assert.equal(elements.get("save-ha").disabled, false);
  elements.get("ha-url").value = "";
  elements.get("ha-settings-form").events.input();
  assert.equal(elements.get("save-ha").disabled, true);
});

test("admin opens without a PIN and adds the anti-CSRF header on writes", async () => {
  const { elements, requests } = await adminPage(false);
  assert.equal(elements.get("editor").hidden, false);
  assert.match(elements.get("status").textContent, /PIN disabled/);
  elements.get("tiles").value = '[{"type":10}]';
  elements.get("tiles").events.input();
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
  elements.get("tiles").value = '[{"type":10}]';
  elements.get("tiles").events.input();
  await elements.get("save-tiles").events.click();
  assert.equal(elements.get("login").hidden, false);
  assert.equal(elements.get("editor").hidden, true);
});
