const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

test("embedded admin assets fit the 64 KiB HTTPS response limit", () => {
  for (const name of ["hati_admin.html", "hati_admin.js", "hati_admin_camera.js", "hati_admin_tiles.js", "hati_admin_remote.html", "hati_admin_remote.js"]) {
    const size = fs.statSync(path.join(__dirname, "..", "src", name)).size;
    assert.ok(size <= 64 * 1024, `${name} is ${size} bytes`);
  }
});

function editorHelpers() {
  const script = fs.readFileSync(path.join(__dirname, "..", "src", "hati_admin.js"), "utf8")
    .replace("})();", "globalThis.helpers = { gridRanges, compactTiles, folderRanges, patchObject, clockEditorFields, tileChanges, tileColor, tileIcon, selectTile, readTileFields, refreshVisual, moveTile, chooseGridCell, applyTile, setVisual: value => { visual = value; }, initial: () => initialFields }; })();");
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
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, "..", "src", "hati_admin_camera.js"), "utf8"), context);
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, "..", "src", "hati_admin_tiles.js"), "utf8"), context);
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

test("clicking a stored empty cell opens fresh settings and replaces stale empty data only when applied", () => {
  const { refreshVisual, chooseGridCell, applyTile, elements } = editorHelpers();
  const source = '[{"type":0,"col":2,"row":1,"title":"Stale","span_w":2,"switch_entity":"switch.old"},{"type":10,"title":"Keep","future":18446744073709551616}]';
  elements.get("tiles").value = source;
  refreshVisual();
  chooseGridCell(2, 1);
  assert.equal(elements.get("tile-editor").hidden, false);
  assert.equal(elements.get("tile-type").value, "0");
  assert.equal(elements.get("tile-title").value, "");
  assert.equal(elements.get("tile-entity").value, "");
  assert.equal(elements.get("tile-width").value, "1");
  assert.equal(elements.get("tiles").value, source);
  elements.get("tile-type").value = "10";
  elements.get("tile-title").value = "New";
  applyTile();
  assert.deepEqual(JSON.parse(elements.get("tiles").value)[0], { type: 10, col: 2, row: 1, title: "New" });
  assert.match(elements.get("tiles").value, /"future":18446744073709551616/);
});

test("removing empty tiles preserves implicit grid positions, wrappers and unknown numeric values", () => {
  const { compactTiles } = editorHelpers();
  const source = '{"future":18446744073709551616,"tiles":[' + Array(8).fill('{"type":0}').join(",")
    + ',{"type":10,"extra":18446744073709551616},{"type":0}]}';
  const compact = compactTiles(source);
  assert.match(compact, /"future":18446744073709551616/);
  assert.match(compact, /"extra":18446744073709551616/);
  assert.deepEqual(JSON.parse(compact).tiles.map(({ type, col, row }) => ({ type, col, row })), [{ type: 10, col: 1, row: 1 }]);
  assert.equal(compactTiles('[{"type":0},{"type":0}]'), "[]");
  assert.equal(compactTiles(compact), compact);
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
  assert.throws(() => readTileFields(), /switch, light or boolean helper/);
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
    assert.equal(elements.get("tile-entity-fields").hidden, true);
    assert.equal(elements.get("tile-camera-fields").hidden, type !== 18);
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
    assert.equal(elements.get("tile-entity-fields").hidden, true);
    assert.equal(elements.get("tile-gallery-entity-fields").hidden, !entityVisible);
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
    addEventListener(type, handler) {
      const previous = this.events[type];
      this.events[type] = previous ? (...args) => { previous(...args); return handler(...args); } : handler;
    },
    setAttribute(name, value) { this.attributes[name] = value; },
    querySelector() { return this.options.find(child => child.className === "grid-tile" && child.attributes["aria-pressed"] === "true") || null; },
    querySelectorAll() { return []; },
    append(option) { this.options.push(option); option.parent = this; if (!this.value) this.value = option.value; },
    remove() { if (this.parent) this.parent.options = this.parent.options.filter(option => option !== this); },
    replaceChildren() { this.options = []; this.value = ""; }
  });
  const context = {
    Headers, URLSearchParams, TextEncoder, TextDecoder, URL: { createObjectURL: () => "blob:test-screenshot", revokeObjectURL() {} },
    setTimeout: fixtures.setTimeout || setTimeout,
    document: {
      getElementById(id) {
        if (!elements.has(id)) {
          const item = element();
          elements.set(id, item);
          if (id === "tile-color-default") item.type = "checkbox";
          if (id === "tile-editor") item.querySelectorAll = () =>
            ["tile-type", "tile-title", "tile-color", "tile-color-default", "tile-target", "tile-gallery-source",
              "tile-gallery-path", "tile-gallery-media", "tile-entity"].map(key => context.document.getElementById(key));
        }
        return elements.get(id);
      },
      createElement: element
    },
    window: {
      confirm: () => { confirmations++; return confirmResult; },
      prompt: () => fixtures.wifiKey ?? null,
      location: { hostname: fixtures.hostname || "192.0.2.26" }
    },
    fetch: async (url, options = {}) => {
      requests.push({ url, options });
      if (url === "/admin/status") return { ok: true, json: async () => ({ pin_required: required, version: "test", certificate_sha256: "test" }) };
      const authorized = !required || new Headers(options.headers).get("Authorization") === `Bearer ${acceptedPin}`;
      if (!authorized) return { ok: false, status: 401, text: async () => '{"error":"Incorrect admin PIN"}' };
      if (url === "/admin/screenshot" && fixtures.screenshot)
        return { ok: true, status: fixtures.screenshot === "unsupported" ? 204 : 200,
          headers: new Headers({ "Content-Type": fixtures.screenshot === "unsupported" ? "text/plain"
            : fixtures.screenshot === "jpeg" ? "image/jpeg" : "image/png" }),
          blob: async () => ({}) };
      if (url === "/admin/gallery/browse" && fixtures.gallery) {
        const result = await fixtures.gallery(JSON.parse(options.body));
        return { ok: !result.status || result.status === 200, status: result.status || 200,
          body: result.stream,
          headers: new Headers(result.headers),
          text: async () => JSON.stringify(result.body) };
      }
      if (fixtures.failedFolder && url.startsWith(`/admin/tiles?folder=${fixtures.failedFolder}&`))
        return { ok: false, status: 503, text: async () => '{"error":"folder unavailable"}' };
      if (fixtures.failTileSave && url.startsWith("/admin/tiles?") && options.method === "PUT")
        return { ok: false, status: 503, text: async () => '{"error":"storage unavailable"}' };
      const body = url.startsWith("/admin/tiles") ? (fixtures.tiles?.[new URLSearchParams(url.split("?")[1]).get("folder")] || "[]")
        : url === "/admin/folders" ? (fixtures.folders || "[]") : "{}";
      return { ok: true, status: 200, text: async () => body };
    }
  };
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, "..", "src", "hati_admin_camera.js"), "utf8"), context);
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, "..", "src", "hati_admin_tiles.js"), "utf8"), context);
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

test("WiFi Files link uses the device hostname and session key", async () => {
  const { elements } = await adminPage(false, { wifiKey: "  abc234xy  ", hostname: "panel.local" });
  let prevented = false;
  elements.get("wifi-files").events.click({ preventDefault() { prevented = true; } });
  assert.equal(prevented, false);
  assert.equal(elements.get("wifi-files").href, "http://panel.local:8080/abc234xy/");
});

