#include <lvgl.h>
#include <stdint.h>

#define INVALID (-33)
#define NO_MEMORY (-12)
#define QUEUE_OVERFLOW (-100)
#define BG 0x0E1218
#define PANEL 0x263345
#define BLUE 0x1666A8
#define WHITE 0xEEEEEE
#define GOLD 0xF0C95B
#define MUTED 0xA6B3C4

typedef struct {
    uint16_t scores[6];
    uint8_t players, current, multiplier, dart_count, double_out, over;
    uint8_t darts[3], doubles[3], choosing;
    const char *notice, *warning;
} view_state;

typedef struct {
    lv_obj_t *root, *board, *bull, *modal;
    lv_obj_t *multipliers[3], *double_out;
    lv_obj_t *player, *score, *visit, *notice, *warning, *players[6];
    lv_obj_t *dart_slots[3];
    uint32_t queue[8];
    uint8_t queue_head, queue_count, overflow;
    uint8_t multiplier, double_enabled, choosing;
    uint8_t dart_count, current_player;
    uint8_t selected_number, selected_multiplier;
    uint32_t dispatched[8];
    uint8_t dispatched_head, dispatched_count;
} dart_ui;

static const int16_t board_directions[20][3] = {
    {20,0,-1000},{1,309,-951},{18,588,-809},{4,809,-588},{13,951,-309},
    {6,1000,0},{10,951,309},{15,809,588},{2,588,809},{17,309,951},
    {3,0,1000},{19,-309,951},{7,-588,809},{16,-809,588},{8,-951,309},
    {11,-1000,0},{14,-951,-309},{9,-809,-588},{12,-588,-809},{5,-309,-951}
};

static int32_t min32(int32_t a, int32_t b) { return a < b ? a : b; }
static int32_t max32(int32_t a, int32_t b) { return a > b ? a : b; }

static void background(lv_obj_t *obj, uint32_t color, int32_t radius)
{
    lv_obj_set_style_bg_color(obj, lv_color_hex(color), 0);
    lv_obj_set_style_bg_opa(obj, LV_OPA_COVER, 0);
    lv_obj_set_style_border_width(obj, 0, 0);
    lv_obj_set_style_radius(obj, radius, 0);
    lv_obj_set_style_shadow_width(obj, 0, 0);
}

static lv_obj_t *container(lv_obj_t *parent, int32_t x, int32_t y, int32_t w, int32_t h)
{
    lv_obj_t *obj = lv_obj_create(parent);
    if (obj == NULL) return NULL;
    lv_obj_remove_style_all(obj);
    lv_obj_clear_flag(obj, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);
    lv_obj_set_pos(obj, x, y);
    lv_obj_set_size(obj, w, h);
    return obj;
}

static const lv_font_t *font_for(int32_t size)
{
    if (size >= 38) return &lv_font_montserrat_40;
    if (size >= 19) return &lv_font_montserrat_20;
    return &lv_font_montserrat_14;
}

static lv_obj_t *label(lv_obj_t *parent, int32_t x, int32_t y, int32_t width,
                       int32_t size, uint32_t color, const char *text)
{
    lv_obj_t *obj = lv_label_create(parent);
    if (obj == NULL) return NULL;
    lv_obj_set_pos(obj, x, y);
    lv_obj_set_width(obj, width);
    lv_label_set_long_mode(obj, LV_LABEL_LONG_WRAP);
    lv_obj_set_style_text_color(obj, lv_color_hex(color), 0);
    lv_obj_set_style_text_font(obj, font_for(size), 0);
    lv_label_set_text(obj, text);
    return obj;
}

static void click(lv_event_t *event)
{
    dart_ui *ui = lv_event_get_user_data(event);
    if (ui->queue_count == 8) {
        ui->overflow = 1;
        return;
    }
    lv_obj_t *obj = lv_event_get_target(event);
    uint8_t index = (uint8_t) ((ui->queue_head + ui->queue_count) % 8);
    ui->queue[index] = (uint32_t) (uintptr_t) lv_obj_get_user_data(obj);
    ++ui->queue_count;
}

