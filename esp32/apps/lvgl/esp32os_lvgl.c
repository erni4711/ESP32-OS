#include "esp32os_lvgl.h"
#include "esp32os_lvgl_memory.h"
#include "esp32os_lvgl_native.h"
#include "draw/lv_draw_private.h"
#include "draw/sw/lv_draw_sw.h"
#include "draw/sw/blend/lv_draw_sw_blend_private.h"
#include "core/lv_refr_private.h"
#include "misc/lv_area_private.h"

#include <stddef.h>
#include <stdint.h>
#include <string.h>

#define ESP32OS_LVGL_MAX_TEXT 4096u
#define ESP32OS_LVGL_MAX_FLUSH_BYTES (64u * 1024u)
#define ESP32OS_LVGL_CLICK_QUEUE_SIZE 8u
#define ESP32OS_LVGL_DAMAGE_LIMIT 32u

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
    bool icons;
    bool warned_non_icon_text;
} esp32os_lvgl_hati_font;

struct esp32os_lvgl {
    const esp32os_api *api;
    const esp32os_lvgl_clock_v1 *clock;
    const esp32os_clock_v2 *native_clock;
    const esp32os_rgb565_v1 *rgb565;
    const esp32os_rgb565_v3 *rgb565_direct;
    const esp32os_scanout_v1 *scanout;
    esp32os_scanout_info scanout_info;
    esp32os_scanout_lease lease;
    esp32os_scanout_metrics scanout_metrics;
#ifdef LVGL_NATIVE_DIRECT
    uint32_t native_samples[32][6];
    uint8_t native_sample_count;
#endif
    lv_display_t *display;
    lv_indev_t *pointer;
    lv_obj_t *base_screen;
    lv_obj_t *press_overlay;
    lv_obj_t *pressed_control;
    lv_obj_t *feedback_control;
    bool feedback_knob;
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
    bool scanout_entered;
    bool lease_live;
    lv_area_t native_previous_damage[ESP32OS_LVGL_DAMAGE_LIMIT];
    lv_area_t native_current_damage[ESP32OS_LVGL_DAMAGE_LIMIT];
    uint8_t native_previous_count, native_current_count;
    bool native_damage_pending, native_damage_replaying;
};

static esp32os_lvgl *active_context;
static void native_blend(lv_draw_task_t *task, const lv_draw_sw_blend_dsc_t *input);

static bool native_incremental(const esp32os_lvgl *context)
{
    return context->scanout != NULL && context->scanout_info.buffers == 2;
}

static void native_invalidate(lv_event_t *event)
{
    esp32os_lvgl *context = lv_event_get_user_data(event);
    if (context->native_damage_replaying) return;
    const lv_area_t area = *(const lv_area_t *)lv_event_get_param(event);
    if (!context->native_damage_pending) {
        context->native_damage_pending = true;
        context->native_damage_replaying = true;
        for (uint8_t i = 0; i < context->native_previous_count; ++i)
            lv_inv_area(context->display, &context->native_previous_damage[i]);
        context->native_damage_replaying = false;
    }
    if (context->native_current_count == ESP32OS_LVGL_DAMAGE_LIMIT) {
        context->native_current_count = 1;
        context->native_current_damage[0] = (lv_area_t){0, 0,
            (int32_t)context->width - 1, (int32_t)context->height - 1};
    } else {
        context->native_current_damage[context->native_current_count++] = area;
    }
}

static bool register_native_blend(void)
{
    lv_draw_sw_custom_blend_handler_t handler = {LV_COLOR_FORMAT_RGB565, native_blend};
    return lv_draw_sw_register_blend_handler(&handler);
}

static void native_blend(lv_draw_task_t *task, const lv_draw_sw_blend_dsc_t *input)
{
    esp32os_lvgl *context = active_context;
    if (context->flush_error != 0) return;
    if (!context->lease_live) {
        context->flush_error = ESP32OS_LVGL_INVALID;
        return;
    }
    if (task->target_layer->draw_buf->data != context->draw_buffer) {
        if (!lv_draw_sw_unregister_blend_handler(LV_COLOR_FORMAT_RGB565)) {
            context->flush_error = ESP32OS_LVGL_INVALID;
            return;
        }
        context->blend_handler_registered = false;
        lv_draw_sw_blend(task, input);
        if (!register_native_blend()) context->flush_error = ESP32OS_LVGL_NO_MEMORY;
        else context->blend_handler_registered = true;
        return;
    }
    context->flush_error = esp32os_lvgl_native_blend(context->draw_buffer, &context->scanout_info, task, input);
    ++context->draw_count;
}

