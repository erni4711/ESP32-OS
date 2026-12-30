#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "esp32os_lvgl.h"

static uint64_t now_ns;
static esp32os_event next_event;
static int redraw_pending;
static unsigned window_calls;
static unsigned log_calls;
static char last_log[256];
static int32_t log_result;
static uint16_t sampled_pixels[4];
static unsigned font_loads, font_frees;
static unsigned icon_font_non_icon_requests;

static uint64_t monotonic(void) { return now_ns; }
static int32_t draw(int32_t x, int32_t y, uint32_t w, uint32_t h,
                    const void *pixels, uint32_t length)
{
    assert(x >= 0 && y >= 0 && x + (int32_t) w <= 690 && y + (int32_t) h <= 668);
    assert(pixels && length == w * h * 2);
    if (y == 0 && x == 0 && w >= 4) {
        memcpy(sampled_pixels, pixels, sizeof(sampled_pixels));
    }
    now_ns += 1000000;
    return 0;
}

static const esp32os_clock_v1 clock_api = {1, sizeof(clock_api), monotonic};
static const esp32os_rgb565_v1 rgb_api = {1, sizeof(rgb_api), draw};
static void *allocate(uint32_t size);
static int32_t release(void *pointer);
static const esp32os_image_buffer_v1 image_api = {1, sizeof(image_api), allocate, release};

static int32_t font_load(const char *name, uint32_t len, void **output)
{
    const char expected[] = "material-symbols-32.hbf";
    if (len != sizeof(expected) - 1 || memcmp(name, expected, len) != 0) return ESP32OS_NOT_FOUND;
    ++font_loads;
    *output = &font_loads;
    return 0;
}

static void font_free(void *font)
{
    assert(font == &font_loads);
    ++font_frees;
}

static int32_t font_info(const void *font, esp32os_font_info *output)
{
    assert(font == &font_loads);
    *output = (esp32os_font_info) {32, 32, 1};
    return 0;
}

static int32_t font_glyph(const void *font, uint32_t code, esp32os_font_glyph *output,
                          uint8_t *alpha, uint32_t capacity, uint32_t stride)
{
    assert(font == &font_loads);
    if (code != 0xe8fd) {
        ++icon_font_non_icon_requests;
        return ESP32OS_NOT_FOUND;
    }
    *output = (esp32os_font_glyph) {32, 2, 2, 0, 0};
    if (alpha != NULL) {
        assert(stride >= 2 && capacity >= stride * 2);
        alpha[0] = 255; alpha[1] = 0;
        alpha[stride] = 0; alpha[stride + 1] = 255;
    }
    return 0;
}

static const esp32os_font_metrics_v2 font_api = {
    .base = {.version = 2, .struct_size = sizeof(font_api), .info = font_info},
    .glyph = font_glyph,
};

static int32_t interface(uint32_t id, uint32_t version, const void **output)
{
    if (id == ESP32OS_CAP_FONT_METRICS && version == 2) {
        *output = &font_api;
        return 0;
    }
    assert(version == 1);
    if (id == ESP32OS_CAP_CLOCK) *output = &clock_api;
    else if (id == ESP32OS_CAP_RGB565) *output = &rgb_api;
    else if (id == ESP32OS_CAP_IMAGE_BUFFER) *output = &image_api;
    else return ESP32OS_UNSUPPORTED;
    return 0;
}

static void *allocate(uint32_t size) { return malloc(size); }
static int32_t release(void *pointer) { free(pointer); return 0; }
static int32_t redraw(uint32_t begin)
{
    assert(begin <= 1);
    now_ns += begin ? 2000000 : 3000000;
    return 0;
}
static int32_t log_message(const char *text, uint32_t len)
{
    assert(len < sizeof(last_log));
    memcpy(last_log, text, len);
    last_log[len] = '\0';
    ++log_calls;
    return log_result;
}
static int32_t window(int32_t x, int32_t y, uint32_t w, uint32_t h, const char *title, uint32_t len)
{
    (void) title; (void) len;
    assert(x == 0 && y == 0 && w == 0 && h == 0);
    ++window_calls;
    redraw_pending = 0;
    return (690 << 16) | 668;
}
static int32_t event(uint32_t timeout, esp32os_event *output)
{
    (void) timeout;
    *output = next_event;
    if (redraw_pending) output->kind = ESP32OS_EVENT_REDRAW;
    next_event.kind = ESP32OS_EVENT_TIMEOUT;
    return 0;
}

