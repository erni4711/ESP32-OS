#include "esp32os_app.h"

ESP32OS_APP_NOTE;

static uint32_t count;
/* Exercise pointer relocations as well as read-only data and zeroed BSS. */
static const char *volatile caption = "Stored native app";

static uint32_t length(const char *text)
{
    uint32_t len = 0;
    while (text[len]) {
        ++len;
    }
    return len;
}

static int32_t draw(const esp32os_api *api, const char *status)
{
    char number[11];
    uint32_t value = count;
    uint32_t offset = sizeof(number);
    do {
        number[--offset] = (char)('0' + value % 10);
        value /= 10;
    } while (value);
    int32_t result;
#define DRAW(call) do { result = (call); if (result < 0) return result; } while (0)
    DRAW(api->redraw(1));
    DRAW(api->window(24, 12, 380, 260, "Native counter", 14));
    DRAW(api->text(14, 14, 0x202020, caption, length(caption)));
    DRAW(api->text(14, 46, 0x202020, number + offset, (uint32_t)sizeof(number) - offset));
    DRAW(api->button(14, 80, 148, 48, 2, 0x3A7BD5));
    DRAW(api->text(30, 96, 0xFFFFFF, "Increment", 9));
    DRAW(api->button(176, 80, 148, 48, 3, 0xD0D0D0));
    DRAW(api->text(198, 96, 0x202020, "Save", 4));
    DRAW(api->text(14, 148, 0x303030, status, length(status)));
    DRAW(api->redraw(0));
#undef DRAW
    return 0;
}

int32_t esp32os_app_main(const esp32os_api *api, const char *arguments, uint32_t arguments_len)
{
    (void)arguments;
    (void)arguments_len;
    if (!api || api->abi_version != ESP32OS_APP_ABI || api->struct_size < ESP32OS_APP_BASE_API_SIZE) {
        return -33;
    }
    const char *status = "Tap Increment, then Save";
    int32_t read = api->file_read("count.bin", 9, 0, &count, sizeof(count));
    if (read == ESP32OS_NOT_FOUND) {
        count = 0;
    } else if (read < 0) {
        status = "Could not read saved count";
    } else if (read != sizeof(count)) {
        count = 0;
        status = "Saved count is incomplete";
    }
    int32_t result = draw(api, status);
    if (result < 0) {
        return result;
    }
    for (;;) {
        esp32os_event event;
        result = api->event(ESP32OS_WAIT_FOREVER, &event);
        if (result < 0) {
            return result;
        }
        if (event.kind == ESP32OS_EVENT_BUTTON) {
            if (event.value == ESP32OS_BUTTON_CLOSE) {
                return 0;
            }
            if (event.value == 2) {
                ++count;
                status = "Count changed (not saved)";
            } else if (event.value == 3) {
                int32_t written = api->file_write("count.bin", 9, &count, sizeof(count));
                status = written == sizeof(count) ? "Saved to this app's data folder" : "Save failed - check storage";
            }
        }
        if (event.kind == ESP32OS_EVENT_REDRAW || event.kind == ESP32OS_EVENT_BUTTON) {
            result = draw(api, status);
            if (result < 0) {
                return result;
            }
        }
    }
}
