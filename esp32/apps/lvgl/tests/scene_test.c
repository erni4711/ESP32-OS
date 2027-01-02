#include "esp32os_lvgl.h"
#include "esp32os_scanout.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "../../rust/hatidart/lvgl/ui.c"

#define WIDTH 1280u
#define HEIGHT 800u
#define CHECK(expression) do { if (!(expression)) { \
    fprintf(stderr, "FAIL line %d: %s\n", __LINE__, #expression); return 1; \
} } while (0)

static uint64_t now;
static uint64_t clock_calls;
static uint64_t flushed;
static int32_t min_x, min_y, max_x, max_y;
static uint16_t framebuffer[WIDTH * HEIGHT];
static esp32os_event pending;
static uint32_t draws_this_redraw, max_draws_per_redraw;
static uint32_t ready_count, ready_at_render_start, refresh_count, legacy_draws, blend_draws;
static uint32_t xrgb_draws, large_stride_chunks;
static uint32_t flush_count, flush_at_render_start, multi_flush_refreshes;
static bool invalid_ready_count;
static bool support_rgb565 = true;
static bool support_direct;
static bool support_redraw_timeout;
static uint32_t redraw_timeout_ms;
static int32_t draw_error;
static bool support_native, native_entered, native_live, native_invalid_free;
static uint16_t native_frames[2][WIDTH * HEIGHT];
static uint32_t native_scanning, native_target, native_id, native_generation;
static uint32_t native_presents, native_cancels, native_enters;
static uint32_t native_busy_acquires;
static uint32_t native_buffer_count = 2;
static bool native_draw_time_unmeasured;
static uint32_t native_orientation = ESP32OS_SCANOUT_LANDSCAPE_LEFT;
static uint64_t native_scanning_hash;
static bool native_bad_descriptor;
#ifdef ESP32OS_TOUCH_EVENTS
static uint32_t trace_presses, trace_releases, trace_renders;
#endif

static uint64_t frame_hash(const uint16_t *pixels)
{
    uint64_t hash = 0;
    for (size_t i = 0; i < WIDTH * HEIGHT; ++i) hash = hash * 31u + pixels[i];
    return hash;
}

static int32_t scanout_query(esp32os_scanout_info *info)
{
    *info = (esp32os_scanout_info) {
        WIDTH, HEIGHT, HEIGHT, WIDTH, HEIGHT * 2u, WIDTH * HEIGHT * 2u,
        2, native_bad_descriptor ? 1u : native_buffer_count, ESP32OS_SCANOUT_RGB565, native_orientation,
    };
    return 0;
}

static int32_t scanout_enter(void)
{
    if (native_entered) return -35;
    native_entered = true;
    ++native_enters;
    ++native_generation;
    return 0;
}

static int32_t scanout_acquire(esp32os_scanout_lease *lease)
{
    if (native_busy_acquires != 0) {
        --native_busy_acquires;
        return -35;
    }
    if (!native_entered || native_live) return -35;
    native_target = 1u - native_scanning;
    native_scanning_hash = frame_hash(native_frames[native_scanning]);
    native_live = true;
    *lease = (esp32os_scanout_lease) {(uintptr_t)native_frames[native_target], ++native_id, native_generation};
    return 0;
}

static int32_t scanout_present(uint32_t id, uint32_t generation, esp32os_scanout_metrics *metrics)
{
    if (!native_live || id != native_id || generation != native_generation ||
        native_scanning == native_target || frame_hash(native_frames[native_scanning]) != native_scanning_hash)
        return -33;
    if (draw_error != 0) return draw_error;
    native_scanning = native_target;
    native_live = false;
    ++native_presents;
    *metrics = (esp32os_scanout_metrics){0};
    // The fixture projects confirmed physical pixels for existing logical assertions.
    for (uint32_t y = 0; y < HEIGHT; ++y)
        for (uint32_t x = 0; x < WIDTH; ++x) {
            size_t i = native_orientation == ESP32OS_SCANOUT_LANDSCAPE_LEFT ?
                (WIDTH - 1u - x) * HEIGHT + y : x * HEIGHT + HEIGHT - 1u - y;
            framebuffer[y * WIDTH + x] = native_frames[native_scanning][i];
        }
    return 0;
}

static int32_t scanout_cancel(uint32_t id, uint32_t generation)
{
    if (!native_live || id != native_id || generation != native_generation) return -33;
    native_live = false;
    ++native_cancels;
    return 0;
}

static int32_t scanout_leave(void)
{
    if (native_live || !native_entered) return -35;
    native_entered = false;
    return 0;
}

static int32_t scanout_pointer(esp32os_event *output)
{
    *output = (esp32os_event){.kind = ESP32OS_EVENT_POINTER};
    return 0;
}

static const esp32os_scanout_v1 scanout_api = {
    1, sizeof(esp32os_scanout_v1), scanout_query, scanout_enter, scanout_acquire,
    scanout_present, scanout_cancel, scanout_leave, scanout_pointer,
};

