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
static uint32_t image_buffers;
static bool support_frames = true, fail_image_allocation;
static int32_t present_error;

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
    if (flushed == 0) { min_x = WIDTH; min_y = HEIGHT; max_x = 0; max_y = 0; }
    if (x < min_x) min_x = x;
    if (y < min_y) min_y = y;
    if (x + (int32_t)w > max_x) max_x = x + (int32_t)w;
    if (y + (int32_t)h > max_y) max_y = y + (int32_t)h;
    for (uint32_t row = 0; row < h; ++row)
        memcpy(framebuffer + ((uint32_t)y + row) * WIDTH + (uint32_t)x,
               (const uint8_t *)pixels + row * stride, w * 2u);
    flushed += (uint64_t)w * h;
    return 0;
}
static int32_t draw(int32_t x, int32_t y, uint32_t w, uint32_t h, const void *pixels, uint32_t len)
{
    return copy_pixels(x, y, w, h, pixels, len, w * 2u);
}
static int32_t present(uint32_t w, uint32_t h, const void *pixels, uint32_t len,
                        int32_t x, int32_t y, uint32_t dirty_w, uint32_t dirty_h)
{
    if (present_error != 0) return present_error;
    if (w != WIDTH || h != HEIGHT || len != w * h * 2u || x < 0 || y < 0) return -33;
    uint32_t offset = ((uint32_t)y * w + (uint32_t)x) * 2u;
    if (offset >= len) return -33;
    return copy_pixels(x, y, dirty_w, dirty_h, (const uint8_t *)pixels + offset, len - offset, w * 2u);
}
static int32_t release(void *pointer) { free(pointer); return 0; }
static void *allocate(uint32_t size) { return malloc(size); }
static void *allocate_image(uint32_t size)
{
    if (fail_image_allocation) return NULL;
    void *buffer = malloc(size);
    if (buffer != NULL) ++image_buffers;
    return buffer;
}
static int32_t release_image(void *buffer)
{
    if (buffer == NULL || image_buffers == 0) return -33;
    --image_buffers;
    free(buffer);
    return 0;
}
static int32_t log_message(const char *text, uint32_t len) { (void)text; (void)len; return 0; }
static int32_t file_write(const char *name, uint32_t name_len, const void *data, uint32_t len)
{
    (void)name; (void)name_len; (void)data;
    return (int32_t)len;
}
static const esp32os_clock_v1 clock_api = {1, sizeof(esp32os_clock_v1), clock_now};
static const esp32os_rgb565_v2 rgb_api = {{2, sizeof(esp32os_rgb565_v2), draw}, present};
static const esp32os_image_buffer_v1 image_api = {1, sizeof(esp32os_image_buffer_v1), allocate_image, release_image};
static int32_t interface(uint32_t id, uint32_t version, const void **output)
{
    if (id == ESP32OS_CAP_CLOCK && version == 1) *output = &clock_api;
    else if (id == ESP32OS_CAP_RGB565 && version == 2 && support_frames) *output = &rgb_api;
    else if (id == ESP32OS_CAP_IMAGE_BUFFER && version == 1) *output = &image_api;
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

int main(void)
{
    esp32os_lvgl *context = NULL;
    lv_obj_t *screen = NULL;
    CHECK(esp32os_lvgl_create(&api, "Scene test", 10, 0, &context) == 0);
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
    CHECK(settle(context) == 0);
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
    CHECK(max_draws_per_redraw <= 1);
    esp32os_lvgl_screen_destroy(context, screen);
    esp32os_lvgl_destroy(context);
    CHECK(image_buffers == 0);
    support_frames = false;
    CHECK(esp32os_lvgl_create(&api, "Scene test", 10, 0, &context) == -34 && context == NULL);
    support_frames = true;
    fail_image_allocation = true;
    CHECK(esp32os_lvgl_create(&api, "Scene test", 10, 0, &context) == ESP32OS_LVGL_NO_MEMORY && context == NULL);
    CHECK(image_buffers == 0);
    fail_image_allocation = false;
    CHECK(esp32os_lvgl_create(&api, "Scene test", 10, 0, &context) == 0);
    present_error = -38;
    uint64_t before_failure = flushed;
    esp32os_event output;
    CHECK(esp32os_lvgl_run_once(context, 0, &output) == -38);
    CHECK(flushed == before_failure);
    esp32os_lvgl_destroy(context);
    CHECK(image_buffers == 0);
    puts("Native LVGL click, damage bounds and overlapping group order passed");
    return 0;
}