test("WiFi Files link rejects invalid keys and permits cancellation", async () => {
  for (const wifiKey of [null, "../other", "abc/key", "ABC234XY", ""]) {
    const { elements } = await adminPage(false, { wifiKey });
    let prevented = false;
    elements.get("wifi-files").events.click({ preventDefault() { prevented = true; } });
    assert.equal(prevented, true);
    assert.equal(elements.get("wifi-files").href, undefined);
    if (wifiKey !== null) assert.match(elements.get("message").textContent, /session key/);
  }
});

test("entity tiles show one picker and retain configured IDs until names load", async () => {
  for (const [type, id, picker, source] of [
    [1, "sensor.room", "sensor", "sensors"],
    [2, "scene.evening", "scene", "entities"],
    [12, "weather.home", "weather", "entities"],
    [14, "sensor.energy_total", "energy", "energy"],
    [15, "media_player.room", "media-player", "media_players"],
    [17, "climate.office", "climate", "climates"],
    [18, "camera.front", "camera", "cameras"],
    [19, "cover.window", "cover", "entities"],
    [21, "light.strip", "wled", "switches"],
    [22, "image.photo", "gallery-entity", "entities"]
  ]) {
    let finish;
    const pending = new Promise(resolve => { finish = resolve; });
    const page = await adminPage(false, {
      tiles: { 0: JSON.stringify([{ type, entity_id: id, gallery_source: 1 }]) },
      gallery: async request => {
        if (type === 21) assert.ok(["switches", "entities"].includes(request.source));
        else assert.equal(request.source, source);
        if (request.action === "start") return { body: { token: 1 } };
        await pending;
        if (type === 21 && request.source === "entities")
          return { body: { pending: false, entities: ["select.strip_preset", "button.strip_restart"],
            names: ["Friendly name Preset", "Friendly name Restart"] } };
        return { body: { pending: false, ...(source === "cameras" ? { cameras: [id] } : { entities: [id] }),
          names: ["Friendly name"] } };
      }
    });
    const { elements } = page;
    assert.equal(elements.get("tile-entity-fields").hidden, true, `type ${type} shows a duplicate ID field`);
    const select = elements.get(`tile-${picker}`);
    assert.equal(select.value, id, `type ${type} must retain its ID before discovery`);
    assert.equal(select.options.find(option => option.value === id)?.textContent, id);
    finish();
    await flushGallery();
    await flushGallery();
    assert.equal(select.options.find(option => option.value === id)?.textContent, "Friendly name");
    assert.equal(elements.get("tile-entity").value, id);
  }
});

test("all entity pickers show names and save one canonical entity ID", async () => {
  const cases = [
    [1, "sensor_entity", "sensor.old", "sensor.new", "sensor", "sensors", "entities"],
    [2, "scene_alias", "scene.old", "scene.new", "scene", "entities", "entities"],
    [5, "switch_entity", "switch.old", "light.new", "switch", "switches", "entities"],
    [12, "weather_entity", "weather.old", "weather.new", "weather", "entities", "entities"],
    [14, "energy_entity", "sensor.energy_old", "sensor.energy_new", "energy", "energy", "entities"],
    [15, "media_entity", "media_player.old", "media_player.new", "media-player", "media_players", "entities"],
    [17, "climate_entity", "climate.old", "climate.new", "climate", "climates", "entities"],
    [18, "camera_entity", "camera.old", "camera.new", "camera", "cameras", "cameras"],
    [19, "cover_entity", "cover.old", "cover.new", "cover", "entities", "entities"],
    [21, "wled_entity", "light.old", "light.new", "wled", "switches", "entities"],
    [22, "gallery_entity", "image.old", "image.new", "gallery-entity", "entities", "entities"]
  ];
  for (const [type, legacy, oldId, newId, picker, source, responseKey] of cases) {
    const tile = { type, [legacy]: oldId, gallery_source: 1, future: "18446744073709551616" };
    if (type === 2) tile.scene_entity = "scene.older";
    if (type === 22) tile.sensor_entity = "camera.older";
    const { elements, requests } = await adminPage(false, {
      tiles: { 0: JSON.stringify([tile]).replace('"18446744073709551616"', "18446744073709551616") },
      gallery: async request => {
        if (type === 21) assert.ok(["switches", "entities"].includes(request.source));
        else assert.equal(request.source, source);
        if (type === 21 && request.source === "entities")
          return { body: request.action === "start" ? { token: 8 } :
            { pending: false, entities: ["select.new_preset", "button.new_restart"],
              names: ["Friendly name Preset", "Friendly name Restart"] } };
        return { body: request.action === "start" ? { token: 7 }
          : { pending: false, [responseKey]: [newId], names: ["Friendly name"] } };
      }
    });
    const select = elements.get(`tile-${picker}`);
    assert.equal(select.options.find(option => option.value === newId)?.textContent, "Friendly name");
    select.value = newId;
    select.events.change();
    elements.get("apply-tile").events.click();
    await elements.get("save-tiles").events.click();
    const saved = requests.find(r => r.url === "/admin/tiles?folder=0" && r.options.method === "PUT");
    const result = JSON.parse(saved.options.body)[0];
    assert.equal(result.entity_id, newId, `type ${type}`);
    assert.equal(result[legacy], undefined, `type ${type} retained ${legacy}`);
    assert.equal(result.scene_entity, undefined, `type ${type} retained scene_entity`);
    assert.equal(result.sensor_entity, undefined, `type ${type} retained sensor_entity`);
  }
});

test("copy includes unapplied edits and pastes across folders without changing the source", async () => {
  const { elements, requests } = await adminPage(false, {
    tiles: {
      0: '[{"type":10,"title":"Source","span_w":2,"extra":18446744073709551616}]',
      1: '{"future":18446744073709551616,"tiles":[{"type":10,"title":"Existing"}]}'
    }
  });
  elements.get("tile-title").value = "Edited";
  elements.get("tile-editor").events.input();
  elements.get("copy-tile").events.click();
  assert.equal(JSON.parse(elements.get("tiles").value)[0].title, "Source");
  elements.get("folder").value = "1";
  await elements.get("folder").events.change();
  elements.get("tile-grid").options[10].events.click();
  elements.get("paste-tile").events.click();
  const text = elements.get("tiles").value;
  const grid = JSON.parse(text);
  assert.equal(grid.tiles[0].title, "Existing");
  assert.equal(grid.tiles[1].title, "Edited");
  assert.equal(grid.tiles[1].col, 3);
  assert.equal(grid.tiles[1].row, 1);
  assert.equal(grid.tiles[1].span_w, 2);
  assert.match(text, /"extra":18446744073709551616/);
  assert.match(text, /"future":18446744073709551616/);
  await elements.get("save-tiles").events.click();
  assert.equal(requests.find(r => r.url === "/admin/tiles?folder=1" && r.options.method === "PUT").options.body, text);
});

test("copy includes a new unapplied tile draft", async () => {
  const { elements } = await adminPage(false, { tiles: { 0: "[]" } });
  elements.get("tile-grid").options[0].events.click();
  elements.get("tile-type").value = "10";
  elements.get("tile-title").value = "Draft";
  elements.get("tile-type").events.change();
  elements.get("tile-editor").events.change();
  elements.get("copy-tile").events.click();
  assert.equal(elements.get("tiles").value, "[]");
  elements.get("tile-grid").options[2].events.click();
  elements.get("paste-tile").events.click();
  const tiles = JSON.parse(elements.get("tiles").value);
  assert.equal(tiles.length, 1);
  assert.equal(tiles[0].title, "Draft");
  assert.equal(tiles[0].col, 2);
});