static uint64_t clock_now(void) { ++clock_calls; return now; }
static int32_t sleep_ms(uint32_t ms) { now += (uint64_t)ms * 1000000u; return 0; }
static int32_t window(int32_t x, int32_t y, uint32_t w, uint32_t h, const char *title, uint32_t len)
{
    (void)x; (void)y; (void)w; (void)h; (void)title; (void)len;
    return (int32_t)(WIDTH << 16 | HEIGHT);
}
static int32_t redraw(uint32_t begin)
{
    if (begin) draws_this_redraw = 0;
    else if (draws_this_redraw > max_draws_per_redraw) max_draws_per_redraw = draws_this_redraw;
    return 0;
}
static int32_t event(uint32_t timeout, esp32os_event *output)
{
    (void)timeout;
    now += 40000000;
    *output = pending;
    pending = (esp32os_event){0};
    return 0;
}
static int32_t copy_pixels(int32_t x, int32_t y, uint32_t w, uint32_t h,
                           const void *pixels, uint32_t len, uint32_t stride)
{
    if (x < 0 || y < 0 || (uint32_t)x + w > WIDTH || (uint32_t)y + h > HEIGHT ||
        h == 0 || stride < w * 2u || len < (h - 1u) * stride + w * 2u) return -33;
    ++draws_this_redraw;
    for (uint32_t row = 0; row < h; ++row)
        memcpy(framebuffer + ((uint32_t)y + row) * WIDTH + (uint32_t)x,
               (const uint8_t *)pixels + row * stride, w * 2u);
    return 0;
}
static int32_t draw(int32_t x, int32_t y, uint32_t w, uint32_t h, const void *pixels, uint32_t len)
{
    ++legacy_draws;
    if (draw_error != 0) return draw_error;
    return copy_pixels(x, y, w, h, pixels, len, w * 2u);
}
static int32_t release(void *pointer)
{
    if (pointer == native_frames[0] || pointer == native_frames[1]) {
        native_invalid_free = true;
        return -33;
    }
    free(pointer);
    return 0;
}
static void *allocate(uint32_t size) { return malloc(size); }
static int32_t log_message(const char *text, uint32_t len)
{
    if (support_native && len < 384) {
        char message[384];
        memcpy(message, text, len);
        message[len] = '\0';
        if (strstr(message, "draw_us=unmeasured") != NULL) native_draw_time_unmeasured = true;
    }
#ifdef ESP32OS_TOUCH_EVENTS
    char copy[384];
    if (len >= sizeof(copy)) return -33;
    memcpy(copy, text, len);
    copy[len] = '\0';
    if (strstr(copy, "[DEBUG-touch] stage=lvgl kernel_s=") == copy) {
        if (strstr(copy, "buttons=1") != NULL) ++trace_presses;
        if (strstr(copy, "buttons=0") != NULL) ++trace_releases;
    }
    if (strstr(copy, "[DEBUG-touch] stage=lvgl-render kernel_s=") == copy)
        ++trace_renders;
#else
    (void)text; (void)len;
#endif
    return 0;
}
static int32_t file_write(const char *name, uint32_t name_len, const void *data, uint32_t len)
{
    (void)name; (void)name_len; (void)data;
    return (int32_t)len;
}
static const esp32os_clock_v1 clock_api = {1, sizeof(esp32os_clock_v1), clock_now};
static const esp32os_clock_v2 clock_api_v2 = {2, sizeof(esp32os_clock_v2), clock_now, sleep_ms};
static const esp32os_rgb565_v1 rgb_api = {1, sizeof(esp32os_rgb565_v1), draw};
static int32_t set_redraw_timeout(uint32_t timeout_ms)
{
    redraw_timeout_ms = timeout_ms;
    return 0;
}
static const esp32os_partial_redraw_v2 redraw_api = {
    {2, sizeof(esp32os_partial_redraw_v2), NULL}, set_redraw_timeout
};
static int32_t blend(const esp32os_rgb565_blend *r)
{
    ++blend_draws;
    if (r != NULL && r->format == ESP32OS_RGB565_BLEND_XRGB8888) ++xrgb_draws;
    if (r != NULL && r->format == ESP32OS_RGB565_BLEND_XRGB8888 &&
        r->pixels_stride == 65532u && r->height == 1) ++large_stride_chunks;
    if (draw_error != 0) return draw_error;
    if (r == NULL || r->x < 0 || r->y < 0 || r->width == 0 || r->height == 0 ||
        (uint32_t)r->x + r->width > WIDTH || (uint32_t)r->y + r->height > HEIGHT ||
        r->pixels_length > 65536u || r->mask_length > 65536u) return -33;
    ++draws_this_redraw;
    for (uint32_t y = 0; y < r->height; ++y) {
        for (uint32_t x = 0; x < r->width; ++x) {
            uint16_t color = (uint16_t)r->color;
            if (r->format == ESP32OS_RGB565_BLEND_IMAGE) {
                const uint8_t *p = (const uint8_t *)r->pixels + y * r->pixels_stride + x * 2u;
                color = (uint16_t)(p[0] | (uint16_t)p[1] << 8);
            } else if (r->format == ESP32OS_RGB565_BLEND_XRGB8888) {
                const uint8_t *p = (const uint8_t *)r->pixels + y * r->pixels_stride + x * 4u;
                color = (uint16_t)((p[2] & 0xf8u) << 8 | (p[1] & 0xfcu) << 3 | p[0] >> 3);
            }
            uint8_t alpha = r->opacity >= 253 ? 255 : (uint8_t)r->opacity;
            if (r->mask != NULL) {
                uint8_t value = ((const uint8_t *)r->mask)[y * r->mask_stride + x];
                alpha = r->opacity >= 253 ? value : (uint8_t)((value * r->opacity) >> 8);
            }
            uint16_t *pixel = &framebuffer[((uint32_t)r->y + y) * WIDTH + (uint32_t)r->x + x];
            if (r->format == ESP32OS_RGB565_BLEND_XRGB8888 && alpha > 0 && alpha < 255) {
                uint32_t inverse = 255u - alpha;
                uint16_t old = *pixel;
                *pixel = (uint16_t)((((color >> 11) * alpha + (old >> 11) * inverse) >> 8) << 11 |
                                    (((color >> 5 & 63u) * alpha + (old >> 5 & 63u) * inverse) >> 8) << 5 |
                                    (((color & 31u) * alpha + (old & 31u) * inverse) >> 8));
            } else {
                *pixel = lv_color_16_16_mix(color, *pixel, alpha);
            }
        }
    }
    return 0;
}
static const esp32os_rgb565_v3 rgb_api_v3 = {
    {{3, sizeof(esp32os_rgb565_v3), draw}, NULL}, blend
};
void esp32os_test_flush_ready(lv_display_t *display)
{
    ++ready_count;
    if (!lv_display_flush_is_last(display)) invalid_ready_count = true;
    lv_display_flush_ready(display);
}
static void record_refresh(lv_event_t *event)
{
    if (lv_event_get_code(event) == LV_EVENT_RENDER_START) {
        ready_at_render_start = ready_count;
        flush_at_render_start = flush_count;
    } else if (lv_event_get_code(event) == LV_EVENT_RENDER_READY) {
        ++refresh_count;
        if (flush_count > flush_at_render_start + 1u) ++multi_flush_refreshes;
        if (ready_count != ready_at_render_start + 1u) invalid_ready_count = true;
    }
}
static void record_flush(lv_event_t *event)
{
    ++flush_count;
    if (draw_error != 0) return;
    const lv_area_t *area = lv_event_get_param(event);
    if (flushed == 0) { min_x = WIDTH; min_y = HEIGHT; max_x = 0; max_y = 0; }
    if (area->x1 < min_x) min_x = area->x1;
    if (area->y1 < min_y) min_y = area->y1;
    if (area->x2 + 1 > max_x) max_x = area->x2 + 1;
    if (area->y2 + 1 > max_y) max_y = area->y2 + 1;
    flushed += (uint64_t)lv_area_get_width(area) * (uint32_t)lv_area_get_height(area);
}
static int32_t interface(uint32_t id, uint32_t version, const void **output)
{
    if (id == ESP32OS_CAP_CLOCK && version == 1) *output = &clock_api;
    else if (id == ESP32OS_CAP_CLOCK && version == 2) *output = &clock_api_v2;
    else if (id == ESP32OS_CAP_RGB565 && version == 1 && support_rgb565) *output = &rgb_api;
    else if (id == ESP32OS_CAP_RGB565 && version == 3 && support_rgb565 && support_direct) *output = &rgb_api_v3;
    else if (id == ESP32OS_CAP_PARTIAL_REDRAW && version == 2 && support_redraw_timeout) *output = &redraw_api;
    else if (id == ESP32OS_CAP_SCANOUT && version == 1 && support_native) *output = &scanout_api;
    else return -34;
    return 0;
}
static const esp32os_api api = {
    .abi_version = ESP32OS_APP_ABI, .struct_size = sizeof(esp32os_api),
    .window = window, .redraw = redraw, .event = event, .file_write = file_write,
    .alloc = allocate, .free = release, .log = log_message, .get_interface = interface,
};

