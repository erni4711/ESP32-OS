#include "esp_heap_caps.h"
#include "esp_attr.h"
#include "esp_err.h"
#include "esp_log.h"
#include "esp32p4/rom/cache.h"
#include "esp_private/cache_utils.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "sdkconfig.h"

int esp32os_app_supported(void)
{
#if CONFIG_ESP_SYSTEM_PMP_IDRAM_SPLIT && CONFIG_SPIRAM_PRE_CONFIGURE_MEMORY_PROTECTION
    ESP_LOGE("native_app", "PSRAM heap is non-executable; rebuild the OS with -NativeApps");
    return 0;
#else
    return 1;
#endif
}

void *esp32os_app_alloc(size_t size)
{
    const uint32_t caps = MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT;
    /* Keep aligned with kern::native_image::MAX_IMAGE_SIZE. */
    if (size == 0 || size > 320 * 1024) {
        return NULL;
    }
    const size_t aligned = (size + 127) & ~(size_t)127;
    if (heap_caps_get_free_size(MALLOC_CAP_SPIRAM) < aligned + 512 * 1024) {
        return NULL;
    }
    return heap_caps_aligned_alloc(128, aligned, caps);
}

void esp32os_app_free(void *pointer)
{
    heap_caps_free(pointer);
}

static void IRAM_ATTR sync_caches(void *argument)
{
    SemaphoreHandle_t done = argument;
    /* P4 has two instruction caches and a write-back L2 cache. */
    Cache_WriteBack_All(CACHE_MAP_L1_DCACHE | CACHE_MAP_L2_CACHE);
    spi_flash_disable_interrupts_caches_and_other_cpu();
    Cache_Invalidate_All(CACHE_MAP_L1_ICACHE_MASK);
    spi_flash_enable_interrupts_caches_and_other_cpu();
    xSemaphoreGive(done);
    vTaskDelete(NULL);
}

int esp32os_app_sync(void *pointer, size_t size)
{
    (void)pointer;
    (void)size;
    if (!esp32os_app_supported()) {
        return ESP_ERR_NOT_SUPPORTED;
    }
    /* App stacks are in PSRAM, which cannot be used with caches disabled.
       xTaskCreate allocates an internal stack, as for the OTA writer. */
    StaticSemaphore_t storage;
    SemaphoreHandle_t done = xSemaphoreCreateBinaryStatic(&storage);
    if (xTaskCreate(sync_caches, "app-cache", 4096, done, 5, NULL) != pdPASS) {
        vSemaphoreDelete(done);
        return ESP_ERR_NO_MEM;
    }
    xSemaphoreTake(done, portMAX_DELAY);
    vSemaphoreDelete(done);
    return ESP_OK;
}