test("pasting replaces only after confirmation and preserves the destination position", async () => {
  const page = await adminPage(false, { tiles: { 0: '[{"type":10,"title":"Source"},{"type":10,"title":"Destination"}]' } });
  const { elements } = page;
  elements.get("copy-tile").events.click();
  elements.get("tile-grid").options.find(option => option.className === "grid-tile" &&
    option.style.gridColumn === "2 / span 1").events.click();
  const before = elements.get("tiles").value;
  page.setConfirm(false);
  elements.get("paste-tile").events.click();
  assert.equal(elements.get("tiles").value, before);
  page.setConfirm(true);
  elements.get("paste-tile").events.click();
  const tiles = JSON.parse(elements.get("tiles").value);
  assert.equal(tiles[1].title, "Source");
  assert.equal(tiles[1].col, 1);
  assert.equal(tiles[1].row, 0);
});

test("paste rejects overlapping and out-of-bounds tile spans", async () => {
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":10,"col":0,"row":0,"span_w":2},{"type":10,"col":4,"row":1}]' }
  });
  elements.get("copy-tile").events.click();
  const before = elements.get("tiles").value;
  elements.get("tile-grid").options[6].events.click();
  elements.get("paste-tile").events.click();
  assert.match(elements.get("message").textContent, /beyond/);
  assert.equal(elements.get("tiles").value, before);
  elements.get("tile-grid").options[10].events.click();
  elements.get("paste-tile").events.click();
  assert.match(elements.get("message").textContent, /overlaps/);
  assert.equal(elements.get("tiles").value, before);
});

test("delete confirms and preserves the implicit positions of remaining tiles", async () => {
  const page = await adminPage(false, {
    tiles: { 0: '{"future":18446744073709551616,"tiles":[{"type":10,"title":"Delete"},{"type":10,"title":"Keep","extra":18446744073709551616}]}' }
  });
  const { elements } = page, before = elements.get("tiles").value;
  page.setConfirm(false);
  elements.get("delete-tile").events.click();
  assert.equal(elements.get("tiles").value, before);
  page.setConfirm(true);
  elements.get("delete-tile").events.click();
  const text = elements.get("tiles").value;
  const tiles = JSON.parse(text).tiles;
  assert.equal(tiles.length, 1);
  assert.equal(tiles[0].title, "Keep");
  assert.equal(tiles[0].col, 1);
  assert.match(text, /"extra":18446744073709551616/);
  assert.match(text, /"future":18446744073709551616/);
  assert.equal(elements.get("save-tiles").disabled, false);
});

test("WLED tiles offer discovered lights and save the selected entity ID", async () => {
  const { elements, requests } = await adminPage(false, {
    tiles: { 0: '[{"type":21,"wled_entity":"light.missing","future":18446744073709551616}]' },
    gallery: async request => {
      assert.ok(["switches", "entities"].includes(request.source));
      if (request.action === "start") return { body: { token: request.source === "switches" ? 7 : 8 } };
      if (request.source === "entities")
        return { body: { pending: false,
          entities: ["select.strip_preset", "button.strip_restart"],
          names: ["Strip Preset", "Strip Restart"] } };
      return { body: { pending: false,
        entities: ["switch.fan", "light.strip", "input_boolean.mode"], names: ["Fan", "Strip", "Mode"] } };
    }
  });
  const select = elements.get("tile-wled");
  assert.ok(select, "WLED tiles must have an entity selector");
  assert.equal(elements.get("tile-wled-fields").hidden, false);
  assert.equal(select.options.find(option => option.value === "light.strip")?.textContent, "Strip");
  assert.equal(select.options.some(option => option.value === "switch.fan"), false);
  assert.equal(select.value, "light.missing");
  select.value = "light.strip";
  select.events.change();
  elements.get("apply-tile").events.click();
  await elements.get("save-tiles").events.click();
  const saved = requests.find(r => r.url === "/admin/tiles?folder=0" && r.options.method === "PUT");
  assert.equal(JSON.parse(saved.options.body)[0].entity_id, "light.strip");
  assert.equal(JSON.parse(saved.options.body)[0].wled_entity, undefined);
  assert.match(saved.options.body, /"future":18446744073709551616/);
});

test("WLED discovery associates preset and restart entities by friendly name", async () => {
  const { elements, requests } = await adminPage(false, {
    tiles: { 0: '[{"type":21}]' },
    gallery: async request => {
      if (request.action === "start")
        return { body: { token: request.source === "switches" ? 7 : 8 } };
      if (request.source === "switches")
        return { body: { pending: false,
          entities: ["light.strip", "light.unconfigured"],
          names: ["Desk Light", "Other Light"] } };
      assert.equal(request.source, "entities");
      return { body: { pending: false,
        entities: ["select.desk_presets", "button.desk_restart"],
        names: ["Desk Light Preset", "Desk Light Restart"] } };
    }
  });
  await flushGallery();
  const select = elements.get("tile-wled");
  assert.deepEqual(select.options.filter(option => option.value).map(option => option.value), ["light.strip"]);
  select.value = "light.strip";
  select.events.change();
  elements.get("apply-tile").events.click();
  await elements.get("save-tiles").events.click();
  const saved = requests.find(r => r.url === "/admin/tiles?folder=0" && r.options.method === "PUT");
  const tile = JSON.parse(saved.options.body)[0];
  assert.equal(tile.entity_id, "light.strip");
  assert.equal(tile.wled_preset_entity, "select.desk_presets");
  assert.equal(tile.wled_restart_entity, "button.desk_restart");
});

test("WLED discovery retries and preserves manually entered IDs", async () => {
  let valid = false;
  const { elements, requests } = await adminPage(false, {
    tiles: { 0: '[{"type":21,"entity_id":"light.old"}]' },
    gallery: async request => ({ body: request.action === "start" ? { token: 7 }
      : request.action === "close" ? { closed: true }
      : request.source === "entities"
        ? { pending: false, entities: [], names: [] }
        : { pending: false, entities: valid ? ["switch.fan"] : ["camera.wrong"] } })
  });
  assert.equal(elements.get("wled-status").textContent, "Invalid switches list");
  assert.ok(requests.some(r => r.url === "/admin/gallery/browse" &&
    JSON.parse(r.options.body).source === "switches" && JSON.parse(r.options.body).action === "close"));
  const input = elements.get("tile-entity"), select = elements.get("tile-wled");
  input.value = "light.manual";
  input.events.input();
  assert.equal(select.value, "light.manual");
  valid = true;
  elements.get("refresh-wled").events.click();
  await flushGallery();
  assert.equal(elements.get("wled-status").textContent, "No WLED lights found.");
  assert.equal(select.value, "light.manual");
  elements.get("apply-tile").events.click();
  assert.equal(JSON.parse(elements.get("tiles").value)[0].entity_id, "light.manual");
});