static int settle(esp32os_lvgl *context)
{
    for (int i = 0; i < 3; ++i) {
        esp32os_event output;
        if (esp32os_lvgl_run_once(context, 0, &output) != 0) return -1;
    }
    return 0;
}

static int compare_incremental_frames(void)
{
    uint64_t reference[9];
    for (unsigned mode = 0; mode < 4; ++mode) {
        support_native = mode != 0;
        support_direct = false;
        native_buffer_count = mode == 3 ? 3 : 2;
        native_orientation = mode == 2 ? ESP32OS_SCANOUT_LANDSCAPE_RIGHT :
                                         ESP32OS_SCANOUT_LANDSCAPE_LEFT;
        memset(framebuffer, 0, sizeof(framebuffer));
        esp32os_lvgl *context = NULL;
        lv_obj_t *screen = NULL;
        CHECK((support_native ? esp32os_lvgl_create_native(&api, "Incremental", 11, &context) :
               esp32os_lvgl_create(&api, "Incremental", 11, 0, &context)) == 0);
        lv_display_add_event_cb(lv_display_get_default(), record_flush, LV_EVENT_FLUSH_START, NULL);
        CHECK(esp32os_lvgl_screen_create(context, &screen) == 0);
        CHECK(esp32os_lvgl_scene_clear(context, screen) == 0);
        lv_obj_t *boxes[2];
        for (int i = 0; i < 2; ++i) {
            boxes[i] = lv_obj_create(screen);
            CHECK(boxes[i] != NULL);
            lv_obj_remove_style_all(boxes[i]);
            lv_obj_set_pos(boxes[i], i ? 900 : 40, i ? 500 : 40);
            lv_obj_set_size(boxes[i], 32, 24);
            lv_obj_set_style_bg_opa(boxes[i], LV_OPA_COVER, 0);
            lv_obj_set_style_bg_color(boxes[i], lv_color_hex(0x224466), 0);
        }
        CHECK(esp32os_lvgl_screen_show(context, screen) == 0);
        CHECK(settle(context) == 0);
        if (mode == 0) reference[0] = frame_hash(framebuffer);
        else CHECK(frame_hash(framebuffer) == reference[0]);
        for (unsigned step = 0; step < 6; ++step) {
            lv_obj_set_style_bg_color(boxes[step % 2],
                                      lv_color_hex(0x203040u + step * 0x152311u), 0);
            flushed = 0;
            CHECK(settle(context) == 0);
            if (mode == 0) reference[step + 1] = frame_hash(framebuffer);
            else {
                CHECK(frame_hash(framebuffer) == reference[step + 1]);
                if (step >= 2) {
                    if (mode == 3) CHECK(flushed == WIDTH * HEIGHT);
                    else CHECK(flushed > 0 && flushed < WIDTH * HEIGHT / 8u);
                }
            }
        }
        for (unsigned i = 0; i < 40; ++i)
            lv_obj_set_style_bg_color(boxes[i % 2], lv_color_hex(0x432100u + i * 0x101u), 0);
        CHECK(settle(context) == 0);
        if (mode == 0) reference[7] = frame_hash(framebuffer);
        else CHECK(frame_hash(framebuffer) == reference[7]);
        lv_obj_set_style_bg_color(boxes[0], lv_color_hex(0x123456), 0);
        CHECK(settle(context) == 0);
        if (mode == 0) reference[8] = frame_hash(framebuffer);
        else CHECK(frame_hash(framebuffer) == reference[8]);
        esp32os_lvgl_screen_destroy(context, screen);
        esp32os_lvgl_destroy(context);
        CHECK(!native_entered && !native_live && !native_invalid_free);
    }
    native_buffer_count = 2;
    return 0;
}

