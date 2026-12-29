#include <assert.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

enum {
    ESP_OK = 0, ESP_ERR_NO_MEM = 0x101, ESP_ERR_NOT_SUPPORTED = 0x106,
    JPEG_DOWN_SAMPLING_YUV420, JPEG_DOWN_SAMPLING_YUV422, JPEG_DOWN_SAMPLING_GRAY,
    JPEG_DEC_ALLOC_INPUT_BUFFER, JPEG_DEC_ALLOC_OUTPUT_BUFFER,
    JPEG_DECODE_OUT_FORMAT_GRAY, JPEG_DECODE_OUT_FORMAT_YUV444, JPEG_DECODE_OUT_FORMAT_RGB565,
    JPEG_DECODE_OUT_FORMAT_YUV420,
    JPEG_DEC_RGB_ELEMENT_ORDER_BGR, JPEG_YUV_RGB_CONV_STD_BT601,
};
typedef void *jpeg_decoder_handle_t;
typedef void *SemaphoreHandle_t;
typedef struct { int intr_priority, timeout_ms; } jpeg_decode_engine_cfg_t;
typedef struct { uint32_t width, height; int sample_method; } jpeg_decode_picture_info_t;
typedef struct { int buffer_direction; } jpeg_decode_memory_alloc_cfg_t;
typedef struct { int output_format, rgb_order, conv_std; } jpeg_decode_cfg_t;
#define portMAX_DELAY 0
#define MALLOC_CAP_SPIRAM 1

static int sample = JPEG_DOWN_SAMPLING_YUV420, locked, allocations, calls;
static int expected_format, expected_bpp, decode_error, fail_output, chip_revision = 200;
static size_t output_bytes;
static uint32_t expected_header_width = 32, expected_header_height = 16;

static SemaphoreHandle_t xSemaphoreCreateMutex(void) { return &locked; }
static void vSemaphoreDelete(SemaphoreHandle_t mutex) { (void)mutex; }
static void xSemaphoreTake(SemaphoreHandle_t mutex, int wait) {
    (void)mutex; (void)wait; assert(!locked); locked = 1;
}
static void xSemaphoreGive(SemaphoreHandle_t mutex) { (void)mutex; assert(locked); locked = 0; }
static int jpeg_new_decoder_engine(const jpeg_decode_engine_cfg_t *config, jpeg_decoder_handle_t *engine) {
    assert(config->timeout_ms > 0);
    *engine = &locked;
    return ESP_OK;
}
static int jpeg_decoder_get_info(const uint8_t *bytes, uint32_t length, jpeg_decode_picture_info_t *info) {
    assert(bytes && length == 23);
    assert(bytes[2] == 0xff && bytes[3] == 0xc0);
    *info = (jpeg_decode_picture_info_t) { .width = 17, .height = 9, .sample_method = sample };
    return ESP_OK;
}
static void *jpeg_alloc_decoder_mem(size_t length, const jpeg_decode_memory_alloc_cfg_t *config, size_t *actual) {
    if (config->buffer_direction == JPEG_DEC_ALLOC_OUTPUT_BUFFER) {
        output_bytes = length;
        if (fail_output) return NULL;
    }
    *actual = length;
    void *result = malloc(length);
    assert(result);
    allocations++;
    return result;
}
static void heap_caps_free(void *pointer) { allocations--; free(pointer); }
static int esp_cache_get_alignment(int caps, size_t *alignment) {
    assert(caps == MALLOC_CAP_SPIRAM);
    *alignment = 64;
    return ESP_OK;
}
static int efuse_hal_chip_revision(void) { return chip_revision; }
static void *heap_caps_aligned_alloc(size_t alignment, size_t size, int caps) {
    assert(caps == MALLOC_CAP_SPIRAM && size % alignment == 0);
    output_bytes = size;
    if (fail_output) return NULL;
    void *result = malloc(size);
    assert(result);
    allocations++;
    return result;
}
static void *esp32os_jpeg_platz(size_t size) { (void)size; return NULL; }
static void esp32os_jpeg_platz_frei(void *pointer, size_t size) { (void)pointer; (void)size; }
static int jpeg_decoder_process(jpeg_decoder_handle_t engine, const jpeg_decode_cfg_t *config,
                                const uint8_t *input, uint32_t length, uint8_t *output,
                                uint32_t capacity, uint32_t *written) {
    assert(engine && locked && length == 23 && input[0] == 0xff);
    assert(((uint32_t)input[7] << 8 | input[8]) == expected_header_height);
    assert(((uint32_t)input[9] << 8 | input[10]) == expected_header_width);
    assert(config->output_format == expected_format);
    assert(config->rgb_order == JPEG_DEC_RGB_ELEMENT_ORDER_BGR);
    assert(config->conv_std == JPEG_YUV_RGB_CONV_STD_BT601);
    memset(output, 0x5a, capacity);
    *written = capacity;
    return decode_error;
}

