#ifndef ESP32OS_SCANOUT_H
#define ESP32OS_SCANOUT_H

#include "esp32os_app.h"

#define ESP32OS_CAP_SCANOUT 22u
#define ESP32OS_SCANOUT_RGB565 1u
#define ESP32OS_SCANOUT_LANDSCAPE_LEFT 1u
#define ESP32OS_SCANOUT_LANDSCAPE_RIGHT 2u

typedef struct {
    uint32_t width, height;
    uint32_t physical_width, physical_height;
    uint32_t stride, bytes, alignment, buffers, format, orientation;
} esp32os_scanout_info;

typedef struct {
    uintptr_t address;
    uint32_t id, generation;
} esp32os_scanout_lease;

typedef struct {
    uint32_t cache_us, submit_us, confirmed_us;
} esp32os_scanout_metrics;

typedef struct {
    uint32_t version, struct_size;
    int32_t (*query)(esp32os_scanout_info *);
    int32_t (*enter)(void);
    int32_t (*acquire)(esp32os_scanout_lease *);
    /* Success means two refresh callbacks confirmed this complete frame. */
    int32_t (*present)(uint32_t id, uint32_t generation, esp32os_scanout_metrics *metrics);
    int32_t (*cancel)(uint32_t id, uint32_t generation);
    int32_t (*leave)(void);
    int32_t (*pointer)(esp32os_event *);
} esp32os_scanout_v1;

#endif