static int compare_dart_updates(void)
{
    uint64_t reference[10];
    for (unsigned mode = 0; mode < 3; ++mode) {
        support_native = mode != 0;
        support_direct = false;
        native_orientation = mode == 2 ? ESP32OS_SCANOUT_LANDSCAPE_RIGHT :
                                         ESP32OS_SCANOUT_LANDSCAPE_LEFT;
        esp32os_lvgl *context = NULL;
        lv_obj_t *screen = NULL;
        CHECK((support_native ? esp32os_lvgl_create_native(&api, "Dart", 4, &context) :
               esp32os_lvgl_create(&api, "Dart", 4, 0, &context)) == 0);
        lv_display_add_event_cb(lv_display_get_default(), record_flush, LV_EVENT_FLUSH_START, NULL);
        CHECK(esp32os_lvgl_screen_create(context, &screen) == 0);
        CHECK(esp32os_lvgl_screen_show(context, screen) == 0);
        void *raw = NULL;
        CHECK(hatidart_ui_create(&raw) == 0);
        dart_ui *ui = raw;
        view_state state = {
            .scores = {501, 501}, .players = 2, .multiplier = 1, .double_out = 1,
            .notice = "Select a multiplier, then a board number", .warning = "",
        };
        CHECK(hatidart_ui_update(ui, &state) == 0);
        CHECK(settle(context) == 0);
        for (unsigned step = 0; step < 5; ++step) {
            uint32_t id = 0;
            lv_obj_t *button = lv_obj_get_child(ui->board, step);
            lv_obj_add_state(button, LV_STATE_PRESSED);
            flushed = 0;
            CHECK(settle(context) == 0);
            if (mode == 0) reference[2 * step] = frame_hash(framebuffer);
            else {
                CHECK(frame_hash(framebuffer) == reference[2 * step]);
                if (step >= 2) CHECK(flushed > 0 && flushed < WIDTH * HEIGHT / 2u);
            }
            lv_obj_remove_state(button, LV_STATE_PRESSED);
            CHECK(lv_obj_send_event(button, LV_EVENT_CLICKED, NULL) == LV_RESULT_OK);
            CHECK(hatidart_ui_take_click(ui, &id) == 1);
            state.dart_count = (uint8_t)(step % 3 + 1);
            state.darts[state.dart_count - 1] = (uint8_t)(id - 100);
            state.notice = "Dart entered - x1 selected for next dart";
            CHECK(hatidart_ui_update(ui, &state) == 0);
            flushed = 0;
            CHECK(settle(context) == 0);
            if (mode == 0) reference[2 * step + 1] = frame_hash(framebuffer);
            else {
                CHECK(frame_hash(framebuffer) == reference[2 * step + 1]);
                if (step >= 2) CHECK(flushed > 0 && flushed < WIDTH * HEIGHT / 2u);
            }
        }
        hatidart_ui_destroy(ui);
        esp32os_lvgl_screen_destroy(context, screen);
        esp32os_lvgl_destroy(context);
    }
    return 0;
}

static int compare_render_paths(bool physical)
{
    uint16_t *reference = malloc(sizeof(framebuffer));
    CHECK(reference != NULL);
    uint8_t rgb565[] = {0x00, 0xf8, 0xe0, 0x07, 0x1f, 0x00, 0xff, 0xff};
    uint8_t *xrgb = calloc(4u, 65532u);
    CHECK(xrgb != NULL);
    for (size_t y = 0; y < 4; ++y) {
        uint8_t *row = xrgb + y * 65532u;
        const uint8_t colors[] = {0x45, 0xa2, 0xe7, 0, 0x30, 0x20, 0x10, 0};
        memcpy(row, colors, sizeof(colors));
    }
    lv_image_dsc_t images[] = {
        {.header = {.magic = LV_IMAGE_HEADER_MAGIC, .cf = LV_COLOR_FORMAT_RGB565,
                    .w = 2, .h = 2, .stride = 4}, .data_size = sizeof(rgb565), .data = rgb565},
        {.header = {.magic = LV_IMAGE_HEADER_MAGIC, .cf = LV_COLOR_FORMAT_XRGB8888,
                    .w = 2, .h = 4, .stride = 65532}, .data_size = 4u * 65532u, .data = xrgb},
    };
    for (unsigned direct = 0; direct < (physical ? 3u : 2u); ++direct) {
        support_direct = !physical && direct != 0;
        support_native = physical && direct != 0;
        native_orientation = direct == 2 ? ESP32OS_SCANOUT_LANDSCAPE_RIGHT : ESP32OS_SCANOUT_LANDSCAPE_LEFT;
        memset(framebuffer, 0, sizeof(framebuffer));
        esp32os_lvgl *context = NULL;
        lv_obj_t *screen = NULL;
        uint32_t before_legacy = legacy_draws, before_blend = blend_draws;
        CHECK((support_native ? esp32os_lvgl_create_native(&api, "Parity", 6, &context) :
               esp32os_lvgl_create_direct(&api, "Parity", 6, 0, &context)) == 0);
        CHECK(esp32os_lvgl_dimensions(context) == ((uint32_t)WIDTH << 16 | HEIGHT));
        CHECK(esp32os_lvgl_screen_create(context, &screen) == 0);
        CHECK(esp32os_lvgl_scene_clear(context, screen) == 0);
        CHECK(esp32os_lvgl_scene_rect(context, screen, 10, 10, 100, 80, 8, 0x18437c) == 0);
        CHECK(esp32os_lvgl_scene_label_box(context, screen, 120, 15, 400, 26, 0xffffff,
                                          14, 0, 0, "Native framebuffer parity", 25) == 0);
        CHECK(esp32os_lvgl_scene_rect(context, screen, WIDTH - 13, HEIGHT - 19, 11, 17, 0, 0xff00ff) == 0);
        CHECK(esp32os_lvgl_scene_value_control(context, screen, 0, 20, 120, 120, 120,
                                              0xffb84d, 0x777777, 630) == 0);
        for (unsigned i = 0; i < 2; ++i) {
            lv_obj_t *object = lv_image_create(screen);
            CHECK(object != NULL);
            lv_image_set_src(object, &images[i]);
            lv_obj_set_pos(object, 30 + 8 * (int32_t)i, 30);
            lv_obj_set_style_image_opa(object, 123, 0);
        }
        CHECK(esp32os_lvgl_screen_show(context, screen) == 0);
        uint64_t before_clock_calls = clock_calls;
        CHECK(settle(context) == 0);
        CHECK(!support_native || clock_calls - before_clock_calls < 200);
        CHECK(!support_native || native_draw_time_unmeasured);
        if (support_native) {
            CHECK(legacy_draws == before_legacy && blend_draws == before_blend);
            uint32_t presents = native_presents, cancels = native_cancels;
            native_busy_acquires = 2;
            CHECK(settle(context) == 0);
            CHECK(native_busy_acquires == 0);
            CHECK(native_presents == presents && native_cancels > cancels);
        }
        if (direct == 0) memcpy(reference, framebuffer, sizeof(framebuffer));
        else {
            for (size_t i = 0; i < WIDTH * HEIGHT; ++i) {
                if (framebuffer[i] != reference[i]) {
                    fprintf(stderr, "render mismatch at %zu,%zu: %04x != %04x\n",
                            i % WIDTH, i / WIDTH, framebuffer[i], reference[i]);
                    free(reference);
                    free(xrgb);
                    return 1;
                }
            }
            if (physical) {
                lv_obj_t *nested = NULL;
                CHECK(esp32os_lvgl_screen_create(context, &nested) == 0);
                CHECK(esp32os_lvgl_scene_clear(context, nested) == 0);
                CHECK(esp32os_lvgl_scene_rect(context, nested, 3, 7, 11, 13, 0, 0x00ff00) == 0);
                CHECK(esp32os_lvgl_screen_show(context, nested) == 0);
                CHECK(settle(context) == 0);
                CHECK(framebuffer[7 * WIDTH + 3] == 0x07e0);
                CHECK(esp32os_lvgl_screen_show(context, screen) == 0);
                CHECK(settle(context) == 0);
                CHECK(memcmp(reference, framebuffer, sizeof(framebuffer)) == 0);
                esp32os_lvgl_screen_destroy(context, nested);
            }
        }
        esp32os_lvgl_screen_destroy(context, screen);
        esp32os_lvgl_destroy(context);
        CHECK(!native_entered && !native_live && !native_invalid_free);
    }
    if (!physical) CHECK(large_stride_chunks >= 4);
    free(reference);
    free(xrgb);
    return 0;
}