test("media tiles offer discovered media players and save the selected entity ID", async () => {
  const { elements, requests } = await adminPage(false, {
    tiles: { 0: '[{"type":15,"media_entity":"media_player.missing","future":18446744073709551616}]' },
    gallery: async request => {
      assert.equal(request.source, "media_players");
      return { body: request.action === "start" ? { token: 7 }
        : { pending: false, entities: ["media_player.lounge"], names: ["Lounge"] } };
    }
  });
  const select = elements.get("tile-media-player");
  assert.ok(select, "media tiles must have an entity selector");
  assert.equal(elements.get("tile-media-player-fields").hidden, false);
  assert.equal(select.options.find(option => option.value === "media_player.lounge")?.textContent, "Lounge");
  assert.equal(select.value, "media_player.missing");
  select.value = "media_player.lounge";
  select.events.change();
  elements.get("apply-tile").events.click();
  await elements.get("save-tiles").events.click();
  const saved = requests.find(r => r.url === "/admin/tiles?folder=0" && r.options.method === "PUT");
  assert.equal(JSON.parse(saved.options.body)[0].entity_id, "media_player.lounge");
  assert.equal(JSON.parse(saved.options.body)[0].media_entity, undefined);
  assert.match(saved.options.body, /"future":18446744073709551616/);
});

test("media player discovery can be retried without losing manual entry", async () => {
  let valid = false;
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":15,"entity_id":"media_player.old"}]' },
    gallery: async request => ({ body: request.action === "start" ? { token: 7 }
      : { pending: false, entities: valid ? ["media_player.lounge"] : ["light.room"] } })
  });
  assert.equal(elements.get("media-player-status").textContent, "Invalid media player entity list");
  const input = elements.get("tile-entity"), select = elements.get("tile-media-player");
  input.value = "media_player.manual";
  input.events.input();
  assert.equal(select.value, "media_player.manual");
  valid = true;
  elements.get("refresh-media_players").events.click();
  await flushGallery();
  assert.equal(select.value, "media_player.manual");
  elements.get("apply-tile").events.click();
  assert.equal(JSON.parse(elements.get("tiles").value)[0].entity_id, "media_player.manual");
});

test("sensor tiles offer discovered sensors and save the selected entity ID", async () => {
  const { elements, requests } = await adminPage(false, {
    tiles: { 0: '[{"type":1,"sensor_entity":"sensor.missing","future":18446744073709551616}]' },
    gallery: async request => {
      assert.equal(request.source, "sensors");
      return { body: request.action === "start" ? { token: 7 }
        : { pending: false, entities: ["sensor.room", "binary_sensor.door"], names: ["Room temperature", "Door"] } };
    }
  });
  const select = elements.get("tile-sensor");
  assert.ok(select, "sensor tiles must have an entity selector");
  assert.equal(elements.get("tile-sensor-picker-fields").hidden, false);
  assert.equal(elements.get("tile-entity-fields").hidden, true);
  assert.equal(select.options.find(option => option.value === "sensor.room")?.textContent, "Room temperature");
  assert.equal(select.options.find(option => option.value === "binary_sensor.door")?.textContent, "Door");
  assert.equal(select.value, "sensor.missing");
  select.value = "sensor.room";
  select.events.change();
  elements.get("apply-tile").events.click();
  await elements.get("save-tiles").events.click();
  const saved = requests.find(r => r.url === "/admin/tiles?folder=0" && r.options.method === "PUT");
  assert.equal(JSON.parse(saved.options.body)[0].entity_id, "sensor.room");
  assert.equal(JSON.parse(saved.options.body)[0].sensor_entity, undefined);
  assert.match(saved.options.body, /"future":18446744073709551616/);
});

test("sensor picker loads every page of a large sensor catalog", async () => {
  const entities = Array.from({ length: 951 }, (_, index) =>
    `${index < 828 ? "sensor" : "binary_sensor"}.entity_${index}`);
  const offsets = [];
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":1,"entity_id":"sensor.entity_827"}]' },
    gallery: async request => {
      if (request.action === "start") return { body: { token: 7 } };
      assert.equal(request.source, "sensors");
      offsets.push(request.offset);
      const end = Math.min(request.offset + 64, entities.length);
      return { body: { pending: false, entities: entities.slice(request.offset, end),
        names: entities.slice(request.offset, end), ...(end < entities.length ? { next_offset: end } : {}) } };
    }
  });
  await flushGallery();
  const options = elements.get("tile-sensor").options;
  assert.equal(offsets.length, 15);
  assert.equal(offsets[14], 896);
  assert.equal(options.filter(option => option.value.startsWith("sensor.")).length, 828);
  assert.ok(options.some(option => option.value === "sensor.entity_827"));
  assert.ok(options.some(option => option.value.startsWith("binary_sensor.")));
  assert.equal(elements.get("sensor-status").textContent, "951 sensors available.");
});

test("sensor picker consumes a streamed category with names in one response", async () => {
  let statuses = 0;
  const pairs = Array.from({ length: 951 }, (_, index) => [`sensor.entity_${index}`, `Sensor ${index}`]);
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":1,"entity_id":"sensor.entity_827"}]' },
    gallery: async request => {
      if (request.action === "start") return { body: { token: 7 } };
      assert.equal(request.action, "status");
      assert.equal(request.stream, true);
      statuses++;
      return { body: pairs };
    }
  });
  await flushGallery();
  assert.equal(statuses, 1);
  assert.equal(elements.get("tile-sensor").options.find(option => option.value === "sensor.entity_827")?.textContent, "Sensor 827");
  assert.equal(elements.get("sensor-status").textContent, "951 sensors available.");
});

test("sensor picker renders arriving stream entries before the response completes", async () => {
  let release;
  const gate = new Promise(resolve => { release = resolve; });
  const encoded = new TextEncoder().encode('[["sensor.z","Zulu"],["sensor.a","Ä"]]');
  const split = encoded.indexOf(0xc3) + 1;
  const chunks = [encoded.subarray(0, split), encoded.subarray(split)];
  let read = 0;
  const stream = { getReader: () => ({
    async read() {
      if (read === 1) await gate;
      return read < chunks.length ? { value: chunks[read++], done: false } : { done: true };
    },
    async cancel() {},
    releaseLock() {},
  }) };
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":1}]' },
    gallery: async request => request.action === "start" ? { body: { token: 7 } } : { stream },
  });
  await flushGallery();
  assert.ok(elements.get("tile-sensor").options.some(option => option.value === "sensor.z"));
  assert.match(elements.get("sensor-status").textContent, /1 received \(incomplete\)/);
  release();
  await flushGallery();
  const options = elements.get("tile-sensor").options.filter(option => option.value);
  assert.deepEqual(options.map(option => option.value), ["sensor.z", "sensor.a"]);
  assert.equal(options[1].textContent, "Ä");
  assert.equal(elements.get("sensor-status").textContent, "2 sensors available.");
});

test("streamed sensors can exceed the old category limit", async () => {
  const pairs = Array.from({ length: 1100 }, (_, index) => [`sensor.entity_${index}`, `Sensor ${index}`]);
  const encoded = new TextEncoder().encode(JSON.stringify(pairs));
  let offset = 0;
  const stream = { getReader: () => ({
    async read() {
      if (offset >= encoded.length) return { done: true };
      const value = encoded.subarray(offset, offset + 4096);
      offset += value.length;
      return { value, done: false };
    },
    async cancel() {},
    releaseLock() {},
  }) };
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":1,"entity_id":"sensor.entity_1099"}]' },
    gallery: async request => request.action === "start" ? { body: { token: 7 } } : { stream },
  });
  await flushGallery();
  assert.equal(elements.get("tile-sensor").options.find(option => option.value === "sensor.entity_1099")?.textContent, "Sensor 1099");
  assert.equal(elements.get("sensor-status").textContent, "1100 sensors available.");
});