int main(void)
{
    esp32os_api api = {
        .abi_version = ESP32OS_APP_ABI, .struct_size = sizeof(api),
        .window = window, .redraw = redraw, .event = event, .log = log_message,
        .alloc = allocate, .free = release, .font_load = font_load, .font_free = font_free,
        .get_interface = interface
    };
    esp32os_lvgl *context = NULL;
    assert(esp32os_lvgl_create(&api, "test", 4, 16, &context) == 0);
    lv_obj_t *button = NULL;
    assert(esp32os_lvgl_button_create(context, 50, 50, 100, 50, 42, "Tap", 3, &button) == 0);
    esp32os_event out;
    now_ns = 100000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    unsigned timer_us, flush_us, flush_max_us, flushes, draw_us, draws, pixels, begin_us, present_us;
    assert(log_calls == 1);
    assert(sscanf(last_log,
                  "LVGL timing: timer_us=%u flush_us=%u flush_max_us=%u flushes=%u draw_us=%u draws=%u pixels=%u begin_us=%u present_us=%u",
                  &timer_us, &flush_us, &flush_max_us, &flushes, &draw_us, &draws, &pixels,
                  &begin_us, &present_us) == 9);
    assert(flushes > 1 && draws == flushes && pixels == 690u * 668u);
    assert(timer_us == draws * 1000 && flush_us == draw_us && draw_us == timer_us);
    assert(flush_max_us == 1000 && begin_us == 2000 && present_us == 3000);
    const unsigned logs_after_draw = log_calls;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(log_calls == logs_after_draw);
    next_event = (esp32os_event) {.kind = ESP32OS_EVENT_POINTER, .x = 75, .y = 75, .buttons = 1};
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    next_event.buttons = 0;
    next_event.kind = ESP32OS_EVENT_POINTER;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    uint32_t id;
    assert(esp32os_lvgl_take_click(context, &id) == 1 && id == 42);

    redraw_pending = 1;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(out.kind == ESP32OS_EVENT_REDRAW && window_calls == 2);
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(out.kind == ESP32OS_EVENT_TIMEOUT);
    redraw_pending = 1;
    log_result = -33;
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == -33);
    redraw_pending = 0;
    log_result = 0;
    lv_obj_t *screen1 = NULL, *screen2 = NULL, *label1 = NULL, *label2 = NULL;
    assert(esp32os_lvgl_screen_create(context, &screen1) == 0);
    assert(esp32os_lvgl_screen_show(context, screen1) == 0);
    assert(esp32os_lvgl_label_create(context, 5, 5, "one", 3, &label1) == 0);
    assert(esp32os_lvgl_button_create(context, 50, 50, 100, 50, 11, "one", 3, &button) == 0);
    assert(esp32os_lvgl_screen_create(context, &screen2) == 0);
    assert(esp32os_lvgl_screen_show(context, screen2) == 0);
    assert(esp32os_lvgl_label_create(context, 5, 5, "two", 3, &label2) == 0);
    assert(esp32os_lvgl_button_create(context, 50, 50, 100, 50, 22, "two", 3, &button) == 0);
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    next_event = (esp32os_event) {.kind = ESP32OS_EVENT_POINTER, .x = 75, .y = 75, .buttons = 1};
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    next_event = (esp32os_event) {.kind = ESP32OS_EVENT_POINTER, .x = 75, .y = 75, .buttons = 0};
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(esp32os_lvgl_take_click(context, &id) == 1 && id == 22);
    assert(esp32os_lvgl_label_set_text(context, label1, "changed", 7) == 0);
    assert(strcmp(lv_label_get_text(label2), "two") == 0);
    assert(esp32os_lvgl_scene_clear(context, screen1) == 0);
    assert(esp32os_lvgl_scene_rect(context, screen1, 0, 0, 4, 4, 0, 0xff0000) == 0);
    assert(esp32os_lvgl_scene_rect(context, screen1, 0, 0, 4, 4, 3, 0) == ESP32OS_LVGL_INVALID);
    assert(!lv_obj_has_flag(lv_obj_get_child(screen1, 0), LV_OBJ_FLAG_CLICKABLE));
    assert(esp32os_lvgl_screen_show(context, screen1) == 0);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(sampled_pixels[0] == 0xf800);
    assert(esp32os_lvgl_scene_clear_widgets(context, screen1) == 0);
    uint8_t batch[] = {
        0, 0, 0, 0, 2, 0, 1, 0, 0, 0, 0xff, 0,
        2, 0, 0, 0, 2, 0, 1, 0, 0, 0xff, 0, 0,
    };
    assert(esp32os_lvgl_scene_rect_batch(context, screen1, batch, sizeof(batch) - 1) == ESP32OS_LVGL_INVALID);
    assert(esp32os_lvgl_scene_rect_batch(context, screen1, batch, sizeof(batch)) == 0);
    memset(batch, 0, sizeof(batch));
    assert(lv_obj_get_child_count(screen1) == 1);
    assert(!lv_obj_has_flag(lv_obj_get_child(screen1, 0), LV_OBJ_FLAG_CLICKABLE));
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(sampled_pixels[0] == 0xf800 && sampled_pixels[1] == 0xf800);
    assert(sampled_pixels[2] == 0x07e0 && sampled_pixels[3] == 0x07e0);
    assert(esp32os_lvgl_scene_clear_widgets(context, screen1) == 0);
    assert(esp32os_lvgl_scene_group_begin(context, screen1, 0, 0, 0, 4, 4) == 0);
    assert(esp32os_lvgl_scene_rect(context, screen1, 0, 0, 4, 4, 0, 0xff0000) == 0);
    assert(esp32os_lvgl_scene_group_present(context, screen1) == 0);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(sampled_pixels[0] == 0xf800);
    assert(esp32os_lvgl_scene_group_begin(context, screen1, 0, 0, 0, 4, 4) == 0);
    assert(esp32os_lvgl_scene_rect(context, screen1, 0, 0, 4, 4, 0, 0x00ff00) == 0);
    lv_obj_invalidate(screen1);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(sampled_pixels[0] == 0xf800);
    assert(esp32os_lvgl_scene_group_abort(context, screen1) == 0);
    assert(esp32os_lvgl_scene_group_begin(context, screen1, 0, 0, 0, 4, 4) == 0);
    assert(esp32os_lvgl_scene_rect(context, screen1, 0, 0, 4, 4, 0, 0x00ff00) == 0);
    assert(esp32os_lvgl_scene_group_present(context, screen1) == 0);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(sampled_pixels[0] == 0x07e0);
    assert(esp32os_lvgl_scene_group_begin(context, screen1, 35, 0, 0, 1, 1) == 0);
    assert(esp32os_lvgl_scene_rect(context, screen1, 0, 0, 1, 1, 0, 0xffffff) == 0);
    assert(esp32os_lvgl_scene_group_present(context, screen1) == 0);
    assert(esp32os_lvgl_scene_group_begin(context, screen1, 0, 0, 0, 4, 4) == 0);
    assert(esp32os_lvgl_scene_rect(context, screen1, 0, 0, 4, 4, 0, 0xff0000) == 0);
    assert(esp32os_lvgl_scene_group_present(context, screen1) == 0);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(sampled_pixels[0] == 0xffff && sampled_pixels[1] == 0xf800);
    assert(esp32os_lvgl_scene_group_begin(context, screen1, 35, 0, 0, 1, 1) == 0);
    assert(esp32os_lvgl_scene_group_present(context, screen1) == 0);
    assert(esp32os_lvgl_scene_group_begin(context, screen1, 0, 0, 0, 4, 4) == 0);
    assert(esp32os_lvgl_scene_rect(context, screen1, 0, 0, 4, 4, 0, 0xff0000) == 0);
    esp32os_lvgl_image *group_image = NULL;
    const uint8_t group_blue[] = {0x1f, 0};
    assert(esp32os_lvgl_image_create(context, 1, 1, &group_image) == 0);
    assert(esp32os_lvgl_image_write(group_image, 0, group_blue, sizeof(group_blue)) == 0);
    assert(esp32os_lvgl_image_show(context, screen1, group_image, 0, 0) == 0);
    assert(esp32os_lvgl_scene_group_present(context, screen1) == 0);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(sampled_pixels[0] == 0x001f && sampled_pixels[1] == 0xf800);
    assert(esp32os_lvgl_scene_group_begin(context, screen1, 0, 0, 0, 4, 4) == 0);
    esp32os_lvgl_image *aborted_group_image = NULL;
    assert(esp32os_lvgl_image_create(context, 1, 1, &aborted_group_image) == 0);
    assert(esp32os_lvgl_image_write(aborted_group_image, 0, group_blue, sizeof(group_blue)) == 0);
    assert(esp32os_lvgl_image_show(context, screen1, aborted_group_image, 0, 0) == 0);
    esp32os_lvgl_image_destroy(aborted_group_image);
    assert(esp32os_lvgl_scene_group_abort(context, screen1) == 0);
    lv_obj_invalidate(screen1);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(sampled_pixels[0] == 0x001f && sampled_pixels[1] == 0xf800);
    assert(esp32os_lvgl_scene_clear_widgets(context, screen1) == ESP32OS_LVGL_INVALID);
    assert(esp32os_lvgl_scene_group_begin(context, screen1, 1, 50, 50, 100, 50) == 0);
    assert(esp32os_lvgl_scene_button(context, screen1, 0, 0, 100, 50, 89, 0x263345, "", 0) == 0);
    const uint8_t group_overlay[] = {0, 0, 0, 0, 100, 0, 50, 0, 0, 0xff, 0, 0};
    assert(esp32os_lvgl_scene_rect_batch(context, screen1, group_overlay, sizeof(group_overlay)) == 0);
    assert(esp32os_lvgl_scene_group_present(context, screen1) == 0);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    next_event = (esp32os_event) {.kind = ESP32OS_EVENT_POINTER, .x = 75, .y = 75, .buttons = 1};
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    next_event = (esp32os_event) {.kind = ESP32OS_EVENT_POINTER, .x = 75, .y = 75, .buttons = 0};
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(esp32os_lvgl_take_click(context, &id) == 1 && id == 89);
    esp32os_lvgl_image_destroy(group_image);
    assert(esp32os_lvgl_scene_clear(context, screen1) == 0);
    for (uint32_t slot = 0; slot < 35; ++slot) {
        assert(esp32os_lvgl_scene_group_begin(context, screen1, slot,
                                              (int32_t) (slot % 7) * 40, (int32_t) (slot / 7) * 40, 38, 38) == 0);
        assert(esp32os_lvgl_scene_button(context, screen1, 0, 0, 38, 38, 100 + slot, 0x123456, "", 0) == 0);
        assert(esp32os_lvgl_scene_rect(context, screen1, 0, 0, 38, 38, 4, 0x123456) == 0);
        assert(esp32os_lvgl_scene_label(context, screen1, 3, 3, 0xffffff, "Tile", 4) == 0);
        assert(esp32os_lvgl_scene_group_present(context, screen1) == 0);
    }
    assert(lv_obj_get_child_count(screen1) == 35);
    assert(esp32os_lvgl_scene_group_begin(context, screen1, 36, 0, 0, 1, 1) == ESP32OS_LVGL_INVALID);
    assert(esp32os_lvgl_scene_clear(context, screen1) == 0);
    assert(esp32os_lvgl_screen_show(context, screen2) == 0);
    assert(esp32os_lvgl_scene_label(context, screen1, 5, 5, 0xffffff, "background", 10) == 0);
    assert(esp32os_lvgl_scene_button(context, screen1, 50, 50, 100, 50, 33, 0x263345, "one", 3) == 0);
    assert(lv_screen_active() == screen2);
    assert(esp32os_lvgl_screen_show(context, screen1) == 0);
    assert(strcmp(lv_label_get_text(lv_obj_get_child(screen1, 0)), "background") == 0);
    esp32os_lvgl_image *image = NULL;
    const uint8_t rgb565[] = {0, 0xf8, 0xe0, 7};
    assert(esp32os_lvgl_image_create(context, 2, 1, &image) == 0);
    assert(esp32os_lvgl_image_write(image, 2, rgb565, 2) == ESP32OS_LVGL_INVALID);
    assert(esp32os_lvgl_image_write(image, 0, rgb565, 6) == ESP32OS_LVGL_INVALID);
    assert(esp32os_lvgl_image_write(image, 0, rgb565, 2) == 0);
    assert(esp32os_lvgl_image_show(context, screen1, image, 0, 0) == ESP32OS_LVGL_INVALID);
    assert(esp32os_lvgl_image_write(image, 2, rgb565 + 2, 2) == 0);
    assert(esp32os_lvgl_image_show(context, screen1, image, 0, 0) == 0);
    const lv_image_dsc_t *descriptor = lv_image_get_src(lv_obj_get_child(screen1, 0));
    assert(descriptor->header.w == 2 && descriptor->header.h == 1);
    assert(memcmp(descriptor->data, rgb565, sizeof(rgb565)) == 0);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(sampled_pixels[0] == 0xf800 && sampled_pixels[1] == 0x07e0);
    esp32os_lvgl_image *second = NULL;
    const uint8_t blue[] = {0x1f, 0};
    assert(esp32os_lvgl_image_create(context, 1, 1, &second) == 0);
    assert(esp32os_lvgl_image_write(second, 0, blue, sizeof(blue)) == 0);
    assert(esp32os_lvgl_image_show(context, screen1, second, 3, 0) == 0);
    lv_obj_invalidate(screen1);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(sampled_pixels[0] == 0xf800 && sampled_pixels[1] == 0x07e0 && sampled_pixels[3] == 0x001f);
    assert(esp32os_lvgl_scene_clear_widgets(context, screen1) == 0);
    assert(lv_obj_get_child_count(screen1) == 2);
    assert(lv_image_get_src(lv_obj_get_child(screen1, 1)) == descriptor);
    lv_obj_invalidate(screen1);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(sampled_pixels[0] == 0xf800 && sampled_pixels[1] == 0x07e0 && sampled_pixels[3] == 0x001f);
    assert(esp32os_lvgl_scene_button(context, screen1, 50, 50, 100, 50, 33, 0x263345, "one", 3) == 0);
    assert(esp32os_lvgl_scene_rect(context, screen1, 50, 50, 100, 50, 0, 0x00ff00) == 0);
    const uint8_t overlay[] = {50, 0, 50, 0, 100, 0, 50, 0, 0, 0, 0xff, 0};
    assert(esp32os_lvgl_scene_rect_batch(context, screen1, overlay, sizeof(overlay)) == 0);
    esp32os_lvgl_image_destroy(second);
    lv_obj_invalidate(screen1);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(sampled_pixels[0] == 0xf800 && sampled_pixels[1] == 0x07e0);
    lv_obj_t *staged_screen = NULL;
    esp32os_lvgl_image *staged_image = NULL;
    assert(esp32os_lvgl_screen_create(context, &staged_screen) == 0);
    assert(esp32os_lvgl_image_create(context, 1, 1, &staged_image) == 0);
    assert(esp32os_lvgl_image_write(staged_image, 0, blue, sizeof(blue)) == 0);
    assert(esp32os_lvgl_image_show(context, staged_screen, staged_image, 0, 0) == 0);
    assert(esp32os_lvgl_scene_label_box(context, staged_screen, 10, 10, 30, 40,
                                       0xffffff, 28, 1, 1, "long value", 10) == 0);
    assert(esp32os_lvgl_scene_label_box(context, staged_screen, 10, 10, 30, 40,
                                       0xffffff, 16, 1, 1, "value", 5) == ESP32OS_LVGL_INVALID);
    assert(lv_screen_active() == screen1);
    assert(esp32os_lvgl_screen_show(context, staged_screen) == 0);
    lv_obj_t *boxed_label = lv_obj_get_child(staged_screen, 1);
    assert(lv_obj_get_width(boxed_label) == 30 && lv_obj_get_height(boxed_label) == 40);
    assert(lv_obj_get_style_text_font(boxed_label, LV_PART_MAIN) == &lv_font_montserrat_28);
    assert(lv_obj_get_style_text_align(boxed_label, LV_PART_MAIN) == LV_TEXT_ALIGN_CENTER);
    assert(lv_label_get_long_mode(boxed_label) == LV_LABEL_LONG_MODE_CLIP);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(sampled_pixels[0] == 0x001f);
    uint16_t untouched = sampled_pixels[1];
    assert(esp32os_lvgl_scene_label_box(context, staged_screen, 0, 0, 32, 32,
                                       0xffffff, 0x80 | 32, 0, 0, "\xee\xa3\xbd", 3) == 0);
    assert(font_loads == 1);
    lv_obj_invalidate(staged_screen);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(sampled_pixels[0] == 0xffff && sampled_pixels[1] == untouched);
    assert(esp32os_lvgl_scene_label_box(context, staged_screen, 0, 40, 80, 32,
                                       0xffffff, 0x80 | 32, 0, 0, "Text", 4) == 0);
    now_ns += 50000000;
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(icon_font_non_icon_requests == 0);
    assert(esp32os_lvgl_screen_show(context, screen1) == 0);
    esp32os_lvgl_image_destroy(staged_image);
    esp32os_lvgl_screen_destroy(context, staged_screen);
    esp32os_lvgl_image *incomplete = NULL;
    assert(esp32os_lvgl_image_create(context, 2, 1, &incomplete) == 0);
    assert(esp32os_lvgl_image_write(incomplete, 0, rgb565, 2) == 0);
    assert(esp32os_lvgl_image_show(context, screen1, incomplete, 0, 0) == ESP32OS_LVGL_INVALID);
    assert(lv_image_get_src(lv_obj_get_child(screen1, 0)) == descriptor);
    esp32os_lvgl_image_destroy(incomplete);
    esp32os_lvgl_image_destroy(image);
    esp32os_lvgl_screen_destroy(context, screen2);
    assert(lv_screen_active() == screen1);
    next_event = (esp32os_event) {.kind = ESP32OS_EVENT_POINTER, .x = 75, .y = 75, .buttons = 1};
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    next_event = (esp32os_event) {.kind = ESP32OS_EVENT_POINTER, .x = 75, .y = 75, .buttons = 0};
    assert(esp32os_lvgl_run_once(context, 0, &out) == 0);
    assert(esp32os_lvgl_take_click(context, &id) == 1 && id == 33);
    esp32os_lvgl_screen_destroy(context, screen1);
    assert(lv_screen_active() != NULL);
    esp32os_lvgl_destroy(context);
    assert(font_frees == 1);
    puts("LVGL adapter pointer, redraw, timing and screen tests passed");
    return 0;
}