static lv_obj_t *button(dart_ui *ui, lv_obj_t *parent, int32_t x, int32_t y,
                        int32_t w, int32_t h, uint32_t id, uint32_t color,
                        int32_t radius, int32_t font_size, const char *text)
{
    lv_obj_t *obj = lv_button_create(parent);
    if (obj == NULL) return NULL;
    lv_obj_set_pos(obj, x, y);
    lv_obj_set_size(obj, w, h);
    background(obj, color, radius);
    lv_obj_set_style_bg_color(obj, lv_color_hex(0x3989C4), LV_STATE_PRESSED);
    lv_obj_set_user_data(obj, (void *) (uintptr_t) id);
    if (lv_obj_add_event_cb(obj, click, LV_EVENT_CLICKED, ui) == NULL) return NULL;
    lv_obj_t *caption = lv_label_create(obj);
    if (caption == NULL) return NULL;
    lv_obj_set_style_text_font(caption, font_for(font_size), 0);
    lv_obj_set_style_text_color(caption, lv_color_hex(WHITE), 0);
    lv_label_set_text(caption, text);
    lv_obj_center(caption);
    return obj;
}

static void arc(lv_layer_t *layer, lv_point_t center, int32_t radius, int32_t width,
                int32_t start, int32_t end, uint32_t color)
{
    lv_draw_arc_dsc_t dsc;
    lv_draw_arc_dsc_init(&dsc);
    dsc.center = center;
    dsc.radius = (uint16_t) radius;
    dsc.width = width;
    dsc.start_angle = start;
    dsc.end_angle = end;
    dsc.color = lv_color_hex(color);
    lv_draw_arc(layer, &dsc);
}

static void draw_board(lv_event_t *event)
{
    lv_obj_t *obj = lv_event_get_target(event);
    dart_ui *ui = lv_event_get_user_data(event);
    lv_layer_t *layer = lv_event_get_layer(event);
    lv_area_t bounds;
    lv_obj_get_coords(obj, &bounds);
    int32_t r = lv_area_get_width(&bounds) / 2;
    lv_point_t center = {bounds.x1 + r, bounds.y1 + r};
    int32_t face = r * 76 / 100;
    arc(layer, center, r * 83 / 100, r * 83 / 100, 0, 360, 0x151A20);
    for (int32_t i = 0; i < 20; ++i) {
        int32_t start = (261 + i * 18) % 360;
        int32_t end = start + 18;
        uint32_t light = i % 2 ? 0xD6C8A8 : 0x252A2D;
        uint32_t ring = i % 2 ? 0x278057 : 0xB02F36;
        uint32_t dim = i % 2 ? 0x20533B : 0x67272B;
        arc(layer, center, face, face, start, end, light);
        arc(layer, center, face, max32(2, r * 8 / 100), start, end,
            ui->multiplier == 2 ? ring : dim);
        arc(layer, center, r * 47 / 100, max32(2, r * 8 / 100), start, end,
            ui->multiplier == 3 ? ring : dim);
        if (board_directions[i][0] == ui->selected_number) {
            int32_t ring_width = max32(2, r * 8 / 100);
            int32_t triple_radius = r * 47 / 100;
            if (ui->selected_multiplier == 1) {
                int32_t outer_single = face - ring_width;
                int32_t inner_single = triple_radius - ring_width;
                arc(layer, center, outer_single, outer_single - triple_radius, start, end, GOLD);
                arc(layer, center, inner_single, inner_single - r * 11 / 100, start, end, GOLD);
            } else if (ui->selected_multiplier == 2) {
                arc(layer, center, face, ring_width, start, end, GOLD);
            } else if (ui->selected_multiplier == 3) {
                arc(layer, center, triple_radius, ring_width, start, end, GOLD);
            }
        }
    }
}

static int make_board(dart_ui *ui, int32_t x, int32_t y, int32_t diameter)
{
    ui->board = container(ui->root, x, y, diameter, diameter);
    if (ui->board == NULL ||
        lv_obj_add_event_cb(ui->board, draw_board, LV_EVENT_DRAW_MAIN, ui) == NULL) return NO_MEMORY;
    int32_t r = diameter / 2;
    int32_t button_size = max32(28, r * 19 / 100);
    int32_t position_radius = r * 89 / 100;
    for (int i = 0; i < 20; ++i) {
        char text[4];
        lv_snprintf(text, sizeof(text), "%d", board_directions[i][0]);
        int32_t bx = r + board_directions[i][1] * position_radius / 1000 - button_size / 2;
        int32_t by = r + board_directions[i][2] * position_radius / 1000 - button_size / 2;
        if (button(ui, ui->board, bx, by, button_size, button_size,
                   100u + (uint32_t) board_directions[i][0], 0x151A20, LV_RADIUS_CIRCLE,
                   button_size * 45 / 100, text) == NULL) return NO_MEMORY;
    }
    int32_t bull_size = max32(32, r * 22 / 100);
    ui->bull = button(ui, ui->board, r - bull_size / 2, r - bull_size / 2,
                      bull_size, bull_size, 125, 0x278057, LV_RADIUS_CIRCLE,
                      bull_size * 42 / 100, "25");
    return ui->bull == NULL ? NO_MEMORY : 0;
}

