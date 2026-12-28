function hatiTileActions({ byId, state, readTileFields, tileChanges, patchObject, gridPosition, compactTiles, refreshVisual, message }) {
  let clipboard = null;
  const copy = byId("copy-tile"), paste = byId("paste-tile"), remove = byId("delete-tile");

  function selection() {
    const current = state();
    const { visual, selectedTile, draftCell } = current;
    const draft = draftCell && selectedTile === draftCell.index;
    const tile = visual && (draft ? draftCell : visual.tiles[selectedTile]);
    return { ...current, draft, tile };
  }

  function update() {
    const { tile, draft, initialFields, tileBusy } = selection();
    copy.disabled = tileBusy || !tile || !initialFields || Number(byId("tile-type").value) === 0;
    paste.disabled = tileBusy || !tile || !initialFields || !clipboard;
    remove.disabled = tileBusy || !tile || draft || (tile.type ?? 0) === 0;
  }

  function copyTile() {
    const { visual, selectedTile, tile, draft, initialFields, tileFormDirty } = selection();
    if (!tile || !initialFields) throw new Error("Select a tile to copy.");
    const source = byId("tiles").value, range = visual.ranges[selectedTile];
    let raw = draft ? JSON.stringify({ type: 0, col: tile.col, row: tile.row }) : source.slice(range.start, range.end);
    if (tileFormDirty) {
      const fields = readTileFields();
      if (fields.type === 0) throw new Error("Select a non-empty tile to copy.");
      raw = patchObject(raw, { start: 0, end: raw.length }, tileChanges(tile, initialFields, fields));
    }
    const value = JSON.parse(raw);
    if ((value.type ?? 0) === 0) throw new Error("Select a non-empty tile to copy.");
    clipboard = raw;
    update();
    message("Tile copied. Select a destination, including in another folder.");
  }

  function pasteTile() {
    const { visual, selectedTile, tile, draft, initialFields, tileFormDirty } = selection();
    if (!clipboard) throw new Error("Copy a tile first.");
    if (!tile || !initialFields) throw new Error("Select a destination tile or empty cell.");
    const target = gridPosition(tile, selectedTile);
    const value = JSON.parse(clipboard), size = gridPosition(value, 0);
    if (target.col < 0 || target.row < 0 || size.width < 1 || size.height < 1 ||
        target.col + size.width > 7 || target.row + size.height > 5)
      throw new Error("Tile extends beyond the 7 × 5 grid.");
    if (visual.tiles.some((other, index) => {
      if ((!draft && index === selectedTile) || (other.type ?? 0) === 0) return false;
      const pos = gridPosition(other, index);
      return target.col < pos.col + pos.width && target.col + size.width > pos.col &&
        target.row < pos.row + pos.height && target.row + size.height > pos.row;
    })) throw new Error("Tile overlaps another tile.");
    if ((!draft && (tile.type ?? 0) !== 0 || tileFormDirty) &&
        !window.confirm("Replace the selected tile and discard its unapplied changes?")) return;
    const source = byId("tiles").value;
    const raw = patchObject(clipboard, { start: 0, end: clipboard.length }, { col: target.col, row: target.row });
    const range = visual.ranges[selectedTile];
    byId("tiles").value = range ? source.slice(0, range.start) + raw + source.slice(range.end)
      : source.slice(0, visual.arrayEnd) + (visual.tiles.length ? "," : "") + raw + source.slice(visual.arrayEnd);
    refreshVisual(selectedTile);
    message("Tile pasted; save the folder to persist it.");
  }

  function deleteTile() {
    const { visual, selectedTile, tile, draft } = selection();
    if (!tile || draft || (tile.type ?? 0) === 0) throw new Error("Select a tile to delete.");
    if (!window.confirm("Delete the selected tile and discard its unapplied changes?")) return;
    const source = byId("tiles").value;
    byId("tiles").value = compactTiles(patchObject(source, visual.ranges[selectedTile], { type: 0 }));
    refreshVisual(selectedTile);
    message("Tile deleted; save the folder to persist it.");
  }

  for (const [button, action] of [[copy, copyTile], [paste, pasteTile], [remove, deleteTile]])
    button.addEventListener("click", () => {
      try { action(); }
      catch (error) { message(error.message); }
    });

  return { update, clear() { clipboard = null; update(); } };
}
