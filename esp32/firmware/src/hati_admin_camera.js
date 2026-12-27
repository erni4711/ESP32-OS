function hatiEntityPicker(byId, request, changed, message, source) {
  const config = source === "cameras"
    ? { id: "camera", type: "18", key: "cameras", label: "cameras", choice: "a camera", error: "camera", limit: 128, valid: /^camera\.[a-z0-9_]+$/ }
    : source === "climates"
      ? { id: "climate", type: "17", key: "entities", label: "climate entities", choice: "a climate entity", error: "climate entity", limit: 512, valid: /^climate\.[a-z0-9_]+$/ }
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
    if (names.size) ids.sort((a, b) => label(a).localeCompare(label(b)) || a.localeCompare(b));
    for (const id of ["", ...ids]) {
      const option = document.createElement("option");
      option.value = id;
      option.textContent = id ? `${label(id)}${counts.get(label(id)) > 1 ? ` (${id})` : ""}` : `Select ${config.choice}`;
      option.title = id;
      select.append(option);
    }
    select.value = selected;
  }

  async function load() {
    if (loading) return;
    loading = attempted = true;
    refresh.disabled = true;
    status.textContent = `Loading Home Assistant ${config.label}...`;
    let session = null;
    try {
      const start = await request({ source, action: "start" });
      if (!Number.isSafeInteger(start.token) || start.token <= 0) throw new Error(`Invalid ${config.error} discovery session`);
      session = start.token;
      for (let attempt = 0; attempt < 120; attempt++) {
        const result = await request({ source, action: "status", token: session });
        if (!result.pending) {
          const entities = result[config.key];
          if (!Array.isArray(entities) || entities.length > config.limit ||
              entities.some(id => typeof id !== "string" || id.length > 255 || !config.valid.test(id)))
            throw new Error(`Invalid ${config.error} list`);
          if (result.names !== undefined && (!Array.isArray(result.names) || result.names.length !== entities.length ||
              result.names.some(name => typeof name !== "string" || name.length > 255)))
            throw new Error(`Invalid ${config.error} names`);
          session = null;
          choices = entities;
          names = new Map(result.names ? entities.map((id, index) => [id, result.names[index].trim() || id]) : []);
          if (byId("tile-type").value === config.type) options();
          status.textContent = choices.length ? `${choices.length} ${config.label} available.` : `No ${config.label} found.`;
          return;
        }
        await new Promise(resolve => setTimeout(resolve, 500));
      }
      throw new Error(`${config.error[0].toUpperCase() + config.error.slice(1)} discovery timed out`);
    } catch (error) { status.textContent = error.message; }
    finally {
      if (session) {
        try { await request({ source, action: "close", token: session }); }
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
  refresh.addEventListener("click", () => void load());

  return visible => {
    byId(`tile-${config.id}-fields`).hidden = !visible;
    if (!visible) return;
    options();
    if (!attempted) void load();
  };
}