static void invalidate_board_sector(dart_ui *ui, uint8_t number)
{
    if (number < 1 || number > 20) return;
    lv_area_t bounds;
    lv_obj_get_coords(ui->board, &bounds);
    int32_t radius = lv_area_get_width(&bounds) / 2;
    int32_t outer = radius * 86 / 100 + 3;
    int32_t center_x = bounds.x1 + radius;
    int32_t center_y = bounds.y1 + radius;
    const int64_t cos9 = 987688;
    const int64_t sin9 = 156434;
    for (int i = 0; i < 20; ++i) {
        if (board_directions[i][0] != number) continue;
        int64_t dx = board_directions[i][1];
        int64_t dy = board_directions[i][2];
        int32_t x1 = (int32_t) ((dx * cos9 - dy * sin9) * outer / 1000000000LL);
        int32_t y1 = (int32_t) ((dx * sin9 + dy * cos9) * outer / 1000000000LL);
        int32_t x2 = (int32_t) ((dx * cos9 + dy * sin9) * outer / 1000000000LL);
        int32_t y2 = (int32_t) ((-dx * sin9 + dy * cos9) * outer / 1000000000LL);
        lv_area_t area = {
            .x1 = min32(center_x, min32(center_x + x1, center_x + x2)),
            .y1 = min32(center_y, min32(center_y + y1, center_y + y2)),
            .x2 = max32(center_x, max32(center_x + x1, center_x + x2)),
            .y2 = max32(center_y, max32(center_y + y1, center_y + y2)),
        };
        lv_obj_invalidate_area(ui->board, &area);
        return;
    }
}

static int make_controls(dart_ui *ui, int32_t x, int32_t y, int32_t w, int32_t h, int32_t max_text_size)
{
    int32_t gap = max32(3, w / 30);
    int32_t third = (w - 2 * gap) / 3;
    int32_t row = h / 8;
    int32_t text_size = min32(max_text_size, row * 42 / 100);
    for (int i = 0; i < 3; ++i) {
        char title[3] = {'x', (char) ('1' + i), '\0'};
        ui->multipliers[i] = button(ui, ui->root, x + i * (third + gap), y, third, row - gap,
                                    11u + (uint32_t) i, PANEL, 8, text_size, title);
        if (ui->multipliers[i] == NULL) return NO_MEMORY;
    }
    ui->double_out = button(ui, ui->root, x, y + row, w, row - gap, 20, PANEL, 8,
                            text_size, "Double out: ON");
    if (ui->double_out == NULL) return NO_MEMORY;
    const uint32_t ids[] = {21, 22, 23, 24, 25};
    const char *titles[] = {"Submit score", "Correction", "Fail (0)", "New game", "Close"};
    for (int i = 0; i < 5; ++i) {
        int32_t slot = i < 3 ? i + 2 : i + 3;
        if (button(ui, ui->root, x, y + slot * row, w, row - gap, ids[i],
                   i == 0 ? BLUE : PANEL, 8, text_size, titles[i]) == NULL) return NO_MEMORY;
    }
    return 0;
}