static int32_t acquire_native(esp32os_lvgl *context)
{
    if (context->lease_live) return 0;
    esp32os_scanout_lease lease = {0};
    const uint64_t start = context->clock->monotonic_ns();
    int32_t status = context->scanout->acquire(&lease);
    while (status == ESP32OS_LVGL_BUSY &&
           context->clock->monotonic_ns() - start < 2000000000ull) {
        status = context->native_clock->sleep_ms(1);
        if (status != 0) return status < 0 ? status : ESP32OS_LVGL_INVALID;
        status = context->scanout->acquire(&lease);
    }
    if (status == ESP32OS_LVGL_BUSY) return ESP32OS_IPC_TIMEOUT;
    if (status != 0) return status < 0 ? status : ESP32OS_LVGL_INVALID;
    context->lease = lease;
    context->lease_live = true;
    if (lease.address == 0 || lease.address % context->scanout_info.alignment != 0 ||
        lease.address > UINTPTR_MAX - context->draw_buffer_size || lease.id == 0 || lease.generation == 0)
        return ESP32OS_LVGL_INVALID;
    context->draw_buffer = (void *)lease.address;
    if (context->display != NULL) {
        lv_display_set_buffers(context->display, context->draw_buffer, NULL,
                               context->draw_buffer_size, native_incremental(context) ?
                               LV_DISPLAY_RENDER_MODE_DIRECT : LV_DISPLAY_RENDER_MODE_FULL);
    }
    return 0;
}

static int32_t cancel_native(esp32os_lvgl *context)
{
    if (!context->lease_live) return 0;
    int32_t status = context->scanout->cancel(context->lease.id, context->lease.generation);
    if (status == 0) context->lease_live = false;
    return status <= 0 ? status : ESP32OS_LVGL_INVALID;
}

static void pressed_control_event(lv_event_t *event);

static void clear_pressed_feedback(esp32os_lvgl *context)
{
    lv_obj_t *control = context->pressed_control;
    lv_obj_t *feedback = context->feedback_control;
    context->pressed_control = NULL;
    context->feedback_control = NULL;
    context->feedback_knob = false;
    if (control != NULL)
        lv_obj_remove_event_cb_with_user_data(control, pressed_control_event, context);
    if (feedback != NULL && feedback != control)
        lv_obj_remove_event_cb_with_user_data(feedback, pressed_control_event, context);
    if (context->press_overlay != NULL)
        lv_obj_add_flag(context->press_overlay, LV_OBJ_FLAG_HIDDEN);
}

static void pressed_control_event(lv_event_t *event)
{
    esp32os_lvgl *context = lv_event_get_user_data(event);
    lv_obj_t *target = lv_event_get_target(event);
    if (target != context->pressed_control && target != context->feedback_control) return;
    const lv_event_code_t code = lv_event_get_code(event);
    if (code == LV_EVENT_DELETE || (code == LV_EVENT_PRESS_LOST && !context->feedback_knob)) {
        if (code == LV_EVENT_DELETE) {
            if (target == context->pressed_control) context->pressed_control = NULL;
            if (target == context->feedback_control) context->feedback_control = NULL;
        }
        clear_pressed_feedback(context);
    }
}

static lv_area_t feedback_knob_bounds(lv_obj_t *control)
{
    lv_area_t area;
    lv_obj_get_coords(control, &area);
    int32_t width = lv_area_get_width(&area), height = lv_area_get_height(&area);
    if (lv_obj_check_type(control, &lv_slider_class)) {
        int32_t x = area.x1 + (int32_t)((int64_t)(width - 1) * lv_slider_get_value(control) / 1000);
        int32_t size = height + 8;
        return (lv_area_t){x - size / 2, area.y1 - 4, x - size / 2 + size - 1, area.y2 + 4};
    }
    int32_t thickness = width / 10;
    if (thickness < 2) thickness = 2;
    int32_t radius = (width - thickness) / 2;
    int32_t angle = 135 + 270 * lv_arc_get_value(control) / 1000;
    int32_t x = area.x1 + width / 2 + (int32_t)((int64_t)lv_trigo_cos(angle) * radius / 32767);
    int32_t y = area.y1 + height / 2 + (int32_t)((int64_t)lv_trigo_sin(angle) * radius / 32767);
    int32_t size = thickness + 10;
    return (lv_area_t){x - size / 2, y - size / 2, x - size / 2 + size - 1, y - size / 2 + size - 1};
}

