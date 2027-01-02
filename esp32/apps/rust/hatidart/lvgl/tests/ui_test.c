#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "../ui.c"

static union {
    uint64_t align;
    uint8_t bytes[LV_MEM_SIZE];
} pool;
static uint16_t draw_buffer[1280 * 16];
static uint16_t pixels[1280 * 1280];
static int display_width;
static unsigned flush_count;
static unsigned flushed_pixels;
static lv_indev_data_t pointer_state;

void *esp32os_lvgl_memory_pool_allocate(size_t size)
{
    assert(size == sizeof(pool.bytes));
    return pool.bytes;
}

static void flush(lv_display_t *display, const lv_area_t *area, uint8_t *map)
{
    assert(area->x1 >= 0 && area->y1 >= 0);
    assert(area->x2 < display_width && area->y2 < lv_display_get_vertical_resolution(display));
    int32_t width = lv_area_get_width(area);
    int32_t height = lv_area_get_height(area);
    for (int32_t row = 0; row < height; ++row)
        memcpy(&pixels[(area->y1 + row) * display_width + area->x1],
               map + row * width * 2, (size_t) width * 2);
    ++flush_count;
    flushed_pixels += (unsigned) (width * height);
    lv_display_flush_ready(display);
}

static void render(void)
{
    lv_tick_inc(100);
    lv_timer_handler();
}

static void read_pointer(lv_indev_t *indev, lv_indev_data_t *data)
{
    (void) indev;
    *data = pointer_state;
}

static void tap(lv_indev_t *indev, lv_obj_t *object)
{
    lv_area_t area;
    lv_obj_get_coords(object, &area);
    pointer_state.point.x = (area.x1 + area.x2) / 2;
    pointer_state.point.y = (area.y1 + area.y2) / 2;
    pointer_state.state = LV_INDEV_STATE_PRESSED;
    lv_indev_read(indev);
    pointer_state.state = LV_INDEV_STATE_RELEASED;
    lv_indev_read(indev);
}

static void check_bounds(lv_obj_t *object, int32_t width, int32_t height)
{
    if (lv_obj_has_flag(object, LV_OBJ_FLAG_HIDDEN)) return;
    lv_area_t area;
    lv_obj_get_coords(object, &area);
    assert(area.x1 >= 0 && area.y1 >= 0 && area.x2 < width && area.y2 < height);
    for (uint32_t i = 0; i < lv_obj_get_child_count(object); ++i)
        check_bounds(lv_obj_get_child(object, (int32_t) i), width, height);
}

