globalThis.hatiAdminJson = (() => {
  function skipSpace(source, pos) {
    while (/\s/.test(source[pos] || "") && pos < source.length) pos++;
    return pos;
  }
  function valueEnd(source, start) {
    const first = source[start];
    if (first === '"') {
      let pos = start + 1;
      while (pos < source.length) {
        if (source[pos] === "\\") pos += 2;
        else if (source[pos++] === '"') return pos;
      }
    } else if (first === "{" || first === "[") {
      const stack = [first];
      for (let pos = start + 1; pos < source.length; pos++) {
        if (source[pos] === '"') pos = valueEnd(source, pos) - 1;
        else if (source[pos] === "{" || source[pos] === "[") stack.push(source[pos]);
        else if (source[pos] === "}" || source[pos] === "]") {
          stack.pop();
          if (!stack.length) return pos + 1;
        }
      }
    } else {
      let pos = start;
      while (pos < source.length && !/[\s,\]}]/.test(source[pos])) pos++;
      return pos;
    }
    throw new Error("Invalid JSON.");
  }
  function objectMembers(source, start) {
    const members = [];
    let pos = skipSpace(source, start + 1), leadingComma = null;
    while (source[pos] !== "}") {
      const memberStart = pos, keyEnd = valueEnd(source, pos);
      const key = JSON.parse(source.slice(pos, keyEnd));
      pos = skipSpace(source, keyEnd);
      if (source[pos++] !== ":") throw new Error("Invalid JSON object.");
      const valueStart = skipSpace(source, pos), end = valueEnd(source, valueStart);
      const commaStart = source[skipSpace(source, end)] === "," ? skipSpace(source, end) : null;
      members.push({ key, start: valueStart, end, memberStart, leadingComma, commaStart });
      pos = skipSpace(source, end);
      if (source[pos] === ",") {
        leadingComma = pos;
        pos = skipSpace(source, pos + 1);
      } else leadingComma = null;
    }
    return members;
  }
  function patchObject(source, range, changes) {
    let end = range.end;
    for (const [key, value] of Object.entries(changes)) {
      if (value !== undefined) continue;
      let member = objectMembers(source, range.start).filter(item => item.key === key).pop();
      while (member) {
        const start = member.commaStart !== null ? member.memberStart
          : member.leadingComma !== null ? member.leadingComma : member.memberStart;
        const memberEnd = member.commaStart !== null ? member.commaStart + 1 : member.end;
        source = source.slice(0, start) + source.slice(memberEnd);
        end -= memberEnd - start;
        member = objectMembers(source, range.start).filter(item => item.key === key).pop();
      }
    }
    const members = objectMembers(source, range.start), edits = [], additions = [];
    for (const [key, value] of Object.entries(changes)) {
      if (value === undefined) continue;
      const member = members.filter(item => item.key === key).pop();
      if (member) edits.push({ start: member.start, end: member.end, text: JSON.stringify(value) });
      else additions.push(`${JSON.stringify(key)}:${JSON.stringify(value)}`);
    }
    if (additions.length)
      edits.push({ start: end - 1, end: end - 1, text: `${members.length ? "," : ""}${additions.join(",")}` });
    edits.sort((a, b) => b.start - a.start);
    for (const edit of edits) source = source.slice(0, edit.start) + edit.text + source.slice(edit.end);
    return source;
  }
  return { skipSpace, valueEnd, objectMembers, patchObject };
})();

function hatiScreenshot(byId, getToken, message, logout) {
  let url = null;
  const button = byId("capture-screenshot"), preview = byId("screenshot-preview");
  button.addEventListener("click", async () => {
    button.disabled = true;
    try {
      const response = await fetch("/admin/screenshot", {
        headers: { Authorization: `Bearer ${getToken()}` }, cache: "no-store"
      });
      if (response.status === 401) logout();
      if (!response.ok) throw new Error(`Screenshot request failed (${response.status})`);
      if (response.status !== 200 || !response.headers.get("Content-Type")?.toLowerCase().startsWith("image/png"))
        throw new Error("Screenshot requires updated firmware.");
      const image = await response.blob();
      const next = URL.createObjectURL(image);
      if (url) URL.revokeObjectURL(url);
      url = next;
      preview.src = url;
      preview.hidden = false;
      message("Screenshot captured.");
    } catch (error) { message(error.message); }
    finally { button.disabled = false; }
  });
}