static void show_feedback_bounds(esp32os_lvgl *context, lv_area_t bounds)
{
    lv_obj_set_pos(context->press_overlay, bounds.x1, bounds.y1);
    lv_obj_set_size(context->press_overlay, lv_area_get_width(&bounds), lv_area_get_height(&bounds));
}

typedef struct {
    lv_obj_t *object;
    lv_area_t bounds;
    uint64_t area;
    bool knob;
    bool ignore;
    uint8_t priority;
} feedback_match;

static void find_feedback(lv_obj_t *parent, lv_point_t point, feedback_match *best)
{
    if (lv_obj_has_flag(parent, LV_OBJ_FLAG_HIDDEN)) return;
    if (lv_obj_has_flag(parent, LV_OBJ_FLAG_USER_1)) {
        uintptr_t kind = (uintptr_t)lv_obj_get_user_data(parent) - 1u;
        lv_area_t bounds;
        lv_obj_get_coords(parent, &bounds);
        bool knob = false, hit = false;
        if (kind >= 2u) {
            lv_area_t kb = feedback_knob_bounds(parent);
            knob = lv_obj_get_style_bg_opa(parent, LV_PART_KNOB) != LV_OPA_TRANSP &&
                point.x >= kb.x1 && point.x <= kb.x2 && point.y >= kb.y1 && point.y <= kb.y2;
            if (knob) bounds = kb;
            else if (kind == 2u) {
                bounds.x1 -= 10; bounds.x2 += 10;
                bounds.y1 -= 10; bounds.y2 += 10;
            } else {
                int32_t dx = point.x - (bounds.x1 + lv_area_get_width(&bounds) / 2);
                int32_t dy = point.y - (bounds.y1 + lv_area_get_height(&bounds) / 2);
                int32_t radius = lv_area_get_width(&bounds) / 2;
                int32_t band = radius / 4 > 12 ? radius / 4 : 12;
                int64_t d = (int64_t)dx * dx + (int64_t)dy * dy;
                hit = d >= (int64_t)(radius - band) * (radius - band)
                    && d <= (int64_t)(radius + 8) * (radius + 8)
                    && !(dy >= 0 && dy > (dx < 0 ? -dx : dx));
            }
        }
        if (kind != 3u || knob)
            hit = point.x >= bounds.x1 && point.x <= bounds.x2 && point.y >= bounds.y1 && point.y <= bounds.y2;
        uint64_t size = (uint64_t)lv_area_get_width(&bounds) * lv_area_get_height(&bounds);
        uint8_t priority = knob ? 2u : kind == 2u ? 1u : 0u;
        if (hit && (priority > best->priority || (priority == best->priority && size <= best->area))) {
            *best = (feedback_match){parent, bounds, size, knob, kind == 1u, priority};
        }
    }
    uint32_t count = lv_obj_get_child_count(parent);
    for (uint32_t i = 0; i < count; ++i)
        find_feedback(lv_obj_get_child(parent, (int32_t)i), point, best);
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
        if (control == NULL || context->press_overlay == NULL) return;
        lv_point_t point;
        lv_indev_get_point(context->pointer, &point);
        lv_obj_t *parent = lv_obj_get_parent(control);
        lv_area_t control_bounds;
        lv_obj_get_coords(control, &control_bounds);
        feedback_match match = {.area = parent == NULL ? UINT64_MAX :
            (uint64_t)lv_area_get_width(&control_bounds) * lv_area_get_height(&control_bounds)};
        find_feedback(parent == NULL ? control : parent, point, &match);
        if (match.ignore) return;
        if (match.object == NULL && parent == NULL) return;
        lv_area_t bounds;
        if (match.object != NULL) bounds = match.bounds;
        else bounds = control_bounds;
        if (lv_obj_add_event_cb(control, pressed_control_event, LV_EVENT_ALL, context) == NULL) {
            context->input_error = ESP32OS_LVGL_NO_MEMORY;
            return;
        }
        context->pressed_control = control;
        if (match.object != NULL && match.object != control) {
            if (lv_obj_add_event_cb(match.object, pressed_control_event, LV_EVENT_ALL, context) == NULL) {
                clear_pressed_feedback(context);
                context->input_error = ESP32OS_LVGL_NO_MEMORY;
                return;
            }
            context->feedback_control = match.object;
        }
        context->feedback_knob = match.knob;
        show_feedback_bounds(context, bounds);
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
    esp32os_lvgl *context = lv_display_get_user_data(display);
    if (context->scanout != NULL) {
        // Native submission is synchronous; an outstanding flush is a protocol error.
        context->flush_error = ESP32OS_LVGL_INVALID;
        lv_display_flush_ready(display);
    }
}

