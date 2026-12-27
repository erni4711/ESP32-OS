#include "esp32os_lvgl.h"
#include "esp32os_lvgl_memory.h"
#include "draw/lv_draw_private.h"
#include "draw/sw/lv_draw_sw.h"
#include "draw/sw/blend/lv_draw_sw_blend_private.h"
#include "misc/lv_area_private.h"

#include <stddef.h>
#include <stdint.h>
#include <string.h>

#define ESP32OS_LVGL_MAX_TEXT 4096u
#define ESP32OS_LVGL_MAX_FLUSH_BYTES (64u * 1024u)
#define ESP32OS_LVGL_CLICK_QUEUE_SIZE 8u

typedef struct {
    uint32_t version;
    uint32_t struct_size;
    uint64_t (*monotonic_ns)(void);
} esp32os_lvgl_clock_v1;

typedef struct {
    lv_font_t font;
    const esp32os_api *api;
    const esp32os_font_metrics_v2 *metrics;
    void *handle;
} esp32os_lvgl_hati_font;

struct esp32os_lvgl {
    const esp32os_api *api;
    const esp32os_lvgl_clock_v1 *clock;
    const esp32os_rgb565_v1 *rgb565;
    const esp32os_rgb565_v3 *rgb565_direct;
    lv_display_t *display;
    lv_indev_t *pointer;
    lv_obj_t *base_screen;
    lv_obj_t *press_overlay;
    lv_obj_t *pressed_control;
    esp32os_lvgl_hati_font fonts[4];
    void *draw_buffer;
    void *lvgl_pool;
    uint32_t draw_buffer_size;
    uint32_t width;
    uint32_t height;
    int32_t flush_error;
    int32_t input_error;
    uint64_t flush_ns;
    uint64_t draw_ns;
    uint64_t flush_max_ns;
    uint64_t flush_pixels;
    uint32_t flush_count;
    uint32_t draw_count;
    uint32_t diagnostic_max_us;
    int32_t pointer_x;
    int32_t pointer_y;
    uint32_t clicks[ESP32OS_LVGL_CLICK_QUEUE_SIZE];
    uint8_t click_head;
    uint8_t click_count;
    bool lvgl_pool_requested;
    bool click_overflow;
    bool pointer_pressed;
    bool needs_full_redraw;
    bool blend_handler_registered;
};

static esp32os_lvgl *active_context;

static void pressed_control_event(lv_event_t *event);

static void clear_pressed_feedback(esp32os_lvgl *context)
{
    lv_obj_t *control = context->pressed_control;
    context->pressed_control = NULL;
    if (control != NULL)
        lv_obj_remove_event_cb_with_user_data(control, pressed_control_event, context);
    if (context->press_overlay != NULL)
        lv_obj_add_flag(context->press_overlay, LV_OBJ_FLAG_HIDDEN);
}

static void pressed_control_event(lv_event_t *event)
{
    esp32os_lvgl *context = lv_event_get_user_data(event);
    if (lv_event_get_target(event) != context->pressed_control) return;
    const lv_event_code_t code = lv_event_get_code(event);
    if (code == LV_EVENT_DELETE || code == LV_EVENT_PRESS_LOST) {
        if (code == LV_EVENT_DELETE) context->pressed_control = NULL;
        clear_pressed_feedback(context);
    }
}

static void press_overlay_deleted(lv_event_t *event)
{
    esp32os_lvgl *context = lv_event_get_user_data(event);
    context->press_overlay = NULL;
    clear_pressed_feedback(context);
}

static void pointer_feedback(lv_event_t *event)
{
    esp32os_lvgl *context = lv_event_get_user_data(event);
    const lv_event_code_t code = lv_event_get_code(event);
    if (code == LV_EVENT_RELEASED || code == LV_EVENT_INDEV_RESET) {
        clear_pressed_feedback(context);
    } else if (code == LV_EVENT_PRESSED) {
        clear_pressed_feedback(context);
        lv_obj_t *control = lv_event_get_param(event);
        if (control == NULL || lv_obj_get_parent(control) == NULL || context->press_overlay == NULL) return;
        lv_area_t bounds;
        lv_obj_get_coords(control, &bounds);
        if (lv_obj_add_event_cb(control, pressed_control_event, LV_EVENT_ALL, context) == NULL) {
            context->input_error = ESP32OS_LVGL_NO_MEMORY;
            return;
        }
        context->pressed_control = control;
        lv_obj_set_pos(context->press_overlay, bounds.x1, bounds.y1);
        lv_obj_set_size(context->press_overlay, lv_area_get_width(&bounds), lv_area_get_height(&bounds));
        lv_display_enable_invalidation(context->display, false);
        lv_obj_move_foreground(context->press_overlay);
        lv_display_enable_invalidation(context->display, true);
        lv_obj_remove_flag(context->press_overlay, LV_OBJ_FLAG_HIDDEN);
    }
}

void *esp32os_lvgl_memory_pool_allocate(size_t size)
{
    if (active_context == NULL || active_context->lvgl_pool == NULL ||
        active_context->lvgl_pool_requested || size != LV_MEM_SIZE)
        return NULL;
    active_context->lvgl_pool_requested = true;
    return active_context->lvgl_pool;
}

static uint32_t lvgl_tick_ms(void)
{
    return (uint32_t) (active_context->clock->monotonic_ns() / 1000000ULL);
}

static uint32_t bounded_u32(uint64_t value)
{
    return value > UINT32_MAX ? UINT32_MAX : (uint32_t) value;
}

static uint32_t elapsed_us(uint64_t start, uint64_t end)
{
    return bounded_u32((end >= start ? end - start : 0) / 1000u);
}

int32_t esp32os_lvgl_set_redraw_timeout(esp32os_lvgl *context, uint32_t timeout_ms)
{
    if (context == NULL) return ESP32OS_LVGL_INVALID;
    const void *table = NULL;
    int32_t status = context->api->get_interface(ESP32OS_CAP_PARTIAL_REDRAW, 2, &table);
    if (status != 0) return status < 0 ? status : ESP32OS_LVGL_INVALID;
    const esp32os_partial_redraw_v2 *redraw = table;
    if (redraw == NULL || redraw->base.version != 2 ||
        redraw->base.struct_size < sizeof(*redraw) || redraw->set_timeout_ms == NULL)
        return ESP32OS_LVGL_INVALID;
    return redraw->set_timeout_ms(timeout_ms);
}

static void pointer_read(lv_indev_t *indev, lv_indev_data_t *data)
{
    esp32os_lvgl *context = (esp32os_lvgl *) lv_indev_get_user_data(indev);
    data->point.x = context->pointer_x;
    data->point.y = context->pointer_y;
    data->state = context->pointer_pressed ? LV_INDEV_STATE_PRESSED : LV_INDEV_STATE_RELEASED;
}

static void direct_blend(lv_draw_task_t *task, const lv_draw_sw_blend_dsc_t *input);

static bool register_direct_blend(void)
{
    lv_draw_sw_custom_blend_handler_t handler = {LV_COLOR_FORMAT_RGB565, direct_blend};
    return lv_draw_sw_register_blend_handler(&handler);
}