async function hatiReadEntityResponse(response, onEntries) {
  const reader = response.body.getReader(), decoder = new TextDecoder("utf-8", { fatal: true });
  let mode = "start", text = "", entry = "", depth = 0, quoted = false, escaped = false;
  const feed = input => {
    const entries = [];
    for (const char of input) {
      if (mode === "object") {
        text += char;
        if (text.length > 60000) throw new Error("Discovery response is too large");
      } else if (mode === "pair") {
        entry += char;
        if (entry.length > 8192) throw new Error("Discovery entry is too large");
        if (quoted) {
          if (escaped) escaped = false;
          else if (char === "\\") escaped = true;
          else if (char === '"') quoted = false;
        } else if (char === '"') quoted = true;
        else if (char === "[") depth++;
        else if (char === "]" && --depth === 0) {
          entries.push(JSON.parse(entry));
          entry = "";
          mode = "separator";
        }
      } else if (char === " " || char === "\t" || char === "\r" || char === "\n") {
        continue;
      } else if (mode === "start") {
        if (char === "[") mode = "first";
        else { mode = "object"; text = char; }
      } else if ((mode === "first" || mode === "item") && char === "[") {
        mode = "pair"; entry = "["; depth = 1; quoted = false; escaped = false;
      } else if (mode === "first" && char === "]") mode = "done";
      else if (mode === "separator" && char === ",") mode = "item";
      else if (mode === "separator" && char === "]") mode = "done";
      else throw new Error("Invalid entity discovery stream");
    }
    if (entries.length) onEntries(entries);
  };
  try {
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      feed(decoder.decode(value, { stream: true }));
    }
    feed(decoder.decode());
    if (mode === "object") return JSON.parse(text);
    if (mode !== "done") throw new Error("Incomplete entity discovery stream");
    return { streamed: true, pending: false, stale: response.headers?.get("X-HATi-Discovery-Cache") === "stale" };
  } catch (error) {
    try { await reader.cancel(); }
    catch (cancelError) { throw new Error(`${error.message}; stream cancellation failed: ${cancelError.message}`); }
    throw error;
  } finally {
    reader.releaseLock();
  }
}

function hatiEntityPickers(byId, request, changed, message) {
  const pickers = [["cameras", "18"], ["switches", "5"], ["climates", "17"],
    ["sensors", "1"], ["energy", "14"], ["media_players", "15"], ["wled", "21"],
    ["scene", "2"], ["weather", "12"], ["cover", "19"], ["gallery-entity", "22"]]
    .map(([source, type]) => [hatiEntityPicker(byId, request, changed, message, source), type]);
  return type => { for (const [show, pickerType] of pickers) show(type === pickerType && (type !== "22" || byId("tile-gallery-source").value === "1")); };
}

