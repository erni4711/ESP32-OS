#include "esp32os_lvgl_native.h"
#include "draw/lv_draw_private.h"
#include "draw/sw/blend/lv_draw_sw_blend_to_rgb565.h"
#include "misc/lv_area_private.h"

int32_t esp32os_lvgl_native_blend(uint16_t *pixels, const esp32os_scanout_info *info,
                                 lv_draw_task_t *task, const lv_draw_sw_blend_dsc_t *input)
{
    if (pixels == NULL || info == NULL || task == NULL || input == NULL ||
        info->width != info->physical_height || info->height != info->physical_width ||
        info->stride != info->physical_width * 2u ||
        (info->orientation != ESP32OS_SCANOUT_LANDSCAPE_LEFT &&
         info->orientation != ESP32OS_SCANOUT_LANDSCAPE_RIGHT))
        return -33;
    if (input->opa <= LV_OPA_MIN ||
        (input->mask_buf != NULL && input->mask_res == LV_DRAW_SW_MASK_RES_TRANSP)) return 0;
    lv_area_t area;
    if (!lv_area_intersect(&area, input->blend_area, &task->clip_area)) return 0;
    if (input->src_buf != NULL) {
        if (input->src_area == NULL) return -33;
        if (!lv_area_intersect(&area, &area, input->src_area)) return 0;
    }
    const bool masked = input->mask_buf != NULL && input->mask_res != LV_DRAW_SW_MASK_RES_FULL_COVER;
    if (masked) {
        if (input->mask_area == NULL) return -33;
        if (!lv_area_intersect(&area, &area, input->mask_area)) return 0;
    }
    if (area.x1 < 0 || area.y1 < 0 || area.x2 >= (int32_t)info->width ||
        area.y2 >= (int32_t)info->height) return -33;
    const uint32_t pixel_bytes = input->src_buf != NULL ?
        lv_color_format_get_size(input->src_color_format) : 0;
    if (input->src_buf != NULL && (pixel_bytes == 0 ||
        lv_color_format_get_bpp(input->src_color_format) < 8 ||
        (uint64_t)lv_area_get_width(input->src_area) * pixel_bytes > input->src_stride))
        return -34;
    if (input->src_buf != NULL && input->src_color_format != LV_COLOR_FORMAT_RGB565 &&
        input->src_color_format != LV_COLOR_FORMAT_XRGB8888)
        return ESP32OS_UNSUPPORTED;
    const int32_t mask_stride = masked ?
        (input->mask_stride ? input->mask_stride : lv_area_get_width(input->mask_area)) : 0;
    if (masked && mask_stride < lv_area_get_width(input->mask_area)) return -33;
    const uint16_t fill_color = input->src_buf == NULL ? lv_color_to_u16(input->color) : 0;

    if (input->src_buf == NULL && masked) {
        const bool left = info->orientation == ESP32OS_SCANOUT_LANDSCAPE_LEFT;
        const ptrdiff_t step = left ? -(ptrdiff_t)info->height : (ptrdiff_t)info->height;
        for (int32_t y = area.y1; y <= area.y2; ++y) {
            const uint8_t *mask = input->mask_buf +
                (size_t)(y - input->mask_area->y1) * (uint32_t)mask_stride +
                (uint32_t)(area.x1 - input->mask_area->x1);
            const uint32_t row = left ? info->width - 1u - (uint32_t)area.x1 : (uint32_t)area.x1;
            const uint32_t column = left ? (uint32_t)y : info->height - 1u - (uint32_t)y;
            uint16_t *destination = pixels + (size_t)row * info->height + column;
            for (int32_t x = area.x1; x <= area.x2; ++x, ++mask) {
                const uint8_t opa = input->opa >= LV_OPA_MAX ? *mask : LV_OPA_MIX2(*mask, input->opa);
                if (opa == LV_OPA_COVER) *destination = fill_color;
                else if (opa != LV_OPA_TRANSP) *destination = lv_color_16_16_mix(fill_color, *destination, opa);
                if (x != area.x2) destination += step;
            }
        }
        return 0;
    }

    for (int32_t x = area.x1; x <= area.x2; ++x) {
        const uint32_t row = info->orientation == ESP32OS_SCANOUT_LANDSCAPE_LEFT ?
            info->width - 1u - (uint32_t)x : (uint32_t)x;
        if (input->src_buf == NULL && !masked) {
            const uint32_t column = info->orientation == ESP32OS_SCANOUT_LANDSCAPE_LEFT ?
                (uint32_t)area.y1 : info->height - 1u - (uint32_t)area.y2;
            lv_draw_sw_blend_fill_dsc_t fill = {
                .dest_buf = pixels + (size_t)row * info->height + column,
                .dest_w = lv_area_get_height(&area), .dest_h = 1,
                .dest_stride = info->stride, .color = input->color, .opa = input->opa,
            };
            lv_draw_sw_blend_color_to_rgb565(&fill);
            continue;
        }
        for (int32_t y = area.y1; y <= area.y2; ++y) {
            const uint32_t column = info->orientation == ESP32OS_SCANOUT_LANDSCAPE_LEFT ?
                (uint32_t)y : info->height - 1u - (uint32_t)y;
            uint16_t *destination = pixels + (size_t)row * info->height + column;
            const uint8_t *mask = masked ? input->mask_buf +
                (size_t)(y - input->mask_area->y1) * (uint32_t)mask_stride +
                (uint32_t)(x - input->mask_area->x1) : NULL;
            lv_draw_sw_blend_image_dsc_t image = {
                .dest_buf = destination, .dest_w = 1, .dest_h = 1, .dest_stride = 2,
                .src_buf = (const uint8_t *)input->src_buf +
                    (size_t)(y - input->src_area->y1) * input->src_stride +
                    (uint32_t)(x - input->src_area->x1) * pixel_bytes,
                .src_stride = input->src_stride, .src_color_format = input->src_color_format,
                .opa = input->opa, .blend_mode = input->blend_mode,
                .mask_buf = mask, .mask_stride = 1,
            };
            lv_draw_sw_blend_image_to_rgb565(&image);
        }
    }
    return 0;
}
