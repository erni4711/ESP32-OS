#include <assert.h>
#include <stddef.h>
#include <stdint.h>

#define MALLOC_CAP_SPIRAM 1
#define MALLOC_CAP_8BIT 2
#define IRAM_ATTR
#define CACHE_MAP_L1_DCACHE 1
#define CACHE_MAP_L2_CACHE 2
#define CACHE_MAP_L1_ICACHE_MASK 4
#define ESP_ERR_NOT_SUPPORTED -1
#define ESP_ERR_NO_MEM -2
#define ESP_OK 0
#define pdPASS 1
#define portMAX_DELAY 0
typedef void *SemaphoreHandle_t;
typedef int StaticSemaphore_t;

size_t heap_caps_get_free_size(uint32_t caps);
void *heap_caps_aligned_alloc(size_t alignment, size_t size, uint32_t caps);
void heap_caps_free(void *pointer);
void Cache_WriteBack_All(int flags);
void Cache_Invalidate_All(int flags);
void spi_flash_disable_interrupts_caches_and_other_cpu(void);
void spi_flash_enable_interrupts_caches_and_other_cpu(void);
void xSemaphoreGive(SemaphoreHandle_t semaphore);
void vTaskDelete(void *task);
SemaphoreHandle_t xSemaphoreCreateBinaryStatic(StaticSemaphore_t *storage);
int xTaskCreate(void (*task)(void *), const char *name, int stack, void *argument, int priority, void *handle);
void vSemaphoreDelete(SemaphoreHandle_t semaphore);
void xSemaphoreTake(SemaphoreHandle_t semaphore, int timeout);

#include "native_app.c"

static size_t available, allocated, alignment;

size_t heap_caps_get_free_size(uint32_t caps) { assert(caps == MALLOC_CAP_SPIRAM); return available; }
void *heap_caps_aligned_alloc(size_t a, size_t size, uint32_t caps) {
    assert(caps == (MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT));
    alignment = a;
    allocated = size;
    return &available;
}
void heap_caps_free(void *pointer) { (void)pointer; }
void Cache_WriteBack_All(int flags) { (void)flags; }
void Cache_Invalidate_All(int flags) { (void)flags; }
void spi_flash_disable_interrupts_caches_and_other_cpu(void) {}
void spi_flash_enable_interrupts_caches_and_other_cpu(void) {}
void xSemaphoreGive(SemaphoreHandle_t semaphore) { (void)semaphore; }
void vTaskDelete(void *task) { (void)task; }
SemaphoreHandle_t xSemaphoreCreateBinaryStatic(StaticSemaphore_t *storage) { return storage; }
int xTaskCreate(void (*task)(void *), const char *name, int stack, void *argument, int priority, void *handle) {
    (void)task; (void)name; (void)stack; (void)argument; (void)priority; (void)handle; return pdPASS;
}
void vSemaphoreDelete(SemaphoreHandle_t semaphore) { (void)semaphore; }
void xSemaphoreTake(SemaphoreHandle_t semaphore, int timeout) { (void)semaphore; (void)timeout; }

int main(void) {
    available = 832 * 1024;
    assert(esp32os_app_alloc(320 * 1024) != NULL);
    assert(allocated == 320 * 1024 && alignment == 128);
    assert(esp32os_app_alloc(320 * 1024 + 1) == NULL);
    assert(esp32os_app_alloc(0) == NULL);
    available = 512 * 1024 + 129;
    assert(esp32os_app_alloc(129) == NULL);
    available = 512 * 1024 + 256;
    assert(esp32os_app_alloc(129) != NULL && allocated == 256);
    return 0;
}