function hatiEntityPicker(byId, request, changed, message, source) {
  const extra = {
    scene: { id: "scene", type: "2", label: "scenes and scripts", choice: "a scene or script", valid: /^(scene|script)\.[a-z0-9_]+$/ },
    weather: { id: "weather", type: "12", label: "weather entities", choice: "a weather entity", valid: /^weather\.[a-z0-9_]+$/ },
    cover: { id: "cover", type: "19", label: "covers", choice: "a cover", valid: /^cover\.[a-z0-9_]+$/ },
    "gallery-entity": { id: "gallery-entity", type: "22", label: "images and cameras", choice: "an image or camera", valid: /^(image|camera)\.[a-z0-9_]+$/ }
  };
  const config = extra[source]
    ? { key: "entities", error: "entity", limit: 512, ...extra[source] }
    : source === "cameras"
    ? { id: "camera", type: "18", key: "cameras", label: "cameras", choice: "a camera", error: "camera", limit: 128, valid: /^camera\.[a-z0-9_]+$/ }
    : source === "climates"
      ? { id: "climate", type: "17", key: "entities", label: "climate entities", choice: "a climate entity", error: "climate entity", limit: 512, valid: /^climate\.[a-z0-9_]+$/ }
      : source === "energy"
        ? { id: "energy", type: "14", key: "entities", label: "energy sources", choice: "an energy source", error: "energy source", limit: 71, valid: /^[!-~]{1,255}$/ }
        : source === "sensors"
        ? { id: "sensor", type: "1", key: "entities", label: "sensors", choice: "a sensor", error: "sensor entity", limit: 1024, valid: /^(sensor|binary_sensor)\.[a-z0-9_]+$/ }
        : source === "media_players"
          ? { id: "media-player", type: "15", key: "entities", label: "media players", choice: "a media player", error: "media player entity", limit: 512, valid: /^media_player\.[a-z0-9_]+$/ }
          : source === "wled"
            ? { id: "wled", type: "21", key: "entities", label: "lights", choice: "a light", error: "light entity", limit: 512, valid: /^(switch|light|input_boolean)\.[a-z0-9_]+$/ }
        : { id: "switch", type: "5", key: "entities", label: "switches, lights and boolean helpers", choice: "a switch, light or boolean helper", error: "switch entity", limit: 512, valid: /^(switch|light|input_boolean)\.[a-z0-9_]+$/ };
  const field = byId(`tile-${config.id}`), status = byId(`${config.id}-status`);
  const refresh = byId(`refresh-${source}`);
  let choices = null, names = new Map(), loading = false, attempted = false;

  function options() {
    const select = field, selected = byId("tile-entity").value;
    select.replaceChildren();
    const ids = [...new Set([...(choices || []), ...(selected ? [selected] : [])])];
    const label = id => names.get(id) || id;
    const counts = new Map();
    for (const id of ids) counts.set(label(id), (counts.get(label(id)) || 0) + 1);
    for (const id of ["", ...ids]) {
      const option = document.createElement("option");
      option.value = id;
      option.textContent = id ? `${label(id)}${counts.get(label(id)) > 1 ? ` (${id})` : ""}` : `Select ${config.choice}`;
      option.title = id;
      select.append(option);
    }
    select.value = selected;
  }

  async function resolveEnergyNames() {
    const unresolved = new Set((choices || []).filter(id =>
      /^(sensor|binary_sensor)\.[a-z0-9_]+$/.test(id) && (!names.has(id) || names.get(id) === id)));
    if (!unresolved.size) return;
    let token = null;
    try {
      const start = await request({ source: "sensors", action: "start", cache: true, refresh: false });
      if (!Number.isSafeInteger(start.token) || start.token <= 0) throw new Error("Invalid sensor discovery session");
      token = start.token;
      const receive = pairs => {
        for (const pair of pairs) {
          if (!Array.isArray(pair) || pair.length !== 2 || typeof pair[0] !== "string" ||
              !/^(sensor|binary_sensor)\.[a-z0-9_]+$/.test(pair[0]) ||
              typeof pair[1] !== "string" || pair[1].length > 255)
            throw new Error("Invalid sensor entity list");
          if (unresolved.has(pair[0]) && pair[1].trim()) {
            names.set(pair[0], pair[1].trim());
            unresolved.delete(pair[0]);
          }
        }
        if (byId("tile-type").value === config.type) options();
      };
      const deadline = Date.now() + 60000;
      while (Date.now() < deadline) {
        const result = await request({ source: "sensors", action: "status", token, stream: true, offset: 0 }, receive);
        if (result.streamed === true) { token = null; return result.stale === true; }
        if (Array.isArray(result)) { receive(result); token = null; return; }
        if (!result.pending) throw new Error("Invalid sensor discovery response");
        await new Promise(resolve => setTimeout(resolve, result.phase === "cache-validating" ? 10 : 500));
      }
      throw new Error("Sensor discovery timed out");
    } finally {
      if (token) await request({ source: "sensors", action: "close", token });
    }
  }

  async function load(forceRefresh = false) {
    if (loading) return;
    loading = attempted = true;
    refresh.disabled = true;
    status.textContent = `Loading Home Assistant ${config.label}...`;
    let session = null, partial = false;
    try {
      const discoverySource = extra[source] ? "entities" : source === "wled" ? "switches" : source;
      const start = await request({ source: discoverySource, action: "start",
        ...(discoverySource !== "energy" ? { cache: !forceRefresh, refresh: forceRefresh } : {}) });
      if (!Number.isSafeInteger(start.token) || start.token <= 0) throw new Error(`Invalid ${config.error} discovery session`);
      session = start.token;
      const collected = [], collectedNames = [];
      let offset = 0, haveNames = false;
      const updateChoices = () => {
        choices = extra[source] ? collected.filter(id => config.valid.test(id))
          : source === "wled" ? collected.filter(id => id.startsWith("light.")) : [...collected];
        names = new Map(haveNames ? collected.map((id, index) => [id, collectedNames[index].trim() || id]) : []);
        if (byId("tile-type").value === config.type) options();
      };
      const receive = pairs => {
        for (const pair of pairs) {
          if (!Array.isArray(pair) || pair.length !== 2 || typeof pair[0] !== "string" ||
              pair[0].length > 255 || !(extra[source] ? /^(scene|script|weather|cover|image|camera)\.[a-z0-9_]+$/ : config.valid).test(pair[0]) ||
              typeof pair[1] !== "string" || pair[1].length > 255 || collected.length >= 4 * 1024 * 1024)
            throw new Error(`Invalid ${config.error} list`);
          collected.push(pair[0]);
          collectedNames.push(pair[1]);
          haveNames = true;
        }
        partial = true;
        updateChoices();
        status.textContent = `Loading ${config.label}: ${choices.length} received (incomplete).`;
      };
      const deadline = Date.now() + 60000;
      for (let waited = 0; waited < 60000 && Date.now() < deadline;) {
        let result = await request({ source: discoverySource, action: "status", token: session,
          ...(discoverySource !== "energy" ? { stream: true } : {}),
          ...(discoverySource === "sensors" ? { offset } : {}) },
          discoverySource !== "energy" ? receive : undefined);
        if (result.streamed === true) {
          session = null;
          updateChoices();
          const label = choices.length ? `${choices.length} ${config.label} available.` : `No ${config.label} found.`;
          status.textContent = result.stale ? `${label} Cached results may be stale; refresh to update.` : label;
          return;
        }
        if (Array.isArray(result)) {
          if (result.some(pair => !Array.isArray(pair) || pair.length !== 2))
            throw new Error(`Invalid ${config.error} list`);
          result = { pending: false, [config.key]: result.map(pair => pair[0]), names: result.map(pair => pair[1]) };
        }
        if (!result.pending) {
          const entities = result[config.key];
          if (!Array.isArray(entities) || collected.length + entities.length > config.limit ||
              entities.some(id => typeof id !== "string" || id.length > 255 ||
                !(extra[source] ? /^(scene|script|weather|cover|image|camera)\.[a-z0-9_]+$/ : config.valid).test(id)))
            throw new Error(`Invalid ${config.error} list`);
          if (result.names !== undefined && (!Array.isArray(result.names) || result.names.length !== entities.length ||
              result.names.some(name => typeof name !== "string" || name.length > 255)))
            throw new Error(`Invalid ${config.error} names`);
          collected.push(...entities);
          collectedNames.push(...(result.names || entities));
          haveNames ||= result.names !== undefined;
          if (result.next_offset !== undefined) {
            if (discoverySource !== "sensors" || !Number.isSafeInteger(result.next_offset) ||
                result.next_offset !== offset + entities.length || !entities.length || result.next_offset >= config.limit)
              throw new Error(`Invalid ${config.error} page`);
            offset = result.next_offset;
            continue;
          }
          session = null;
          updateChoices();
          status.textContent = choices.length ? `${choices.length} ${config.label} available.` : `No ${config.label} found.`;
          if (source === "energy") {
            try {
              if (await resolveEnergyNames()) status.textContent += " Cached sensor names may be stale.";
            }
            catch (error) { status.textContent += ` Sensor names unavailable: ${error.message}`; }
          }
          return;
        }
        const delay = result.phase === "cache-validating" ? 10 : 500;
        waited += delay;
        await new Promise(resolve => setTimeout(resolve, delay));
      }
      throw new Error(`${config.error[0].toUpperCase() + config.error.slice(1)} discovery timed out`);
    } catch (error) { status.textContent = error.message + (partial ? " (results may be incomplete)" : ""); }
    finally {
      if (session) {
        try { await request({ source: extra[source] ? "entities" : source === "wled" ? "switches" : source, action: "close", token: session }); }
        catch (error) { message(`Entity discovery close failed: ${error.message}`); }
      }
      loading = false;
      refresh.disabled = false;
    }
  }

  field.addEventListener("change", () => {
    byId("tile-entity").value = field.value;
    changed();
  });
  if (source === "sensors" || source === "media_players" || source === "wled") byId("tile-entity").addEventListener("input", () => {
    if (byId("tile-type").value === config.type) options();
  });
  refresh.addEventListener("click", () => void load(true));

  return visible => {
    byId(source === "sensors" ? "tile-sensor-picker-fields" : `tile-${config.id}-fields`).hidden = !visible;
    if (!visible) return;
    options();
    if (!attempted) void load();
  };
}