#include "../komponenten/esp32os/jpeg.c"

static void complete(void *context, const uint8_t *pixels, uint32_t width, uint32_t height,
                     uint32_t stride, uint32_t bpp) {
    assert(context == &calls && locked && pixels[0] == 0x5a);
    assert(width == 17 && height == 9);
    assert(bpp == (uint32_t)expected_bpp);
    assert(stride == (sample == JPEG_DOWN_SAMPLING_GRAY ? 24 : 32));
    calls++;
}

int main(void) {
    uint8_t input[] = {
        0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x09, 0x00, 0x11, 0x03,
        0x01, 0x22, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xff, 0xd9,
    };
    expected_format = JPEG_DECODE_OUT_FORMAT_RGB565; expected_bpp = 2;
    assert(esp32os_jpeg_dekodieren_rgb565(input, sizeof(input), &calls, complete) == ESP_OK);
    assert(output_bytes == 32 * 16 * 2 && calls == 1 && allocations == 0 && !locked);

    expected_format = JPEG_DECODE_OUT_FORMAT_YUV444; expected_bpp = 3;
    assert(esp32os_jpeg_dekodieren(input, sizeof(input), false, &calls, complete) == ESP_OK);
    assert(output_bytes == 32 * 16 * 3 && calls == 2 && allocations == 0 && !locked);

    expected_format = JPEG_DECODE_OUT_FORMAT_YUV420; expected_bpp = 2;
    assert(esp32os_jpeg_dekodieren(input, sizeof(input), true, &calls, complete) == ESP_OK);
    assert(output_bytes == 32 * 16 * 3 / 2 && calls == 3 && allocations == 0 && !locked);

    chip_revision = 300;
    expected_format = JPEG_DECODE_OUT_FORMAT_YUV444; expected_bpp = 3;
    assert(esp32os_jpeg_dekodieren(input, sizeof(input), true, &calls, complete) == ESP_OK);
    assert(output_bytes == 32 * 16 * 3 && calls == 4 && allocations == 0 && !locked);
    chip_revision = 200;

    sample = JPEG_DOWN_SAMPLING_GRAY;
    input[13] = 0x11;
    expected_header_width = 24;
    expected_format = JPEG_DECODE_OUT_FORMAT_GRAY; expected_bpp = 1;
    assert(esp32os_jpeg_dekodieren_rgb565(input, sizeof(input), &calls, complete) == ESP_OK);
    assert(output_bytes == 24 * 16 && calls == 5 && allocations == 0 && !locked);

    decode_error = 123;
    assert(esp32os_jpeg_dekodieren_rgb565(input, sizeof(input), &calls, complete) == 123);
    assert(calls == 5 && allocations == 0 && !locked);

    decode_error = 0; fail_output = 1;
    assert(esp32os_jpeg_dekodieren_rgb565(input, sizeof(input), &calls, complete) == ESP_ERR_NO_MEM);
    assert(calls == 5 && allocations == 0 && !locked);
    return 0;
}