int main(int argc, char **argv)
{
    if (argc > 1 && strcmp(argv[1], "native") == 0) {
        CHECK(compare_incremental_frames() == 0);
        CHECK(compare_dart_updates() == 0);
        CHECK(compare_render_paths(true) == 0);
        support_native = true;
        esp32os_lvgl *native = NULL;
        uint32_t enters = native_enters;
        native_bad_descriptor = true;
        CHECK(esp32os_lvgl_create_native(&api, "Invalid", 7, &native) == -33 && native == NULL);
        CHECK(native_enters == enters);
        native_bad_descriptor = false;
        native_busy_acquires = 2001;
        CHECK(esp32os_lvgl_create_native(&api, "Pinned", 6, &native) == ESP32OS_IPC_TIMEOUT && native == NULL);
        CHECK(!native_entered && !native_live && !native_invalid_free);
        native_busy_acquires = 0;
        CHECK(esp32os_lvgl_create_native(&api, "Failure", 7, &native) == 0);
        uint32_t presents = native_presents;
        uint64_t confirmed = frame_hash(native_frames[native_scanning]);
        draw_error = -38;
        esp32os_event output;
        CHECK(esp32os_lvgl_run_once(native, 0, &output) == -38);
        CHECK(native_presents == presents && frame_hash(native_frames[native_scanning]) == confirmed);
        esp32os_lvgl_destroy(native);
        CHECK(!native_entered && !native_live && !native_invalid_free);
        CHECK(native_presents >= 2 && native_cancels > 0 && native_enters == enters + 2);
        puts("Physical native rendering, both orientations, rebind/cancel and failure parity passed");
        return 0;
    }
    support_direct = argc > 1 && strcmp(argv[1], "direct") == 0;
    esp32os_lvgl *context = NULL;
    lv_obj_t *screen = NULL;
    CHECK(esp32os_lvgl_create_direct(&api, "Scene test", 10, 0, &context) == 0);
    CHECK(esp32os_lvgl_set_redraw_timeout(context, 60000) == ESP32OS_UNSUPPORTED);
    support_redraw_timeout = true;
    CHECK(esp32os_lvgl_set_redraw_timeout(context, 60000) == 0 && redraw_timeout_ms == 60000);
    CHECK(esp32os_lvgl_set_redraw_timeout(context, 0) == 0 && redraw_timeout_ms == 0);
    lv_display_add_event_cb(lv_display_get_default(), record_flush, LV_EVENT_FLUSH_START, NULL);
    lv_display_add_event_cb(lv_display_get_default(), record_refresh, LV_EVENT_ALL, NULL);
    CHECK(esp32os_lvgl_screen_create(context, &screen) == 0);
    CHECK(esp32os_lvgl_scene_clear(context, screen) == 0);
    CHECK(esp32os_lvgl_screen_show(context, screen) == 0);
    CHECK(esp32os_lvgl_scene_group_begin(context, screen, 0, 20, 20, 100, 100) == 0);
    CHECK(esp32os_lvgl_scene_button(context, screen, 0, 0, 100, 100, 42, 0x00ff00, "", 0) == 0);
    CHECK(esp32os_lvgl_scene_group_present(context, screen) == 0);
    CHECK(esp32os_lvgl_scene_group_begin(context, screen, 1, 70, 20, 100, 100) == 0);
    CHECK(esp32os_lvgl_scene_rect(context, screen, 0, 0, 100, 100, 0, 0x0000ff) == 0);
    CHECK(esp32os_lvgl_scene_group_present(context, screen) == 0);
    CHECK(esp32os_lvgl_scene_group_begin(context, screen, 3, 1000, 100, 200, 40) == 0);
    CHECK(esp32os_lvgl_scene_button(context, screen, 0, 0, 200, 40, 99, 0x536579, "Back", 4) == 0);
    CHECK(esp32os_lvgl_scene_group_present(context, screen) == 0);
    uint8_t image_data[8 * 8 * 4];
    for (size_t i = 0; i < sizeof(image_data); i += 4) {
        image_data[i] = 0x45; image_data[i + 1] = 0xa2;
        image_data[i + 2] = 0xe7; image_data[i + 3] = 0;
    }
    lv_image_dsc_t image = {
        .header = {.magic = LV_IMAGE_HEADER_MAGIC, .cf = LV_COLOR_FORMAT_XRGB8888,
                   .w = 8, .h = 8, .stride = 32},
        .data_size = sizeof(image_data), .data = image_data,
    };
    lv_obj_t *image_object = lv_image_create(screen);
    CHECK(image_object != NULL);
    lv_image_set_src(image_object, &image);
    lv_obj_set_pos(image_object, 1250, 100);
    CHECK(settle(context) == 0);
    CHECK(framebuffer[103 * WIDTH + 1253] == 0xe508);
    CHECK(!support_direct || xrgb_draws > 0);
    uint32_t idle_ready = ready_count;
    CHECK(settle(context) == 0);
    CHECK(ready_count == idle_ready);
    uint32_t bright_label_pixels = 0;
    for (uint32_t y = 100; y < 140; ++y)
        for (uint32_t x = 1000; x < 1200; ++x)
            if (framebuffer[y * WIDTH + x] == 0xffff) ++bright_label_pixels;
    CHECK(bright_label_pixels > 10);
    uint32_t id = 0;
    CHECK(framebuffer[35 * WIDTH + 85] == 0x001f);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 85, .y = 35, .buttons = 1};
    CHECK(settle(context) == 0);