test("cached discovery is marked stale and refresh explicitly requests a new scan", async () => {
  const starts = [];
  const stream = () => {
    let read = false;
    return { getReader: () => ({
      async read() {
        if (read) return { done: true };
        read = true;
        return { value: new TextEncoder().encode('[["sensor.x","X"]]'), done: false };
      },
      async cancel() {},
      releaseLock() {},
    }) };
  };
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":1}]' },
    gallery: async request => {
      if (request.action === "start") { starts.push(request); return { body: { token: starts.length } }; }
      return { stream: stream(), headers: starts.length === 1 ? { "X-HATi-Discovery-Cache": "stale" } : {} };
    },
  });
  await flushGallery();
  assert.equal(starts[0].cache, true);
  assert.match(elements.get("sensor-status").textContent, /Cached results may be stale/);
  elements.get("refresh-sensors").events.click();
  await flushGallery();
  assert.equal(starts[1].refresh, true);
  assert.equal(starts[1].cache, false);
  assert.equal(elements.get("sensor-status").textContent, "1 sensors available.");
});

test("sensor picker retains and marks partial results when a stream fails", async () => {
  let read = 0, closed = false, cancelled = false;
  const chunks = ['[["sensor.ok","OK"],', '["sensor.bad","Broken"]'];
  const stream = { getReader: () => ({
    async read() {
      return read < chunks.length ? { value: new TextEncoder().encode(chunks[read++]), done: false } : { done: true };
    },
    async cancel() { cancelled = true; },
    releaseLock() {},
  }) };
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":1}]' },
    gallery: async request => {
      if (request.action === "start") return { body: { token: 7 } };
      if (request.action === "close") { closed = true; return { body: { closed: true } }; }
      return { stream };
    },
  });
  await flushGallery();
  assert.ok(elements.get("tile-sensor").options.some(option => option.value === "sensor.ok"));
  assert.match(elements.get("sensor-status").textContent, /Incomplete.*results may be incomplete/);
  assert.equal(cancelled, true);
  assert.equal(closed, true);
});

test("sensor picker rejects invalid streamed entries and closes its session", async () => {
  let closed = false;
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":1,"entity_id":"sensor.old"}]' },
    gallery: async request => {
      if (request.action === "start") return { body: { token: 7 } };
      if (request.action === "close") { closed = true; return { body: { closed: true } }; }
      return { body: [["switch.wrong", "Wrong"]] };
    }
  });
  await flushGallery();
  assert.equal(elements.get("sensor-status").textContent, "Invalid sensor entity list");
  assert.equal(elements.get("tile-sensor").value, "sensor.old");
  assert.equal(closed, true);
});

test("energy picker accepts configured statistics and synthetic consumption", async () => {
  const { elements, requests } = await adminPage(false, {
    tiles: { 0: '[{"type":14,"entity_id":"consumption_total"}]' },
    gallery: async request => {
      assert.equal(request.source, "energy");
      if (request.action === "start") return { body: { token: 7 } };
      return { body: { pending: false, entities: ["consumption_total", "utility:import", "sensor.solar"],
        names: ["House consumed", "Grid", "Solar"] } };
    }
  });
  await flushGallery();
  const options = elements.get("tile-energy").options;
  assert.ok(options.some(option => option.value === "consumption_total"));
  assert.ok(options.some(option => option.value === "utility:import"));
  assert.equal(elements.get("energy-status").textContent, "3 energy sources available.");
  elements.get("tile-energy").value = "utility:import";
  elements.get("tile-energy").events.change();
  elements.get("apply-tile").events.click();
  await elements.get("save-tiles").events.click();
  const saved = requests.find(r => r.url === "/admin/tiles?folder=0" && r.options.method === "PUT");
  assert.equal(JSON.parse(saved.options.body)[0].entity_id, "utility:import");
});

test("energy picker resolves configured sensors to friendly names", async () => {
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":14,"entity_id":"sensor.solar"}]' },
    gallery: async request => {
      if (request.source === "energy") {
        return { body: request.action === "start" ? { token: 7 }
          : { pending: false, entities: ["consumption_total", "sensor.solar", "utility:import"],
              names: ["House consumed", "sensor.solar", "utility:import"] } };
      }
      assert.equal(request.source, "sensors");
      if (request.action === "start") return { body: { token: 8 } };
      assert.equal(request.stream, true);
      return { body: [["sensor.solar", "Solar production"], ["sensor.other", "Other"]] };
    }
  });
  await flushGallery();
  const options = elements.get("tile-energy").options;
  assert.equal(options.find(option => option.value === "sensor.solar")?.textContent, "Solar production");
  assert.equal(options.find(option => option.value === "utility:import")?.textContent, "utility:import");
  assert.ok(!options.some(option => option.value === "sensor.other"));
});

test("energy picker resolves names from streamed sensor discovery", async () => {
  const chunks = [
    new TextEncoder().encode('[["sensor.solar","Solar '),
    new TextEncoder().encode('production"],["sensor.other","Other"]]'),
  ];
  let index = 0;
  const stream = { getReader: () => ({
    async read() { return index < chunks.length ? { value: chunks[index++], done: false } : { done: true }; },
    async cancel() {},
    releaseLock() {},
  }) };
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":14,"entity_id":"sensor.solar"}]' },
    gallery: async request => {
      if (request.source === "energy") {
        return { body: request.action === "start" ? { token: 7 }
          : { pending: false, entities: ["sensor.solar"], names: ["sensor.solar"] } };
      }
      return request.action === "start" ? { body: { token: 8 } } : { stream };
    }
  });
  await flushGallery();
  assert.equal(elements.get("tile-energy").options.find(option => option.value === "sensor.solar")?.textContent, "Solar production");
});

test("energy picker keeps configured sources selectable when sensor name lookup fails", async () => {
  let closed = false;
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":14,"entity_id":"sensor.solar"}]' },
    gallery: async request => {
      if (request.source === "energy") {
        return { body: request.action === "start" ? { token: 7 }
          : { pending: false, entities: ["sensor.solar"], names: ["sensor.solar"] } };
      }
      if (request.action === "start") return { body: { token: 8 } };
      if (request.action === "close") { closed = true; return { body: { closed: true } }; }
      throw new Error("Sensor cache unavailable");
    }
  });
  await flushGallery();
  assert.equal(elements.get("tile-energy").options.find(option => option.value === "sensor.solar")?.textContent, "sensor.solar");
  assert.match(elements.get("energy-status").textContent, /Sensor names unavailable/);
  assert.equal(closed, true);
});

test("sensor picker rejects invalid pagination and closes the session", async () => {
  let closed = false;
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":1,"entity_id":"sensor.old"}]' },
    gallery: async request => {
      if (request.action === "start") return { body: { token: 7 } };
      if (request.action === "close") {
        closed = true;
        return { body: { closed: true } };
      }
      return { body: { pending: false, entities: ["sensor.room"], next_offset: 2 } };
    }
  });
  await flushGallery();
  assert.equal(elements.get("sensor-status").textContent, "Invalid sensor entity page");
  assert.equal(elements.get("tile-sensor").value, "sensor.old");
  assert.equal(closed, true);
});

