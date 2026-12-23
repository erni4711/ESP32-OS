#include "esp32os_lvgl.h"

ESP32OS_APP_NOTE;

int32_t esp32os_app_main(const esp32os_api *api, const char *arguments, uint32_t arguments_len)
{
    (void) arguments;
    (void) arguments_len;
    if (api == NULL || api->abi_version != ESP32OS_APP_ABI ||
        api->struct_size < sizeof(esp32os_api))
        return ESP32OS_LVGL_INVALID;

    esp32os_lvgl *context = NULL;
    int32_t status = esp32os_lvgl_create(api, "LVGL EApp", 9, 0, &context);
    if (status != 0) return status;

    lv_obj_t *label = NULL;
    status = esp32os_lvgl_label_create(context, 32, 32, "Count: 0", 8, &label);
    if (status != 0) {
        esp32os_lvgl_destroy(context);
        return status;
    }
    lv_obj_set_style_text_color(label, lv_color_hex(0x202020), LV_PART_MAIN);

    lv_obj_t *button = NULL;
    status = esp32os_lvgl_button_create(context, 32, 84, 220, 60, 2, "Increment", 9, &button);
    if (status != 0) {
        esp32os_lvgl_destroy(context);
        return status;
    }

    lv_obj_t *close_button = NULL;
    status = esp32os_lvgl_button_create(context, 32, 156, 220, 60, 1, "Close", 5, &close_button);
    if (status != 0) {
        esp32os_lvgl_destroy(context);
        return status;
    }

    uint32_t count = 0;
    uint32_t running = 1;
    while (running) {
        esp32os_event event;
        status = esp32os_lvgl_run_once(context, ESP32OS_WAIT_FOREVER, &event);
        if (status != 0) break;
        if (event.kind == ESP32OS_EVENT_BUTTON && event.value == ESP32OS_BUTTON_CLOSE) {
            status = 0;
            break;
        }
        uint32_t id = 0;
        for (;;) {
            int32_t clicked = esp32os_lvgl_take_click(context, &id);
            if (clicked < 0) {
                status = clicked;
                break;
            }
            if (clicked == 0) break;
            if (id == 1) {
                status = 0;
                running = 0;
                break;
            }
            if (id == 2) {
                char text[24];
                static const char prefix[] = "Count: ";
                uint32_t offset = sizeof(text) - 1u;
                uint32_t value = ++count;
                do {
                    text[--offset] = (char) ('0' + value % 10u);
                    value /= 10u;
                } while (value != 0);
                uint32_t digits = (uint32_t) sizeof(text) - 1u - offset;
                uint32_t prefix_len = (uint32_t) sizeof(prefix) - 1u;
                offset -= prefix_len;
                for (uint32_t i = 0; i < prefix_len; ++i) text[offset + i] = prefix[i];
                text[offset + prefix_len + digits] = '\0';
                status = esp32os_lvgl_label_set_text(context, label, text + offset,
                                                     prefix_len + digits);
                if (status != 0) break;
            }
        }
        if (status != 0) break;
    }
    esp32os_lvgl_destroy(context);
    return status;
}