static int make_info(dart_ui *ui, int32_t x, int32_t y, int32_t width, int32_t height, int wide)
{
    int32_t small = wide ? 20 : 14;
    ui->player = label(ui->root, x, y, width, small, GOLD, "");
    ui->score = label(ui->root, x, y + (wide ? 26 : 20), width, wide ? 40 : 28, WHITE, "");
    int32_t visit_x = wide ? x : x + 160;
    int32_t visit_width = wide ? width : width - 160;
    ui->visit = label(ui->root, visit_x, y + (wide ? 98 : 0), visit_width, small, WHITE, "THIS VISIT");
    for (int i = 0; i < 3; ++i) {
        int32_t slot_width = wide ? width : (visit_width - 16) / 3;
        int32_t slot_x = wide ? x : visit_x + i * (slot_width + 8);
        int32_t slot_y = y + (wide ? 126 + i * 42 : 24);
        lv_obj_t *slot = container(ui->root, slot_x, slot_y, slot_width, 34);
        if (!slot) return NO_MEMORY;
        background(slot, PANEL, 6);
        ui->dart_slots[i] = label(slot, 8, 7, slot_width - 16, small, MUTED, "");
        if (!ui->dart_slots[i]) return NO_MEMORY;
    }
    ui->notice = label(ui->root, x, y + (wide ? 266 : 84), width, small, GOLD, "");
    ui->warning = label(ui->root, x, y + (wide ? 396 : 112), width, small, 0xFF9A9A, "");
    if (!ui->player || !ui->score || !ui->visit || !ui->notice || !ui->warning) return NO_MEMORY;
    for (int i = 0; i < 6; ++i) {
        int32_t px = wide ? x : x + (i % 3) * (width / 3);
        int32_t py = wide ? y + height - (6 - i) * 24 : y + height - 48 + (i / 3) * 24;
        ui->players[i] = label(ui->root, px, py, wide ? width : width / 3, small, WHITE, "");
        if (ui->players[i] == NULL) return NO_MEMORY;
    }
    return 0;
}

static int make_compact_info(dart_ui *ui, int32_t x, int32_t y, int32_t width, int32_t height)
{
    ui->player = label(ui->root, x, y, width, 14, GOLD, "");
    ui->score = label(ui->root, x, y + 18, width, 28, WHITE, "");
    ui->visit = label(ui->root, x, y + 50, width, 14, WHITE, "THIS VISIT");
    if (!ui->player || !ui->score || !ui->visit) return NO_MEMORY;
    for (int i = 0; i < 3; ++i) {
        lv_obj_t *slot = container(ui->root, x, y + 68 + i * 23, width, 21);
        if (!slot) return NO_MEMORY;
        background(slot, PANEL, 4);
        ui->dart_slots[i] = label(slot, 4, 3, width - 8, 14, MUTED, "");
        if (!ui->dart_slots[i]) return NO_MEMORY;
    }
    ui->notice = label(ui->root, x, y + 140, width, 14, GOLD, "");
    ui->warning = label(ui->root, x, y + 204, width, 14, 0xFF9A9A, "");
    if (!ui->notice || !ui->warning) return NO_MEMORY;
    for (int i = 0; i < 6; ++i) {
        ui->players[i] = label(ui->root, x, y + height - 108 + i * 18, width, 14, WHITE, "");
        if (!ui->players[i]) return NO_MEMORY;
    }
    return 0;
}

static int make_modal(dart_ui *ui, int32_t w, int32_t h)
{
    ui->modal = container(ui->root, 0, 0, w, h);
    if (ui->modal == NULL) return NO_MEMORY;
    background(ui->modal, BG, 0);
    lv_obj_add_flag(ui->modal, LV_OBJ_FLAG_HIDDEN | LV_OBJ_FLAG_CLICKABLE);
    int32_t panel_w = min32(w - 32, 500);
    int32_t x = (w - panel_w) / 2;
    int32_t y = max32(16, (h - 350) / 2);
    if (!label(ui->modal, x, y, panel_w, 28, WHITE, "New 501 game") ||
        !label(ui->modal, x, y + 42, panel_w, 20, MUTED, "Choose the number of players")) return NO_MEMORY;
    int32_t gap = 10;
    int32_t bw = (panel_w - 2 * gap) / 3;
    for (int i = 0; i < 6; ++i) {
        char title[2] = {(char) ('1' + i), '\0'};
        if (!button(ui, ui->modal, x + (i % 3) * (bw + gap), y + 86 + (i / 3) * 76,
                    bw, 66, 201u + (uint32_t) i, BLUE, 8, 28, title)) return NO_MEMORY;
    }
    if (!button(ui, ui->modal, x, y + 250, panel_w, 56, 26, PANEL, 8, 20, "Cancel")) return NO_MEMORY;
    return 0;
}