test("sensor discovery errors retain manual entry and can be retried", async () => {
  let valid = false;
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":1,"entity_id":"sensor.old"}]' },
    gallery: async request => ({ body: request.action === "start" ? { token: 7 }
      : { pending: false, entities: valid ? ["sensor.room"] : ["light.room"] } })
  });
  assert.equal(elements.get("sensor-status").textContent, "Invalid sensor entity list");
  const input = elements.get("tile-entity"), select = elements.get("tile-sensor");
  input.value = "input_number.custom";
  input.events.input();
  assert.equal(select.value, "input_number.custom");
  valid = true;
  elements.get("refresh-sensors").events.click();
  await flushGallery();
  assert.equal(select.value, "input_number.custom");
  elements.get("apply-tile").events.click();
  assert.equal(JSON.parse(elements.get("tiles").value)[0].entity_id, "input_number.custom");
});

test("switch tiles select HA switches or lights without changing legacy or unknown data", async () => {
  const { elements, requests } = await adminPage(false, {
    tiles: { 0: '[{"type":5,"switch_entity":"switch.missing","future":18446744073709551616}]' },
    gallery: async request => {
      assert.equal(request.source, "switches");
      return { body: request.action === "start" ? { token: 7 }
        : { pending: false, entities: ["switch.fan", "light.kitchen"] } };
    }
  });
  const select = elements.get("tile-switch");
  assert.equal(elements.get("tile-switch-fields").hidden, false);
  assert.equal(elements.get("tile-entity-fields").hidden, true);
  assert.deepEqual(select.options.map(option => option.value), ["", "switch.fan", "light.kitchen", "switch.missing"]);
  assert.equal(select.value, "switch.missing");
  assert.equal(elements.get("save-tiles").disabled, true);
  select.value = "light.kitchen";
  select.events.change();
  assert.equal(elements.get("save-tiles").disabled, false);
  elements.get("apply-tile").events.click();
  const source = elements.get("tiles").value;
  assert.equal(JSON.parse(source)[0].entity_id, "light.kitchen");
  assert.equal(JSON.parse(source)[0].switch_entity, undefined);
  assert.match(source, /"future":18446744073709551616/);
  await elements.get("save-tiles").events.click();
  const saved = requests.find(r => r.url === "/admin/tiles?folder=0" && r.options.method === "PUT");
  assert.equal(JSON.parse(saved.options.body)[0].entity_id, "light.kitchen");
  assert.ok(requests.filter(r => r.url === "/admin/gallery/browse")
    .every(r => r.options.method === "PUT" && r.options.headers.get("X-HATi-Admin") === "1"));
});

test("switch tiles discover and save boolean helpers", async () => {
  const { elements, requests } = await adminPage(false, {
    tiles: { 0: '[{"type":5,"switch_entity":"switch.missing","future":18446744073709551616}]' },
    gallery: async request => ({ body: request.action === "start" ? { token: 7 } : {
      pending: false, entities: ["switch.fan", "light.kitchen", "input_boolean.guest_mode"],
      names: ["Fan", "Kitchen", "Guest mode"]
    } })
  });
  const select = elements.get("tile-switch");
  const helper = select.options.find(option => option.value === "input_boolean.guest_mode");
  assert.ok(helper, "Boolean helper must be available in the switch picker");
  assert.equal(helper.textContent, "Guest mode");
  select.value = "input_boolean.guest_mode";
  select.events.change();
  elements.get("apply-tile").events.click();
  await elements.get("save-tiles").events.click();
  const saved = requests.find(r => r.url === "/admin/tiles?folder=0" && r.options.method === "PUT");
  assert.equal(JSON.parse(saved.options.body)[0].entity_id, "input_boolean.guest_mode");
  assert.equal(JSON.parse(saved.options.body)[0].switch_entity, undefined);
  assert.match(saved.options.body, /"future":18446744073709551616/);
});

test("entity pickers show friendly names safely, distinguish duplicates and save only IDs", async () => {
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":5,"entity_id":"switch.missing","future":18446744073709551616}]' },
    gallery: async request => ({ body: request.action === "start" ? { token: 7 } : {
      pending: false, entities: ["switch.a", "switch.b", "light.kitchen"],
      names: ["Desk", "Desk", "Kitchen <b>"]
    } })
  });
  const select = elements.get("tile-switch");
  assert.equal(select.options.find(option => option.value === "light.kitchen").textContent, "Kitchen <b>");
  assert.equal(select.options.find(option => option.value === "switch.a").textContent, "Desk (switch.a)");
  assert.equal(select.options.find(option => option.value === "switch.b").textContent, "Desk (switch.b)");
  assert.equal(select.value, "switch.missing");
  assert.equal(elements.get("save-tiles").disabled, true);
  select.value = "light.kitchen";
  select.events.change();
  elements.get("apply-tile").events.click();
  const source = elements.get("tiles").value;
  assert.equal(JSON.parse(source)[0].entity_id, "light.kitchen");
  assert.ok(!source.includes("Kitchen <b>"));
  assert.match(source, /"future":18446744073709551616/);
});

test("grid clicks select normal tiles and give stored Empty cells a unique fresh draft option", async () => {
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":10,"title":"First"},{"type":0,"title":"Stale"},{"type":10,"title":"Last"}]' }
  });
  elements.get("tile-grid").options.filter(button => button.className === "grid-tile")[1].events.click();
  assert.equal(elements.get("tile-title").value, "Last");
  elements.get("tile-grid").options.find(button => button.attributes["aria-label"] === "Empty column 2, row 1").events.click();
  const choices = elements.get("tile-list").options.filter(option => option.value === "1");
  assert.equal(choices.length, 1);
  assert.equal(choices[0].textContent, "New tile (1, 0)");
  assert.equal(elements.get("tile-title").value, "");
  assert.equal(elements.get("tiles").value.includes('"title":"Stale"'), true);
});

test("saving removes Empty tiles from storage without moving the remaining implicit-position tile", async () => {
  const { elements, requests } = await adminPage(false, {
    tiles: { 0: '{"future":18446744073709551616,"tiles":[{"type":10,"title":"Remove"},{"type":0},{"type":10,"title":"Stay","extra":18446744073709551616}]}' }
  });
  elements.get("tile-type").value = "0";
  elements.get("tile-type").events.change();
  elements.get("tile-editor").events.change();
  await elements.get("save-tiles").events.click();
  const saved = requests.find(request => request.url === "/admin/tiles?folder=0" && request.options.method === "PUT");
  const body = JSON.parse(saved.options.body);
  assert.equal(body.tiles.length, 1);
  assert.equal(body.tiles[0].title, "Stay");
  assert.equal(body.tiles[0].col, 2);
  assert.match(saved.options.body, /"extra":18446744073709551616/);
  assert.match(saved.options.body, /"future":18446744073709551616/);
  assert.equal(elements.get("tiles").value, saved.options.body);
  assert.equal(elements.get("save-tiles").disabled, true);
});

test("saving the last tile as Empty stores an empty grid and clears the tile editor", async () => {
  const { elements, requests } = await adminPage(false, { tiles: { 0: '[{"type":10,"title":"Remove"}]' } });
  elements.get("tile-type").value = "0";
  elements.get("tile-type").events.change();
  elements.get("tile-editor").events.change();
  await elements.get("save-tiles").events.click();
  const saved = requests.find(request => request.url === "/admin/tiles?folder=0" && request.options.method === "PUT");
  assert.equal(saved.options.body, "[]");
  assert.equal(elements.get("tile-editor").hidden, true);
  assert.equal(elements.get("save-tiles").disabled, true);
});