static void direct_blend(lv_draw_task_t *task, const lv_draw_sw_blend_dsc_t *input)
{
    esp32os_lvgl *context = active_context;
    if (context->flush_error != 0) return;
    if (task->target_layer->draw_buf->data != context->draw_buffer) {
        if (!lv_draw_sw_unregister_blend_handler(LV_COLOR_FORMAT_RGB565)) {
            context->flush_error = ESP32OS_LVGL_INVALID;
            return;
        }
        context->blend_handler_registered = false;
        lv_draw_sw_blend(task, input);
        if (!register_direct_blend()) context->flush_error = ESP32OS_LVGL_NO_MEMORY;
        else context->blend_handler_registered = true;
        return;
    }

    lv_area_t area;
    if (!lv_area_intersect(&area, input->blend_area, &task->clip_area)) return;
    if (input->src_buf != NULL && input->src_area == NULL) {
        context->flush_error = ESP32OS_LVGL_INVALID;
        return;
    }
    if (input->src_buf != NULL && !lv_area_intersect(&area, &area, input->src_area)) return;
    if (input->src_buf != NULL && input->mask_area != NULL &&
        !lv_area_intersect(&area, &area, input->mask_area)) return;
    if (area.x1 < 0 || area.y1 < 0 || area.x2 >= (int32_t)context->width ||
        area.y2 >= (int32_t)context->height ||
        (input->src_buf != NULL &&
         ((input->src_color_format != LV_COLOR_FORMAT_RGB565 &&
           input->src_color_format != LV_COLOR_FORMAT_XRGB8888) ||
          input->blend_mode != LV_BLEND_MODE_NORMAL))) {
        context->flush_error = ESP32OS_UNSUPPORTED;
        return;
    }
    const uint32_t width = (uint32_t)lv_area_get_width(&area);
    const uint32_t pixel_bytes = input->src_color_format == LV_COLOR_FORMAT_XRGB8888 ? 4u : 2u;
    uint32_t remaining = (uint32_t)lv_area_get_height(&area);
    const uint8_t *source = NULL;
    uint32_t source_stride = 0;
    if (input->src_buf != NULL) {
        source_stride = input->src_stride;
        const uint64_t source_column = (uint64_t)((int64_t)area.x1 - input->src_area->x1) * pixel_bytes;
        const uint64_t source_row = (uint64_t)((int64_t)area.y1 - input->src_area->y1);
        if (source_column + (uint64_t)width * pixel_bytes > source_stride ||
            source_row > (SIZE_MAX - source_column) / source_stride) {
            context->flush_error = ESP32OS_LVGL_INVALID;
            return;
        }
        const size_t source_offset = (size_t)(source_row * source_stride + source_column);
        source = (const uint8_t *)input->src_buf +
                 (size_t)source_offset;
    }
    const uint8_t *mask = NULL;
    uint32_t mask_stride = 0;
    if (input->mask_buf != NULL && input->mask_res != LV_DRAW_SW_MASK_RES_FULL_COVER) {
        if (input->mask_area == NULL || input->mask_stride < 0 ||
            area.x1 < input->mask_area->x1 || area.y1 < input->mask_area->y1 ||
            area.x2 > input->mask_area->x2 || area.y2 > input->mask_area->y2) {
            context->flush_error = ESP32OS_LVGL_INVALID;
            return;
        }
        mask_stride = input->mask_stride != 0 ? (uint32_t)input->mask_stride :
                      (uint32_t)lv_area_get_width(input->mask_area);
        const uint64_t mask_column = (uint64_t)((int64_t)area.x1 - input->mask_area->x1);
        const uint64_t mask_row = (uint64_t)((int64_t)area.y1 - input->mask_area->y1);
        if (mask_column + width > mask_stride || mask_row > (SIZE_MAX - mask_column) / mask_stride) {
            context->flush_error = ESP32OS_LVGL_INVALID;
            return;
        }
        const size_t mask_offset = (size_t)(mask_row * mask_stride + mask_column);
        mask = input->mask_buf + (size_t)mask_offset;
    }
    if ((source != NULL && (source_stride < width * pixel_bytes || width * pixel_bytes > ESP32OS_LVGL_MAX_FLUSH_BYTES)) ||
        (mask != NULL && (mask_stride < width || width > ESP32OS_LVGL_MAX_FLUSH_BYTES))) {
        context->flush_error = ESP32OS_LVGL_INVALID;
        return;
    }
    uint32_t max_rows = remaining;
    if (source != NULL) {
        uint32_t rows = 1u + (ESP32OS_LVGL_MAX_FLUSH_BYTES - width * pixel_bytes) / source_stride;
        if (rows < max_rows) max_rows = rows;
    }
    if (mask != NULL) {
        uint32_t rows = 1u + (ESP32OS_LVGL_MAX_FLUSH_BYTES - width) / mask_stride;
        if (rows < max_rows) max_rows = rows;
    }
    int32_t y = area.y1;
    while (remaining != 0) {
        const uint32_t rows = remaining < max_rows ? remaining : max_rows;
        const esp32os_rgb565_blend request = {
            .x = area.x1, .y = y, .width = width, .height = rows,
            .format = source == NULL ? ESP32OS_RGB565_BLEND_COLOR :
                      pixel_bytes == 4u ? ESP32OS_RGB565_BLEND_XRGB8888 : ESP32OS_RGB565_BLEND_IMAGE,
            .color = source != NULL ? 0u : lv_color_to_u16(input->color), .opacity = input->opa,
            .pixels = source, .pixels_length = source != NULL ? (rows - 1u) * source_stride + width * pixel_bytes : 0u,
            .pixels_stride = source_stride,
            .mask = mask, .mask_length = mask != NULL ? (rows - 1u) * mask_stride + width : 0u,
            .mask_stride = mask_stride,
        };
        const uint64_t start = context->clock->monotonic_ns();
        int32_t status = context->rgb565_direct->blend(&request);
        const uint64_t end = context->clock->monotonic_ns();
        context->draw_ns += end >= start ? end - start : 0;
        ++context->draw_count;
        if (status != 0) {
            context->flush_error = status < 0 ? status : ESP32OS_LVGL_INVALID;
            return;
        }
        y += (int32_t)rows;
        remaining -= rows;
        if (remaining != 0) {
            if (source != NULL) source += (size_t)rows * source_stride;
            if (mask != NULL) mask += (size_t)rows * mask_stride;
        }
    }
}

static void flush_wait(lv_display_t *display)
{
    (void)display;
}

static void flush_display(lv_display_t *display, const lv_area_t *area, uint8_t *pixels)
{
    esp32os_lvgl *context = (esp32os_lvgl *) lv_display_get_user_data(display);
    const uint64_t flush_start = context->clock->monotonic_ns();
    const int32_t width_signed = area->x2 - area->x1 + 1;
    const int32_t height_signed = area->y2 - area->y1 + 1;
    if (context->flush_error != 0) goto ready;
    if (width_signed <= 0 || height_signed <= 0 || pixels == NULL ||
        area->x1 < 0 || area->y1 < 0 ||
        area->x2 >= (int32_t) context->width || area->y2 >= (int32_t) context->height) {
        context->flush_error = ESP32OS_LVGL_INVALID;
        goto ready;
    }

    const uint32_t width = (uint32_t) width_signed;
    const uint32_t row_bytes = width * 2u;
    if ((uint64_t)row_bytes * (uint32_t)height_signed > context->draw_buffer_size) {
        context->flush_error = ESP32OS_LVGL_INVALID;
        goto ready;
    }
    if (context->rgb565_direct == NULL) {
        const int32_t draw_status = context->rgb565->draw(
            area->x1, area->y1, width, (uint32_t)height_signed,
            pixels, row_bytes * (uint32_t)height_signed);
        if (draw_status != 0) {
            context->flush_error = draw_status < 0 ? draw_status : ESP32OS_LVGL_INVALID;
            goto ready;
        }
    }
    ++context->flush_count;
    context->flush_pixels += (uint64_t)width * (uint32_t)height_signed;
ready:
    if (lv_display_flush_is_last(display)) lv_display_flush_ready(display);
    const uint64_t flush_end = context->clock->monotonic_ns();
    const uint64_t elapsed = flush_end >= flush_start ? flush_end - flush_start : 0;
    context->flush_ns += elapsed;
    if (elapsed > context->flush_max_ns) context->flush_max_ns = elapsed;
}

static void queue_button_click(lv_event_t *event)
{
    if (active_context == NULL || lv_event_get_code(event) != LV_EVENT_CLICKED) return;
    esp32os_lvgl *context = active_context;
    if (context->click_count == ESP32OS_LVGL_CLICK_QUEUE_SIZE) {
        context->click_overflow = true;
        return;
    }
    const uint8_t index = (uint8_t) ((context->click_head + context->click_count) %
                                     ESP32OS_LVGL_CLICK_QUEUE_SIZE);
    context->clicks[index] = (uint32_t) (uintptr_t) lv_event_get_user_data(event);
    ++context->click_count;
}