static void test_display(int32_t width, int32_t height, const char *image)
{
    display_width = width;
    lv_init();
    lv_display_t *display = lv_display_create(width, height);
    assert(display);
    lv_display_set_color_format(display, LV_COLOR_FORMAT_RGB565);
    lv_display_set_buffers(display, draw_buffer, NULL, (uint32_t) (width * 16 * 2),
                           LV_DISPLAY_RENDER_MODE_PARTIAL);
    lv_display_set_flush_cb(display, flush);
    lv_indev_t *indev = lv_indev_create();
    assert(indev);
    lv_indev_set_type(indev, LV_INDEV_TYPE_POINTER);
    lv_indev_set_display(indev, display);
    lv_indev_set_read_cb(indev, read_pointer);
    void *raw = NULL;
    assert(hatidart_ui_create(&raw) == 0);
    dart_ui *ui = raw;
    view_state state = {
        .scores = {501, 501, 501, 501, 501, 501},
        .players = 6, .multiplier = 1, .double_out = 1,
        .notice = "Select a multiplier, then a board number", .warning = ""
    };
    assert(hatidart_ui_update(ui, &state) == 0);
    render();
    check_bounds(ui->root, width, height);
    if (width == 640 && height == 400) {
        state.warning = "Save unavailable - choose New game to replace saved state";
        state.over = 1;
        assert(hatidart_ui_update(ui, &state) == 0);
        render();
        check_bounds(ui->root, width, height);
        lv_area_t notice, warning, winner, next_player;
        lv_obj_get_coords(ui->notice, &notice);
        lv_obj_get_coords(ui->warning, &warning);
        lv_obj_get_coords(ui->players[0], &winner);
        lv_obj_get_coords(ui->players[1], &next_player);
        assert(notice.y2 < warning.y1 && warning.y2 < winner.y1 && winner.y2 < next_player.y1);
        state.warning = "";
        state.over = 0;
        assert(hatidart_ui_update(ui, &state) == 0);
        render();
    }
    assert(flush_count > 0);
    flush_count = flushed_pixels = 0;
    assert(hatidart_ui_update(ui, &state) == 0);
    render();
    assert(flush_count == 0 && flushed_pixels == 0);
    lv_mem_monitor_t memory;
    lv_mem_monitor(&memory);
    assert(memory.free_size > 0);
    lv_area_t board_area;
    lv_obj_get_coords(ui->board, &board_area);
    int32_t board_radius = lv_area_get_width(&board_area) / 2;
    int32_t board_cx = board_area.x1 + board_radius;
    int32_t board_cy = board_area.y1 + board_radius;
    for (int multiplier = 1; multiplier <= 3; ++multiplier) {
        state.multiplier = (uint8_t) multiplier;
        assert(hatidart_ui_update(ui, &state) == 0);
        render();
        for (int ring = 2; ring <= 3; ++ring) {
            int32_t radius = board_radius * (ring == 2 ? 72 : 43) / 100;
            uint32_t red = multiplier == ring ? 0xB02F36 : 0x67272B;
            uint32_t green = multiplier == ring ? 0x278057 : 0x20533B;
            uint16_t red565 = (uint16_t) (((red >> 19) << 11) |
                                          (((red >> 10) & 63) << 5) | ((red >> 3) & 31));
            uint16_t green565 = (uint16_t) (((green >> 19) << 11) |
                                            (((green >> 10) & 63) << 5) | ((green >> 3) & 31));
            assert(pixels[(board_cy - radius) * width + board_cx] == red565);
            assert(pixels[(board_cy - radius * 951 / 1000) * width +
                          board_cx + radius * 309 / 1000] == green565);
        }
        int32_t radius = board_radius * 60 / 100;
        uint32_t dark = 0x252A2D;
        uint16_t dark565 = (uint16_t) (((dark >> 19) << 11) |
                                       (((dark >> 10) & 63) << 5) | ((dark >> 3) & 31));
        assert(pixels[(board_cy - radius) * width + board_cx] == dark565);
    }
    state.multiplier = 1;
    assert(hatidart_ui_update(ui, &state) == 0);
    render();
    assert(strcmp(lv_label_get_text(ui->visit), "THIS VISIT") == 0);
    for (int i = 0; i < 3; ++i) {
        char expected[16];
        snprintf(expected, sizeof(expected), "%d: Empty", i + 1);
        assert(strcmp(lv_label_get_text(ui->dart_slots[i]), expected) == 0);
    }
    if (image) {
        FILE *file = fopen(image, "wb");
        assert(file);
        fprintf(file, "P6\n%d %d\n255\n", width, height);
        for (int i = 0; i < width * height; ++i) {
            uint16_t c = pixels[i];
            uint8_t rgb[3] = {(uint8_t) (((c >> 11) & 31) * 255 / 31),
                              (uint8_t) (((c >> 5) & 63) * 255 / 63),
                              (uint8_t) ((c & 31) * 255 / 31)};
            assert(fwrite(rgb, 1, 3, file) == 3);
        }
        fclose(file);
    }

    flush_count = flushed_pixels = 0;
    tap(indev, lv_obj_get_child(ui->board, 0));
    uint32_t id = 0;
    assert(hatidart_ui_take_click(ui, &id) == 1 && id == 120);
    state.darts[0] = 20;
    state.dart_count = 1;
    state.notice = "Dart entered - x1 selected for next dart";
    assert(hatidart_ui_update(ui, &state) == 0);
    render();
    assert(flush_count > 0);
    assert(flushed_pixels < (unsigned) (width * height / 8));
    assert(ui->selected_number == 20 && ui->selected_multiplier == 1);
    assert(strcmp(lv_label_get_text(ui->dart_slots[0]), "1: 20") == 0);
    assert(strcmp(lv_label_get_text(ui->dart_slots[1]), "2: Empty") == 0);
    state.dart_count = 3;
    state.darts[0] = 40;
    state.darts[1] = 50;
    state.darts[2] = 60;
    state.doubles[0] = state.doubles[1] = 1;
    assert(hatidart_ui_update(ui, &state) == 0);
    render();
    assert(strcmp(lv_label_get_text(ui->dart_slots[0]), "1: 40 D") == 0);
    assert(strcmp(lv_label_get_text(ui->dart_slots[1]), "2: 50 D") == 0);
    assert(strcmp(lv_label_get_text(ui->dart_slots[2]), "3: 60") == 0);
    for (int i = 0; i < 3; ++i) {
        lv_area_t slot, value, notice;
        lv_obj_get_coords(lv_obj_get_parent(ui->dart_slots[i]), &slot);
        lv_obj_get_coords(ui->dart_slots[i], &value);
        lv_obj_get_coords(ui->notice, &notice);
        assert(value.x1 >= slot.x1 && value.x2 <= slot.x2);
        assert(value.y1 >= slot.y1 && value.y2 <= slot.y2);
        assert(slot.y2 < notice.y1);
    }
    state.dart_count = 0;
    assert(hatidart_ui_update(ui, &state) == 0);
    render();
    assert(strcmp(lv_label_get_text(ui->dart_slots[0]), "1: Empty") == 0);

    const uint32_t values[] = {20, 1, 18, 4, 13, 6, 10, 15, 2, 17,
                               3, 19, 7, 16, 8, 11, 14, 9, 12, 5};
    for (int i = 0; i < 20; ++i) {
        tap(indev, lv_obj_get_child(ui->board, i));
        assert(hatidart_ui_take_click(ui, &id) == 1 && id == 100 + values[i]);
        assert(hatidart_ui_update(ui, &state) == 0);
    }
    tap(indev, ui->bull);
    assert(hatidart_ui_take_click(ui, &id) == 1 && id == 125);
    assert(hatidart_ui_take_click(ui, &id) == 0);
    state.multiplier = 2;
    flush_count = flushed_pixels = 0;
    assert(hatidart_ui_update(ui, &state) == 0);
    render();
    assert(flush_count > 0 && flushed_pixels < (unsigned) (width * height * 9 / 10));
    assert(strcmp(lv_label_get_text(lv_obj_get_child(ui->bull, 0)), "50") == 0);

    const uint16_t gold565 = (uint16_t) (((GOLD >> 19) << 11) |
                                         (((GOLD >> 10) & 63) << 5) | ((GOLD >> 3) & 31));
    for (int multiplier = 1; multiplier <= 3; ++multiplier) {
        state.dart_count = 0;
        state.multiplier = (uint8_t) multiplier;
        assert(hatidart_ui_update(ui, &state) == 0);
        render();
        tap(indev, lv_obj_get_child(ui->board, 0));
        assert(hatidart_ui_take_click(ui, &id) == 1 && id == 120);
        state.dart_count = 1;
        state.darts[0] = (uint8_t) (20 * multiplier);
        state.doubles[0] = multiplier == 2;
        state.multiplier = 1;
        assert(hatidart_ui_update(ui, &state) == 0);
        render();
        assert(ui->selected_number == 20 && ui->selected_multiplier == multiplier);
        lv_area_t area;
        lv_obj_get_coords(ui->board, &area);
        int32_t r = lv_area_get_width(&area) / 2;
        int32_t cx = area.x1 + r;
        int32_t cy = area.y1 + r;
        const int radii[] = {25, 60, 72, 43};
        for (int band = 0; band < 4; ++band) {
            uint16_t pixel = pixels[(cy - r * radii[band] / 100) * width + cx];
            assert((pixel == gold565) == (multiplier == (band < 2 ? 1 : band)));
        }
        state.multiplier = 3;
        assert(hatidart_ui_update(ui, &state) == 0);
        render();
        assert(ui->selected_number == 20 && ui->selected_multiplier == multiplier);
        tap(indev, ui->bull);
        assert(hatidart_ui_take_click(ui, &id) == 1 && id == 125);
        assert(hatidart_ui_update(ui, &state) == 0);
        render();
        assert(ui->selected_number == 20 && ui->selected_multiplier == multiplier);
        state.multiplier = 1;
        assert(hatidart_ui_update(ui, &state) == 0);
        render();
        tap(indev, lv_obj_get_child(ui->board, 1));
        assert(hatidart_ui_take_click(ui, &id) == 1 && id == 101);
        state.dart_count = 2;
        state.darts[1] = 1;
        state.doubles[1] = 0;
        assert(hatidart_ui_update(ui, &state) == 0);
        render();
        assert(ui->selected_number == 1 && ui->selected_multiplier == 1);
        state.dart_count = 1;
        assert(hatidart_ui_update(ui, &state) == 0);
        render();
        assert(ui->selected_number == 0);
        state.dart_count = 0;
        assert(hatidart_ui_update(ui, &state) == 0);
        render();
        assert(ui->selected_number == 0);
    }
    state.multiplier = 2;
    assert(hatidart_ui_update(ui, &state) == 0);
    render();
    tap(indev, ui->bull);
    assert(hatidart_ui_take_click(ui, &id) == 1 && id == 125);
    state.dart_count = 1;
    state.darts[0] = 50;
    state.doubles[0] = 1;
    state.multiplier = 1;
    assert(hatidart_ui_update(ui, &state) == 0);
    render();
    assert(ui->selected_number == 25 && ui->selected_multiplier == 2);
    state.dart_count = 0;
    assert(hatidart_ui_update(ui, &state) == 0);
    render();
    assert(ui->selected_number == 0);

    tap(indev, ui->multipliers[1]);
    tap(indev, lv_obj_get_child(ui->board, 0));
    assert(hatidart_ui_take_click(ui, &id) == 1 && id == 12);
    assert(hatidart_ui_take_click(ui, &id) == 1 && id == 120);
    state.multiplier = 2;
    assert(hatidart_ui_update(ui, &state) == 0);
    state.multiplier = 1;
    state.dart_count = 1;
    state.darts[0] = 40;
    state.doubles[0] = 1;
    assert(hatidart_ui_update(ui, &state) == 0);
    render();
    assert(ui->selected_number == 20 && ui->selected_multiplier == 2);
    state.dart_count = 0;
    assert(hatidart_ui_update(ui, &state) == 0);
    render();

    state.choosing = 1;
    assert(hatidart_ui_update(ui, &state) == 0);
    render();
    check_bounds(ui->root, width, height);
    lv_obj_t *six = lv_obj_get_child(ui->modal, 7);
    tap(indev, six);
    assert(hatidart_ui_take_click(ui, &id) == 1 && id == 206);

    lv_obj_t *first_screen = lv_screen_active();
    lv_obj_t *second_screen = lv_obj_create(NULL);
    assert(second_screen);
    lv_screen_load(second_screen);
    void *other_raw = NULL;
    assert(hatidart_ui_create(&other_raw) == 0);
    dart_ui *other = other_raw;
    view_state other_state = state;
    other_state.scores[0] = 123;
    other_state.choosing = 0;
    assert(hatidart_ui_update(other, &other_state) == 0);
    render();
    assert(strcmp(lv_label_get_text(other->score), "123") == 0);
    assert(strcmp(lv_label_get_text(ui->score), "501") == 0);
    lv_obj_t *extra_screens[2];
    void *extra_uis[2];
    for (int i = 0; i < 2; ++i) {
        lv_mem_monitor(&memory);
        assert(memory.free_biggest_size >= 80u * 1024u);
        extra_screens[i] = lv_obj_create(NULL);
        assert(extra_screens[i]);
        lv_screen_load(extra_screens[i]);
        assert(hatidart_ui_create(&extra_uis[i]) == 0);
        assert(hatidart_ui_update(extra_uis[i], &other_state) == 0);
        render();
    }
    lv_screen_load(first_screen);
    for (int i = 0; i < 2; ++i) {
        hatidart_ui_destroy(extra_uis[i]);
        lv_obj_delete(extra_screens[i]);
    }
    hatidart_ui_destroy(other);
    lv_obj_delete(second_screen);
    assert(lv_screen_active() == first_screen);
    hatidart_ui_destroy(ui);
    lv_indev_delete(indev);
    lv_display_delete(display);
    lv_deinit();
}

static void test_display_too_small(int32_t width, int32_t height)
{
    lv_init();
    lv_display_t *display = lv_display_create(width, height);
    assert(display);
    void *ui = (void *) 1;
    assert(hatidart_ui_create(&ui) == INVALID && ui == NULL);
    lv_display_delete(display);
    lv_deinit();
}

int main(int argc, char **argv)
{
    test_display_too_small(639, 400);
    test_display_too_small(640, 399);
    test_display(640, 400, NULL);
    flush_count = flushed_pixels = 0;
    test_display(800, 480, NULL);
    flush_count = flushed_pixels = 0;
    test_display(1280, 720, argc > 1 ? argv[1] : NULL);
    flush_count = flushed_pixels = 0;
    test_display(690, 668, NULL);
    puts("LVGL Dart UI tests passed");
    return 0;
}