test("failed tile saves retain unsaved JSON instead of committing empty-tile cleanup locally", async () => {
  const { elements, requests } = await adminPage(false, {
    tiles: { 0: '[{"type":10,"title":"Remove"}]' }, failTileSave: true
  });
  elements.get("tile-type").value = "0";
  elements.get("tile-type").events.change();
  elements.get("tile-editor").events.change();
  await elements.get("save-tiles").events.click();
  const saved = requests.find(request => request.url === "/admin/tiles?folder=0" && request.options.method === "PUT");
  assert.equal(saved.options.body, "[]");
  assert.equal(JSON.parse(elements.get("tiles").value)[0].type, 0);
  assert.equal(elements.get("save-tiles").disabled, false);
  assert.equal(elements.get("message").textContent, "storage unavailable");
});

test("switch discovery accepts 512 entities and permits selecting beyond the old 128 limit", async () => {
  const entities = Array.from({ length: 512 }, (_, index) => `switch.s${index}`);
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":5,"entity_id":"switch.missing"}]' },
    gallery: async request => ({ body: request.action === "start" ? { token: 7 }
      : { pending: false, entities } })
  });
  const select = elements.get("tile-switch");
  assert.equal(select.options.length, 514);
  assert.equal(select.value, "switch.missing");
  assert.equal(elements.get("save-tiles").disabled, true);
  select.value = "switch.s511";
  select.events.change();
  elements.get("apply-tile").events.click();
  assert.equal(JSON.parse(elements.get("tiles").value)[0].entity_id, "switch.s511");
});

test("switch discovery errors can be retried, invalid domains are rejected, and empty lists preserve the selection", async () => {
  let mode = "offline";
  const calls = [];
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":5,"entity_id":"switch.fan"}]' },
    gallery: async request => {
      calls.push(request.action);
      if (mode === "offline") return { status: 503, body: { error: "Home Assistant is offline" } };
      return { body: request.action === "start" ? { token: 7 } : request.action === "close" ? { closed: true }
        : { pending: false, entities: mode === "invalid" ? ["camera.front"] : [] } };
    }
  });
  assert.equal(elements.get("switch-status").textContent, "Home Assistant is offline");
  mode = "invalid";
  elements.get("refresh-switches").events.click();
  await flushGallery();
  assert.equal(elements.get("switch-status").textContent, "Invalid switch entity list");
  assert.equal(calls.at(-1), "close");
  mode = "empty";
  elements.get("refresh-switches").events.click();
  await flushGallery();
  assert.equal(elements.get("switch-status").textContent, "No switches, lights and boolean helpers found.");
  assert.equal(elements.get("tile-switch").value, "switch.fan");
  assert.equal(elements.get("save-tiles").disabled, true);
});

test("late switch discovery preserves the newly selected tile and an edited entity", async () => {
  let finishStatus;
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":5,"entity_id":"switch.fan"},{"type":5,"entity_id":"light.kitchen"}]' },
    gallery: async request => request.action === "start" ? { body: { token: 7 } }
      : await new Promise(resolve => { finishStatus = resolve; })
  });
  elements.get("tile-list").value = "1";
  elements.get("tile-list").events.change();
  finishStatus({ body: { pending: false, entities: ["switch.fan", "light.kitchen"] } });
  await flushGallery();
  assert.equal(elements.get("tile-switch").value, "light.kitchen");
  assert.equal(elements.get("save-tiles").disabled, true);
  elements.get("refresh-switches").events.click();
  await flushGallery();
  elements.get("tile-switch").value = "switch.fan";
  elements.get("tile-switch").events.change();
  finishStatus({ body: { pending: false, entities: ["light.kitchen"] } });
  await flushGallery();
  assert.equal(elements.get("tile-switch").value, "switch.fan");
  assert.equal(elements.get("tile-entity").value, "switch.fan");
  assert.equal(elements.get("save-tiles").disabled, false);
});

test("climate tiles offer friendly-name choices, preserve legacy fields and store the selected ID", async () => {
  const { elements, requests } = await adminPage(false, {
    tiles: { 0: '[{"type":17,"climate_entity":"climate.missing","future":18446744073709551616}]' },
    gallery: async request => {
      assert.equal(request.source, "climates");
      return { body: request.action === "start" ? { token: 7 } : {
        pending: false, entities: ["climate.office", "climate.bedroom"], names: ["Office", "Bedroom"]
      } };
    }
  });
  const select = elements.get("tile-climate");
  assert.ok(select, "climate tiles must have an entity selector");
  assert.equal(elements.get("tile-climate-fields").hidden, false);
  assert.equal(elements.get("tile-entity-fields").hidden, true);
  assert.deepEqual(select.options.map(option => option.textContent), ["Select a climate entity", "Office", "Bedroom", "climate.missing"]);
  assert.equal(select.value, "climate.missing");
  assert.equal(elements.get("save-tiles").disabled, true, "discovery must not make the tile dirty");
  select.value = "climate.bedroom";
  select.events.change();
  await elements.get("save-tiles").events.click();
  const saved = requests.find(request => request.url === "/admin/tiles?folder=0" && request.options.method === "PUT");
  assert.equal(JSON.parse(saved.options.body)[0].entity_id, "climate.bedroom");
  assert.equal(JSON.parse(saved.options.body)[0].climate_entity, undefined);
  assert.match(saved.options.body, /"future":18446744073709551616/);
  assert.ok(!saved.options.body.includes("Bedroom"));
});

test("climate discovery rejects other domains and can refresh after an error", async () => {
  let valid = false;
  const calls = [];
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":17,"entity_id":"climate.office"}]' },
    gallery: async request => {
      calls.push(request.action);
      return { body: request.action === "start" ? { token: 7 } : {
        pending: false, entities: valid ? ["climate.office"] : ["light.office"], names: ["Office"]
      } };
    }
  });
  assert.equal(elements.get("climate-status").textContent, "Invalid climate entity list");
  assert.equal(calls.at(-1), "close");
  assert.equal(elements.get("tile-climate").value, "climate.office");
  valid = true;
  elements.get("refresh-climates").events.click();
  await flushGallery();
  assert.equal(elements.get("climate-status").textContent, "1 climate entities available.");
  assert.equal(elements.get("tile-climate").options[1].textContent, "Office");
  assert.equal(elements.get("save-tiles").disabled, true);
});

