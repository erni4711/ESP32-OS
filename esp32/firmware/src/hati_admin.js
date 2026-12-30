    (() => {
      const { skipSpace, valueEnd, objectMembers, patchObject } = hatiAdminJson;
      let token = "";
      let loadedFolder = null;
      let loadedTiles = "";
      let loadedFolders = null;
      let loadedHaUrl = null;
      let tileBusy = false;
      let folderBusy = false;
      let haBusy = false;
      let visual = null;
      let initialFields = null;
      let tileFormBaseline = "";
      let selectedTile = 0;
      let draftCell = null;
      let tileFormDirty = false;
      let folderVisual = null;
      let selectedFolder = 0;
      let initialFolderFields = null;
      let folderFormDirty = false;
      let galleryBrowser = null;
      let tileActions = null;
      const byId = id => document.getElementById(id);
      const entityKeys = { 1: "sensor_entity", 2: "scene_alias", 5: "switch_entity",
        12: "weather_entity", 14: "energy_entity", 15: "media_entity",
        17: "climate_entity", 18: "camera_entity", 19: "cover_entity",
        21: "wled_entity", 22: "gallery_entity" };
      const entityAliasKeys = { 1: ["sensor_entity"], 2: ["scene_alias", "scene_entity"],
        5: ["switch_entity"], 12: ["weather_entity"], 14: ["energy_entity"],
        15: ["media_entity"], 17: ["climate_entity"], 18: ["camera_entity"],
        19: ["cover_entity"], 21: ["wled_entity"], 22: ["gallery_entity", "sensor_entity"] };
      const message = text => { byId("message").textContent = text; };

      byId("wifi-files").addEventListener("click", event => {
        const key = window.prompt("Enter the session key shown in Files over Wi-Fi on the device.");
        if (key === null) { event.preventDefault(); return; }
        const trimmed = key.trim();
        if (!/^[a-z0-9]{1,32}$/.test(trimmed)) {
          event.preventDefault();
          message("Enter the session key shown on the device.");
          return;
        }
        byId("wifi-files").href = `http://${window.location.hostname}:8080/${trimmed}/`;
      });

      function updateSaveButtons() {
        tileActions?.update();
        byId("apply-tile").disabled = tileBusy || !tileFormDirty || !initialFields;
        byId("apply-folder").disabled = folderBusy || !folderFormDirty || !initialFolderFields;
        byId("save-tiles").disabled = tileBusy || loadedFolder === null ||
          (!tileFormDirty && byId("tiles").value === loadedTiles);
        byId("save-folders").disabled = folderBusy || loadedFolders === null ||
          (!folderFormDirty && byId("folders").value === loadedFolders);
        byId("save-ha").disabled = haBusy || loadedHaUrl === null ||
          (byId("ha-url").value === loadedHaUrl && !byId("ha-token").value);
      }

      function tileFormSnapshot() {
        return JSON.stringify(Array.from(byId("tile-editor").querySelectorAll("input, select:not(#tile-camera):not(#tile-switch):not(#tile-climate):not(#tile-sensor):not(#tile-energy):not(#tile-media-player):not(#tile-wled):not(#tile-scene):not(#tile-weather):not(#tile-cover):not(#tile-gallery-entity), textarea"),
          input => input.type === "checkbox" ? input.checked : input.value));
      }

      function updateTileFormDirty() {
        tileFormDirty = tileFormSnapshot() !== tileFormBaseline;
        updateSaveButtons();
      }

      function updateFolderFormDirty() {
        folderFormDirty = !!initialFolderFields &&
          (byId("folder-name").value !== initialFolderFields.name || byId("folder-icon").value !== initialFolderFields.icon_name);
        updateSaveButtons();
      }

      function showTab(name) {
        if (name !== "tiles") closeGalleryBrowser();
        for (const tab of ["tiles", "folders", "home-assistant"]) {
          const selected = name === tab;
          byId(`tab-${tab}`).setAttribute("aria-selected", String(selected));
          byId(`tab-${tab}`).tabIndex = selected ? 0 : -1;
          byId(`panel-${tab}`).hidden = !selected;
        }
      }

      async function api(path, options = {}, raw = false, onEntries = null) {
        const headers = new Headers(options.headers || {});
        headers.set("Authorization", `Bearer ${token}`);
        if (options.method === "PUT") headers.set("X-HATi-Admin", "1");
        if (options.body) headers.set("Content-Type", "application/json");
        const response = await fetch(path, { ...options, headers, cache: "no-store" });
        if (!response.ok) {
          const text = await response.text();
          if (response.status === 401) {
            token = "";
            tileActions?.clear();
            byId("login").hidden = false;
            byId("editor").hidden = true;
          }
          let reason = `Request failed (${response.status})`;
          if (text) reason = JSON.parse(text).error || reason;
          throw new Error(reason);
        }
        if (onEntries && response.body?.getReader) return hatiReadEntityResponse(response, onEntries);
        const text = await response.text();
        return raw ? text : text ? JSON.parse(text) : null;
      }

      const galleryApi = (body, onEntries) =>
        api("/admin/gallery/browse", { method: "PUT", body: JSON.stringify(body) }, false, onEntries);
      const showEntityPickers = hatiEntityPickers(byId, galleryApi, updateTileFormDirty, message);
      tileActions = hatiTileActions({ byId, state: () => ({ visual, initialFields, selectedTile, draftCell, tileFormDirty, tileBusy }),
        readTileFields, tileChanges, patchObject, gridPosition, compactTiles, refreshVisual, message });
      hatiScreenshot(byId, () => token, message, () => {
        token = ""; tileActions.clear(); byId("login").hidden = false; byId("editor").hidden = true;
      });

      async function releaseGalleryBrowser(state) {
        if (!state?.token) return;
        const browserToken = state.token;
        state.token = null;
        try { await galleryApi({ source: "media", action: "close", token: browserToken }); }
        catch (error) { message(`Gallery browser close failed: ${error.message}`); }
      }

      function closeGalleryBrowser() {
        const old = galleryBrowser;
        galleryBrowser = null;
        byId("gallery-browser").hidden = true;
        byId("gallery-browse-sd").setAttribute("aria-expanded", "false");
        byId("gallery-browse-media").setAttribute("aria-expanded", "false");
        return old && !old.selecting ? releaseGalleryBrowser(old) : Promise.resolve();
      }

      function galleryControls(state) {
        const disabled = state.busy || state.failed;
        byId("gallery-browser-sources").disabled = disabled || !state.stack.length;
        byId("gallery-browser-back").disabled = disabled || !state.stack.length;
        byId("gallery-browser-use").disabled = disabled || !state.stack.length;
      }

      function galleryError(state, error) {
        if (galleryBrowser !== state) return;
        state.busy = false;
        state.failed = true;
        byId("gallery-browser-status").textContent = error.message;
        galleryControls(state);
        void releaseGalleryBrowser(state);
      }

      function displayGalleryFolders(state, children) {
        const list = byId("gallery-browser-list");
        list.replaceChildren();
        for (const child of children) {
          const button = document.createElement("button");
          button.type = "button";
          button.textContent = `📁 ${state.source === "sd" ? child : child.name}`;
          button.addEventListener("click", () => void enterGalleryFolder(state, child));
          list.append(button);
        }
        byId("gallery-browser-location").textContent = "/" + state.stack.join("/");
        byId("gallery-browser-status").textContent = children.length ? "Select a folder to open it." : "No subfolders.";
        state.busy = false;
        galleryControls(state);
      }

      async function listGallerySd(state, stack) {
        const result = await galleryApi({ source: "sd", path: stack.join("/") });
        if (galleryBrowser !== state) return;
        if (!Array.isArray(result.children)) throw new Error("Invalid SD folder response");
        state.stack = stack;
        displayGalleryFolders(state, result.children);
      }

      async function pollGalleryMedia(state) {
        for (let attempt = 0; attempt < 120; attempt++) {
          if (galleryBrowser !== state) return;
          const result = await galleryApi({ source: "media", action: "status", token: state.token });
          if (galleryBrowser !== state) return;
          if (!result.pending) {
            if (!Array.isArray(result.children)) throw new Error("Invalid Media folder response");
            displayGalleryFolders(state, result.children);
            return;
          }
          byId("gallery-browser-status").textContent = result.phase === "connecting"
            ? "Connecting to Home Assistant…" : "Loading folders…";
          await new Promise(resolve => setTimeout(resolve, 500));
        }
        throw new Error("Home Assistant Media folder browsing timed out");
      }

      async function startGalleryMedia(state) {
        const result = await galleryApi({ source: "media", action: "start" });
        if (!Number.isSafeInteger(result.token) || result.token <= 0) throw new Error("Invalid Media browser session");
        state.token = result.token;
        if (galleryBrowser !== state) { await releaseGalleryBrowser(state); return; }
        await pollGalleryMedia(state);
      }

      async function openGalleryBrowser(source) {
        const closing = closeGalleryBrowser();
        const state = { source, token: null, stack: [], busy: true, failed: false, selecting: false };
        galleryBrowser = state;
        byId("gallery-browser").hidden = false;
        byId(source === "sd" ? "gallery-browse-sd" : "gallery-browse-media").setAttribute("aria-expanded", "true");
        byId("gallery-browser-title").textContent = source === "sd" ? "SD card folders" : "Home Assistant Media sources";
        byId("gallery-browser-sources").textContent = source === "sd" ? "SD root" : "Sources";
        byId("gallery-browser-location").textContent = "/";
        byId("gallery-browser-status").textContent = "Loading folders…";
        byId("gallery-browser-list").replaceChildren();
        galleryControls(state);
        try {
          await closing;
          if (galleryBrowser !== state) return;
          if (source === "sd") await listGallerySd(state, []);
          else await startGalleryMedia(state);
        } catch (error) { galleryError(state, error); }
      }

      async function enterGalleryFolder(state, child) {
        if (galleryBrowser !== state || state.busy || state.failed) return;
        state.busy = true;
        galleryControls(state);
        byId("gallery-browser-status").textContent = "Loading folders…";
        try {
          if (state.source === "sd") await listGallerySd(state, [...state.stack, child]);
          else {
            await galleryApi({ source: "media", action: "enter", token: state.token, directory: child.id });
            if (galleryBrowser !== state) return;
            state.stack.push(child.name);
            await pollGalleryMedia(state);
          }
        } catch (error) { galleryError(state, error); }
      }

      async function galleryBack(toRoot = false) {
        const state = galleryBrowser;
        if (!state || state.busy || state.failed || !state.stack.length) return;
        state.busy = true;
        galleryControls(state);
        byId("gallery-browser-status").textContent = "Loading folders…";
        try {
          if (state.source === "sd") await listGallerySd(state, toRoot ? [] : state.stack.slice(0, -1));
          else {
            do {
              await galleryApi({ source: "media", action: "up", token: state.token });
              if (galleryBrowser !== state) return;
              state.stack.pop();
              await pollGalleryMedia(state);
              if (galleryBrowser !== state) return;
            } while (toRoot && state.stack.length);
          }
        } catch (error) { galleryError(state, error); }
      }

      async function useGalleryFolder() {
        const state = galleryBrowser;
        if (!state || state.busy || state.failed || !state.stack.length) return;
        state.busy = true;
        state.selecting = true;
        galleryControls(state);
        try {
          let path = state.stack.join("/");
          if (state.source === "media") {
            const result = await galleryApi({ source: "media", action: "select", token: state.token });
            state.token = null;
            if (galleryBrowser !== state) return;
            if (typeof result.path !== "string" || !result.path.startsWith("media-source://"))
              throw new Error("Invalid Media folder ID");
            path = result.path;
          }
          byId(state.source === "sd" ? "tile-gallery-path" : "tile-gallery-media").value = path;
          closeGalleryBrowser();
          updateTileFormDirty();
        } catch (error) {
          state.selecting = false;
          if (galleryBrowser !== state) await releaseGalleryBrowser(state);
          else galleryError(state, error);
        }
      }

      async function loadFolders() {
        const folders = await api("/admin/folders", {}, true);
        folderRanges(folders);
        byId("folders").value = folders;
        loadedFolders = folders;
        refreshFolders();
        updateSaveButtons();
      }

      async function loadTiles() {
        const id = byId("folder").value;
        if (loadedFolder !== null && (tileFormDirty || byId("tiles").value !== loadedTiles) &&
            !window.confirm("Discard unsaved tile changes and load this folder?")) return false;
        tileBusy = true;
        byId("panel-tiles").inert = true;
        updateSaveButtons();
        try {
          const tiles = await api(`/admin/tiles?folder=${encodeURIComponent(id)}&document=1`, {}, true);
          gridRanges(tiles);
          byId("tiles").value = tiles;
          loadedFolder = id;
          loadedTiles = tiles;
          refreshVisual();
          return true;
        } finally {
          tileBusy = false;
          byId("panel-tiles").inert = false;
          updateSaveButtons();
        }
      }

      function documentRanges(source, key, limit) {
        const parsed = JSON.parse(source);
        const start = skipSpace(source, 0);
        let arrayStart = start;
        if (!Array.isArray(parsed)) {
          if (!parsed || typeof parsed !== "object" || !Array.isArray(parsed[key]))
            throw new Error(`Expected an array or an object containing ${key}.`);
          const member = objectMembers(source, start).filter(item => item.key === key).pop();
          arrayStart = member.start;
        }
        const entries = Array.isArray(parsed) ? parsed : parsed[key];
        if (entries.length > limit || entries.some(entry => !entry || typeof entry !== "object" || Array.isArray(entry)))
          throw new Error(`Expected at most ${limit} ${key} objects.`);
        const ranges = [];
        let pos = skipSpace(source, arrayStart + 1);
        while (source[pos] !== "]") {
          const end = valueEnd(source, pos);
          ranges.push({ start: pos, end });
          pos = skipSpace(source, end);
          if (source[pos] === ",") pos = skipSpace(source, pos + 1);
        }
        return { entries, ranges, arrayEnd: pos };
      }

      function gridRanges(source) {
        const { entries, ranges, arrayEnd } = documentRanges(source, "tiles", 35);
        return { tiles: entries, ranges, arrayEnd };
      }

      function compactTiles(source) {
        const grid = gridRanges(source);
        if (!grid.tiles.some(tile => (tile.type ?? 0) === 0)) return source;
        const kept = [];
        grid.tiles.forEach((tile, index) => {
          if ((tile.type ?? 0) === 0) return;
          const pos = gridPosition(tile, index), changes = {};
          if (number(tile.col, kept.length % 7) !== pos.col) changes.col = pos.col;
          if (number(tile.row, Math.floor(kept.length / 7)) !== pos.row) changes.row = pos.row;
          const raw = source.slice(grid.ranges[index].start, grid.ranges[index].end);
          kept.push(patchObject(raw, { start: 0, end: raw.length }, changes));
        });
        return source.slice(0, grid.ranges[0].start) + kept.join(",") + source.slice(grid.arrayEnd);
      }

      function folderRanges(source) {
        const document = JSON.parse(source);
        if (document && typeof document === "object" && !Array.isArray(document) &&
            "success" in document && document.success !== true)
          throw new Error("Invalid folder response.");
        const result = documentRanges(source, "folders", 10);
        const ids = new Set();
        for (const folder of result.entries) {
          if (!Number.isInteger(folder.id) || folder.id < 0 || folder.id > 9 || ids.has(folder.id))
            throw new Error("Folder IDs must be unique integers from 0 to 9.");
          if (folder.parent_id !== undefined &&
              (!Number.isInteger(folder.parent_id) || folder.parent_id < 0 || folder.parent_id > 9))
            throw new Error("Parent folder IDs must be integers from 0 to 9.");
          if ((folder.name !== undefined && typeof folder.name !== "string") ||
              (folder.icon_name !== undefined && typeof folder.icon_name !== "string") ||
              (folder.pin_enabled !== undefined && typeof folder.pin_enabled !== "boolean"))
            throw new Error("Invalid folder metadata.");
          ids.add(folder.id);
        }
        return result;
      }

      function selectFolder() {
        const index = Number(byId("folder-list").value);
        const folder = folderVisual && folderVisual.entries[index];
        selectedFolder = index;
        folderFormDirty = false;
        if (!folder) {
          initialFolderFields = null;
          byId("folder-editor").hidden = true;
          byId("folder-hint").textContent = "No folder metadata. Add a folder to create it.";
          updateSaveButtons();
          return;
        }
        initialFolderFields = { name: folder.name ?? "", icon_name: folder.icon_name ?? "" };
        byId("folder-name").value = initialFolderFields.name;
        byId("folder-icon").value = initialFolderFields.icon_name;
        byId("folder-editor").hidden = false;
        byId("folder-hint").textContent = `Editing folder ${folder.id}.`;
        updateSaveButtons();
      }

      function refreshFolders(selected = 0) {
        folderVisual = folderRanges(byId("folders").value);
        const list = byId("folder-list");
        list.replaceChildren();
        folderVisual.entries.forEach((folder, index) => {
          const option = document.createElement("option");
          option.value = String(index);
          option.textContent = `${folder.id}: ${folder.name || (folder.id === 0 ? "Home" : `Folder ${folder.id + 1}`)}`;
          list.append(option);
        });
        if (folderVisual.entries.length) list.value = String(Math.min(selected, folderVisual.entries.length - 1));
        selectFolder();
        for (const selectId of ["folder", "tile-target"]) {
          for (const option of byId(selectId).options) {
            const id = Number(option.value);
            if (!Number.isInteger(id) || id < 0 || id > 9) continue;
            const folder = folderVisual.entries.find(entry => entry.id === id);
            const name = folder && folder.name ? folder.name : id === 0 ? "Home" : `Folder ${id}`;
            option.textContent = `${name} (${id})`;
          }
        }
        updateSaveButtons();
      }

      function applyFolder() {
        if (!folderVisual || !initialFolderFields) throw new Error("Refresh the folder editor first.");
        const fields = { name: byId("folder-name").value, icon_name: byId("folder-icon").value };
        const changes = {};
        for (const [key, value] of Object.entries(fields))
          if (value !== initialFolderFields[key]) changes[key] = value;
        byId("folders").value = patchObject(byId("folders").value, folderVisual.ranges[selectedFolder], changes);
        refreshFolders(selectedFolder);
      }

      function addFolder() {
        if (!folderVisual) throw new Error("Refresh the folder editor first.");
        const used = new Set(folderVisual.entries.map(folder => folder.id));
        const id = Array.from({ length: 10 }, (_, index) => index).find(index => !used.has(index));
        if (id === undefined) throw new Error("The folder limit of 10 has been reached.");
        const source = byId("folders").value;
        const folder = { id, parent_id: 0, name: id === 0 ? "Home" : `Folder ${id + 1}`, icon_name: "" };
        const addition = `${folderVisual.entries.length ? "," : ""}${JSON.stringify(folder)}`;
        byId("folders").value = source.slice(0, folderVisual.arrayEnd) + addition + source.slice(folderVisual.arrayEnd);
        refreshFolders(folderVisual.entries.length);
      }

      function number(value, fallback) {
        return Number.isInteger(Number(value)) && value !== null && value !== "" && value !== undefined
          ? Number(value) : fallback;
      }

      function defaultTileColor(type) {
        return ({ 1: 0x1e3a5f, 2: 0x3a2e1e, 4: 0x1a2a3a, 5: 0x2e4a1e, 9: 0x1a1a2e,
          12: 0x1a3a4a, 14: 0x3a2a0a, 15: 0x2a1a3a, 17: 0x2a1a1a, 20: 0x3a1e24, 21: 0x202e3a })[type] ?? 0x353535;
      }

      function tileColor(tile) {
        const value = storedTileColor(tile);
        return value ? value & 0xffffff : defaultTileColor(tile.type);
      }

      function storedTileColor(tile) {
        return Number.isInteger(tile.bg_color) && tile.bg_color > 0 && tile.bg_color <= 0x1ffffff
          ? tile.bg_color : 0;
      }

      function colorHex(value) {
        return `#${value.toString(16).padStart(6, "0")}`;
      }

      function paintTileColor(button, color) {
        button.style.backgroundColor = colorHex(color);
        const brightness = ((color >> 16) * 299 + ((color >> 8) & 255) * 587 + (color & 255) * 114) / 1000;
        button.style.color = brightness >= 145 ? "#101820" : "#ffffff";
      }

      function previewTileColor() {
        const color = byId("tile-color-default").checked
          ? defaultTileColor(Number(byId("tile-type").value))
          : parseInt(byId("tile-color").value.slice(1), 16);
        const grid = byId("tile-grid");
        const button = grid.querySelector('.grid-tile[aria-pressed="true"]') ||
          grid.querySelector('.grid-cell[aria-pressed="true"]');
        if (button) paintTileColor(button, color);
      }

      function tileIcon(tile) {
        const defaults = { 1: "thermometer", 2: "play-circle", 4: "folder", 5: "lightbulb",
          7: "cog", 8: "arrow-left", 9: "clock-outline", 12: "weather-partly-cloudy", 14: "flash",
          15: "television", 16: "animation-outline", 17: "thermostat", 18: "video",
          19: "window-shutter", 21: "lightbulb" };
        const configured = typeof tile.icon_name === "string" ? tile.icon_name.trim().toLowerCase() : "";
        const name = (configured || defaults[tile.type] || "").replace(/^mdi[:-]/, "");
        if (["", "-", "none", "null", "no", "off"].includes(name)) return null;
        const symbols = {
          "home": "\u2302", "folder": "\u{1f4c1}", "thermometer": "\u{1f321}",
          "play-circle": "\u25b6", "lightbulb": "\u{1f4a1}", "cog": "\u2699",
          "arrow-left": "\u2190", "clock-outline": "\u{1f552}", "flash": "\u26a1",
          "television": "\u{1f4fa}", "thermostat": "\u{1f321}", "video": "\u{1f4f9}",
          "weather-partly-cloudy": "\u26c5"
        };
        return { name, symbol: symbols[name] || "\u25c7", approximate: !symbols[name] };
      }

      function clockBoolean(value, fallback) {
        if (value === true || value === 1 || value === "1" || value === "true") return true;
        if (value === false || value === 0 || value === "0" || value === "false") return false;
        return fallback;
      }

      function clockNumber(value, fallback) {
        if (typeof value === "number" && Number.isInteger(value)) return value;
        if (typeof value === "string" && /^[+-]?\d+$/.test(value) && Number.isInteger(Number(value)))
          return Number(value);
        return fallback;
      }

      function clockEditorFields(tile) {
        const flags = clockNumber(tile.clock_flags, clockNumber(tile.sensor_decimals, 1)) & 3;
        let time = (flags & 1) !== 0;
        let date = (flags & 2) !== 0;
        if (tile.clock_show_time !== undefined || tile.clock_show_date !== undefined) {
          time = clockBoolean(tile.clock_show_time, time);
          date = clockBoolean(tile.clock_show_date, date);
        }
        if (!time && !date) time = true;
        return {
          clock_show_time: time, clock_show_date: date,
          clock_show_weekday: clockBoolean(tile.clock_show_weekday, false),
          clock_shadow: clockBoolean(tile.clock_shadow, false),
          clock_show_battery: clockBoolean(tile.clock_show_battery, false),
          clock_time_format: clockNumber(tile.clock_time_format, clockNumber(tile.sensor_gauge_min, 0)),
          clock_date_format: clockNumber(tile.clock_date_format, clockNumber(tile.sensor_gauge_max, 0)),
          clock_time_alignment: clockNumber(tile.clock_time_alignment, 1),
          clock_date_alignment: clockNumber(tile.clock_date_alignment, 1),
          key_code: clockNumber(tile.key_code, 40),
          key_modifier: clockNumber(tile.key_modifier, 20)
        };
      }

      function setChoice(id, value) {
        const select = byId(id);
        for (const option of Array.from(select.options))
          if (option.dataset.unknown === "true") option.remove();
        if (!Array.from(select.options).some(option => option.value === String(value))) {
          const option = document.createElement("option");
          option.value = String(value);
          option.textContent = `Other (${value})`;
          option.dataset.unknown = "true";
          select.append(option);
        }
        select.value = String(value);
      }

      function tileChanges(tile, initial, fields) {
        const changes = {};
        for (const [key, value] of Object.entries(fields))
          if (value !== initial[key]) changes[key] = value;
        const aliases = entityAliasKeys[fields.type] || [];
        const canonicalSelected = Object.hasOwn(changes, "entity_id") ||
          Object.hasOwn(tile, "entity_id");
        if (canonicalSelected) {
          for (const alias of aliases)
            if (Object.hasOwn(tile, alias)) changes[alias] = undefined;
        }
        if (fields.type === 9 && ("clock_show_time" in changes || "clock_show_date" in changes)) {
          changes.clock_show_time = fields.clock_show_time;
          changes.clock_show_date = fields.clock_show_date;
        }
        if ("clock_time_format" in changes && Object.hasOwn(tile, "sensor_gauge_min"))
          changes.sensor_gauge_min = fields.clock_time_format;
        if ("clock_date_format" in changes && Object.hasOwn(tile, "sensor_gauge_max"))
          changes.sensor_gauge_max = fields.clock_date_format;
        return changes;
      }

      function showTileFields() {
        const type = byId("tile-type").value;
        const gallerySource = byId("tile-gallery-source").value;
        if (galleryBrowser && (type !== "22" || (galleryBrowser.source === "sd" ? gallerySource !== "0" : gallerySource !== "2")))
          closeGalleryBrowser();
        byId("tile-folder-fields").hidden = type !== "4";
        byId("tile-text-fields").hidden = type !== "10";
        byId("tile-clock-fields").hidden = type !== "9";
        byId("tile-gallery-fields").hidden = type !== "22";
        byId("tile-gallery-sd-fields").hidden = gallerySource === "1" || gallerySource === "2";
        byId("tile-gallery-media-fields").hidden = gallerySource !== "2";
        byId("tile-gallery-ha-hint").hidden = gallerySource !== "1" && gallerySource !== "2";
        byId("tile-entity-fields").hidden = true;
        showEntityPickers(type);
        byId("tile-entity").placeholder = type === "22"
          ? "image.family or camera.front_door" : "sensor.temperature, light.living_room or climate.room";
        byId("tile-sensor-fields").hidden = type !== "1";
      }

      function selectTile() {
        closeGalleryBrowser();
        const index = Number(byId("tile-list").value);
        const tile = visual && (draftCell && index === draftCell.index ? draftCell : visual.tiles[index]);
        selectedTile = index;
        tileFormDirty = false;
        const type = tile && Number.isInteger(tile.type) ? tile.type : 0;
        if (!tile || !Number.isSafeInteger(type)) {
          initialFields = null;
          byId("tile-editor").hidden = true;
          byId("tile-hint").textContent = tile ? "This tile type is too large to edit safely. Use JSON to edit it." : "No tile selected.";
          updateSaveButtons();
          return;
        }
        initialFields = {
          type, col: number(tile.col, index % 7), row: number(tile.row, Math.floor(index / 7)),
          span_w: number(tile.span_w, 1), span_h: number(tile.span_h, 1),
          title: typeof tile.title === "string" ? tile.title : "",
          icon_name: typeof tile.icon_name === "string" ? tile.icon_name : "",
          bg_color: storedTileColor(tile),
          navigate_target: number(tile.navigate_target, 0),
          text_value: typeof tile.text_value === "string" ? tile.text_value : "",
          text_value_font: clockNumber(tile.text_value_font, 0),
          entity_id: tile.entity_id ?? tile[entityKeys[type]] ?? (type === 2 ? tile.scene_entity : type === 22 ? tile.sensor_entity : undefined) ?? "",
          gallery_source: Number.isSafeInteger(tile.gallery_source) ? tile.gallery_source : 0,
          gallery_path: typeof tile.gallery_path === "string" ? tile.gallery_path : "",
          gallery_media_folder: typeof tile.gallery_media_folder === "string" ? tile.gallery_media_folder : "",
          gallery_interval: Number.isSafeInteger(tile.gallery_interval) ? tile.gallery_interval : 10,
          wled_preset_entity: typeof tile.wled_preset_entity === "string" ? tile.wled_preset_entity : "",
          wled_restart_entity: typeof tile.wled_restart_entity === "string" ? tile.wled_restart_entity : "",
          sensor_unit: typeof tile.sensor_unit === "string" ? tile.sensor_unit : "",
          sensor_decimals: clockNumber(tile.sensor_decimals, -1),
          sensor_display_mode: clockNumber(tile.sensor_display_mode, 0),
          sensor_gauge_min: tile.sensor_gauge_min ?? 0,
          sensor_gauge_max: tile.sensor_gauge_max ?? 100,
          ...clockEditorFields(tile)
        };
        for (const [id, key] of Object.entries({
          "tile-col": "col", "tile-row": "row", "tile-width": "span_w",
          "tile-height": "span_h", "tile-title": "title", "tile-icon": "icon_name", "tile-text": "text_value",
          "tile-entity": "entity_id", "tile-sensor-unit": "sensor_unit", "tile-sensor-decimals": "sensor_decimals",
          "tile-sensor-min": "sensor_gauge_min", "tile-sensor-max": "sensor_gauge_max",
          "tile-gallery-path": "gallery_path", "tile-gallery-media": "gallery_media_folder",
          "tile-gallery-interval": "gallery_interval"
        })) byId(id).value = String(initialFields[key]);
        for (const [id, key] of Object.entries({
          "tile-type": "type", "tile-text-font": "text_value_font", "tile-sensor-mode": "sensor_display_mode",
          "tile-target": "navigate_target",
          "tile-gallery-source": "gallery_source",
          "tile-time-format": "clock_time_format", "tile-date-format": "clock_date_format",
          "tile-time-align": "clock_time_alignment", "tile-date-align": "clock_date_alignment",
          "tile-time-font": "key_code", "tile-date-font": "key_modifier"
        })) setChoice(id, initialFields[key]);
        byId("tile-wled-preset").value = initialFields.wled_preset_entity;
        byId("tile-wled-restart").value = initialFields.wled_restart_entity;
        byId("tile-time").checked = initialFields.clock_show_time;
        byId("tile-date").checked = initialFields.clock_show_date;
        byId("tile-weekday").checked = initialFields.clock_show_weekday;
        byId("tile-shadow").checked = initialFields.clock_shadow;
        byId("tile-battery").checked = initialFields.clock_show_battery;
        byId("tile-color-default").checked = initialFields.bg_color === 0;
        byId("tile-color").value = colorHex(tileColor(tile));
        byId("tile-editor").hidden = false;
        byId("tile-hint").textContent = `Editing tile ${index + 1}.` +
          (![0, 1, 2, 4, 5, 7, 8, 9, 10, 17, 18, 22].includes(type)
            ? " Type-specific settings remain available in advanced JSON." : "") +
          (initialFields.bg_color > 0xffffff
            ? " This imported background color is shown here, but ESP32-OS does not yet render its encoded format."
            : "");
        showTileFields();
        tileFormBaseline = tileFormSnapshot();
        updateSaveButtons();
      }

      function refreshVisual(selected = 0) {
        visual = null;
        draftCell = null;
        initialFields = null;
        byId("tile-editor").hidden = true;
        renderGrid();
        visual = gridRanges(byId("tiles").value);
        const list = byId("tile-list");
        list.replaceChildren();
        visual.tiles.forEach((tile, index) => {
          const option = document.createElement("option");
          option.value = String(index);
          option.textContent = `${index + 1}: ${tile.title || `Type ${tile.type ?? 0}`} (${number(tile.col, index % 7)}, ${number(tile.row, Math.floor(index / 7))})`;
          list.append(option);
        });
        if (visual.tiles.length) list.value = String(Math.min(selected, visual.tiles.length - 1));
        selectTile();
        renderGrid();
        updateSaveButtons();
      }

      function gridPosition(tile, index) {
        return {
          col: number(tile.col, index % 7), row: number(tile.row, Math.floor(index / 7)),
          width: number(tile.span_w, 1), height: number(tile.span_h, 1)
        };
      }

      function moveTile(index, col, row) {
        if (!visual || !visual.tiles[index]) throw new Error("Refresh the visual editor first.");
        const tile = visual.tiles[index];
        const { width, height } = gridPosition(tile, index);
        if (!Number.isInteger(col) || !Number.isInteger(row) || col < 0 || row < 0 ||
            width < 1 || height < 1 || col + width > 7 || row + height > 5)
          throw new Error("Tile extends beyond the 7 × 5 grid.");
        if (visual.tiles.some((other, otherIndex) => {
          if (otherIndex === index || (other.type ?? 0) === 0) return false;
          const pos = gridPosition(other, otherIndex);
          return col < pos.col + pos.width && col + width > pos.col &&
            row < pos.row + pos.height && row + height > pos.row;
        })) throw new Error("Tile overlaps another tile.");
        const source = byId("tiles").value;
        byId("tiles").value = patchObject(source, visual.ranges[index], { col, row });
        refreshVisual(index);
      }

      function chooseGridTile(index) {
        if (index === selectedTile) return true;
        if (index !== selectedTile && tileFormDirty && !window.confirm("Discard unapplied tile changes?")) return false;
        for (const option of Array.from(byId("tile-list").options))
          if (option.dataset.draft === "true") option.remove();
        byId("tile-list").value = String(index);
        draftCell = null;
        selectTile();
        renderGrid();
        return true;
      }

      function chooseGridCell(col, row) {
        if (!visual) return;
        const existing = visual.tiles.findIndex((tile, index) => {
          const pos = gridPosition(tile, index);
          return (tile.type ?? 0) === 0 && pos.col === col && pos.row === row;
        });
        if (draftCell && draftCell.col === col && draftCell.row === row) return;
        if (tileFormDirty && !window.confirm("Discard unapplied tile changes?")) return;
        if (existing < 0 && visual.tiles.length >= 35) {
          message("The grid already contains 35 tile entries. Edit an empty tile instead.");
          return;
        }
        draftCell = { type: 0, col, row, index: existing < 0 ? visual.tiles.length : existing };
        const list = byId("tile-list");
        for (const option of Array.from(list.options))
          if (option.dataset.draft === "true" || option.value === String(draftCell.index)) option.remove();
        const option = document.createElement("option");
        option.value = String(draftCell.index);
        option.textContent = `New tile (${col}, ${row})`;
        option.dataset.draft = "true";
        list.append(option);
        list.value = option.value;
        selectTile();
        renderGrid();
      }

      function renderGrid() {
        const grid = byId("tile-grid");
        grid.replaceChildren();
        if (!visual) return;
        for (let cell = 0; cell < 35; cell++) {
          const col = cell % 7, row = Math.floor(cell / 7);
          const button = document.createElement("button");
          button.type = "button";
          button.className = "grid-cell";
          button.style.gridColumn = String(col + 1);
          button.style.gridRow = String(row + 1);
          button.setAttribute("aria-label", `Empty column ${col + 1}, row ${row + 1}`);
          const occupied = visual.tiles.some((tile, index) => {
            if ((tile.type ?? 0) === 0) return false;
            const pos = gridPosition(tile, index);
            return col >= pos.col && col < pos.col + pos.width && row >= pos.row && row < pos.row + pos.height;
          });
          if (occupied) {
            button.tabIndex = -1;
            button.setAttribute("aria-hidden", "true");
          }
          const selected = draftCell && draftCell.col === col && draftCell.row === row ||
            visual.tiles[selectedTile] && (visual.tiles[selectedTile].type ?? 0) === 0 &&
            gridPosition(visual.tiles[selectedTile], selectedTile).col === col &&
            gridPosition(visual.tiles[selectedTile], selectedTile).row === row;
          button.setAttribute("aria-pressed", String(!!selected));
          button.addEventListener("click", () => chooseGridCell(col, row));
          button.addEventListener("dragover", event => event.preventDefault());
          button.addEventListener("drop", event => {
            event.preventDefault();
            const value = event.dataTransfer.getData("application/x-hati-tile");
            if (!/^\d+$/.test(value)) return;
            const index = Number(value);
            if (!Number.isInteger(index) || index < 0 || index >= visual.tiles.length) return;
            if (tileFormDirty && !window.confirm("Discard unapplied tile changes?")) return;
            try { moveTile(index, col, row); message("Tile moved; save the folder to persist it."); }
            catch (error) { message(error.message); }
          });
          grid.append(button);
        }
        visual.tiles.forEach((tile, index) => {
          if ((tile.type ?? 0) === 0) return;
          const pos = gridPosition(tile, index);
          if (pos.col < 0 || pos.row < 0 || pos.width < 1 || pos.height < 1 ||
              pos.col + pos.width > 7 || pos.row + pos.height > 5) return;
          const button = document.createElement("button");
          button.type = "button";
          button.className = "grid-tile";
          button.style.gridColumn = `${pos.col + 1} / span ${pos.width}`;
          button.style.gridRow = `${pos.row + 1} / span ${pos.height}`;
          paintTileColor(button, tileColor(tile));
          const icon = tileIcon(tile);
          if (icon) {
            const symbol = document.createElement("span");
            symbol.className = "grid-icon";
            symbol.textContent = icon.symbol;
            symbol.setAttribute("aria-hidden", "true");
            button.append(symbol);
          }
          const label = document.createElement("span");
          label.className = "grid-title";
          label.textContent = tile.title || tile.text_value || `Type ${tile.type}`;
          button.append(label);
          if (icon && icon.approximate) {
            const name = document.createElement("span");
            name.className = "grid-icon-name";
            name.textContent = icon.name;
            button.append(name);
          }
          if (icon) button.setAttribute("aria-label", `${label.textContent}, icon ${icon.name}`);
          button.setAttribute("aria-pressed", String(index === selectedTile));
          button.draggable = true;
          button.addEventListener("click", () => chooseGridTile(index));
          button.addEventListener("dragstart", event => {
            event.dataTransfer.setData("application/x-hati-tile", String(index));
            event.dataTransfer.effectAllowed = "move";
          });
          grid.append(button);
        });
      }

      function readTileFields() {
        const integer = (id, min, max) => {
          const value = byId(id).value;
          if (!/^\d+$/.test(value) || Number(value) < min || Number(value) > max)
            throw new Error(`Invalid ${byId(id).parentElement.textContent.trim()}.`);
          return Number(value);
        };
        const selectedColor = parseInt(byId("tile-color").value.slice(1), 16);
        const preservedColor = initialFields && initialFields.bg_color > 0xffffff &&
          (initialFields.bg_color & 0xffffff) === selectedColor ? initialFields.bg_color : selectedColor;
        const typeText = byId("tile-type").value;
        if (!/^-?\d+$/.test(typeText) || !Number.isSafeInteger(Number(typeText)))
          throw new Error("Invalid tile type.");
        const fields = {
          type: Number(typeText),
          col: integer("tile-col", 0, 6), row: integer("tile-row", 0, 4),
          span_w: integer("tile-width", 1, 7), span_h: integer("tile-height", 1, 5),
          title: byId("tile-title").value,
          icon_name: byId("tile-icon").value,
          bg_color: byId("tile-color-default").checked ? 0 : preservedColor
        };
        if (!Number.isInteger(fields.bg_color) || fields.bg_color < 0 || fields.bg_color > 0x1ffffff ||
            (!byId("tile-color-default").checked && fields.bg_color === 0))
          throw new Error("Choose a non-black background color or use the default.");
        if (fields.col + fields.span_w > 7 || fields.row + fields.span_h > 5)
          throw new Error("Tile extends beyond the 7 × 5 grid.");
        if (fields.type === 22) {
          fields.gallery_source = Number(byId("tile-gallery-source").value);
          fields.gallery_path = byId("tile-gallery-path").value;
          fields.gallery_media_folder = byId("tile-gallery-media").value;
          const interval = byId("tile-gallery-interval").value;
          const sourceChanged = initialFields.type !== 22 || fields.gallery_source !== initialFields.gallery_source;
          if (!Number.isSafeInteger(fields.gallery_source) ||
              (![0, 1, 2].includes(fields.gallery_source) && sourceChanged))
            throw new Error("Choose a gallery source.");
          if (initialFields.type !== 22 || interval !== String(initialFields.gallery_interval)) {
            if (!/^\d+$/.test(interval) || Number(interval) < 1 || Number(interval) > 86400)
              throw new Error("Gallery interval must be between 1 and 86400 seconds.");
          }
          fields.gallery_interval = Number(interval);
          const path = fields.gallery_path.replace(/^[\/\\]+|[\/\\]+$/g, "");
          if ((sourceChanged && fields.gallery_source === 0) || fields.gallery_path !== initialFields.gallery_path) {
            if (new TextEncoder().encode(path).length > 1024 || /[\\:\p{Cc}]/u.test(path) ||
                path.split("/").some(part => part === "." || part.includes("..") || (!part && path)))
              throw new Error("Enter a valid SD folder relative to the SD root.");
          }
          const media = fields.gallery_media_folder;
          if ((sourceChanged && fields.gallery_source === 2) ||
              (media !== initialFields.gallery_media_folder && (fields.gallery_source === 2 || media !== ""))) {
            if (!media.startsWith("media-source://") || new TextEncoder().encode(media).length > 1024 || /\p{Cc}/u.test(media))
              throw new Error("Enter a valid Home Assistant media-source:// folder ID.");
          }
        }
        if (Object.hasOwn(entityKeys, fields.type) && (fields.type !== 22 || fields.gallery_source === 1)) {
          const enteredEntity = byId("tile-entity").value;
          const unchangedExtra = [12, 15, 18, 21, 22].includes(fields.type) && initialFields &&
            fields.type === initialFields.type && enteredEntity === String(initialFields.entity_id) &&
            (fields.type !== 22 || fields.gallery_source === initialFields.gallery_source);
          fields.entity_id = unchangedExtra ? initialFields.entity_id : enteredEntity.trim();
          if (!unchangedExtra && (fields.entity_id.length > 255 ||
              !(fields.type === 14 ? /^[!-~]+$/ : /^[a-z0-9_]+\.[a-z0-9_]+$/).test(fields.entity_id)))
            throw new Error(fields.type === 14 ? "Enter a valid energy statistic ID." : "Enter a valid Home Assistant entity ID.");
          if (fields.type === 5 && !/^(switch|light|input_boolean)\./.test(fields.entity_id))
            throw new Error("Switch tiles require a switch, light or boolean helper entity.");
          if (fields.type === 2 && !/^(scene|script)\./.test(fields.entity_id))
            throw new Error("Scene tiles require a scene or script entity.");
          if (fields.type === 17 && !/^climate\./.test(fields.entity_id))
            throw new Error("Climate tiles require a climate entity.");
          const domain = { 12: "weather", 15: "media_player", 18: "camera", 21: "light" }[fields.type];
          if (!unchangedExtra && domain && !fields.entity_id.startsWith(`${domain}.`))
            throw new Error(`This tile requires a ${domain} entity.`);
        } else if (fields.type === 22 && byId("tile-entity").value !== String(initialFields.entity_id)) {
          fields.entity_id = byId("tile-entity").value.trim();
          if (fields.entity_id && (fields.entity_id.length > 255 || !/^[a-z0-9_]+\.[a-z0-9_]+$/.test(fields.entity_id)))
            throw new Error("Enter a valid Home Assistant entity ID.");
        }
        if (fields.type === 21) {
          fields.wled_preset_entity = byId("tile-wled-preset").value.trim();
          fields.wled_restart_entity = byId("tile-wled-restart").value.trim();
          if (fields.wled_preset_entity && (fields.wled_preset_entity.length > 255 ||
              !/^select\.[a-z0-9_]+$/.test(fields.wled_preset_entity)))
            throw new Error("WLED presets require a select entity.");
          if (fields.wled_restart_entity && (fields.wled_restart_entity.length > 255 ||
              !/^button\.[a-z0-9_]+$/.test(fields.wled_restart_entity)))
            throw new Error("WLED restart requires a button entity.");
        }
        if (fields.type === 1) {
          fields.sensor_unit = byId("tile-sensor-unit").value;
          const decimals = byId("tile-sensor-decimals").value;
          if (!/^-?\d+$/.test(decimals) || Number(decimals) < -1 || Number(decimals) > 6)
            throw new Error("Decimal places must be between -1 and 6.");
          fields.sensor_decimals = Number(decimals);
          fields.sensor_display_mode = Number(byId("tile-sensor-mode").value);
          const min = byId("tile-sensor-min").value, max = byId("tile-sensor-max").value;
          if (!min.trim() || !max.trim() || !Number.isFinite(Number(min)) || !Number.isFinite(Number(max)) || Number(max) <= Number(min))
            throw new Error("Gauge maximum must be greater than its minimum.");
          fields.sensor_gauge_min = Number(min);
          fields.sensor_gauge_max = Number(max);
        }
        if (fields.type === 4) fields.navigate_target = integer("tile-target", 0, 9);
        if (fields.type === 10) {
          fields.text_value = byId("tile-text").value;
          fields.text_value_font = Number(byId("tile-text-font").value);
        }
        if (fields.type === 9) {
          fields.clock_show_time = byId("tile-time").checked;
          fields.clock_show_date = byId("tile-date").checked;
          fields.clock_show_weekday = byId("tile-weekday").checked;
          fields.clock_shadow = byId("tile-shadow").checked;
          fields.clock_show_battery = byId("tile-battery").checked;
          fields.clock_time_format = Number(byId("tile-time-format").value);
          fields.clock_date_format = Number(byId("tile-date-format").value);
          fields.clock_time_alignment = Number(byId("tile-time-align").value);
          fields.clock_date_alignment = Number(byId("tile-date-align").value);
          fields.key_code = Number(byId("tile-time-font").value);
          fields.key_modifier = Number(byId("tile-date-font").value);
          if (!fields.clock_show_time && !fields.clock_show_date)
            throw new Error("A clock must show time, date, or both.");
        }
        return fields;
      }

      function applyTile() {
        if (!visual || !initialFields) throw new Error("Refresh the visual editor first.");
        const fields = readTileFields();
        if (fields.type !== 0 && visual.tiles.some((tile, index) => {
          if (index === selectedTile || (tile.type ?? 0) === 0) return false;
          const col = number(tile.col, index % 7), row = number(tile.row, Math.floor(index / 7));
          const width = number(tile.span_w, 1), height = number(tile.span_h, 1);
          return fields.col < col + width && fields.col + fields.span_w > col &&
            fields.row < row + height && fields.row + fields.span_h > row;
        })) throw new Error("Tile overlaps another tile.");
        const tile = draftCell && selectedTile === draftCell.index ? draftCell : visual.tiles[selectedTile];
        const changes = tileChanges(tile, initialFields, fields);
        if (draftCell && selectedTile === draftCell.index) {
          if (fields.type === 0) { selectTile(); return; }
          const source = byId("tiles").value;
          const value = JSON.stringify({ type: fields.type, col: fields.col, row: fields.row, ...changes });
          const range = visual.ranges[selectedTile];
          byId("tiles").value = range ? source.slice(0, range.start) + value + source.slice(range.end)
            : source.slice(0, visual.arrayEnd) + (visual.tiles.length ? "," : "") + value + source.slice(visual.arrayEnd);
        } else {
          byId("tiles").value = patchObject(byId("tiles").value, visual.ranges[selectedTile], changes);
        }
        refreshVisual(selectedTile);
      }

      function addTile() {
        if (!visual) throw new Error("Refresh the visual editor first.");
        if (visual.tiles.length >= 35) throw new Error("The grid already contains 35 tile entries. Edit an empty tile instead.");
        const occupied = Array.from({ length: 35 }, () => false);
        visual.tiles.forEach((tile, index) => {
          if ((tile.type ?? 0) === 0) return;
          const col = number(tile.col, index % 7), row = number(tile.row, Math.floor(index / 7));
          const width = number(tile.span_w, 1), height = number(tile.span_h, 1);
          for (let y = row; y < Math.min(row + height, 5); y++)
            for (let x = col; x < Math.min(col + width, 7); x++)
              if (x >= 0 && y >= 0) occupied[y * 7 + x] = true;
        });
        const cell = occupied.indexOf(false);
        if (cell < 0) throw new Error("There is no free cell in the grid.");
        const source = byId("tiles").value;
        const addition = `${visual.tiles.length ? "," : ""}${JSON.stringify({ type: 10, col: cell % 7, row: Math.floor(cell / 7) })}`;
        byId("tiles").value = source.slice(0, visual.arrayEnd) + addition + source.slice(visual.arrayEnd);
        refreshVisual(visual.tiles.length);
      }

      async function loadHomeAssistantSettings() {
        const settings = await api("/admin/settings");
        const configured = Boolean(settings.home_assistant_token_configured);
        byId("ha-url").value = settings.home_assistant_url || "";
        loadedHaUrl = byId("ha-url").value;
        byId("ha-token").required = !configured;
        byId("ha-status").textContent = configured
          ? "A Home Assistant token is saved. Its value is hidden."
          : "Home Assistant is not configured.";
        updateSaveButtons();
      }

      async function connect() {
        await loadFolders();
        await loadTiles();
        await loadHomeAssistantSettings();
        byId("login").hidden = true;
        byId("editor").hidden = false;
        byId("token").value = "";
        message("Connected.");
      }

      byId("login-form").addEventListener("submit", async event => {
        event.preventDefault();
        token = byId("token").value;
        try { await connect(); }
        catch (error) { token = ""; message(error.message); }
      });

      const tabs = ["tiles", "folders", "home-assistant"];
      for (const [index, tab] of tabs.entries()) {
        byId(`tab-${tab}`).addEventListener("click", () => showTab(tab));
        byId(`tab-${tab}`).addEventListener("keydown", event => {
          if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
          event.preventDefault();
          const next = event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1
            : (index + (event.key === "ArrowRight" ? 1 : -1) + tabs.length) % tabs.length;
          showTab(tabs[next]);
          byId(`tab-${tabs[next]}`).focus();
        });
      }

      byId("folder").addEventListener("change", async () => {
        try {
          if (await loadTiles()) message("Folder loaded.");
          else if (loadedFolder !== null) byId("folder").value = loadedFolder;
        } catch (error) {
          if (loadedFolder !== null) byId("folder").value = loadedFolder;
          message(error.message);
        }
      });

      byId("load-tiles").addEventListener("click", async () => {
        try { if (await loadTiles()) message("Folder loaded."); }
        catch (error) { message(error.message); }
      });

      byId("tile-list").addEventListener("change", () => {
        if (tileFormDirty && !window.confirm("Discard unapplied tile changes?")) {
          byId("tile-list").value = String(selectedTile);
          return;
        }
        if (visual && Number(byId("tile-list").value) < visual.tiles.length) {
          draftCell = null;
          for (const option of Array.from(byId("tile-list").options))
            if (option.dataset.draft === "true") option.remove();
        }
        selectTile();
        renderGrid();
      });

      byId("tile-editor").addEventListener("input", updateTileFormDirty);
      byId("tile-editor").addEventListener("change", updateTileFormDirty);
      byId("tile-color-default").addEventListener("change", () => {
        if (byId("tile-color-default").checked)
          byId("tile-color").value = colorHex(defaultTileColor(Number(byId("tile-type").value)));
        previewTileColor();
        updateTileFormDirty();
      });
      function colorInputChanged() {
        byId("tile-color-default").checked = false;
        previewTileColor();
        updateTileFormDirty();
      }
      byId("tile-color").addEventListener("input", colorInputChanged);
      byId("tile-color").addEventListener("change", colorInputChanged);
      byId("tile-type").addEventListener("change", () => {
        showTileFields();
        if (byId("tile-color-default").checked) {
          byId("tile-color").value = colorHex(defaultTileColor(Number(byId("tile-type").value)));
          previewTileColor();
        }
      });
      byId("tile-gallery-source").addEventListener("change", showTileFields);
      byId("gallery-browse-sd").addEventListener("click", () => void openGalleryBrowser("sd"));
      byId("gallery-browse-media").addEventListener("click", () => void openGalleryBrowser("media"));
      byId("gallery-browser-sources").addEventListener("click", () => void galleryBack(true));
      byId("gallery-browser-back").addEventListener("click", () => void galleryBack());
      byId("gallery-browser-use").addEventListener("click", () => void useGalleryFolder());
      byId("gallery-browser-close").addEventListener("click", closeGalleryBrowser);
      byId("apply-tile").addEventListener("click", () => {
        try { applyTile(); message("Tile applied to JSON; save the folder to persist it."); }
        catch (error) { message(error.message); }
      });
      byId("add-tile").addEventListener("click", () => {
        if (tileFormDirty && !window.confirm("Discard unapplied tile changes?")) return;
        try { addTile(); message("Tile added to JSON; save the folder to persist it."); }
        catch (error) { message(error.message); }
      });
      byId("tiles").addEventListener("input", () => {
        visual = null;
        initialFields = null;
        renderGrid();
        byId("tile-editor").hidden = true;
        byId("tile-hint").textContent = "JSON changed; refresh the visual editor before editing tiles.";
        updateSaveButtons();
      });
      byId("refresh-tiles").addEventListener("click", () => {
        if (tileFormDirty && !window.confirm("Discard unapplied tile changes?")) return;
        try { refreshVisual(); message("Visual editor refreshed."); }
        catch (error) { visual = null; byId("tile-editor").hidden = true; message(error.message); }
      });

      byId("folder-list").addEventListener("change", () => {
        if (folderFormDirty && !window.confirm("Discard unapplied folder changes?")) {
          byId("folder-list").value = String(selectedFolder);
          return;
        }
        selectFolder();
      });
      byId("folder-editor").addEventListener("input", updateFolderFormDirty);
      byId("folder-editor").addEventListener("change", updateFolderFormDirty);
      byId("apply-folder").addEventListener("click", () => {
        try { applyFolder(); message("Folder applied to JSON; save folders to persist it."); }
        catch (error) { message(error.message); }
      });
      byId("add-folder").addEventListener("click", () => {
        if (folderFormDirty && !window.confirm("Discard unapplied folder changes?")) return;
        try { addFolder(); message("Folder added to JSON; save folders to persist it."); }
        catch (error) { message(error.message); }
      });
      byId("folders").addEventListener("input", () => {
        folderVisual = null;
        initialFolderFields = null;
        byId("folder-editor").hidden = true;
        byId("folder-hint").textContent = "JSON changed; refresh the visual editor before editing folders.";
        updateSaveButtons();
      });
      byId("refresh-folders").addEventListener("click", () => {
        if (folderFormDirty && !window.confirm("Discard unapplied folder changes?")) return;
        try { refreshFolders(); message("Folder editor refreshed."); }
        catch (error) { folderVisual = null; byId("folder-editor").hidden = true; message(error.message); }
      });

      byId("save-folders").addEventListener("click", async () => {
        if (byId("save-folders").disabled) return;
        try {
          if (folderFormDirty) applyFolder();
          const body = byId("folders").value;
          folderBusy = true;
          byId("panel-folders").inert = true;
          updateSaveButtons();
          await api("/admin/folders", { method: "PUT", body });
          loadedFolders = body;
          message("Folders saved.");
        } catch (error) { message(error.message); }
        finally {
          folderBusy = false;
          byId("panel-folders").inert = false;
          updateSaveButtons();
        }
      });

      byId("save-tiles").addEventListener("click", async () => {
        if (byId("save-tiles").disabled) return;
        try {
          const id = byId("folder").value;
          if (id !== loadedFolder) throw new Error("Load the selected folder before saving.");
          if (tileFormDirty) applyTile();
          const body = compactTiles(byId("tiles").value);
          const selected = visual ? visual.tiles.slice(0, selectedTile).filter(tile => (tile.type ?? 0) !== 0).length : 0;
          tileBusy = true;
          byId("panel-tiles").inert = true;
          updateSaveButtons();
          await api(`/admin/tiles?folder=${encodeURIComponent(id)}`, { method: "PUT", body });
          loadedTiles = body;
          byId("tiles").value = body;
          refreshVisual(selected);
          message("Tiles saved.");
        } catch (error) { message(error.message); }
        finally {
          tileBusy = false;
          byId("panel-tiles").inert = false;
          updateSaveButtons();
        }
      });

      byId("ha-settings-form").addEventListener("input", updateSaveButtons);
      byId("ha-settings-form").addEventListener("submit", async event => {
        event.preventDefault();
        if (byId("save-ha").disabled) return;
        try {
          if (byId("ha-url").value.trim().startsWith("http://") &&
              !window.confirm("HTTP sends the Home Assistant token and commands unencrypted. Continue only on a trusted network.")) return;
          haBusy = true;
          byId("panel-home-assistant").inert = true;
          updateSaveButtons();
          await api("/admin/settings", {
            method: "PUT",
            body: JSON.stringify({
              home_assistant_url: byId("ha-url").value,
              home_assistant_token: byId("ha-token").value
            })
          });
          byId("ha-token").value = "";
          await loadHomeAssistantSettings();
          message("Home Assistant settings saved.");
        } catch (error) { message(error.message); }
        finally {
          haBusy = false;
          byId("panel-home-assistant").inert = false;
          updateSaveButtons();
        }
      });

      byId("clear-ha").addEventListener("click", async () => {
        if (!window.confirm("Clear the saved Home Assistant URL and token?")) return;
        try {
          await api("/admin/settings", { method: "PUT", body: JSON.stringify({ clear: true }) });
          byId("ha-token").value = "";
          await loadHomeAssistantSettings();
          message("Home Assistant settings cleared.");
        } catch (error) { message(error.message); }
      });

      for (let id = 0; id < 10; id++) {
        for (const selectId of ["folder", "tile-target"]) {
          const option = document.createElement("option");
          option.value = String(id);
          option.textContent = `Folder ${id}`;
          byId(selectId).append(option);
        }
      }

      fetch("/admin/status", { cache: "no-store" })
        .then(response => {
          if (!response.ok) throw new Error(`Device status failed (${response.status})`);
          return response.json();
        })
        .then(async status => {
          if (typeof status.pin_required !== "boolean") throw new Error("Invalid device status");
          byId("status").textContent = `Device online · ${status.version} · certificate SHA-256: ${status.certificate_sha256}`;
          if (status.pin_required) byId("login").hidden = false;
          else {
            byId("status").textContent += " · admin PIN disabled";
            await connect();
          }
        })
        .catch(error => { byId("status").textContent = `Admin unavailable: ${error.message}`; });
    })();