#ifdef ESP32OS_TOUCH_EVENTS
    CHECK(trace_presses == 1 && trace_renders > 0);
#endif
    CHECK(framebuffer[35 * WIDTH + 85] != 0x001f);
    CHECK(esp32os_lvgl_take_click(context, &id) == 0);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 85, .y = 35, .buttons = 0};
    CHECK(settle(context) == 0);
#ifdef ESP32OS_TOUCH_EVENTS
    CHECK(trace_releases == 1);
#endif
    CHECK(framebuffer[35 * WIDTH + 85] == 0x001f);
    CHECK(esp32os_lvgl_take_click(context, &id) == 1 && id == 42);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 85, .y = 35, .buttons = 1};
    CHECK(settle(context) == 0);
    CHECK(framebuffer[35 * WIDTH + 85] != 0x001f);
    CHECK(esp32os_lvgl_screen_show(context, screen) == 0);
    CHECK(settle(context) == 0);
    CHECK(framebuffer[35 * WIDTH + 85] == 0x001f);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 85, .y = 35, .buttons = 0};
    CHECK(settle(context) == 0);
    CHECK(esp32os_lvgl_take_click(context, &id) == 0);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 35, .y = 35, .buttons = 1};
    CHECK(settle(context) == 0);
    flushed = 0;
    CHECK(esp32os_lvgl_scene_group_begin(context, screen, 0, 20, 20, 100, 100) == 0);
    CHECK(esp32os_lvgl_scene_rect(context, screen, 0, 0, 100, 100, 0, 0xff0000) == 0);
    CHECK(esp32os_lvgl_scene_group_present(context, screen) == 0);
    CHECK(settle(context) == 0);
    printf("100x100 tile update flushed %llu pixels\n", (unsigned long long)flushed);
    CHECK(flushed <= 20000);
    CHECK(framebuffer[35 * WIDTH + 35] == 0xf800);
    CHECK(framebuffer[35 * WIDTH + 85] == 0x001f);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 35, .y = 35, .buttons = 0};
    CHECK(settle(context) == 0);
    CHECK(esp32os_lvgl_take_click(context, &id) == 0);
    CHECK(esp32os_lvgl_scene_group_begin(context, screen, 0, 360, 110, 560, 650) == 0);
    CHECK(esp32os_lvgl_scene_rect(context, screen, 0, 0, 560, 650, 0, 0xff0000) == 0);
    CHECK(esp32os_lvgl_scene_group_present(context, screen) == 0);
    CHECK(esp32os_lvgl_scene_group_begin(context, screen, 2, 0, 770, WIDTH, 30) == 0);
    CHECK(esp32os_lvgl_scene_rect(context, screen, 0, 0, WIDTH, 30, 0, 0xff0000) == 0);
    CHECK(esp32os_lvgl_scene_group_present(context, screen) == 0);
    CHECK(settle(context) == 0);
    flushed = 0;
    CHECK(esp32os_lvgl_scene_group_begin(context, screen, 2, 0, 770, WIDTH, 30) == 0);
    CHECK(esp32os_lvgl_scene_rect(context, screen, 0, 0, WIDTH, 30, 0, 0x00ff00) == 0);
    CHECK(esp32os_lvgl_scene_group_present(context, screen) == 0);
    CHECK(settle(context) == 0);
    printf("Climate status update flushed %llu pixels\n", (unsigned long long)flushed);
    CHECK(flushed <= 60000);
    CHECK(framebuffer[780 * WIDTH + 640] == 0x07e0);
    CHECK(framebuffer[400 * WIDTH + 640] == 0xf800);
    flushed = 0;
    CHECK(esp32os_lvgl_scene_group_begin(context, screen, 0, 360, 110, 560, 650) == 0);
    CHECK(esp32os_lvgl_scene_rect(context, screen, 0, 0, 560, 650, 0, 0x0000ff) == 0);
    CHECK(esp32os_lvgl_scene_button(context, screen, 0, 0, 560, 650, 77, 0x0000ff, "", 0) == 0);
    CHECK(esp32os_lvgl_scene_value_control(context, screen, 0, 80, 129, 400, 400, 0xffb84d, 0x777777, 0) == 0);
    CHECK(esp32os_lvgl_scene_label_box(context, screen, 8, 355, 544, 20, 0xffffff,
                                      14, 1, 0, "12.0", 4) == 0);
    CHECK(esp32os_lvgl_scene_group_present(context, screen) == 0);
    CHECK(settle(context) == 0);
    printf("Climate dial update flushed %llu pixels, bounds (%d,%d)-(%d,%d)\n",
           (unsigned long long)flushed, min_x, min_y, max_x, max_y);
    CHECK(flushed <= 400000);
    CHECK(min_x == 360 && min_y == 110 && max_x == 920 && max_y == 760);
    CHECK(framebuffer[400 * WIDTH + 640] == 0x001f);
    CHECK(framebuffer[780 * WIDTH + 640] == 0x07e0);
    uint16_t label_before[544 * 20];
    for (uint32_t row = 0; row < 20; ++row)
        memcpy(label_before + row * 544, framebuffer + (465 + row) * WIDTH + 368, 544 * 2u);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 640, .y = 400, .buttons = 1};
    CHECK(settle(context) == 0);
    flushed = 0;
    CHECK(esp32os_lvgl_scene_control_preview(context, screen, 0, 80, 129, 500, 8, 355, "Preview 21.50", 13) == 0);
    CHECK(settle(context) == 0);
    printf("Held-touch target preview flushed %llu pixels\n", (unsigned long long)flushed);
    CHECK(flushed > 0 && flushed <= 544u * 450u);
    CHECK(framebuffer[259 * WIDTH + 640] == 0xffff);
    CHECK(framebuffer[566 * WIDTH + 513] != 0xffff);
    bool changed = false;
    for (uint32_t row = 0; row < 20; ++row)
        if (memcmp(label_before + row * 544, framebuffer + (465 + row) * WIDTH + 368, 544 * 2u) != 0)
            changed = true;
    CHECK(changed);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 640, .y = 400, .buttons = 0};
    CHECK(settle(context) == 0);
    CHECK(esp32os_lvgl_take_click(context, &id) == 1 && id == 77);
    CHECK(esp32os_lvgl_scene_control_preview(context, screen, 0, 80, 129, 1000, 9, 355, "Invalid", 7) ==
          ESP32OS_LVGL_INVALID);
    CHECK(settle(context) == 0);
    CHECK(framebuffer[259 * WIDTH + 640] == 0xffff);
    CHECK(esp32os_lvgl_scene_group_begin(context, screen, 4, 20, 200, 300, 100) == 0);
    CHECK(esp32os_lvgl_scene_value_control(context, screen, 1, 20, 20, 200, 12, 0x26a69a, 0x183b52, 0) == 0);
    CHECK(esp32os_lvgl_scene_label_box(context, screen, 230, 15, 60, 26, 0xffffff,
                                      14, 1, 0, "0%", 2) == 0);
    CHECK(esp32os_lvgl_scene_group_present(context, screen) == 0);
    CHECK(settle(context) == 0);
    CHECK(framebuffer[226 * WIDTH + 40] == 0xffff);
    CHECK(esp32os_lvgl_scene_control_preview(context, screen, 4, 20, 20, 1000, 230, 15, "100%", 4) == 0);
    CHECK(settle(context) == 0);
    CHECK(framebuffer[226 * WIDTH + 240] == 0xffff);
    CHECK(framebuffer[226 * WIDTH + 40] != 0xffff);
    CHECK(esp32os_lvgl_scene_group_begin(context, screen, 5, 400, 200, 300, 180) == 0);
    CHECK(esp32os_lvgl_scene_button(context, screen, 0, 0, 300, 180, 123, 0x333333, "", 0) == 0);
    CHECK(esp32os_lvgl_scene_value_control(context, screen, 1, 20, 120, 200, 12, 0x26a69a, 0x183b52, 500) == 0);
    CHECK(esp32os_lvgl_scene_label_box(context, screen, 230, 115, 60, 26, 0xffffff,
                                      14, 1, 0, "50%", 3) == 0);
    CHECK(esp32os_lvgl_scene_feedback(context, screen, 2, 20, 120, 200, 12) == 0);
    CHECK(esp32os_lvgl_scene_feedback(context, screen, 0, 30, 30, 40, 40) == 0);
    CHECK(esp32os_lvgl_scene_feedback(context, screen, 0, 20, 120, 40, 20) == 0);
    CHECK(esp32os_lvgl_scene_group_present(context, screen) == 0);
    CHECK(settle(context) == 0);
    lv_obj_t *overlay = lv_obj_get_child(lv_display_get_layer_top(lv_display_get_default()), 0);
    lv_area_t marked;
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 520, .y = 326, .buttons = 1};
    CHECK(settle(context) == 0);
    CHECK(!lv_obj_has_flag(overlay, LV_OBJ_FLAG_HIDDEN));
    lv_obj_get_coords(overlay, &marked);
    CHECK(lv_area_get_width(&marked) == 20 && marked.x1 >= 508 && marked.x2 <= 530);
    CHECK(esp32os_lvgl_scene_control_preview(context, screen, 5, 20, 120, 800, 230, 115, "80%", 3) == 0);
    CHECK(settle(context) == 0);
    lv_obj_get_coords(overlay, &marked);
    CHECK(marked.x1 >= 568 && marked.x2 <= 590);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 580, .y = 326, .buttons = 0};
    CHECK(settle(context) == 0);
    CHECK(lv_obj_has_flag(overlay, LV_OBJ_FLAG_HIDDEN));
    CHECK(esp32os_lvgl_take_click(context, &id) == 1 && id == 123);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 450, .y = 326, .buttons = 1};
    CHECK(settle(context) == 0);
    lv_obj_get_coords(overlay, &marked);
    CHECK(!lv_obj_has_flag(overlay, LV_OBJ_FLAG_HIDDEN) && lv_area_get_width(&marked) == 220);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 450, .y = 326, .buttons = 0};
    CHECK(settle(context) == 0);
    CHECK(esp32os_lvgl_take_click(context, &id) == 1 && id == 123);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 440, .y = 240, .buttons = 1};
    CHECK(settle(context) == 0);
    lv_obj_get_coords(overlay, &marked);
    CHECK(!lv_obj_has_flag(overlay, LV_OBJ_FLAG_HIDDEN) && lv_area_get_width(&marked) == 40);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 440, .y = 240, .buttons = 0};
    CHECK(settle(context) == 0);
    CHECK(esp32os_lvgl_take_click(context, &id) == 1 && id == 123);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 650, .y = 250, .buttons = 1};
    CHECK(settle(context) == 0);
    lv_obj_get_coords(overlay, &marked);
    CHECK(!lv_obj_has_flag(overlay, LV_OBJ_FLAG_HIDDEN) && lv_area_get_width(&marked) == 300);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 650, .y = 250, .buttons = 0};
    CHECK(settle(context) == 0);
    CHECK(esp32os_lvgl_take_click(context, &id) == 1 && id == 123);
    CHECK(esp32os_lvgl_scene_group_begin(context, screen, 6, 800, 200, 100, 100) == 0);
    CHECK(esp32os_lvgl_scene_button(context, screen, 0, 0, 100, 100, 124, 0x333333, "", 0) == 0);
    CHECK(esp32os_lvgl_scene_feedback(context, screen, 1, 0, 0, 100, 100) == 0);
    CHECK(esp32os_lvgl_scene_group_present(context, screen) == 0);
    CHECK(settle(context) == 0);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 850, .y = 250, .buttons = 1};
    CHECK(settle(context) == 0);
    CHECK(lv_obj_has_flag(overlay, LV_OBJ_FLAG_HIDDEN));
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 850, .y = 250, .buttons = 0};
    CHECK(settle(context) == 0);
    CHECK(esp32os_lvgl_take_click(context, &id) == 1 && id == 124);
    CHECK(esp32os_lvgl_scene_group_begin(context, screen, 7, 950, 300, 240, 150) == 0);
    CHECK(esp32os_lvgl_scene_value_control(context, screen, 1, 20, 50, 180, 12, 0x26a69a, 0x183b52, 500) == 0);
    CHECK(esp32os_lvgl_scene_feedback(context, screen, 2, 20, 50, 180, 12) == 0);
    CHECK(esp32os_lvgl_scene_group_present(context, screen) == 0);
    CHECK(settle(context) == 0);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 1060, .y = 356, .buttons = 1};
    CHECK(settle(context) == 0);
    CHECK(!lv_obj_has_flag(overlay, LV_OBJ_FLAG_HIDDEN));
    lv_obj_get_coords(overlay, &marked);
    CHECK(lv_area_get_width(&marked) == 20);
    CHECK(esp32os_lvgl_scene_group_begin(context, screen, 7, 950, 300, 240, 150) == 0);
    CHECK(esp32os_lvgl_scene_group_present(context, screen) == 0);
    CHECK(settle(context) == 0);
    CHECK(lv_obj_has_flag(overlay, LV_OBJ_FLAG_HIDDEN));
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 1060, .y = 356, .buttons = 0};
    CHECK(settle(context) == 0);
    CHECK(esp32os_lvgl_take_click(context, &id) == 0);
    CHECK(esp32os_lvgl_scene_group_begin(context, screen, 8, 100, 400, 220, 220) == 0);
    CHECK(esp32os_lvgl_scene_button(context, screen, 0, 0, 220, 220, 125, 0x333333, "", 0) == 0);
    CHECK(esp32os_lvgl_scene_value_control(context, screen, 0, 10, 10, 200, 200, 0xffb84d, 0x777777, 500) == 0);
    CHECK(esp32os_lvgl_scene_feedback(context, screen, 3, 10, 10, 200, 200) == 0);
    CHECK(esp32os_lvgl_scene_feedback(context, screen, 2, 10, 10, 200, 200) == ESP32OS_LVGL_INVALID);
    CHECK(esp32os_lvgl_scene_group_present(context, screen) == 0);
    CHECK(settle(context) == 0);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 210, .y = 420, .buttons = 1};
    CHECK(settle(context) == 0);
    lv_obj_get_coords(overlay, &marked);
    CHECK(!lv_obj_has_flag(overlay, LV_OBJ_FLAG_HIDDEN) && lv_area_get_width(&marked) == 30);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 210, .y = 420, .buttons = 0};
    CHECK(settle(context) == 0);
    CHECK(esp32os_lvgl_take_click(context, &id) == 1 && id == 125);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 120, .y = 510, .buttons = 1};
    CHECK(settle(context) == 0);
    lv_obj_get_coords(overlay, &marked);
    CHECK(!lv_obj_has_flag(overlay, LV_OBJ_FLAG_HIDDEN) && lv_area_get_width(&marked) == 200);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 120, .y = 510, .buttons = 0};
    CHECK(settle(context) == 0);
    CHECK(esp32os_lvgl_take_click(context, &id) == 1 && id == 125);
    CHECK(max_draws_per_redraw > 0);
    esp32os_lvgl_screen_destroy(context, screen);
    esp32os_lvgl_destroy(context);
    support_rgb565 = false;
    CHECK(esp32os_lvgl_create_direct(&api, "Scene test", 10, 0, &context) == -34 && context == NULL);
    support_rgb565 = true;
    CHECK(esp32os_lvgl_create_direct(&api, "Scene test", 10, 0, &context) == 0);
    lv_display_add_event_cb(lv_display_get_default(), record_flush, LV_EVENT_FLUSH_START, NULL);
    lv_display_add_event_cb(lv_display_get_default(), record_refresh, LV_EVENT_ALL, NULL);
    draw_error = -38;
    uint64_t before_failure = flushed;
    esp32os_event output;
    CHECK(esp32os_lvgl_run_once(context, 0, &output) == -38);
    CHECK(flushed == before_failure);
    CHECK(refresh_count > 0 && multi_flush_refreshes > 0 && !invalid_ready_count);
    CHECK(support_direct ? (blend_draws > 0 && legacy_draws == 0) : (legacy_draws > 0 && blend_draws == 0));
    esp32os_lvgl_destroy(context);
    if (support_direct) {
        draw_error = 0;
        uint32_t previous_blends = blend_draws;
        uint32_t previous_legacy = legacy_draws;
        CHECK(esp32os_lvgl_create(&api, "Scene test", 10, 0, &context) == 0);
        CHECK(esp32os_lvgl_run_once(context, 0, &output) == 0);
        CHECK(legacy_draws > previous_legacy && blend_draws == previous_blends);
        esp32os_lvgl_destroy(context);
        CHECK(compare_render_paths(false) == 0);
    }
    puts("Native LVGL click, damage bounds and overlapping group order passed");
    return 0;
}
