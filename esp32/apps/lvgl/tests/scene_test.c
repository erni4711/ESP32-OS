#include "esp32os_lvgl.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define WIDTH 1280u
#define HEIGHT 800u
#define CHECK(expression) do { if (!(expression)) { \
    fprintf(stderr, "FAIL line %d: %s\n", __LINE__, #expression); return 1; \
} } while (0)

static uint64_t now;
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

static uint64_t clock_now(void) { return now; }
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
static int32_t release(void *pointer) { free(pointer); return 0; }
static void *allocate(uint32_t size) { return malloc(size); }
static int32_t log_message(const char *text, uint32_t len) { (void)text; (void)len; return 0; }
static int32_t file_write(const char *name, uint32_t name_len, const void *data, uint32_t len)
{
    (void)name; (void)name_len; (void)data;
    return (int32_t)len;
}
static const esp32os_clock_v1 clock_api = {1, sizeof(esp32os_clock_v1), clock_now};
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
    else if (id == ESP32OS_CAP_RGB565 && version == 1 && support_rgb565) *output = &rgb_api;
    else if (id == ESP32OS_CAP_RGB565 && version == 3 && support_rgb565 && support_direct) *output = &rgb_api_v3;
    else if (id == ESP32OS_CAP_PARTIAL_REDRAW && version == 2 && support_redraw_timeout) *output = &redraw_api;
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

static int compare_render_paths(void)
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
    for (unsigned direct = 0; direct < 2; ++direct) {
        support_direct = direct != 0;
        memset(framebuffer, 0, sizeof(framebuffer));
        esp32os_lvgl *context = NULL;
        lv_obj_t *screen = NULL;
        CHECK(esp32os_lvgl_create_direct(&api, "Parity", 6, 0, &context) == 0);
        CHECK(esp32os_lvgl_screen_create(context, &screen) == 0);
        CHECK(esp32os_lvgl_scene_clear(context, screen) == 0);
        CHECK(esp32os_lvgl_scene_rect(context, screen, 10, 10, 100, 80, 8, 0x18437c) == 0);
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
        CHECK(settle(context) == 0);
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
        }
        esp32os_lvgl_screen_destroy(context, screen);
        esp32os_lvgl_destroy(context);
    }
    CHECK(large_stride_chunks >= 4);
    free(reference);
    free(xrgb);
    return 0;
}

int main(int argc, char **argv)
{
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
    CHECK(framebuffer[35 * WIDTH + 85] != 0x001f);
    CHECK(esp32os_lvgl_take_click(context, &id) == 0);
    pending = (esp32os_event){.kind = ESP32OS_EVENT_POINTER, .x = 85, .y = 35, .buttons = 0};
    CHECK(settle(context) == 0);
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
        CHECK(compare_render_paths() == 0);
    }
    puts("Native LVGL click, damage bounds and overlapping group order passed");
    return 0;
}
