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
    assert(flush_count > 0);
    lv_mem_monitor_t memory;
    lv_mem_monitor(&memory);
    assert(memory.free_size > 0);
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
    state.darts[0] = 20;
    state.dart_count = 1;
    state.notice = "Dart entered - x1 selected for next dart";
    assert(hatidart_ui_update(ui, &state) == 0);
    render();
    assert(flush_count > 0);
    assert(flushed_pixels < (unsigned) (width * height / 2));
    assert(strcmp(lv_label_get_text(ui->visit), "THIS VISIT\n20  --  --") == 0);

    uint32_t id = 0;
    const uint32_t values[] = {20, 1, 18, 4, 13, 6, 10, 15, 2, 17,
                               3, 19, 7, 16, 8, 11, 14, 9, 12, 5};
    for (int i = 0; i < 20; ++i) {
        tap(indev, lv_obj_get_child(ui->board, i));
        assert(hatidart_ui_take_click(ui, &id) == 1 && id == 100 + values[i]);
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

int main(int argc, char **argv)
{
    test_display(1280, 720, argc > 1 ? argv[1] : NULL);
    flush_count = flushed_pixels = 0;
    test_display(690, 668, NULL);
    puts("LVGL Dart UI tests passed");
    return 0;
}