int32_t hatidart_ui_create(void **output)
{
    if (output == NULL) return INVALID;
    *output = NULL;
    lv_display_t *display = lv_display_get_default();
    if (display == NULL) return INVALID;
    int32_t w = lv_display_get_horizontal_resolution(display);
    int32_t h = lv_display_get_vertical_resolution(display);
    if (w < 640 || h < 400) return INVALID;
    dart_ui *ui = lv_malloc_zeroed(sizeof(*ui));
    if (ui == NULL) return NO_MEMORY;
    ui->multiplier = ui->double_enabled = ui->choosing = 255;
    ui->root = container(lv_display_get_screen_active(display), 0, 0, w, h);
    if (ui->root == NULL) { lv_free(ui); return NO_MEMORY; }
    background(ui->root, BG, 0);
    int status;
    if (w >= 1000 && h >= 700 && w * 10 >= h * 14) {
        int32_t control_w = min32(320, max32(240, w * 23 / 100));
        int32_t info_w = 160;
        int32_t diameter = min32(h - 20, w - info_w - control_w - 20);
        int32_t board_x = info_w + (w - info_w - control_w - diameter) / 2;
        status = make_board(ui, board_x, (h - diameter) / 2, diameter);
        if (!status) status = make_controls(ui, w - control_w + 8, (h - min32(h - 16, 640)) / 2,
                                            control_w - 16, min32(h - 16, 640), 20);
        if (!status) status = make_info(ui, 12, 12, info_w - 20, h - 24, 1);
    } else if (w >= 690 && h >= 668) {
        int32_t scale = min32(w * 1024 / 690, h * 1024 / 668);
        int32_t left = (w - 690 * scale / 1024) / 2;
        int32_t top = (h - 668 * scale / 1024) / 2;
        status = make_board(ui, left + 10 * scale / 1024, top + 16 * scale / 1024,
                            430 * scale / 1024);
        if (!status) status = make_controls(ui, left + 456 * scale / 1024, top + 8 * scale / 1024,
                                            220 * scale / 1024, 448 * scale / 1024, 20);
        if (!status) status = make_info(ui, left + 14 * scale / 1024, top + 468 * scale / 1024,
                                        662 * scale / 1024, 190 * scale / 1024, 0);
    } else {
        int32_t info_w = 165;
        int32_t control_w = 155;
        int32_t diameter = min32(h - 16, w - info_w - control_w - 16);
        int32_t board_x = info_w + (w - info_w - control_w - diameter) / 2;
        status = make_board(ui, board_x, (h - diameter) / 2, diameter);
        if (!status) status = make_controls(ui, w - control_w + 4, 8, control_w - 8, h - 16, 14);
        if (!status) status = make_compact_info(ui, 8, 8, info_w - 16, h - 16);
    }
    if (!status) status = make_modal(ui, w, h);
    if (status) { lv_obj_delete(ui->root); lv_free(ui); return status; }
    *output = ui;
    return 0;
}

void hatidart_ui_destroy(void *pointer)
{
    dart_ui *ui = pointer;
    if (ui != NULL) { lv_obj_delete(ui->root); lv_free(ui); }
}

static void set_text(lv_obj_t *obj, const char *text)
{
    if (lv_strcmp(lv_label_get_text(obj), text) != 0) lv_label_set_text(obj, text);
}

