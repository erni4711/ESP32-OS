#ifndef ESP32OS_APP_H
#define ESP32OS_APP_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define ESP32OS_APP_ABI 1u
#define ESP32OS_WAIT_FOREVER UINT32_MAX
#define ESP32OS_EVENT_TIMEOUT 0u
#define ESP32OS_EVENT_REDRAW 1u
#define ESP32OS_EVENT_KEY 2u
#define ESP32OS_EVENT_BUTTON 3u
#define ESP32OS_EVENT_POINTER 6u
#define ESP32OS_BUTTON_CLOSE 1u
#define ESP32OS_NOT_FOUND (-5)

typedef struct esp32os_event {
    uint32_t kind;
    uint32_t value;
    int32_t x;
    int32_t y;
    uint32_t buttons;
} esp32os_event;

typedef struct esp32os_api {
    uint32_t abi_version;
    uint32_t struct_size;
    /* (0,0,0,0) creates borderless fullscreen; result packs width:height.
       Other valid dimensions create a framed window and return zero. */
    int32_t (*window)(int32_t x, int32_t y, uint32_t width, uint32_t height,
                      const char *title, uint32_t title_len);
    int32_t (*redraw)(uint32_t begin);
    int32_t (*rectangle)(int32_t x, int32_t y, uint32_t width, uint32_t height, uint32_t color);
    int32_t (*text)(int32_t x, int32_t y, uint32_t color, const char *text, uint32_t len);
    int32_t (*button)(int32_t x, int32_t y, uint32_t width, uint32_t height, uint32_t id, uint32_t color);
    int32_t (*event)(uint32_t timeout_ms, esp32os_event *output);
    int32_t (*file_read)(const char *name, uint32_t name_len, uint32_t offset, void *buffer, uint32_t capacity);
    int32_t (*file_write)(const char *name, uint32_t name_len, const void *buffer, uint32_t len);
    void *(*alloc)(uint32_t size);
    int32_t (*free)(void *pointer);
    int32_t (*log)(const char *text, uint32_t len);
} esp32os_api;

#if UINTPTR_MAX == UINT32_MAX
#ifdef __cplusplus
static_assert(sizeof(esp32os_api) == 52 && sizeof(esp32os_event) == 20, "ESP32-OS ABI layout");
#else
_Static_assert(sizeof(esp32os_api) == 52 && sizeof(esp32os_event) == 20, "ESP32-OS ABI layout");
#endif
#endif

/* Emit once per app. The loader requires this ELF note before executing code. */
#define ESP32OS_APP_NOTE \
    __attribute__((used, section(".note.esp32os"), aligned(4))) \
    static const struct { \
        uint32_t name_size, desc_size, type; \
        char name[8]; \
        uint32_t abi; \
    } esp32os_app_note = {8, 4, 1, "ESP32OS", ESP32OS_APP_ABI}

int32_t esp32os_app_main(const esp32os_api *api, const char *arguments, uint32_t arguments_len);

#ifdef __cplusplus
}
#endif
#endif
