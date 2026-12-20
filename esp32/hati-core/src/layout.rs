//! Resolution-dependent layout shared by HATi renderers.
use alloc::vec::Vec;
use serde_json::Value;
use crate::grid::{Grid, GRID_COLUMNS, GRID_ROWS};

const GRID_PADDING: i32 = 8;
const GRID_GAP: i32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct PositionedTile<'a> {
    pub index: usize,
    pub data: &'a Value,
    pub rect: TileRect,
}

pub fn layout_tiles(grid: &Grid, width: i32, height: i32) -> Vec<PositionedTile<'_>> {
    let available_width = width - 2 * GRID_PADDING - (GRID_COLUMNS as i32 - 1) * GRID_GAP;
    let available_height = height - 2 * GRID_PADDING - (GRID_ROWS as i32 - 1) * GRID_GAP;
    if available_width < GRID_COLUMNS as i32 || available_height < GRID_ROWS as i32 {
        return Vec::new();
    }
    let cell_width = available_width / GRID_COLUMNS as i32;
    let cell_height = available_height / GRID_ROWS as i32;
    let mut occupied = [[false; GRID_COLUMNS]; GRID_ROWS];
    let mut positioned = Vec::with_capacity(grid.tiles().len());

    for (index, tile) in grid.tiles().iter().enumerate() {
        let tile_type = tile.get("type").and_then(Value::as_i64).unwrap_or(0);
        if tile_type == 0 {
            continue;
        }
        let col = tile.get("col").and_then(Value::as_u64).unwrap_or((index % GRID_COLUMNS) as u64) as usize;
        let row = tile.get("row").and_then(Value::as_u64).unwrap_or((index / GRID_COLUMNS) as u64) as usize;
        let span_width = tile.get("span_w").and_then(Value::as_u64).unwrap_or(1) as usize;
        let span_height = tile.get("span_h").and_then(Value::as_u64).unwrap_or(1) as usize;

        if (row..row + span_height).any(|r| (col..col + span_width).any(|c| occupied[r][c])) {
            continue;
        }
        for r in row..row + span_height {
            for c in col..col + span_width {
                occupied[r][c] = true;
            }
        }

        positioned.push(PositionedTile {
            index,
            data: tile,
            rect: TileRect {
                x: GRID_PADDING + col as i32 * (cell_width + GRID_GAP),
                y: GRID_PADDING + row as i32 * (cell_height + GRID_GAP),
                width: span_width as i32 * cell_width + (span_width as i32 - 1) * GRID_GAP,
                height: span_height as i32 * cell_height + (span_height as i32 - 1) * GRID_GAP,
            },
        });
    }
    positioned
}
