#ifndef ESP32OS_LVGL_NATIVE_H
#define ESP32OS_LVGL_NATIVE_H

#include "esp32os_scanout.h"
#include "draw/sw/blend/lv_draw_sw_blend_private.h"

int32_t esp32os_lvgl_native_blend(uint16_t *pixels, const esp32os_scanout_info *info,
                                 lv_draw_task_t *task, const lv_draw_sw_blend_dsc_t *input);

#endif
