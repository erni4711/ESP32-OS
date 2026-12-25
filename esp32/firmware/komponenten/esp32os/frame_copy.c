#include "frame_copy.h"
#include <stdlib.h>
#include <stdatomic.h>
#include "esp_async_fbcpy.h"
#include "esp_cache.h"
#include "esp_check.h"
#include "esp_heap_caps.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"

static const char *TAG = "frame_copy";

struct esp32os_frame_copy {
    esp_async_fbcpy_handle_t dma;
    esp32os_frame_copy_callback_t callback;
    void *user;
    atomic_bool busy;
    StaticSemaphore_t done_storage;
    SemaphoreHandle_t done;
};

static bool copy_done(esp_async_fbcpy_handle_t dma,
    esp_async_fbcpy_event_data_t *event, void *user)
{
    (void)dma;
    (void)event;
    struct esp32os_frame_copy *handle = user;
    atomic_store_explicit(&handle->busy, false, memory_order_release);
    return handle->callback(handle->user);
}

esp_err_t esp32os_frame_copy_new(esp32os_frame_copy_handle_t *out)
{
    ESP_RETURN_ON_FALSE(out, ESP_ERR_INVALID_ARG, TAG, "missing output handle");
    struct esp32os_frame_copy *handle = heap_caps_calloc(
        1, sizeof(*handle), MALLOC_CAP_INTERNAL | MALLOC_CAP_8BIT);
    ESP_RETURN_ON_FALSE(handle, ESP_ERR_NO_MEM, TAG, "no copy context");
    atomic_init(&handle->busy, false);
    handle->done = xSemaphoreCreateBinaryStatic(&handle->done_storage);
    if (!handle->done) {
        free(handle);
        ESP_RETURN_ON_FALSE(false, ESP_ERR_NO_MEM, TAG, "no completion semaphore");
    }
    esp_async_fbcpy_config_t config = {};
    esp_err_t error = esp_async_fbcpy_install(&config, &handle->dma);
    if (error != ESP_OK) {
        vSemaphoreDelete(handle->done);
        free(handle);
        ESP_RETURN_ON_ERROR(error, TAG, "DMA2D install failed");
    }
    *out = handle;
    return ESP_OK;
}

esp_err_t esp32os_frame_copy_submit(esp32os_frame_copy_handle_t handle,
    const uint16_t *source, uint16_t *target, size_t width, size_t height,
    esp32os_frame_copy_callback_t callback, void *user)
{
    ESP_RETURN_ON_FALSE(handle && source && target && callback && width && height &&
        width <= SIZE_MAX / height / 2, ESP_ERR_INVALID_ARG, TAG, "invalid copy");
    bool expected = false;
    ESP_RETURN_ON_FALSE(atomic_compare_exchange_strong(&handle->busy, &expected, true),
        ESP_ERR_INVALID_STATE, TAG, "copy already running");
    esp_err_t ret = ESP_OK;
    size_t bytes = width * height * 2;
    ESP_GOTO_ON_ERROR(esp_cache_msync((void *)source, bytes,
        ESP_CACHE_MSYNC_FLAG_DIR_C2M | ESP_CACHE_MSYNC_FLAG_UNALIGNED),
        err, TAG, "source writeback failed");
    ESP_GOTO_ON_ERROR(esp_cache_msync(target, bytes, ESP_CACHE_MSYNC_FLAG_DIR_M2C),
        err, TAG, "destination invalidation failed");
    esp_async_fbcpy_trans_desc_t transaction = {
        .src_buffer = source,
        .dst_buffer = target,
        .src_buffer_size_x = width,
        .src_buffer_size_y = height,
        .dst_buffer_size_x = width,
        .dst_buffer_size_y = height,
        .copy_size_x = width,
        .copy_size_y = height,
        .pixel_format_unique_id = {
            .color_type_id = COLOR_TYPE_ID(COLOR_SPACE_RGB, COLOR_PIXEL_RGB565),
        },
    };
    handle->callback = callback;
    handle->user = user;
    ESP_GOTO_ON_ERROR(esp_async_fbcpy(handle->dma, &transaction, copy_done, handle),
        err, TAG, "DMA2D submission failed");
    return ESP_OK;
err:
    atomic_store_explicit(&handle->busy, false, memory_order_release);
    return ret;
}

static bool copy_wake(void *user)
{
    struct esp32os_frame_copy *handle = user;
    BaseType_t woken = pdFALSE;
    xSemaphoreGiveFromISR(handle->done, &woken);
    return woken == pdTRUE;
}

esp_err_t esp32os_frame_copy_wait(esp32os_frame_copy_handle_t handle,
    const uint16_t *source, uint16_t *target, size_t width, size_t height,
    uint32_t timeout_ms)
{
    ESP_RETURN_ON_FALSE(handle && timeout_ms, ESP_ERR_INVALID_ARG, TAG, "invalid copy wait");
    ESP_RETURN_ON_FALSE(!atomic_load_explicit(&handle->busy, memory_order_acquire),
        ESP_ERR_INVALID_STATE, TAG, "copy already running");
    xSemaphoreTake(handle->done, 0);
    ESP_RETURN_ON_ERROR(esp32os_frame_copy_submit(handle, source, target, width, height,
        copy_wake, handle), TAG, "copy failed");
    TickType_t ticks = pdMS_TO_TICKS(timeout_ms);
    ESP_RETURN_ON_FALSE(xSemaphoreTake(handle->done, ticks ? ticks : 1) == pdTRUE,
        ESP_ERR_TIMEOUT, TAG, "DMA2D completion timed out");
    ESP_RETURN_ON_ERROR(esp_cache_msync(target, width * height * 2, ESP_CACHE_MSYNC_FLAG_DIR_M2C),
        TAG, "completed destination invalidation failed");
    return ESP_OK;
}

esp_err_t esp32os_frame_copy_delete(esp32os_frame_copy_handle_t handle)
{
    ESP_RETURN_ON_FALSE(handle, ESP_ERR_INVALID_ARG, TAG, "missing copy handle");
    ESP_RETURN_ON_FALSE(!atomic_load_explicit(&handle->busy, memory_order_acquire),
        ESP_ERR_INVALID_STATE, TAG, "copy still running");
    ESP_RETURN_ON_ERROR(esp_async_fbcpy_uninstall(handle->dma), TAG, "DMA2D uninstall failed");
    vSemaphoreDelete(handle->done);
    free(handle);
    return ESP_OK;
}
