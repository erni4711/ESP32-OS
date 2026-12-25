#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include "esp_err.h"

typedef struct esp32os_frame_copy *esp32os_frame_copy_handle_t;
typedef bool (*esp32os_frame_copy_callback_t)(void *user);

esp_err_t esp32os_frame_copy_new(esp32os_frame_copy_handle_t *out);
// One complete, cache-line-aligned RGB565 destination; one outstanding copy.
esp_err_t esp32os_frame_copy_submit(esp32os_frame_copy_handle_t handle,
    const uint16_t *source, uint16_t *target, size_t width, size_t height,
    esp32os_frame_copy_callback_t callback, void *user);
// Includes source writeback, DMA completion and CPU-visible destination data.
// On timeout, the destination must remain inaccessible until DMA has stopped.
esp_err_t esp32os_frame_copy_wait(esp32os_frame_copy_handle_t handle,
    const uint16_t *source, uint16_t *target, size_t width, size_t height,
    uint32_t timeout_ms);
// The caller must wait for completion before deleting the handle.
esp_err_t esp32os_frame_copy_delete(esp32os_frame_copy_handle_t handle);
