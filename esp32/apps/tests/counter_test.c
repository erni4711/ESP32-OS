#include "esp32os_app.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>

static uint32_t saved_count;
static int has_save, step, frames, number_seen, save_error, save_error_seen;

static int32_t window(int32_t x, int32_t y, uint32_t w, uint32_t h, const char *title, uint32_t len)
{
    assert(x == 24 && y == 12 && w == 380 && h == 260);
    assert(len == strlen("Native counter") && !memcmp(title, "Native counter", len));
    return 0;
}

static int32_t redraw(uint32_t begin)
{
    if (!begin) ++frames;
    return 0;
}

static int32_t text(int32_t x, int32_t y, uint32_t color, const char *value, uint32_t len)
{
    (void)color;
    if (x == 14 && y == 46) {
        assert(len == 1 && value[0] >= '0' && value[0] <= '9');
        number_seen = value[0] - '0';
    }
    if (x == 14 && y == 148 && len == strlen("Save failed - check storage") &&
        !memcmp(value, "Save failed - check storage", len)) {
        save_error_seen = 1;
    }
    return 0;
}

static int32_t button(int32_t x, int32_t y, uint32_t w, uint32_t h, uint32_t id, uint32_t color)
{
    (void)x; (void)y; (void)color;
    assert(w == 148 && h == 48 && (id == 2 || id == 3));
    return 0;
}

static int32_t event(uint32_t timeout, esp32os_event *output)
{
    assert(timeout == ESP32OS_WAIT_FOREVER);
    *output = (esp32os_event){.kind = ESP32OS_EVENT_BUTTON, .value = ++step == 1 ? 2 : step == 2 ? 3 : 1};
    return 0;
}

static int32_t read_file(const char *name, uint32_t len, uint32_t offset, void *buffer, uint32_t capacity)
{
    assert(len == 9 && !memcmp(name, "count.bin", 9) && offset == 0 && capacity == 4);
    if (!has_save) return ESP32OS_NOT_FOUND;
    memcpy(buffer, &saved_count, 4);
    return 4;
}

static int32_t write_file(const char *name, uint32_t len, const void *buffer, uint32_t size)
{
    assert(len == 9 && !memcmp(name, "count.bin", 9) && size == 4);
    if (save_error) return -9;
    memcpy(&saved_count, buffer, 4);
    has_save = 1;
    return 4;
}

int main(void)
{
    esp32os_api api = {
        .abi_version = ESP32OS_APP_ABI, .struct_size = sizeof(api),
        .window = window, .redraw = redraw, .text = text, .button = button,
        .event = event, .file_read = read_file, .file_write = write_file
    };
    assert(sizeof(esp32os_event) == 20);
    api.struct_size = ESP32OS_APP_BASE_API_SIZE;
    for (int run = 1; run <= 2; ++run) {
        step = 0;
        assert(esp32os_app_main(&api, "", 0) == 0);
        assert(saved_count == (uint32_t)run && number_seen == run);
    }
    api.struct_size = sizeof(api);
    assert(frames == 6);
    save_error = 1;
    step = 0;
    assert(esp32os_app_main(&api, "", 0) == 0);
    assert(saved_count == 2 && number_seen == 3 && save_error_seen);
    api.abi_version = 2;
    assert(esp32os_app_main(&api, "", 0) == -33);
    puts("Counter GUI, events, persistence, failed save and ABI checks passed");
    return 0;
}
