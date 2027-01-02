#include "esp32os_lvgl_native.h"
#include "draw/lv_draw_private.h"
#include "draw/sw/blend/lv_draw_sw_blend_to_rgb565.h"

#include <stdio.h>
#include <string.h>

#define WIDTH 40
#define HEIGHT 24
#define CHECK(expression) do { if (!(expression)) { \
    fprintf(stderr, "FAIL line %d: %s\n", __LINE__, #expression); return 1; \
} } while (0)

static unsigned fill_calls;

void *esp32os_lvgl_memory_pool_allocate(size_t size)
{
    (void)size;
    return NULL;
}

static void counted_fill(lv_draw_sw_blend_fill_dsc_t *dsc)
{
    ++fill_calls;
    lv_draw_sw_blend_color_to_rgb565(dsc);
}

#define lv_draw_sw_blend_color_to_rgb565 counted_fill
#include "../esp32os_lvgl_native.c"
#undef lv_draw_sw_blend_color_to_rgb565

static int test_masked_fill(uint32_t orientation, uint8_t opacity, lv_area_t clip)
{
    uint16_t pixels[WIDTH * HEIGHT], expected[WIDTH * HEIGHT];
    uint8_t mask[HEIGHT * (WIDTH + 3)];
    for (unsigned i = 0; i < WIDTH * HEIGHT; ++i)
        pixels[i] = expected[i] = (uint16_t)(i * 43u + 17u);
    for (unsigned i = 0; i < sizeof(mask); ++i)
        mask[i] = (uint8_t)(i * 19u);

    esp32os_scanout_info info = {
        WIDTH, HEIGHT, HEIGHT, WIDTH, HEIGHT * 2u, WIDTH * HEIGHT * 2u,
        2, 2, ESP32OS_SCANOUT_RGB565, orientation,
    };
    lv_area_t area = {0, 0, WIDTH - 1, HEIGHT - 1};
    lv_area_t mask_area = {0, 0, WIDTH - 1, HEIGHT - 1};
    lv_draw_task_t task = {.clip_area = clip};
    lv_draw_sw_blend_dsc_t input = {
        .blend_area = &area, .mask_area = &mask_area, .mask_buf = mask,
        .mask_stride = WIDTH + 3, .mask_res = LV_DRAW_SW_MASK_RES_CHANGED,
        .color = lv_color_hex(0xb02f36), .opa = opacity,
    };
    for (int32_t y = task.clip_area.y1; y <= task.clip_area.y2; ++y) {
        for (int32_t x = task.clip_area.x1; x <= task.clip_area.x2; ++x) {
            size_t index = orientation == ESP32OS_SCANOUT_LANDSCAPE_LEFT ?
                (WIDTH - 1u - (unsigned)x) * HEIGHT + (unsigned)y :
                (unsigned)x * HEIGHT + HEIGHT - 1u - (unsigned)y;
            lv_draw_sw_blend_fill_dsc_t ref = {
                .dest_buf = &expected[index], .dest_w = 1, .dest_h = 1, .dest_stride = 2,
                .color = input.color, .opa = opacity,
                .mask_buf = &mask[y * (WIDTH + 3) + x], .mask_stride = 1,
            };
            lv_draw_sw_blend_color_to_rgb565(&ref);
        }
    }
    fill_calls = 0;
    CHECK(esp32os_lvgl_native_blend(pixels, &info, &task, &input) == 0);
    CHECK(memcmp(pixels, expected, sizeof(pixels)) == 0);
    CHECK(fill_calls <= WIDTH);
    return 0;
}

int main(void)
{
    const uint32_t orientations[] = {
        ESP32OS_SCANOUT_LANDSCAPE_LEFT, ESP32OS_SCANOUT_LANDSCAPE_RIGHT
    };
    const uint8_t opacities[] = {3, 128, 253, 254, 255};
    const lv_area_t clips[] = {
        {4, 3, WIDTH - 5, HEIGHT - 4},
        {0, 0, WIDTH - 1, HEIGHT - 1},
        {0, HEIGHT / 2, WIDTH - 1, HEIGHT / 2},
        {WIDTH - 1, HEIGHT - 1, WIDTH - 1, HEIGHT - 1},
    };
    for (unsigned i = 0; i < sizeof(orientations) / sizeof(orientations[0]); ++i)
        for (unsigned j = 0; j < sizeof(opacities) / sizeof(opacities[0]); ++j)
            for (unsigned k = 0; k < sizeof(clips) / sizeof(clips[0]); ++k)
                CHECK(test_masked_fill(orientations[i], opacities[j], clips[k]) == 0);
    puts("Native masked fill parity and bounded blend calls passed");
    return 0;
}
