#ifndef ESP32OS_LVGL_H
#define ESP32OS_LVGL_H

#include "esp32os_app.h"
#include <lvgl.h>

#ifdef __cplusplus
extern "C" {
#endif

#define ESP32OS_LVGL_DEFAULT_BUFFER_LINES 16u
#define ESP32OS_LVGL_MAX_BUFFER_LINES 32u
#define ESP32OS_LVGL_INVALID (-33)
#define ESP32OS_LVGL_NO_MEMORY (-12)
#define ESP32OS_LVGL_BUSY (-35)
#define ESP32OS_LVGL_CLICK_QUEUE_OVERFLOW (-100)

typedef struct esp32os_lvgl esp32os_lvgl;
typedef struct esp32os_lvgl_image esp32os_lvgl_image;

int32_t esp32os_lvgl_create(const esp32os_api *api, const char *title, uint32_t title_len,
                            uint32_t buffer_lines, esp32os_lvgl **output);
/* Opt into direct blending when RGB565 v3 is available; otherwise use strips. */
int32_t esp32os_lvgl_create_direct(const esp32os_api *api, const char *title, uint32_t title_len,
                                   uint32_t buffer_lines, esp32os_lvgl **output);
int32_t esp32os_lvgl_create_native(const esp32os_api *api, const char *title, uint32_t title_len,
                                  esp32os_lvgl **output);
void esp32os_lvgl_destroy(esp32os_lvgl *context);
uint32_t esp32os_lvgl_dimensions(const esp32os_lvgl *context);
int32_t esp32os_lvgl_run_once(esp32os_lvgl *context, uint32_t max_wait_ms, esp32os_event *output);
int32_t esp32os_lvgl_set_redraw_timeout(esp32os_lvgl *context, uint32_t timeout_ms);
int32_t esp32os_lvgl_screen_create(esp32os_lvgl *context, lv_obj_t **output);
int32_t esp32os_lvgl_screen_show(esp32os_lvgl *context, lv_obj_t *screen);
void esp32os_lvgl_screen_destroy(esp32os_lvgl *context, lv_obj_t *screen);
uint32_t esp32os_lvgl_largest_free(esp32os_lvgl *context);
int32_t esp32os_lvgl_scene_clear(esp32os_lvgl *context, lv_obj_t *screen);
int32_t esp32os_lvgl_scene_clear_widgets(esp32os_lvgl *context, lv_obj_t *screen);
int32_t esp32os_lvgl_scene_rect(esp32os_lvgl *context, lv_obj_t *screen, int32_t x, int32_t y,
                               uint32_t width, uint32_t height, uint32_t radius, uint32_t color);
int32_t esp32os_lvgl_scene_rect_batch(esp32os_lvgl *context, lv_obj_t *screen,
                                     const uint8_t *rects, uint32_t length);
int32_t esp32os_lvgl_scene_value_control(esp32os_lvgl *context, lv_obj_t *screen, uint32_t kind,
                                        int32_t x, int32_t y, uint32_t width, uint32_t height,
                                        uint32_t color, uint32_t track, int32_t value);
int32_t esp32os_lvgl_scene_feedback(esp32os_lvgl *context, lv_obj_t *screen, uint32_t kind,
                                   int32_t x, int32_t y, uint32_t width, uint32_t height);
int32_t esp32os_lvgl_scene_control_preview(esp32os_lvgl *context, lv_obj_t *screen, uint32_t slot,
                                          int32_t x, int32_t y, int32_t value, int32_t label_x, int32_t label_y,
                                          const char *text, uint32_t text_len);
int32_t esp32os_lvgl_scene_group_begin(esp32os_lvgl *context, lv_obj_t *screen, uint32_t slot,
                                      int32_t x, int32_t y, uint32_t width, uint32_t height);
int32_t esp32os_lvgl_scene_group_present(esp32os_lvgl *context, lv_obj_t *screen);
int32_t esp32os_lvgl_scene_group_abort(esp32os_lvgl *context, lv_obj_t *screen);
int32_t esp32os_lvgl_scene_label_text(esp32os_lvgl *context, lv_obj_t *screen, uint32_t slot,
                                     int32_t x, int32_t y, const char *text, uint32_t text_len);
int32_t esp32os_lvgl_scene_label(esp32os_lvgl *context, lv_obj_t *screen, int32_t x, int32_t y,
                                uint32_t color, const char *text, uint32_t text_len);
int32_t esp32os_lvgl_scene_label_box(esp32os_lvgl *context, lv_obj_t *screen, int32_t x, int32_t y,
                                    uint32_t width, uint32_t height, uint32_t color, uint32_t font_size,
                                    uint32_t alignment, uint32_t center_y, const char *text, uint32_t text_len);
int32_t esp32os_lvgl_scene_button(esp32os_lvgl *context, lv_obj_t *screen, int32_t x, int32_t y,
                                 uint32_t width, uint32_t height, uint32_t id, uint32_t color,
                                 const char *text, uint32_t text_len);
int32_t esp32os_lvgl_image_create(esp32os_lvgl *context, uint32_t width, uint32_t height,
                                  esp32os_lvgl_image **output);
int32_t esp32os_lvgl_image_write(esp32os_lvgl_image *image, uint32_t offset,
                                 const uint8_t *bytes, uint32_t length);
int32_t esp32os_lvgl_image_show(esp32os_lvgl *context, lv_obj_t *screen, esp32os_lvgl_image *image,
                                int32_t x, int32_t y);
void esp32os_lvgl_image_destroy(esp32os_lvgl_image *image);
int32_t esp32os_lvgl_label_create(esp32os_lvgl *context, int32_t x, int32_t y,
                                  const char *text, uint32_t text_len, lv_obj_t **output);
int32_t esp32os_lvgl_label_set_text(esp32os_lvgl *context, lv_obj_t *label,
                                    const char *text, uint32_t text_len);
int32_t esp32os_lvgl_button_create(esp32os_lvgl *context, int32_t x, int32_t y,
                                   uint32_t width, uint32_t height, uint32_t id,
                                   const char *text, uint32_t text_len, lv_obj_t **output);
int32_t esp32os_lvgl_button_set_text(esp32os_lvgl *context, lv_obj_t *button,
                                     const char *text, uint32_t text_len);
int32_t esp32os_lvgl_take_click(esp32os_lvgl *context, uint32_t *id);

#ifdef __cplusplus
}
#endif
#endif