static int32_t render(esp32os_lvgl *context, bool invalidate, bool acknowledge, uint32_t *next_delay)
{
    context->flush_ns = 0;
    context->draw_ns = 0;
    context->flush_max_ns = 0;
    context->flush_pixels = 0;
    context->flush_count = 0;
    context->draw_count = 0;
    const uint64_t begin_start = context->clock->monotonic_ns();
    int32_t status = context->api->redraw(1);
    const uint64_t begin_end = context->clock->monotonic_ns();
    if (status != 0) return status < 0 ? status : ESP32OS_LVGL_INVALID;
    if (acknowledge) {
        status = context->api->window(0, 0, 0, 0, "", 0);
        if (status < 0 || (uint32_t) status != (context->width << 16 | context->height)) {
            const int32_t end_status = context->api->redraw(0);
            if (end_status != 0) return end_status < 0 ? end_status : ESP32OS_LVGL_INVALID;
            return status < 0 ? status : ESP32OS_LVGL_INVALID;
        }
    }
    if (invalidate) lv_obj_invalidate(lv_display_get_screen_active(context->display));
    context->flush_error = 0;
    const uint64_t timer_start = context->clock->monotonic_ns();
    *next_delay = lv_timer_handler();
    const uint64_t timer_end = context->clock->monotonic_ns();
    if (context->rgb565_direct == NULL) {
        context->draw_ns = context->flush_ns;
        context->draw_count = context->flush_count;
    }
    const int32_t end_status = context->api->redraw(0);
    const uint64_t end_end = context->clock->monotonic_ns();
    int32_t log_status = 0;
    const uint32_t render_us = elapsed_us(begin_start, end_end);
    if (context->flush_count != 0 || render_us >= 100000u) {
        char message[256];
        const int length = lv_snprintf(
            message, sizeof(message),
            "LVGL timing: timer_us=%u flush_us=%u flush_max_us=%u flushes=%u draw_us=%u draws=%u pixels=%u begin_us=%u present_us=%u",
            (unsigned) elapsed_us(timer_start, timer_end),
            (unsigned) bounded_u32(context->flush_ns / 1000u),
            (unsigned) bounded_u32(context->flush_max_ns / 1000u),
            (unsigned) context->flush_count, (unsigned) bounded_u32(context->draw_ns / 1000u),
            (unsigned) context->draw_count, (unsigned) bounded_u32(context->flush_pixels),
            (unsigned) elapsed_us(begin_start, begin_end), (unsigned) elapsed_us(timer_end, end_end));
        if (length < 0 || (size_t) length >= sizeof(message)) log_status = ESP32OS_LVGL_INVALID;
        else {
            log_status = context->api->log(message, (uint32_t) length);
            /* [DEBUG-26touch] Preserve the slowest render without serial access. */
            if (render_us >= 100000u && render_us > context->diagnostic_max_us) {
                context->diagnostic_max_us = render_us;
                const int32_t written = context->api->file_write(
                    "render-diagnostic.txt", sizeof("render-diagnostic.txt") - 1u,
                    message, (uint32_t) length);
                if (written != length)
                    return written < 0 ? written : ESP32OS_LVGL_INVALID;
            }
        }
    }
    if (context->flush_error != 0) return context->flush_error;
    if (end_status != 0) return end_status < 0 ? end_status : ESP32OS_LVGL_INVALID;
    if (log_status != 0) return log_status < 0 ? log_status : ESP32OS_LVGL_INVALID;
    return 0;
}