test("camera tiles discover HA cameras, preserve unavailable selections and save only selected IDs", async () => {
  const { elements, requests } = await adminPage(false, {
    tiles: { 0: '[{"type":18,"camera_entity":"camera.missing","future":18446744073709551616}]' },
    gallery: async request => ({ body: request.action === "start" ? { token: 7 }
      : { pending: false, cameras: ["camera.front", "camera.garden"] } })
  });
  const select = elements.get("tile-camera");
  assert.deepEqual(select.options.map(option => option.value), ["", "camera.front", "camera.garden", "camera.missing"]);
  assert.equal(select.value, "camera.missing");
  assert.equal(elements.get("save-tiles").disabled, true, "discovery must not make the tile dirty");
  assert.equal(elements.get("camera-status").textContent, "2 cameras available.");
  select.value = "camera.garden";
  select.events.change();
  assert.equal(elements.get("save-tiles").disabled, false);
  elements.get("apply-tile").events.click();
  const source = elements.get("tiles").value;
  assert.equal(JSON.parse(source)[0].entity_id, "camera.garden");
  assert.match(source, /"future":18446744073709551616/);
  assert.equal(JSON.parse(source)[0].camera_entity, undefined);
  await elements.get("save-tiles").events.click();
  const saved = requests.find(r => r.url === "/admin/tiles?folder=0" && r.options.method === "PUT");
  assert.equal(JSON.parse(saved.options.body)[0].entity_id, "camera.garden");
  assert.ok(requests.filter(r => r.url === "/admin/gallery/browse")
    .every(r => r.options.method === "PUT" && r.options.headers.get("X-HATi-Admin") === "1"));
});

test("camera discovery reports errors, permits retry and retains configured cameras on an empty list", async () => {
  let fail = true;
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":18,"entity_id":"camera.front"}]' },
    gallery: async request => fail ? { status: 503, body: { error: "Home Assistant is offline" } }
      : { body: request.action === "start" ? { token: 7 } : { pending: false, cameras: [] } }
  });
  assert.equal(elements.get("camera-status").textContent, "Home Assistant is offline");
  assert.equal(elements.get("tile-camera").value, "camera.front");
  assert.equal(elements.get("save-tiles").disabled, true);
  fail = false;
  elements.get("refresh-cameras").events.click();
  await flushGallery();
  assert.equal(elements.get("camera-status").textContent, "No cameras found.");
  assert.equal(elements.get("tile-camera").value, "camera.front");
  assert.equal(elements.get("save-tiles").disabled, true);
});

test("late camera discovery does not overwrite another tile or an in-progress camera selection", async () => {
  let finishStatus;
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":18,"entity_id":"camera.front"},{"type":18,"entity_id":"camera.back"},{"type":10,"title":"Other"}]' },
    gallery: async request => request.action === "start" ? { body: { token: 7 } }
      : await new Promise(resolve => { finishStatus = resolve; })
  });
  elements.get("tile-list").value = "1";
  elements.get("tile-list").events.change();
  finishStatus({ body: { pending: false, cameras: ["camera.front", "camera.back"] } });
  await flushGallery();
  assert.equal(elements.get("tile-camera").value, "camera.back");
  assert.equal(elements.get("tile-entity").value, "camera.back");
  assert.equal(elements.get("save-tiles").disabled, true);
  elements.get("refresh-cameras").events.click();
  await flushGallery();
  elements.get("tile-camera").value = "camera.front";
  elements.get("tile-camera").events.change();
  finishStatus({ body: { pending: false, cameras: ["camera.front"] } });
  await flushGallery();
  assert.equal(elements.get("tile-camera").value, "camera.front");
  assert.equal(elements.get("save-tiles").disabled, false);
  elements.get("apply-tile").events.click();
  elements.get("tile-list").value = "2";
  elements.get("tile-list").events.change();
  assert.equal(elements.get("tile-camera-fields").hidden, true);
});

test("invalid camera discovery data is rejected and its session is closed", async () => {
  const calls = [];
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":18,"entity_id":"camera.front"}]' },
    gallery: async request => {
      calls.push(request.action);
      return { body: request.action === "start" ? { token: 7 }
        : request.action === "status" ? { pending: false, cameras: ["sensor.private"] } : { closed: true } };
    }
  });
  assert.equal(elements.get("camera-status").textContent, "Invalid camera list");
  assert.deepEqual(calls, ["start", "status", "close"]);
  assert.equal(elements.get("tile-camera").value, "camera.front");
});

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

test("Media browser waits through connection and scan startup without restarting its session", async () => {
  let resume, polls = 0, starts = 0;
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":22,"gallery_source":2,"gallery_media_folder":"media-source://synology_dsm"}]' },
    setTimeout: resolve => { resume = resolve; },
    gallery: async request => {
      if (request.action === "start") { starts++; return { body: { token: 42 } }; }
      polls++;
      return { body: polls === 1 ? { pending: true, phase: "connecting" }
        : polls === 2 ? { pending: true } : { pending: false, children: [{ id: 1, name: "Synology Photos" }] } };
    }
  });
  elements.get("gallery-browse-media").events.click();
  await flushGallery();
  assert.equal(elements.get("gallery-browser-status").textContent, "Connecting to Home Assistant…");
  assert.equal(elements.get("gallery-browser-use").disabled, true);
  resume();
  await flushGallery();
  assert.equal(elements.get("gallery-browser-status").textContent, "Loading folders…");
  resume();
  await flushGallery();
  assert.equal(elements.get("gallery-browser-list").options[0].textContent, "📁 Synology Photos");
  assert.equal(starts, 1);
  assert.equal(elements.get("tile-gallery-media").value, "media-source://synology_dsm");
  assert.equal(elements.get("save-tiles").disabled, true);
});

test("permanently unavailable Media browsing times out and releases its session", async () => {
  let closed, polls = 0;
  const cleanup = new Promise(resolve => { closed = resolve; });
  const { elements } = await adminPage(false, {
    tiles: { 0: '[{"type":22,"gallery_source":2}]' },
    setTimeout: resolve => setImmediate(resolve),
    gallery: async request => {
      if (request.action === "start") return { body: { token: 42 } };
      if (request.action === "close") { closed(); return { body: { closed: true } }; }
      polls++;
      return { body: { pending: true, phase: "connecting" } };
    }
  });
  elements.get("gallery-browse-media").events.click();
  await cleanup;
  await flushGallery();
  assert.equal(polls, 120);
  assert.equal(elements.get("gallery-browser-status").textContent, "Home Assistant Media folder browsing timed out");
  assert.equal(elements.get("gallery-browser-use").disabled, true);
  assert.equal(elements.get("save-tiles").disabled, true);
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

test("screenshot button accepts PNG or hardware JPEG using the in-memory Admin PIN", async () => {
  for (const screenshot of [true, "jpeg"]) {
  const { elements, requests } = await adminPage(true, { screenshot });
  if (!elements.has("token")) elements.set("token", { value: "" });
  elements.get("token").value = "0123";
  await elements.get("login-form").events.submit({ preventDefault() {} });
  await elements.get("capture-screenshot").events.click();
  const request = requests.find(request => request.url === "/admin/screenshot");
  assert.equal(new Headers(request.options.headers).get("Authorization"), "Bearer 0123");
  assert.equal(elements.get("screenshot-preview").src, "blob:test-screenshot");
  assert.equal(elements.get("screenshot-preview").hidden, false);
  }
});

test("screenshot reports firmware mismatch and returns to login when the PIN changes", async () => {
  const { elements, setPin } = await adminPage(true, { screenshot: "unsupported" });
  if (!elements.has("token")) elements.set("token", { value: "" });
  elements.get("token").value = "0123";
  await elements.get("login-form").events.submit({ preventDefault() {} });
  await elements.get("capture-screenshot").events.click();
  assert.equal(elements.get("message").textContent, "Screenshot requires updated firmware.");
  setPin("9999");
  await elements.get("capture-screenshot").events.click();
  assert.equal(elements.get("login").hidden, false);
  assert.equal(elements.get("editor").hidden, true);
  assert.equal(elements.get("message").textContent, "Screenshot request failed (401)");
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
