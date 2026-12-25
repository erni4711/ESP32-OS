#include <assert.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef int esp_err_t;
typedef int BaseType_t;
typedef uint32_t TickType_t;
typedef struct { int value; } StaticSemaphore_t;
typedef StaticSemaphore_t *SemaphoreHandle_t;
typedef void *esp_async_fbcpy_handle_t;
typedef struct { int unused; } esp_async_fbcpy_config_t;
typedef struct { int unused; } esp_async_fbcpy_event_data_t;
typedef bool (*dma_callback_t)(esp_async_fbcpy_handle_t, esp_async_fbcpy_event_data_t *, void *);
typedef struct {
    const void *src_buffer;
    void *dst_buffer;
    size_t src_buffer_size_x, src_buffer_size_y, dst_buffer_size_x, dst_buffer_size_y;
    size_t src_offset_x, src_offset_y, dst_offset_x, dst_offset_y, copy_size_x, copy_size_y;
    struct { uint32_t color_type_id; } pixel_format_unique_id;
} esp_async_fbcpy_trans_desc_t;

#define ESP_OK 0
#define ESP_FAIL -1
#define ESP_ERR_INVALID_ARG -2
#define ESP_ERR_NO_MEM -3
#define ESP_ERR_INVALID_STATE -4
#define ESP_ERR_TIMEOUT -5
#define MALLOC_CAP_INTERNAL 1
#define MALLOC_CAP_8BIT 2
#define ESP_CACHE_MSYNC_FLAG_DIR_C2M 4
#define ESP_CACHE_MSYNC_FLAG_DIR_M2C 8
#define ESP_CACHE_MSYNC_FLAG_UNALIGNED 1
#define COLOR_SPACE_RGB 1
#define COLOR_PIXEL_RGB565 2
#define COLOR_TYPE_ID(space, pixel) (((space) << 16) | (pixel))
#define pdFALSE 0
#define pdTRUE 1
#define pdMS_TO_TICKS(ms) (ms)
#define ESP_RETURN_ON_FALSE(condition, error, tag, ...) do { (void)(tag); if (!(condition)) return (error); } while (0)
#define ESP_RETURN_ON_ERROR(call, tag, ...) do { (void)(tag); esp_err_t e = (call); if (e != ESP_OK) return e; } while (0)
#define ESP_GOTO_ON_ERROR(call, label, tag, ...) do { (void)(tag); ret = (call); if (ret != ESP_OK) goto label; } while (0)

static dma_callback_t pending_callback;
static void *pending_user;
static esp_async_fbcpy_trans_desc_t pending;
static bool auto_complete = true;
static esp_err_t submit_error;
static int cache_flags[32], cache_calls, uninstalls;

static void complete(void) {
    assert(pending_callback);
    memcpy(pending.dst_buffer, pending.src_buffer, pending.copy_size_x * pending.copy_size_y * 2);
    dma_callback_t callback = pending_callback;
    pending_callback = NULL;
    callback((void *)1, NULL, pending_user);
}

static void *heap_caps_calloc(size_t count, size_t size, int caps) {
    assert(caps == (MALLOC_CAP_INTERNAL | MALLOC_CAP_8BIT));
    return calloc(count, size);
}
static SemaphoreHandle_t xSemaphoreCreateBinaryStatic(StaticSemaphore_t *storage) { storage->value = 0; return storage; }
static void vSemaphoreDelete(SemaphoreHandle_t sem) { (void)sem; }
static void xSemaphoreGiveFromISR(SemaphoreHandle_t sem, BaseType_t *woken) { sem->value = 1; *woken = pdTRUE; }
static int xSemaphoreTake(SemaphoreHandle_t sem, TickType_t ticks) {
    if (ticks && auto_complete && pending_callback) complete();
    if (!sem->value) return pdFALSE;
    sem->value = 0;
    return pdTRUE;
}
static esp_err_t esp_cache_msync(void *address, size_t bytes, int flags) {
    assert(address && bytes && cache_calls < 32);
    cache_flags[cache_calls++] = flags;
    return ESP_OK;
}
static esp_err_t esp_async_fbcpy_install(const esp_async_fbcpy_config_t *config, esp_async_fbcpy_handle_t *out) {
    assert(config); *out = (void *)1; return ESP_OK;
}
static esp_err_t esp_async_fbcpy_uninstall(esp_async_fbcpy_handle_t handle) {
    assert(handle && !pending_callback); ++uninstalls; return ESP_OK;
}
static esp_err_t esp_async_fbcpy(esp_async_fbcpy_handle_t handle, esp_async_fbcpy_trans_desc_t *transaction,
    dma_callback_t callback, void *user) {
    assert(handle && !pending_callback);
    assert(transaction->pixel_format_unique_id.color_type_id == COLOR_TYPE_ID(COLOR_SPACE_RGB, COLOR_PIXEL_RGB565));
    if (submit_error) return submit_error;
    pending = *transaction;
    pending_callback = callback;
    pending_user = user;
    return ESP_OK;
}

#include "frame_copy.c"

int main(void) {
    uint16_t source[256], target[256];
    for (size_t i = 0; i < 256; ++i) source[i] = (uint16_t)(i * 40503);
    esp32os_frame_copy_handle_t handle;
    assert(esp32os_frame_copy_new(&handle) == ESP_OK);
    memset(target, 0xa5, sizeof(target));
    assert(esp32os_frame_copy_wait(handle, source, target, 16, 16, 100) == ESP_OK);
    assert(memcmp(source, target, sizeof(source)) == 0);
    assert(cache_calls == 3);
    assert(cache_flags[0] == (ESP_CACHE_MSYNC_FLAG_DIR_C2M | ESP_CACHE_MSYNC_FLAG_UNALIGNED));
    assert(cache_flags[1] == ESP_CACHE_MSYNC_FLAG_DIR_M2C && cache_flags[2] == ESP_CACHE_MSYNC_FLAG_DIR_M2C);

    cache_calls = 0;
    auto_complete = false;
    memset(target, 0xa5, sizeof(target));
    assert(esp32os_frame_copy_wait(handle, source, target, 16, 16, 100) == ESP_ERR_TIMEOUT);
    assert(target[0] == 0xa5a5 && cache_calls == 2);
    assert(esp32os_frame_copy_delete(handle) == ESP_ERR_INVALID_STATE);
    assert(uninstalls == 0);
    assert(esp32os_frame_copy_wait(handle, source, target, 16, 16, 100) == ESP_ERR_INVALID_STATE);
    complete();

    memset(target, 0xa5, sizeof(target));
    assert(esp32os_frame_copy_wait(handle, source, target, 16, 16, 100) == ESP_ERR_TIMEOUT);
    assert(target[0] == 0xa5a5 && "a late completion token must not finish the next copy");
    complete();
    auto_complete = true;
    assert(esp32os_frame_copy_wait(handle, source, target, 16, 16, 100) == ESP_OK);
    assert(memcmp(source, target, sizeof(source)) == 0);

    submit_error = ESP_FAIL;
    assert(esp32os_frame_copy_wait(handle, source, target, 16, 16, 100) == ESP_FAIL);
    assert(esp32os_frame_copy_delete(handle) == ESP_OK);
    assert(uninstalls == 1);
    return 0;
}