static void flush_display(lv_display_t *display, const lv_area_t *area, uint8_t *pixels)
{
    esp32os_lvgl *context = (esp32os_lvgl *) lv_display_get_user_data(display);
    const uint64_t flush_start = context->clock->monotonic_ns();
    if (context->scanout != NULL) {
        if (!context->lease_live || pixels != context->draw_buffer) {
            context->flush_error = ESP32OS_LVGL_INVALID;
        }
        ++context->flush_count;
        if (lv_display_flush_is_last(display) && context->flush_error == 0) {
            int32_t status = context->scanout->present(context->lease.id, context->lease.generation,
                                                     &context->scanout_metrics);
            if (status == 0) context->lease_live = false;
            else context->flush_error = status < 0 ? status : ESP32OS_LVGL_INVALID;
        }
        lv_display_flush_ready(display);
        const uint64_t end = context->clock->monotonic_ns();
        context->flush_ns += end >= flush_start ? end - flush_start : 0;
        context->flush_pixels += (uint64_t)lv_area_get_width(area) * lv_area_get_height(area);
        return;
    }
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

#ifdef LVGL_NATIVE_DIRECT
static int32_t record_native_timing(esp32os_lvgl *context, uint32_t timer_us,
                                    uint32_t acquire_us, uint32_t render_us)
{
    if (context->scanout == NULL || context->native_sample_count == 32) return 0;
    uint32_t *sample = context->native_samples[context->native_sample_count++];
    sample[0] = timer_us;
    sample[1] = acquire_us;
    sample[2] = context->scanout_metrics.cache_us;
    sample[3] = context->scanout_metrics.submit_us;
    sample[4] = context->scanout_metrics.confirmed_us;
    sample[5] = render_us;
    if (context->native_sample_count != 1 && context->native_sample_count % 8 != 0) return 0;

    char data[4096];
    int length = lv_snprintf(data, sizeof(data),
        "timer_without_flush_us,acquire_us,cache_us,submit_us,confirmed_us,render_us\n");
    if (length < 0 || (size_t)length >= sizeof(data)) return ESP32OS_LVGL_INVALID;
    for (uint8_t i = 0; i < context->native_sample_count; ++i) {
        const uint32_t *row = context->native_samples[i];
        const int added = lv_snprintf(data + length, sizeof(data) - (size_t)length,
            "%u,%u,%u,%u,%u,%u\n", (unsigned)row[0], (unsigned)row[1],
            (unsigned)row[2], (unsigned)row[3], (unsigned)row[4], (unsigned)row[5]);
        if (added < 0 || (size_t)added >= sizeof(data) - (size_t)length) return ESP32OS_LVGL_INVALID;
        length += added;
    }
    const int32_t written = context->api->file_write(
        "native-timings.csv", sizeof("native-timings.csv") - 1u, data, (uint32_t)length);
    return written == length ? 0 : (written < 0 ? written : ESP32OS_LVGL_INVALID);
}
#endif

static int32_t render(esp32os_lvgl *context, bool invalidate, bool acknowledge, uint32_t *next_delay)
{
    context->flush_ns = 0;
    context->draw_ns = 0;
    context->flush_max_ns = 0;
    context->flush_pixels = 0;
    context->flush_count = 0;
    context->draw_count = 0;
    context->scanout_metrics = (esp32os_scanout_metrics){0};
    const uint64_t begin_start = context->clock->monotonic_ns();
    int32_t status = context->scanout != NULL ? acquire_native(context) : context->api->redraw(1);
    const uint64_t begin_end = context->clock->monotonic_ns();
    if (status != 0) return status < 0 ? status : ESP32OS_LVGL_INVALID;
    if (acknowledge && context->scanout != NULL) {
        status = context->api->window(0, 0, 0, 0, "", 0);
        if (status <= 0) return status < 0 ? status : ESP32OS_LVGL_INVALID;
    }
    if (acknowledge && context->scanout == NULL) {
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
    if (context->rgb565_direct == NULL && context->scanout == NULL) {
        context->draw_ns = context->flush_ns;
        context->draw_count = context->flush_count;
    }
    const int32_t end_status = context->scanout != NULL ?
        (context->flush_count == 0 ? cancel_native(context) : 0) : context->api->redraw(0);
    const uint64_t end_end = context->clock->monotonic_ns();
    int32_t log_status = 0;
    const uint32_t render_us = elapsed_us(begin_start, end_end);
    if (context->flush_count != 0 || render_us >= 100000u) {
#ifdef ESP32OS_TOUCH_EVENTS
        if (context->flush_count != 0) {
            char trace[144];
            const uint64_t start_us = begin_start / 1000u;
            const int trace_length = lv_snprintf(trace, sizeof(trace),
                "[DEBUG-touch] stage=lvgl-render kernel_s=%u.%06u duration_us=%u pixels=%u",
                (unsigned)(start_us / 1000000u), (unsigned)(start_us % 1000000u),
                (unsigned)render_us, (unsigned)bounded_u32(context->flush_pixels));
            if (trace_length < 0 || (size_t)trace_length >= sizeof(trace)) return ESP32OS_LVGL_INVALID;
            const int32_t trace_status = context->api->log(trace, (uint32_t)trace_length);
            if (trace_status != 0) return trace_status < 0 ? trace_status : ESP32OS_LVGL_INVALID;
        }
#endif
        char message[384];
        char draw_time_buffer[16];
        const char *draw_time = "unmeasured";
        if (context->scanout == NULL) {
            const int count = lv_snprintf(draw_time_buffer, sizeof(draw_time_buffer), "%u",
                                          (unsigned)bounded_u32(context->draw_ns / 1000u));
            if (count < 0 || (size_t)count >= sizeof(draw_time_buffer)) return ESP32OS_LVGL_INVALID;
            draw_time = draw_time_buffer;
        }
        int length = lv_snprintf(
            message, sizeof(message),
            "LVGL timing: timer_us=%u flush_us=%u flush_max_us=%u flushes=%u draw_us=%s draws=%u pixels=%u begin_us=%u present_us=%u",
            (unsigned) elapsed_us(timer_start, timer_end),
            (unsigned) bounded_u32(context->flush_ns / 1000u),
            (unsigned) bounded_u32(context->flush_max_ns / 1000u),
            (unsigned) context->flush_count, draw_time,
            (unsigned) context->draw_count, (unsigned) bounded_u32(context->flush_pixels),
            (unsigned) elapsed_us(begin_start, begin_end), (unsigned) elapsed_us(timer_end, end_end));
        if (length >= 0 && (size_t)length < sizeof(message) && context->scanout != NULL) {
            const int added = lv_snprintf(message + length, sizeof(message) - (size_t)length,
                " native cache_us=%u submit_us=%u confirmed_us=%u",
                (unsigned)context->scanout_metrics.cache_us,
                (unsigned)context->scanout_metrics.submit_us,
                (unsigned)context->scanout_metrics.confirmed_us);
            if (added < 0 || (size_t)added >= sizeof(message) - (size_t)length)
                length = -1;
            else length += added;
        }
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
    if (native_incremental(context) && context->flush_count != 0) {
        memcpy(context->native_previous_damage, context->native_current_damage,
               context->native_current_count * sizeof(lv_area_t));
        context->native_previous_count = context->native_current_count;
        context->native_current_count = 0;
        context->native_damage_pending = false;
    }
#ifdef LVGL_NATIVE_DIRECT
    if (context->flush_count != 0) {
        const uint64_t timer_ns = timer_end >= timer_start ? timer_end - timer_start : 0;
        const uint32_t timer_us = bounded_u32(
            timer_ns >= context->flush_ns ? (timer_ns - context->flush_ns) / 1000u : 0);
        const int32_t trace_status = record_native_timing(context, timer_us,
            elapsed_us(begin_start, begin_end), render_us);
        if (trace_status != 0) return trace_status;
    }
#endif
    return 0;
}

uint32_t esp32os_lvgl_dimensions(const esp32os_lvgl *context)
{
    return context->width << 16 | context->height;
}

static int32_t create_lvgl(const esp32os_api *api, const char *title, uint32_t title_len,
                           uint32_t buffer_lines, esp32os_lvgl **output, bool direct, bool native)
{
#ifndef LVGL_NATIVE_DIRECT
    if (native) return ESP32OS_UNSUPPORTED;
#endif
    if (output == NULL) return ESP32OS_LVGL_INVALID;
    *output = NULL;
    if (api == NULL || api->abi_version != ESP32OS_APP_ABI ||
        api->struct_size < sizeof(esp32os_api) || api->get_interface == NULL || api->log == NULL ||
        (title == NULL && title_len != 0) || title_len > 128u)
        return ESP32OS_LVGL_INVALID;
    if (active_context != NULL) return ESP32OS_LVGL_BUSY;

    const void *table = NULL;
    const esp32os_scanout_v1 *scanout = NULL;
    const esp32os_clock_v2 *native_clock = NULL;
    esp32os_scanout_info info = {0};
    if (native) {
        int32_t clock_status = api->get_interface(ESP32OS_CAP_CLOCK, 2, &table);
        if (clock_status != 0) return clock_status < 0 ? clock_status : ESP32OS_LVGL_INVALID;
        native_clock = table;
        if (native_clock == NULL || native_clock->version != 2 ||
            native_clock->struct_size < sizeof(*native_clock) ||
            native_clock->monotonic_ns == NULL || native_clock->sleep_ms == NULL)
            return ESP32OS_LVGL_INVALID;
        int32_t result = api->get_interface(ESP32OS_CAP_SCANOUT, 1, &table);
        if (result != 0) return result < 0 ? result : ESP32OS_LVGL_INVALID;
        scanout = table;
        if (scanout == NULL || scanout->version != 1 || scanout->struct_size < sizeof(*scanout) ||
            scanout->query == NULL || scanout->enter == NULL || scanout->acquire == NULL ||
            scanout->present == NULL || scanout->cancel == NULL || scanout->leave == NULL ||
            scanout->pointer == NULL) return ESP32OS_LVGL_INVALID;
        result = scanout->query(&info);
        if (result != 0) return result < 0 ? result : ESP32OS_LVGL_INVALID;
        if (info.width == 0 || info.height == 0 || info.width > 32767u || info.height > 32767u ||
            info.width != info.physical_height || info.height != info.physical_width ||
            info.format != ESP32OS_SCANOUT_RGB565 || info.buffers < 2 ||
            info.alignment < 2 || (info.alignment & (info.alignment - 1u)) != 0 ||
            (uint64_t)info.physical_width * 2u != info.stride ||
            (uint64_t)info.stride * info.physical_height != info.bytes ||
            (info.orientation != ESP32OS_SCANOUT_LANDSCAPE_LEFT &&
             info.orientation != ESP32OS_SCANOUT_LANDSCAPE_RIGHT))
            return ESP32OS_LVGL_INVALID;
    }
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
    context->scanout = scanout;
    context->native_clock = native_clock;
    context->scanout_info = info;
    context->needs_full_redraw = true;

    if (native) {
        context->lvgl_pool = api->alloc(LV_MEM_SIZE);
        if (context->lvgl_pool == NULL) {
            esp32os_lvgl_destroy(context);
            return ESP32OS_LVGL_NO_MEMORY;
        }
        status = scanout->enter();
        if (status != 0) {
            esp32os_lvgl_destroy(context);
            return status < 0 ? status : ESP32OS_LVGL_INVALID;
        }
        context->scanout_entered = true;
        status = scanout->query(&context->scanout_info);
        if (status != 0 ||
            context->scanout_info.width != info.width || context->scanout_info.height != info.height ||
            context->scanout_info.bytes != info.bytes || context->scanout_info.stride != info.stride ||
            context->scanout_info.physical_width != info.physical_width ||
            context->scanout_info.physical_height != info.physical_height ||
            context->scanout_info.format != info.format || context->scanout_info.alignment != info.alignment ||
            context->scanout_info.buffers != info.buffers ||
            (context->scanout_info.orientation != ESP32OS_SCANOUT_LANDSCAPE_LEFT &&
             context->scanout_info.orientation != ESP32OS_SCANOUT_LANDSCAPE_RIGHT)) {
            esp32os_lvgl_destroy(context);
            return status < 0 ? status : ESP32OS_LVGL_INVALID;
        }
    }
    status = native ? 0 : api->redraw(1);
    if (status == 0) {
        status = api->window(0, 0, 0, 0, title, title_len);
        const int32_t end_status = native ? 0 : api->redraw(0);
        if (status >= 0 && end_status != 0) status = end_status;
    }
    if (status <= 0) {
        esp32os_lvgl_destroy(context);
        return status < 0 ? status : ESP32OS_LVGL_INVALID;
    }

    const uint32_t dimensions = native ? info.width << 16 | info.height : (uint32_t) status;
    context->width = dimensions >> 16;
    context->height = dimensions & 0xFFFFu;
    if (context->width == 0 || context->height == 0 ||
        context->width > 32767u || context->height > 32767u ||
        context->width * 2u > ESP32OS_LVGL_MAX_FLUSH_BYTES) {
        esp32os_lvgl_destroy(context);
        return ESP32OS_LVGL_INVALID;
    }

    if (native) {
        context->draw_buffer_size = info.bytes;
        status = acquire_native(context);
        if (status != 0) {
            esp32os_lvgl_destroy(context);
            return status;
        }
    } else {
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
    }
    if (context->lvgl_pool == NULL) context->lvgl_pool = api->alloc(LV_MEM_SIZE);
    if (context->lvgl_pool == NULL) {
        esp32os_lvgl_destroy(context);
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
                           context->draw_buffer_size, native ?
                           (native_incremental(context) ? LV_DISPLAY_RENDER_MODE_DIRECT : LV_DISPLAY_RENDER_MODE_FULL) :
                           LV_DISPLAY_RENDER_MODE_PARTIAL);
    if (native) {
        if (native_incremental(context)) {
            context->native_previous_damage[0] = (lv_area_t){0, 0,
                (int32_t)context->width - 1, (int32_t)context->height - 1};
            context->native_previous_count = 1;
            lv_display_add_event_cb(context->display, native_invalidate, LV_EVENT_INVALIDATE_AREA, context);
            lv_obj_invalidate(lv_display_get_screen_active(context->display));
        }
        if (!register_native_blend()) {
            esp32os_lvgl_destroy(context);
            return ESP32OS_LVGL_NO_MEMORY;
        }
        context->blend_handler_registered = true;
    } else if (context->rgb565_direct != NULL) {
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
    return create_lvgl(api, title, title_len, buffer_lines, output, false, false);
}

int32_t esp32os_lvgl_create_direct(const esp32os_api *api, const char *title, uint32_t title_len,
                                   uint32_t buffer_lines, esp32os_lvgl **output)
{
    return create_lvgl(api, title, title_len, buffer_lines, output, true, false);
}

int32_t esp32os_lvgl_create_native(const esp32os_api *api, const char *title, uint32_t title_len,
                                  esp32os_lvgl **output)
{
    return create_lvgl(api, title, title_len, 0, output, false, true);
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
    if (context->scanout != NULL && context->scanout_entered) {
        if (cancel_native(context) != 0) {
            static const char message[] = "LVGL native lease cancellation failed; ownership retained for recovery";
            context->api->log(message, sizeof(message) - 1u);
        }
        if (context->scanout->leave() != 0) {
            static const char message[] = "LVGL native fullscreen exit failed; ownership retained for recovery";
            context->api->log(message, sizeof(message) - 1u);
        }
    }
    if (context->draw_buffer != NULL && context->scanout == NULL) context->api->free(context->draw_buffer);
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

    if (context->scanout != NULL &&
        (output->kind == ESP32OS_EVENT_POINTER || output->kind == ESP32OS_EVENT_TIMEOUT)) {
        esp32os_event pointer = {0};
        status = context->scanout->pointer(&pointer);
        if (status != 0) return status < 0 ? status : ESP32OS_LVGL_INVALID;
        if (pointer.kind != ESP32OS_EVENT_POINTER || pointer.x < 0 || pointer.y < 0 ||
            pointer.x >= (int32_t)context->width || pointer.y >= (int32_t)context->height)
            return ESP32OS_LVGL_INVALID;
        if (pointer.x != context->pointer_x || pointer.y != context->pointer_y ||
            (pointer.buttons != 0) != context->pointer_pressed) *output = pointer;
        else if (output->kind == ESP32OS_EVENT_POINTER) *output = (esp32os_event){0};
    }
    context->needs_full_redraw = output->kind == ESP32OS_EVENT_REDRAW;
    if (output->kind == ESP32OS_EVENT_POINTER) {
        context->pointer_x = output->x;
        context->pointer_y = output->y;
        context->pointer_pressed = output->buttons != 0;
#ifdef ESP32OS_TOUCH_EVENTS
        const uint64_t touch_us = context->clock->monotonic_ns() / 1000u;
#endif
        lv_indev_read(context->pointer);
        if (context->input_error != 0) return context->input_error;
#ifdef ESP32OS_TOUCH_EVENTS
        char message[160];
        const int length = lv_snprintf(message, sizeof(message),
            "[DEBUG-touch] stage=lvgl kernel_s=%u.%06u buttons=%u",
            (unsigned)(touch_us / 1000000u), (unsigned)(touch_us % 1000000u),
            (unsigned)output->buttons);
        if (length < 0 || (size_t)length >= sizeof(message)) return ESP32OS_LVGL_INVALID;
        const int32_t log_status = context->api->log(message, (uint32_t)length);
        if (log_status != 0) return log_status < 0 ? log_status : ESP32OS_LVGL_INVALID;
#endif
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
    esp32os_lvgl_hati_font *source = (esp32os_lvgl_hati_font *) font->dsc;
    if (source->icons && !(code >= 0xe000u && code <= 0xf8ffu) &&
        !(code >= 0xf0000u && code <= 0xffffdu) && !(code >= 0x100000u && code <= 0x10fffdu))
    {
        if (!source->warned_non_icon_text) {
            static const char message[] = "LVGL: non-icon text requested with Material Symbols; using fallback font";
            source->api->log(message, sizeof(message) - 1u);
            source->warned_non_icon_text = true;
        }
        return false;
    }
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
        source->icons = index == 3;
        source->font = (lv_font_t) {
            .get_glyph_dsc = hati_glyph_info,
            .get_glyph_bitmap = hati_glyph_bitmap,
            .line_height = (int32_t) info.height,
            .base_line = 0,
            .dsc = source,
            .fallback = source->icons ? &lv_font_montserrat_28 : NULL,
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

int32_t esp32os_lvgl_scene_feedback(esp32os_lvgl *context, lv_obj_t *screen, uint32_t kind,
                                   int32_t x, int32_t y, uint32_t width, uint32_t height)
{
    if (!valid_screen(context, screen) || kind > 3u || width == 0 || height == 0 ||
        width > 32767 || height > 32767) return ESP32OS_LVGL_INVALID;
    lv_obj_t *parent = scene_target(screen);
    lv_obj_t *object = NULL;
    if (kind >= 2u) {
        uint32_t count = lv_obj_get_child_count(parent);
        for (uint32_t i = 0; i < count; ++i) {
            lv_obj_t *child = lv_obj_get_child(parent, (int32_t)i);
            if (lv_obj_get_style_x(child, LV_PART_MAIN) == x && lv_obj_get_style_y(child, LV_PART_MAIN) == y &&
                lv_obj_get_style_width(child, LV_PART_MAIN) == (int32_t)width &&
                lv_obj_get_style_height(child, LV_PART_MAIN) == (int32_t)height &&
                lv_obj_check_type(child, kind == 2u ? &lv_slider_class : &lv_arc_class)) {
                if (object != NULL) return ESP32OS_LVGL_INVALID;
                object = child;
            }
        }
        if (object == NULL) return ESP32OS_LVGL_INVALID;
    } else {
        if (esp32os_lvgl_largest_free(context) < 8192u) return ESP32OS_LVGL_NO_MEMORY;
        object = lv_obj_create(parent);
        if (object == NULL) return ESP32OS_LVGL_NO_MEMORY;
        lv_obj_remove_style_all(object);
        lv_obj_clear_flag(object, LV_OBJ_FLAG_CLICKABLE | LV_OBJ_FLAG_SCROLLABLE);
        lv_obj_set_pos(object, x, y);
        lv_obj_set_size(object, (int32_t)width, (int32_t)height);
    }
    lv_obj_add_flag(object, LV_OBJ_FLAG_USER_1);
    lv_obj_set_user_data(object, (void *)(uintptr_t)(kind + 1u));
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
    if (context->feedback_knob && context->feedback_control == control && context->press_overlay != NULL)
        show_feedback_bounds(context, feedback_knob_bounds(control));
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