int32_t hatidart_ui_update(void *pointer, const view_state *state)
{
    dart_ui *ui = pointer;
    if (!ui || !state || !state->notice || !state->warning || state->players < 1 ||
        state->players > 6 || state->current >= state->players || state->multiplier > 3 ||
        state->dart_count > 3 || state->choosing > 1) return INVALID;
    uint8_t previous_selected_number = ui->selected_number;
    uint8_t selected_number = ui->selected_number;
    uint8_t selected_multiplier = ui->selected_multiplier;
    uint32_t dispatched_id = 0;
    if (ui->dispatched_count) {
        dispatched_id = ui->dispatched[ui->dispatched_head];
        ui->dispatched_head = (ui->dispatched_head + 1u) % 8u;
        --ui->dispatched_count;
    }
    uint8_t pending_number = (dispatched_id >= 101 && dispatched_id <= 120) || dispatched_id == 125
                             ? (uint8_t) (dispatched_id - 100) : 0;
    uint8_t pending_multiplier = ui->multiplier;
    if (state->dart_count == 0 || state->dart_count < ui->dart_count ||
        state->current != ui->current_player) {
        selected_number = selected_multiplier = 0;
    } else if (pending_number && pending_multiplier >= 1 && pending_multiplier <= 3 &&
               state->dart_count == ui->dart_count + 1 &&
               state->darts[state->dart_count - 1] == pending_number * pending_multiplier &&
               state->doubles[state->dart_count - 1] == (pending_multiplier == 2)) {
        selected_number = pending_number;
        selected_multiplier = pending_multiplier;
    }
    bool selection_changed = selected_number != ui->selected_number ||
                             selected_multiplier != ui->selected_multiplier;
    ui->selected_number = selected_number;
    ui->selected_multiplier = selected_multiplier;
    ui->dart_count = state->dart_count;
    ui->current_player = state->current;
    char text[96];
    lv_snprintf(text, sizeof(text), "PLAYER %u / %u", state->current + 1u, state->players);
    set_text(ui->player, text);
    lv_snprintf(text, sizeof(text), "%u", state->scores[state->current]);
    set_text(ui->score, text);
    for (int i = 0; i < 3; ++i) {
        if (i < state->dart_count)
            lv_snprintf(text, sizeof(text), "%d: %u%s", i + 1,
                        state->darts[i], state->doubles[i] ? " D" : "");
        else
            lv_snprintf(text, sizeof(text), "%d: Empty", i + 1);
        if (lv_strcmp(lv_label_get_text(ui->dart_slots[i]), text) != 0) {
            set_text(ui->dart_slots[i], text);
            lv_obj_set_style_text_color(ui->dart_slots[i],
                                        lv_color_hex(i < state->dart_count ? WHITE : MUTED), 0);
        }
    }
    set_text(ui->notice, state->notice);
    set_text(ui->warning, state->warning);
    for (int i = 0; i < 6; ++i) {
        if (i < state->players)
            lv_snprintf(text, sizeof(text), "P%d: %u%s", i + 1, state->scores[i],
                        state->over && i == state->current ? " WINNER" : "");
        else text[0] = '\0';
        set_text(ui->players[i], text);
    }
    bool multiplier_changed = ui->multiplier != state->multiplier;
    if (multiplier_changed) {
        ui->multiplier = state->multiplier;
        lv_obj_invalidate(ui->board);
        for (int i = 0; i < 3; ++i)
            lv_obj_set_style_bg_color(ui->multipliers[i],
                                      lv_color_hex(state->multiplier == i + 1 ? BLUE : PANEL), 0);
        set_text(lv_obj_get_child(ui->bull, 0), state->multiplier == 2 ? "50" :
                 state->multiplier == 1 ? "25" : "--");
        lv_obj_center(lv_obj_get_child(ui->bull, 0));
    }
    if (selection_changed && !multiplier_changed) {
        invalidate_board_sector(ui, previous_selected_number);
        if (selected_number != previous_selected_number)
            invalidate_board_sector(ui, selected_number);
    }
    if (selection_changed || multiplier_changed) {
        lv_obj_set_style_bg_color(ui->bull, lv_color_hex(ui->selected_number == 25 ? GOLD :
                                  state->multiplier == 2 ? 0xB02F36 : 0x278057), 0);
    }
    if (ui->double_enabled != state->double_out) {
        ui->double_enabled = state->double_out;
        lv_obj_set_style_bg_color(ui->double_out, lv_color_hex(state->double_out ? BLUE : PANEL), 0);
        set_text(lv_obj_get_child(ui->double_out, 0), state->double_out ? "Double out: ON" : "Straight out");
        lv_obj_center(lv_obj_get_child(ui->double_out, 0));
    }
    if (ui->choosing != state->choosing) {
        ui->choosing = state->choosing;
        if (state->choosing) lv_obj_clear_flag(ui->modal, LV_OBJ_FLAG_HIDDEN);
        else lv_obj_add_flag(ui->modal, LV_OBJ_FLAG_HIDDEN);
    }
    return 0;
}

int32_t hatidart_ui_take_click(void *pointer, uint32_t *id)
{
    dart_ui *ui = pointer;
    if (!ui || !id) return INVALID;
    if (ui->overflow) { ui->overflow = 0; return QUEUE_OVERFLOW; }
    if (!ui->queue_count) return 0;
    if (ui->dispatched_count == 8) return QUEUE_OVERFLOW;
    *id = ui->queue[ui->queue_head];
    ui->queue_head = (ui->queue_head + 1u) % 8u;
    --ui->queue_count;
    ui->dispatched[(ui->dispatched_head + ui->dispatched_count) % 8u] = *id;
    ++ui->dispatched_count;
    return 1;
}