static int32_t create_lvgl(const esp32os_api *api, const char *title, uint32_t title_len,
                           uint32_t buffer_lines, esp32os_lvgl **output, bool direct)
{
    if (output == NULL) return ESP32OS_LVGL_INVALID;
    *output = NULL;
    if (api == NULL || api->abi_version != ESP32OS_APP_ABI ||
        api->struct_size < sizeof(esp32os_api) || api->get_interface == NULL || api->log == NULL ||
        (title == NULL && title_len != 0) || title_len > 128u)
        return ESP32OS_LVGL_INVALID;
    if (active_context != NULL) return ESP32OS_LVGL_BUSY;

    const void *table = NULL;
    int32_t status = api->get_interface(ESP32OS_CAP_RGB565, 1, &table);
    if (status != 0) {
        static const char message[] = "LVGL requires RGB565 drawing; update ESP32-OS firmware";
        api->log(message, sizeof(message) - 1u);
        return status;
    }
    if (table == NULL || ((const uint32_t *) table)[0] != 1u ||
        ((const uint32_t *) table)[1] < sizeof(esp32os_rgb565_v1) ||
        ((const esp32os_rgb565_v1 *)table)->draw == NULL)
        return ESP32OS_LVGL_INVALID;
    const esp32os_rgb565_v1 *rgb565 = table;

    const esp32os_rgb565_v3 *rgb565_direct = NULL;
    if (direct) {
        table = NULL;
        status = api->get_interface(ESP32OS_CAP_RGB565, 3, &table);
        if (status == 0) {
            if (table == NULL || ((const uint32_t *)table)[0] != 3u ||
                ((const uint32_t *)table)[1] < sizeof(esp32os_rgb565_v3) ||
                ((const esp32os_rgb565_v3 *)table)->blend == NULL)
                return ESP32OS_LVGL_INVALID;
            rgb565_direct = table;
        } else if (status != ESP32OS_UNSUPPORTED) {
            return status < 0 ? status : ESP32OS_LVGL_INVALID;
        }
    }

    table = NULL;
    status = api->get_interface(ESP32OS_CAP_CLOCK, 1, &table);
    if (status != 0) return status;
    if (table == NULL || ((const uint32_t *) table)[0] != 1u ||
        ((const uint32_t *) table)[1] < sizeof(esp32os_lvgl_clock_v1))
        return ESP32OS_LVGL_INVALID;
    const esp32os_lvgl_clock_v1 *clock = (const esp32os_lvgl_clock_v1 *) table;

    esp32os_lvgl *context = (esp32os_lvgl *) api->alloc(sizeof(*context));
    if (context == NULL) return ESP32OS_LVGL_NO_MEMORY;
    for (size_t i = 0; i < sizeof(*context); ++i) ((uint8_t *) context)[i] = 0;
    context->api = api;
    context->clock = clock;
    context->rgb565 = rgb565;
    context->rgb565_direct = rgb565_direct;
    context->needs_full_redraw = true;

    status = api->redraw(1);
    if (status == 0) {
        status = api->window(0, 0, 0, 0, title, title_len);
        const int32_t end_status = api->redraw(0);
        if (status >= 0 && end_status != 0) status = end_status;
    }
    if (status <= 0) {
        api->free(context);
        return status < 0 ? status : ESP32OS_LVGL_INVALID;
    }

    const uint32_t dimensions = (uint32_t) status;
    context->width = dimensions >> 16;
    context->height = dimensions & 0xFFFFu;
    if (context->width == 0 || context->height == 0 ||
        context->width > 32767u || context->height > 32767u ||
        context->width * 2u > ESP32OS_LVGL_MAX_FLUSH_BYTES) {
        api->free(context);
        return ESP32OS_LVGL_INVALID;
    }

    if (buffer_lines == 0) buffer_lines = ESP32OS_LVGL_DEFAULT_BUFFER_LINES;
    const uint32_t max_lines = ESP32OS_LVGL_MAX_FLUSH_BYTES / (context->width * 2u);
    if (buffer_lines > ESP32OS_LVGL_MAX_BUFFER_LINES || buffer_lines > max_lines) {
        api->free(context);
        return ESP32OS_LVGL_INVALID;
    }
    context->draw_buffer_size = context->width * 2u * buffer_lines;
    context->draw_buffer = api->alloc(context->draw_buffer_size);
    if (context->draw_buffer == NULL) {
        api->free(context);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    context->lvgl_pool = api->alloc(LV_MEM_SIZE);
    if (context->lvgl_pool == NULL) {
        api->free(context->draw_buffer);
        api->free(context);
        return ESP32OS_LVGL_NO_MEMORY;
    }

    active_context = context;
    lv_init();
    if (!context->lvgl_pool_requested) {
        esp32os_lvgl_destroy(context);
        return ESP32OS_LVGL_INVALID;
    }
    lv_tick_set_cb(lvgl_tick_ms);
    context->display = lv_display_create((int32_t) context->width, (int32_t) context->height);
    if (context->display == NULL) {
        esp32os_lvgl_destroy(context);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    context->base_screen = lv_display_get_screen_active(context->display);
    lv_display_set_color_format(context->display, LV_COLOR_FORMAT_RGB565);
    lv_display_set_flush_cb(context->display, flush_display);
    lv_display_set_flush_wait_cb(context->display, flush_wait);
    lv_display_set_user_data(context->display, context);
    lv_display_set_buffers(context->display, context->draw_buffer, NULL,
                           context->draw_buffer_size, LV_DISPLAY_RENDER_MODE_PARTIAL);
    if (context->rgb565_direct != NULL) {
        if (!register_direct_blend()) {
            esp32os_lvgl_destroy(context);
            return ESP32OS_LVGL_NO_MEMORY;
        }
        context->blend_handler_registered = true;
    }

    context->pointer = lv_indev_create();
    if (context->pointer == NULL) {
        esp32os_lvgl_destroy(context);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    lv_indev_set_type(context->pointer, LV_INDEV_TYPE_POINTER);
    lv_indev_set_display(context->pointer, context->display);
    lv_indev_set_read_cb(context->pointer, pointer_read);
    lv_indev_set_user_data(context->pointer, context);
    context->press_overlay = lv_obj_create(lv_display_get_layer_top(context->display));
    if (context->press_overlay == NULL) {
        esp32os_lvgl_destroy(context);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    lv_obj_remove_style_all(context->press_overlay);
    lv_obj_remove_flag(context->press_overlay, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(context->press_overlay, LV_OBJ_FLAG_HIDDEN);
    lv_obj_set_style_bg_color(context->press_overlay, lv_color_hex(0xffffff), LV_PART_MAIN);
    lv_obj_set_style_bg_opa(context->press_overlay, LV_OPA_20, LV_PART_MAIN);
    lv_obj_set_style_border_color(context->press_overlay, lv_color_hex(0xffffff), LV_PART_MAIN);
    lv_obj_set_style_border_opa(context->press_overlay, LV_OPA_80, LV_PART_MAIN);
    lv_obj_set_style_border_width(context->press_overlay, 3, LV_PART_MAIN);
    lv_obj_set_style_radius(context->press_overlay, 12, LV_PART_MAIN);
    if (lv_obj_add_event_cb(context->press_overlay, press_overlay_deleted, LV_EVENT_DELETE, context) == NULL) {
        lv_obj_t *overlay = context->press_overlay;
        context->press_overlay = NULL;
        lv_obj_delete(overlay);
        esp32os_lvgl_destroy(context);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    lv_indev_add_event_cb(context->pointer, pointer_feedback, LV_EVENT_ALL, context);

    *output = context;
    return 0;
}

int32_t esp32os_lvgl_create(const esp32os_api *api, const char *title, uint32_t title_len,
                            uint32_t buffer_lines, esp32os_lvgl **output)
{
    return create_lvgl(api, title, title_len, buffer_lines, output, false);
}

int32_t esp32os_lvgl_create_direct(const esp32os_api *api, const char *title, uint32_t title_len,
                                   uint32_t buffer_lines, esp32os_lvgl **output)
{
    return create_lvgl(api, title, title_len, buffer_lines, output, true);
}

void esp32os_lvgl_destroy(esp32os_lvgl *context)
{
    if (context == NULL) return;
    if (context->pointer != NULL) lv_indev_delete(context->pointer);
    if (context->display != NULL) lv_display_delete(context->display);
    for (unsigned i = 0; i < 4; ++i) {
        if (context->fonts[i].handle != NULL) context->api->font_free(context->fonts[i].handle);
    }
    if (active_context == context) {
        if (context->blend_handler_registered)
            lv_draw_sw_unregister_blend_handler(LV_COLOR_FORMAT_RGB565);
        lv_deinit();
        active_context = NULL;
    }
    if (context->draw_buffer != NULL) context->api->free(context->draw_buffer);
    if (context->lvgl_pool != NULL) context->api->free(context->lvgl_pool);
    context->api->free(context);
}

int32_t esp32os_lvgl_run_once(esp32os_lvgl *context, uint32_t max_wait_ms, esp32os_event *output)
{
    if (context == NULL || output == NULL) return ESP32OS_LVGL_INVALID;
    uint32_t next_delay = 0;
    int32_t status = render(context, context->needs_full_redraw, false, &next_delay);
    if (status != 0) return status;
    if (context->input_error != 0) return context->input_error;
    context->needs_full_redraw = false;

    uint32_t timeout = max_wait_ms;
    if (next_delay < timeout) timeout = next_delay;
    status = context->api->event(timeout, output);
    if (status != 0) return status < 0 ? status : ESP32OS_LVGL_INVALID;

    context->needs_full_redraw = output->kind == ESP32OS_EVENT_REDRAW;
    if (output->kind == ESP32OS_EVENT_POINTER) {
        context->pointer_x = output->x;
        context->pointer_y = output->y;
        context->pointer_pressed = output->buttons != 0;
        lv_indev_read(context->pointer);
        if (context->input_error != 0) return context->input_error;
    }
    status = render(context, context->needs_full_redraw, context->needs_full_redraw, &next_delay);
    if (status == 0) context->needs_full_redraw = false;
    return status != 0 ? status : context->input_error;
}

int32_t esp32os_lvgl_screen_create(esp32os_lvgl *context, lv_obj_t **output)
{
    if (context == NULL || output == NULL) return ESP32OS_LVGL_INVALID;
    *output = lv_obj_create(NULL);
    return *output != NULL ? 0 : ESP32OS_LVGL_NO_MEMORY;
}

int32_t esp32os_lvgl_screen_show(esp32os_lvgl *context, lv_obj_t *screen)
{
    if (context == NULL || screen == NULL || lv_obj_get_display(screen) != context->display ||
        lv_obj_get_parent(screen) != NULL) return ESP32OS_LVGL_INVALID;
    context->pointer_pressed = false;
    clear_pressed_feedback(context);
    lv_indev_reset(context->pointer, NULL);
    context->click_head = 0;
    context->click_count = 0;
    context->click_overflow = false;
    lv_screen_load(screen);
    lv_obj_update_layout(screen);
    return 0;
}

void esp32os_lvgl_screen_destroy(esp32os_lvgl *context, lv_obj_t *screen)
{
    if (context == NULL || screen == NULL || screen == context->base_screen) return;
    if (lv_display_get_screen_active(context->display) == screen)
        (void) esp32os_lvgl_screen_show(context, context->base_screen);
    lv_obj_delete(screen);
}

uint32_t esp32os_lvgl_largest_free(esp32os_lvgl *context)
{
    if (context == NULL) return 0;
    lv_mem_monitor_t memory;
    lv_mem_monitor(&memory);
    return bounded_u32(memory.free_biggest_size);
}

static int32_t copy_text(const char *text, uint32_t text_len, char **copy)
{
    if ((text == NULL && text_len != 0) || text_len > ESP32OS_LVGL_MAX_TEXT)
        return ESP32OS_LVGL_INVALID;
    char *value = (char *) lv_malloc((size_t) text_len + 1u);
    if (value == NULL) return ESP32OS_LVGL_NO_MEMORY;
    for (uint32_t i = 0; i < text_len; ++i) {
        if (text[i] == '\0') {
            lv_free(value);
            return ESP32OS_LVGL_INVALID;
        }
        value[i] = text[i];
    }
    value[text_len] = '\0';
    *copy = value;
    return 0;
}

static bool valid_screen(esp32os_lvgl *context, lv_obj_t *screen)
{
    return context != NULL && screen != NULL && lv_obj_get_display(screen) == context->display &&
           lv_obj_get_parent(screen) == NULL;
}

#define SCENE_GROUPS 36u
typedef struct {
    lv_obj_t *groups[SCENE_GROUPS];
    lv_obj_t *pending;
    uint32_t slot;
} scene_groups;

static void scene_groups_delete(lv_event_t *event)
{
    lv_free(lv_event_get_user_data(event));
}

static scene_groups *scene_groups_get(lv_obj_t *screen)
{
    return lv_obj_get_user_data(screen);
}

static lv_obj_t *scene_target(lv_obj_t *screen)
{
    scene_groups *groups = scene_groups_get(screen);
    return groups != NULL && groups->pending != NULL ? groups->pending : screen;
}

int32_t esp32os_lvgl_scene_group_begin(esp32os_lvgl *context, lv_obj_t *screen, uint32_t slot,
                                      int32_t x, int32_t y, uint32_t width, uint32_t height)
{
    if (!valid_screen(context, screen) || slot >= SCENE_GROUPS || width == 0 || height == 0 ||
        width > 32767u || height > 32767u) return ESP32OS_LVGL_INVALID;
    scene_groups *groups = scene_groups_get(screen);
    if (groups == NULL) {
        groups = lv_malloc_zeroed(sizeof(*groups));
        if (groups == NULL) return ESP32OS_LVGL_NO_MEMORY;
        if (lv_obj_add_event_cb(screen, scene_groups_delete, LV_EVENT_DELETE, groups) == NULL) {
            lv_free(groups);
            return ESP32OS_LVGL_NO_MEMORY;
        }
        lv_obj_set_user_data(screen, groups);
    }
    if (groups->pending != NULL) return ESP32OS_LVGL_INVALID;
    if (esp32os_lvgl_largest_free(context) < 8192u) return ESP32OS_LVGL_NO_MEMORY;
    lv_obj_t *group = lv_obj_create(screen);
    if (group == NULL) return ESP32OS_LVGL_NO_MEMORY;
    lv_obj_remove_style_all(group);
    lv_obj_clear_flag(group, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(group, LV_OBJ_FLAG_HIDDEN);
    lv_obj_set_pos(group, x, y);
    lv_obj_set_size(group, (int32_t) width, (int32_t) height);
    groups->pending = group;
    groups->slot = slot;
    return 0;
}

int32_t esp32os_lvgl_scene_group_present(esp32os_lvgl *context, lv_obj_t *screen)
{
    if (!valid_screen(context, screen)) return ESP32OS_LVGL_INVALID;
    scene_groups *groups = scene_groups_get(screen);
    if (groups == NULL || groups->pending == NULL) return ESP32OS_LVGL_INVALID;
    uint32_t slot = groups->slot;
    /* Resolve deferred coordinates before revealing invalidates the group. */
    lv_obj_update_layout(groups->pending);
    if (groups->groups[slot] != NULL) lv_obj_delete(groups->groups[slot]);
    groups->groups[slot] = groups->pending;
    groups->pending = NULL;
    lv_obj_clear_flag(groups->groups[slot], LV_OBJ_FLAG_HIDDEN);
    for (uint32_t i = slot + 1; i < SCENE_GROUPS; ++i) {
        if (groups->groups[i] != NULL) {
            /* Reordering invalidates the whole parent; only this group's pixels change. */
            lv_display_enable_invalidation(context->display, false);
            lv_obj_move_to_index(groups->groups[slot], lv_obj_get_index(groups->groups[i]));
            lv_display_enable_invalidation(context->display, true);
            lv_obj_invalidate(groups->groups[slot]);
            break;
        }
    }
    return 0;
}

int32_t esp32os_lvgl_scene_group_abort(esp32os_lvgl *context, lv_obj_t *screen)
{
    if (!valid_screen(context, screen)) return ESP32OS_LVGL_INVALID;
    scene_groups *groups = scene_groups_get(screen);
    if (groups == NULL || groups->pending == NULL) return ESP32OS_LVGL_INVALID;
    lv_obj_delete(groups->pending);
    groups->pending = NULL;
    return 0;
}

static bool hati_glyph_info(const lv_font_t *font, lv_font_glyph_dsc_t *output, uint32_t code, uint32_t next)
{
    (void) next;
    const esp32os_lvgl_hati_font *source = (const esp32os_lvgl_hati_font *) font->dsc;
    esp32os_font_glyph info;
    int32_t status = source->metrics->glyph(source->handle, code, &info, NULL, 0, 0);
    if (status != 0) {
        if (status != ESP32OS_NOT_FOUND) {
            static const char message[] = "LVGL: HATi font glyph metrics failed";
            source->api->log(message, sizeof(message) - 1u);
        }
        return false;
    }
    int32_t offset_y = font->line_height - info.y - (int32_t) info.height;
    if (info.advance > UINT16_MAX || info.width > UINT16_MAX || info.height > UINT16_MAX ||
        info.x < INT16_MIN || info.x > INT16_MAX || offset_y < INT16_MIN || offset_y > INT16_MAX) {
        static const char message[] = "LVGL: invalid HATi font glyph metrics";
        source->api->log(message, sizeof(message) - 1u);
        return false;
    }
    output->adv_w = (uint16_t) info.advance;
    output->box_w = (uint16_t) info.width;
    output->box_h = (uint16_t) info.height;
    output->ofs_x = (int16_t) info.x;
    output->ofs_y = (int16_t) offset_y;
    output->stride = 0;
    output->format = LV_FONT_GLYPH_FORMAT_A8;
    output->gid.index = code;
    return true;
}

static const void *hati_glyph_bitmap(lv_font_glyph_dsc_t *glyph, lv_draw_buf_t *buffer)
{
    const esp32os_lvgl_hati_font *source = (const esp32os_lvgl_hati_font *) glyph->resolved_font->dsc;
    if (buffer == NULL || buffer->data == NULL || buffer->header.stride < glyph->box_w ||
        (uint32_t) glyph->box_h * buffer->header.stride > buffer->data_size ||
        (uint32_t) glyph->box_h * buffer->header.stride > 65536u) return NULL;
    esp32os_font_glyph info;
    int32_t status = source->metrics->glyph(source->handle, glyph->gid.index, &info, buffer->data,
                                           (uint32_t) glyph->box_h * buffer->header.stride, buffer->header.stride);
    if (status != 0 || info.width != glyph->box_w || info.height != glyph->box_h) {
        static const char message[] = "LVGL: HATi font glyph pixels failed";
        source->api->log(message, sizeof(message) - 1u);
        return NULL;
    }
    return buffer;
}

static int32_t hati_font(esp32os_lvgl *context, uint32_t size, const lv_font_t **output)
{
    static const char *names[] = {"inter-14.hbf", "inter-20.hbf", "inter-28.hbf", "material-symbols-32.hbf"};
    unsigned index;
    switch (size) {
        case 14: index = 0; break;
        case 20: index = 1; break;
        case 28: index = 2; break;
        case 32: index = 3; break;
        default: return ESP32OS_LVGL_INVALID;
    }
    esp32os_lvgl_hati_font *source = &context->fonts[index];
    if (source->handle == NULL) {
        if (context->api->font_load == NULL || context->api->font_free == NULL) return ESP32OS_UNSUPPORTED;
        const void *table = NULL;
        int32_t status = context->api->get_interface(ESP32OS_CAP_FONT_METRICS, 2, &table);
        if (status != 0) return status;
        const esp32os_font_metrics_v2 *metrics = (const esp32os_font_metrics_v2 *) table;
        if (metrics == NULL || metrics->base.version != 2 || metrics->base.struct_size < sizeof(*metrics) ||
            metrics->base.info == NULL || metrics->glyph == NULL) return ESP32OS_LVGL_INVALID;
        void *handle = NULL;
        status = context->api->font_load(names[index], (uint32_t) strlen(names[index]), &handle);
        if (status != 0) return status;
        if (handle == NULL) return ESP32OS_LVGL_INVALID;
        esp32os_font_info info;
        status = metrics->base.info(handle, &info);
        if (status != 0 || info.size != size || info.height == 0 || info.height > 256u) {
            context->api->font_free(handle);
            return status != 0 ? status : ESP32OS_LVGL_INVALID;
        }
        source->api = context->api;
        source->metrics = metrics;
        source->handle = handle;
        source->font = (lv_font_t) {
            .get_glyph_dsc = hati_glyph_info,
            .get_glyph_bitmap = hati_glyph_bitmap,
            .line_height = (int32_t) info.height,
            .base_line = 0,
            .dsc = source,
        };
    }
    *output = &source->font;
    return 0;
}

struct esp32os_lvgl_image {
    const esp32os_api *api;
    const esp32os_image_buffer_v1 *storage;
    lv_image_dsc_t descriptor;
    lv_obj_t *object;
    uint32_t written;
};

int32_t esp32os_lvgl_image_create(esp32os_lvgl *context, uint32_t width, uint32_t height,
                                  esp32os_lvgl_image **output)
{
    if (context == NULL || output == NULL || width == 0 || height == 0 ||
        width > 32767u || height > 32767u || width > (8u * 1024u * 1024u) / 2u / height)
        return ESP32OS_LVGL_INVALID;
    *output = NULL;
    const void *table = NULL;
    int32_t status = context->api->get_interface(ESP32OS_CAP_IMAGE_BUFFER, 1, &table);
    if (status != 0) return status;
    if (table == NULL || ((const uint32_t *) table)[0] != 1u ||
        ((const uint32_t *) table)[1] < sizeof(esp32os_image_buffer_v1))
        return ESP32OS_LVGL_INVALID;
    const esp32os_image_buffer_v1 *storage = (const esp32os_image_buffer_v1 *) table;
    if (storage->allocate == NULL || storage->release == NULL) return ESP32OS_LVGL_INVALID;
    esp32os_lvgl_image *image = (esp32os_lvgl_image *) context->api->alloc(sizeof(*image));
    if (image == NULL) return ESP32OS_LVGL_NO_MEMORY;
    *image = (esp32os_lvgl_image) {0};
    image->api = context->api;
    image->storage = storage;
    image->descriptor.header.magic = LV_IMAGE_HEADER_MAGIC;
    image->descriptor.header.cf = LV_COLOR_FORMAT_RGB565;
    image->descriptor.header.w = width;
    image->descriptor.header.h = height;
    image->descriptor.header.stride = width * 2u;
    image->descriptor.data_size = width * height * 2u;
    image->descriptor.data = storage->allocate(image->descriptor.data_size);
    if (image->descriptor.data == NULL) {
        context->api->free(image);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    *output = image;
    return 0;
}

int32_t esp32os_lvgl_image_write(esp32os_lvgl_image *image, uint32_t offset,
                                 const uint8_t *bytes, uint32_t length)
{
    if (image == NULL || image->object != NULL || bytes == NULL || length == 0 ||
        offset != image->written || (length & 1u) != 0 || length > image->descriptor.data_size - offset)
        return ESP32OS_LVGL_INVALID;
    uint8_t *destination = (uint8_t *) image->descriptor.data + offset;
    memcpy(destination, bytes, length);
    image->written += length;
    return 0;
}

int32_t esp32os_lvgl_image_show(esp32os_lvgl *context, lv_obj_t *screen, esp32os_lvgl_image *image,
                                int32_t x, int32_t y)
{
    if (!valid_screen(context, screen) || image == NULL || image->api != context->api ||
        image->object != NULL || image->written != image->descriptor.data_size)
        return ESP32OS_LVGL_INVALID;
    if (esp32os_lvgl_largest_free(context) < 8192u) return ESP32OS_LVGL_NO_MEMORY;
    lv_obj_t *target = scene_target(screen);
    image->object = lv_image_create(target);
    if (image->object == NULL) return ESP32OS_LVGL_NO_MEMORY;
    lv_image_set_src(image->object, &image->descriptor);
    lv_obj_set_pos(image->object, x, y);
    if (target == screen) lv_obj_move_to_index(image->object, 0);
    return 0;
}

void esp32os_lvgl_image_destroy(esp32os_lvgl_image *image)
{
    if (image == NULL) return;
    if (image->object != NULL) lv_obj_delete(image->object);
    lv_image_cache_drop(&image->descriptor);
    if (image->storage->release((void *) image->descriptor.data) != 0) {
        static const char message[] = "LVGL: image buffer release failed";
        image->api->log(message, sizeof(message) - 1u);
    }
    image->api->free(image);
}

int32_t esp32os_lvgl_scene_clear(esp32os_lvgl *context, lv_obj_t *screen)
{
    if (!valid_screen(context, screen)) return ESP32OS_LVGL_INVALID;
    if (screen == lv_display_get_screen_active(context->display)) {
        context->pointer_pressed = false;
        lv_indev_reset(context->pointer, NULL);
        context->click_head = 0;
        context->click_count = 0;
        context->click_overflow = false;
    }
    scene_groups *groups = scene_groups_get(screen);
    if (groups != NULL) memset(groups, 0, sizeof(*groups));
    lv_obj_clean(screen);
    lv_obj_set_style_bg_color(screen, lv_color_hex(0), LV_PART_MAIN);
    return 0;
}

int32_t esp32os_lvgl_scene_clear_widgets(esp32os_lvgl *context, lv_obj_t *screen)
{
    if (!valid_screen(context, screen)) return ESP32OS_LVGL_INVALID;
    scene_groups *groups = scene_groups_get(screen);
    if (groups != NULL) {
        if (groups->pending != NULL) return ESP32OS_LVGL_INVALID;
        for (uint32_t i = 0; i < SCENE_GROUPS; ++i)
            if (groups->groups[i] != NULL) return ESP32OS_LVGL_INVALID;
    }
    if (screen == lv_display_get_screen_active(context->display)) {
        context->pointer_pressed = false;
        lv_indev_reset(context->pointer, NULL);
        context->click_head = 0;
        context->click_count = 0;
        context->click_overflow = false;
    }
    for (uint32_t count = lv_obj_get_child_count(screen); count > 0; --count) {
        lv_obj_t *child = lv_obj_get_child(screen, (int32_t) (count - 1));
        if (!lv_obj_check_type(child, &lv_image_class)) lv_obj_delete(child);
    }
    return 0;
}

int32_t esp32os_lvgl_scene_rect(esp32os_lvgl *context, lv_obj_t *screen, int32_t x, int32_t y,
                               uint32_t width, uint32_t height, uint32_t radius, uint32_t color)
{
    if (!valid_screen(context, screen) || width == 0 || height == 0 ||
        width > 32767u || height > 32767u || radius > (width < height ? width : height) / 2u)
        return ESP32OS_LVGL_INVALID;
    if (esp32os_lvgl_largest_free(context) < 8192u) return ESP32OS_LVGL_NO_MEMORY;
    lv_obj_t *rect = lv_obj_create(scene_target(screen));
    if (rect == NULL) return ESP32OS_LVGL_NO_MEMORY;
    lv_obj_remove_style_all(rect);
    lv_obj_clear_flag(rect, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_set_pos(rect, x, y);
    lv_obj_set_size(rect, (int32_t) width, (int32_t) height);
    lv_obj_set_style_bg_color(rect, lv_color_hex(color), LV_PART_MAIN);
    lv_obj_set_style_bg_opa(rect, LV_OPA_COVER, LV_PART_MAIN);
    lv_obj_set_style_radius(rect, (int32_t) radius, LV_PART_MAIN);
    return 0;
}

typedef struct {
    uint32_t length;
    uint8_t bytes[];
} scene_rect_batch;

static uint16_t scene_read_u16(const uint8_t *bytes)
{
    return (uint16_t) ((uint16_t) bytes[0] | ((uint16_t) bytes[1] << 8));
}

static void scene_rect_batch_event(lv_event_t *event)
{
    scene_rect_batch *batch = lv_event_get_user_data(event);
    if (lv_event_get_code(event) == LV_EVENT_DELETE) {
        lv_free(batch);
        return;
    }
    if (lv_event_get_code(event) != LV_EVENT_DRAW_MAIN) return;
    lv_layer_t *layer = lv_event_get_layer(event);
    lv_area_t origin;
    lv_obj_get_coords(lv_event_get_target(event), &origin);
    for (uint32_t offset = 0; offset < batch->length; offset += 12u) {
        const uint8_t *rect = batch->bytes + offset;
        int32_t x = origin.x1 + (int16_t) scene_read_u16(rect);
        int32_t y = origin.y1 + (int16_t) scene_read_u16(rect + 2);
        uint32_t color = (uint32_t) rect[8] | ((uint32_t) rect[9] << 8) |
                         ((uint32_t) rect[10] << 16) | ((uint32_t) rect[11] << 24);
        lv_area_t area = {x, y, x + scene_read_u16(rect + 4) - 1, y + scene_read_u16(rect + 6) - 1};
        lv_draw_rect_dsc_t descriptor;
        lv_draw_rect_dsc_init(&descriptor);
        descriptor.bg_color = lv_color_hex(color);
        descriptor.bg_opa = LV_OPA_COVER;
        lv_draw_rect(layer, &descriptor, &area);
    }
}

int32_t esp32os_lvgl_scene_rect_batch(esp32os_lvgl *context, lv_obj_t *screen,
                                     const uint8_t *rects, uint32_t length)
{
    if (!valid_screen(context, screen) || rects == NULL || length == 0 || length > 128u * 12u ||
        length % 12u != 0) return ESP32OS_LVGL_INVALID;
    for (uint32_t offset = 0; offset < length; offset += 12u) {
        uint16_t width = scene_read_u16(rects + offset + 4);
        uint16_t height = scene_read_u16(rects + offset + 6);
        if (width == 0 || height == 0 || width > 32767u || height > 32767u) return ESP32OS_LVGL_INVALID;
    }
    if (esp32os_lvgl_largest_free(context) < 8192u + length + sizeof(scene_rect_batch))
        return ESP32OS_LVGL_NO_MEMORY;
    scene_rect_batch *batch = lv_malloc(sizeof(*batch) + length);
    if (batch == NULL) return ESP32OS_LVGL_NO_MEMORY;
    batch->length = length;
    memcpy(batch->bytes, rects, length);
    lv_obj_t *target = scene_target(screen);
    lv_obj_t *object = lv_obj_create(target);
    if (object == NULL) {
        lv_free(batch);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    lv_obj_remove_style_all(object);
    lv_obj_clear_flag(object, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_set_pos(object, 0, 0);
    lv_obj_update_layout(target);
    lv_obj_set_size(object, lv_obj_get_width(target), lv_obj_get_height(target));
    if (lv_obj_add_event_cb(object, scene_rect_batch_event, LV_EVENT_ALL, batch) == NULL) {
        lv_obj_delete(object);
        lv_free(batch);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    return 0;
}

int32_t esp32os_lvgl_scene_value_control(esp32os_lvgl *context, lv_obj_t *screen, uint32_t kind,
                                        int32_t x, int32_t y, uint32_t width, uint32_t height,
                                        uint32_t color, uint32_t track, int32_t value)
{
    if (!valid_screen(context, screen) || kind > 1 || width < 12 || height < 2 ||
        width > 32767 || height > 32767 || (kind == 0 && width != height) || value < -1 || value > 1000)
        return ESP32OS_LVGL_INVALID;
    if (esp32os_lvgl_largest_free(context) < 8192u) return ESP32OS_LVGL_NO_MEMORY;
    lv_obj_t *control = kind == 0 ? lv_arc_create(scene_target(screen)) : lv_slider_create(scene_target(screen));
    if (control == NULL) return ESP32OS_LVGL_NO_MEMORY;
    lv_obj_remove_style_all(control);
    lv_obj_clear_flag(control, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_set_pos(control, x, y);
    lv_obj_set_size(control, (int32_t) width, (int32_t) height);
    lv_obj_set_style_bg_color(control, lv_color_white(), LV_PART_KNOB);
    lv_obj_set_style_bg_opa(control, value < 0 ? LV_OPA_TRANSP : LV_OPA_COVER, LV_PART_KNOB);
    lv_obj_set_style_radius(control, LV_RADIUS_CIRCLE, LV_PART_KNOB);
    lv_obj_set_style_pad_all(control, kind == 0 ? 5 : 4, LV_PART_KNOB);
    if (kind == 0) {
        int32_t thickness = (int32_t) width / 10;
        if (thickness < 2) thickness = 2;
        lv_arc_set_bg_angles(control, 135, 45);
        lv_arc_set_range(control, 0, 1000);
        lv_arc_set_value(control, value < 0 ? 0 : value);
        lv_obj_set_style_arc_width(control, thickness, LV_PART_MAIN);
        lv_obj_set_style_arc_width(control, thickness, LV_PART_INDICATOR);
        lv_obj_set_style_arc_color(control, lv_color_hex(track), LV_PART_MAIN);
        lv_obj_set_style_arc_color(control, lv_color_hex(color), LV_PART_INDICATOR);
        lv_obj_set_style_arc_opa(control, LV_OPA_COVER, LV_PART_MAIN);
        lv_obj_set_style_arc_opa(control, value < 0 ? LV_OPA_TRANSP : LV_OPA_COVER, LV_PART_INDICATOR);
        lv_obj_set_style_arc_rounded(control, true, LV_PART_MAIN);
        lv_obj_set_style_arc_rounded(control, true, LV_PART_INDICATOR);
        lv_obj_set_style_border_width(control, 5, LV_PART_KNOB);
        lv_obj_set_style_border_color(control, lv_color_hex(color), LV_PART_KNOB);
        lv_obj_set_style_border_opa(control, value < 0 ? LV_OPA_TRANSP : LV_OPA_COVER, LV_PART_KNOB);
    } else {
        lv_slider_set_range(control, 0, 1000);
        lv_slider_set_value(control, value < 0 ? 0 : value, LV_ANIM_OFF);
        lv_obj_set_style_bg_color(control, lv_color_hex(track), LV_PART_MAIN);
        lv_obj_set_style_bg_color(control, lv_color_hex(color), LV_PART_INDICATOR);
        lv_obj_set_style_bg_opa(control, LV_OPA_COVER, LV_PART_MAIN);
        lv_obj_set_style_bg_opa(control, value < 0 ? LV_OPA_TRANSP : LV_OPA_COVER, LV_PART_INDICATOR);
        lv_obj_set_style_radius(control, LV_RADIUS_CIRCLE, LV_PART_MAIN);
        lv_obj_set_style_radius(control, LV_RADIUS_CIRCLE, LV_PART_INDICATOR);
    }
    return 0;
}

int32_t esp32os_lvgl_scene_control_preview(esp32os_lvgl *context, lv_obj_t *screen, uint32_t slot,
                                          int32_t x, int32_t y, int32_t value, int32_t label_x, int32_t label_y,
                                          const char *text, uint32_t text_len)
{
    if (!valid_screen(context, screen) || (slot != 255u && slot >= SCENE_GROUPS) || value < 0 || value > 1000)
        return ESP32OS_LVGL_INVALID;
    lv_obj_t *parent = screen;
    if (slot != 255u) {
        scene_groups *groups = scene_groups_get(screen);
        if (groups == NULL || groups->groups[slot] == NULL) return ESP32OS_LVGL_INVALID;
        parent = groups->groups[slot];
    }
    lv_obj_t *control = NULL, *label = NULL;
    uint32_t count = lv_obj_get_child_count(parent);
    for (uint32_t i = 0; i < count; ++i) {
        lv_obj_t *child = lv_obj_get_child(parent, (int32_t) i);
        int32_t child_x = lv_obj_get_style_x(child, LV_PART_MAIN);
        int32_t child_y = lv_obj_get_style_y(child, LV_PART_MAIN);
        if (child_x == x && child_y == y &&
            (lv_obj_check_type(child, &lv_arc_class) || lv_obj_check_type(child, &lv_slider_class))) {
            if (control != NULL) return ESP32OS_LVGL_INVALID;
            control = child;
        }
        if (child_x == label_x && child_y == label_y && lv_obj_check_type(child, &lv_label_class)) {
            if (label != NULL) return ESP32OS_LVGL_INVALID;
            label = child;
        }
    }
    if (control == NULL || label == NULL) return ESP32OS_LVGL_INVALID;
    char *copy = NULL;
    int32_t status = copy_text(text, text_len, &copy);
    if (status != 0) return status;
    if (lv_obj_check_type(control, &lv_arc_class)) {
        lv_arc_set_value(control, value);
        lv_obj_set_style_arc_opa(control, LV_OPA_COVER, LV_PART_INDICATOR);
    } else {
        lv_slider_set_value(control, value, LV_ANIM_OFF);
        lv_obj_set_style_bg_opa(control, LV_OPA_COVER, LV_PART_INDICATOR);
    }
    lv_obj_set_style_bg_opa(control, LV_OPA_COVER, LV_PART_KNOB);
    lv_obj_set_style_border_opa(control, LV_OPA_COVER, LV_PART_KNOB);
    lv_label_set_text(label, copy);
    lv_free(copy);
    return 0;
}

int32_t esp32os_lvgl_scene_label_text(esp32os_lvgl *context, lv_obj_t *screen, uint32_t slot,
                                     int32_t x, int32_t y, const char *text, uint32_t text_len)
{
    if (!valid_screen(context, screen) || (slot != 255u && slot >= SCENE_GROUPS))
        return ESP32OS_LVGL_INVALID;
    lv_obj_t *parent = screen;
    if (slot != 255u) {
        scene_groups *groups = scene_groups_get(screen);
        if (groups == NULL || groups->groups[slot] == NULL) return ESP32OS_LVGL_INVALID;
        parent = groups->groups[slot];
    }
    lv_obj_t *found = NULL;
    uint32_t count = lv_obj_get_child_count(parent);
    for (uint32_t i = 0; i < count; ++i) {
        lv_obj_t *child = lv_obj_get_child(parent, (int32_t) i);
        if (lv_obj_check_type(child, &lv_label_class) &&
            lv_obj_get_style_x(child, LV_PART_MAIN) == x && lv_obj_get_style_y(child, LV_PART_MAIN) == y) {
            if (found != NULL) return ESP32OS_LVGL_INVALID;
            found = child;
        }
    }
    if (found == NULL) return ESP32OS_LVGL_INVALID;
    char *copy = NULL;
    int32_t status = copy_text(text, text_len, &copy);
    if (status != 0) return status;
    lv_label_set_text(found, copy);
    lv_free(copy);
    return 0;
}

int32_t esp32os_lvgl_scene_label(esp32os_lvgl *context, lv_obj_t *screen, int32_t x, int32_t y,
                                uint32_t color, const char *text, uint32_t text_len)
{
    if (!valid_screen(context, screen)) return ESP32OS_LVGL_INVALID;
    if (esp32os_lvgl_largest_free(context) < 8192u) return ESP32OS_LVGL_NO_MEMORY;
    char *copy = NULL;
    int32_t status = copy_text(text, text_len, &copy);
    if (status != 0) return status;
    lv_obj_t *label = lv_label_create(scene_target(screen));
    if (label == NULL) {
        lv_free(copy);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    lv_label_set_text(label, copy);
    lv_free(copy);
    lv_obj_set_pos(label, x, y);
    lv_obj_set_style_text_color(label, lv_color_hex(color), LV_PART_MAIN);
    return 0;
}

int32_t esp32os_lvgl_scene_label_box(esp32os_lvgl *context, lv_obj_t *screen, int32_t x, int32_t y,
                                    uint32_t width, uint32_t height, uint32_t color, uint32_t font_size,
                                    uint32_t alignment, uint32_t center_y, const char *text, uint32_t text_len)
{
    if (!valid_screen(context, screen) || width == 0 || height == 0 || width > 32767u || height > 32767u ||
        alignment > 2 || center_y > 1) return ESP32OS_LVGL_INVALID;
    const lv_font_t *font = NULL;
    if ((font_size & 0x80u) != 0) {
        int32_t status = hati_font(context, font_size & 0x7fu, &font);
        if (status != 0) return status;
    } else switch (font_size) {
        case 14: font = &lv_font_montserrat_14; break;
        case 20: font = &lv_font_montserrat_20; break;
        case 28: font = &lv_font_montserrat_28; break;
        default: return ESP32OS_LVGL_INVALID;
    }
    if (esp32os_lvgl_largest_free(context) < 8192u) return ESP32OS_LVGL_NO_MEMORY;
    char *copy = NULL;
    int32_t status = copy_text(text, text_len, &copy);
    if (status != 0) return status;
    lv_obj_t *label = lv_label_create(scene_target(screen));
    if (label == NULL) {
        lv_free(copy);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    lv_label_set_long_mode(label, LV_LABEL_LONG_MODE_CLIP);
    lv_obj_set_pos(label, x, y);
    lv_obj_set_size(label, (int32_t) width, (int32_t) height);
    lv_obj_set_style_text_font(label, font, LV_PART_MAIN);
    lv_obj_set_style_text_color(label, lv_color_hex(color), LV_PART_MAIN);
    lv_obj_set_style_text_align(label, alignment == 1 ? LV_TEXT_ALIGN_CENTER :
                                     alignment == 2 ? LV_TEXT_ALIGN_RIGHT : LV_TEXT_ALIGN_LEFT, LV_PART_MAIN);
    if (center_y && font->line_height > 0 && height > (uint32_t) font->line_height)
        lv_obj_set_style_pad_top(label, (int32_t) (height - (uint32_t) font->line_height) / 2, LV_PART_MAIN);
    lv_label_set_text(label, copy);
    lv_free(copy);
    return 0;
}

int32_t esp32os_lvgl_scene_button(esp32os_lvgl *context, lv_obj_t *screen, int32_t x, int32_t y,
                                 uint32_t width, uint32_t height, uint32_t id, uint32_t color,
                                 const char *text, uint32_t text_len)
{
    if (!valid_screen(context, screen) || width == 0 || height == 0 ||
        width > 32767u || height > 32767u) return ESP32OS_LVGL_INVALID;
    if (esp32os_lvgl_largest_free(context) < 8192u) return ESP32OS_LVGL_NO_MEMORY;
    char *copy = NULL;
    int32_t status = copy_text(text, text_len, &copy);
    if (status != 0) return status;
    lv_obj_t *button = lv_button_create(scene_target(screen));
    if (button == NULL) {
        lv_free(copy);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    lv_obj_set_pos(button, x, y);
    lv_obj_set_size(button, (int32_t) width, (int32_t) height);
    lv_obj_set_style_bg_color(button, lv_color_hex(color), LV_PART_MAIN);
    lv_obj_t *label = lv_label_create(button);
    if (label == NULL) {
        lv_obj_delete(button);
        lv_free(copy);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    lv_label_set_text(label, copy);
    lv_obj_set_style_text_color(label, lv_color_hex(0xffffff), LV_PART_MAIN);
    lv_obj_center(label);
    lv_obj_add_event_cb(button, queue_button_click, LV_EVENT_CLICKED, (void *) (uintptr_t) id);
    lv_free(copy);
    return 0;
}

int32_t esp32os_lvgl_label_create(esp32os_lvgl *context, int32_t x, int32_t y,
                                  const char *text, uint32_t text_len, lv_obj_t **output)
{
    if (context == NULL || output == NULL) return ESP32OS_LVGL_INVALID;
    *output = NULL;
    char *copy = NULL;
    int32_t status = copy_text(text, text_len, &copy);
    if (status != 0) return status;
    lv_obj_t *label = lv_label_create(lv_display_get_screen_active(context->display));
    if (label == NULL) {
        lv_free(copy);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    lv_label_set_text(label, copy);
    lv_free(copy);
    lv_obj_set_pos(label, x, y);
    *output = label;
    return 0;
}

int32_t esp32os_lvgl_label_set_text(esp32os_lvgl *context, lv_obj_t *label,
                                    const char *text, uint32_t text_len)
{
    if (context == NULL || label == NULL) return ESP32OS_LVGL_INVALID;
    char *copy = NULL;
    int32_t status = copy_text(text, text_len, &copy);
    if (status != 0) return status;
    lv_label_set_text(label, copy);
    lv_free(copy);
    return 0;
}

int32_t esp32os_lvgl_button_create(esp32os_lvgl *context, int32_t x, int32_t y,
                                   uint32_t width, uint32_t height, uint32_t id,
                                   const char *text, uint32_t text_len, lv_obj_t **output)
{
    if (context == NULL || output == NULL || width == 0 || height == 0)
        return ESP32OS_LVGL_INVALID;
    *output = NULL;
    char *copy = NULL;
    int32_t status = copy_text(text, text_len, &copy);
    if (status != 0) return status;
    lv_obj_t *button = lv_button_create(lv_display_get_screen_active(context->display));
    if (button == NULL) {
        lv_free(copy);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    lv_obj_set_pos(button, x, y);
    lv_obj_set_size(button, (int32_t) width, (int32_t) height);
    lv_obj_set_style_bg_color(button, lv_color_hex(0x3A7BD5), LV_PART_MAIN);
    lv_obj_t *label = lv_label_create(button);
    if (label == NULL) {
        lv_obj_delete(button);
        lv_free(copy);
        return ESP32OS_LVGL_NO_MEMORY;
    }
    lv_label_set_text(label, copy);
    lv_obj_set_style_text_color(label, lv_color_hex(0xffffff), LV_PART_MAIN);
    lv_obj_center(label);
    lv_obj_add_event_cb(button, queue_button_click, LV_EVENT_CLICKED, (void *) (uintptr_t) id);
    lv_free(copy);
    *output = button;
    return 0;
}

int32_t esp32os_lvgl_button_set_text(esp32os_lvgl *context, lv_obj_t *button,
                                     const char *text, uint32_t text_len)
{
    if (context == NULL || button == NULL) return ESP32OS_LVGL_INVALID;
    lv_obj_t *label = lv_obj_get_child(button, 0);
    if (label == NULL) return ESP32OS_LVGL_INVALID;
    return esp32os_lvgl_label_set_text(context, label, text, text_len);
}

int32_t esp32os_lvgl_take_click(esp32os_lvgl *context, uint32_t *id)
{
    if (context == NULL || id == NULL) return ESP32OS_LVGL_INVALID;
    if (context->click_overflow) {
        context->click_overflow = false;
        return ESP32OS_LVGL_CLICK_QUEUE_OVERFLOW;
    }
    if (context->click_count == 0) return 0;
    *id = context->clicks[context->click_head];
    context->click_head = (uint8_t) ((context->click_head + 1u) % ESP32OS_LVGL_CLICK_QUEUE_SIZE);
    --context->click_count;
    return 1;
}
