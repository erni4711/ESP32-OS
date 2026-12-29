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
#define ESP32OS_EVENT_IPC_READY 9u
#define ESP32OS_BUTTON_CLOSE 1u
#define ESP32OS_NOT_FOUND (-5)
#define ESP32OS_UNSUPPORTED (-34)
#define ESP32OS_CAP_CLOCK 1u
#define ESP32OS_CAP_FONT_METRICS 2u
#define ESP32OS_CAP_IPC 3u
#define ESP32OS_CAP_WALL_CLOCK 4u
#define ESP32OS_CAP_ATOMIC_STORAGE 5u
#define ESP32OS_CAP_NAMED_STORAGE 6u
#define ESP32OS_CAP_PROCESS 7u
#define ESP32OS_CAP_TEXT_WEBSOCKET 8u
#define ESP32OS_CAP_AUTHENTICATED_GET 9u
#define ESP32OS_CAP_NAMED_SETTINGS 10u
#define ESP32OS_CAP_DEVICE 11u
#define ESP32OS_CAP_RGB565 12u
#define ESP32OS_CAP_AUDIO 16u
#define ESP32OS_CAP_PARTIAL_REDRAW 17u
#define ESP32OS_CAP_IMAGE_BUFFER 18u
#define ESP32OS_CAP_HARDWARE_JPEG 19u
#define ESP32OS_CAP_SINGLE_FRAMEBUFFER 20u /* Retired; reserved for ABI compatibility. */
#define ESP32OS_CAP_FRAME_COPY_BENCHMARK 21u
#define ESP32OS_CAP_HTTPS_LISTENER 13u
#define ESP32OS_CAP_SD_MEDIA 14u
#define ESP32OS_CAP_TEMP_MEDIA 15u
#define ESP32OS_DEVICE_LANGUAGE 1u
#define ESP32OS_DEVICE_WIFI_CONNECTED 2u
#define ESP32OS_DEVICE_BATTERY_PERCENT 3u
#define ESP32OS_DEVICE_BRIGHTNESS 4u
#define ESP32OS_DEVICE_SCREEN_TIMEOUT 5u
#define ESP32OS_DEVICE_WIFI_IPV4 6u
#define ESP32OS_DEVICE_WIFI_RSSI 7u
#define ESP32OS_DEVICE_WIFI_CHANNEL 8u
#define ESP32OS_DEVICE_INTERNAL_FREE_KIB 9u
#define ESP32OS_DEVICE_INTERNAL_TOTAL_KIB 10u
#define ESP32OS_DEVICE_PSRAM_FREE_KIB 11u
#define ESP32OS_DEVICE_PSRAM_TOTAL_KIB 12u
#define ESP32OS_DEVICE_REBOOT 13u
#define ESP32OS_DEVICE_HATI_AUTOSTART 14u
#define ESP32OS_DEVICE_HATI_ADMIN_AUTOSTART 15u
#define ESP32OS_DEVICE_HATI_ADMIN_PIN 16u
#define ESP32OS_PROCESS_RUNNING 0
#define ESP32OS_PROCESS_NORMAL 1
#define ESP32OS_PROCESS_TERMINATED 2
#define ESP32OS_PROCESS_CRASHED 3
#define ESP32OS_PROCESS_OUT_OF_MEMORY 4
#define ESP32OS_IPC_BUSY (-35)
#define ESP32OS_IPC_NO_PEER (-36)
#define ESP32OS_IPC_TOO_SMALL (-37)
#define ESP32OS_IPC_TIMEOUT (-38)
#define ESP32OS_IPC_PEER_GONE (-39)
#define ESP32OS_IPC_EMPTY (-40)
#define ESP32OS_STORAGE_COMMITTED_CLEANUP (-41)
#define ESP32OS_STORAGE_RECOVERY_FAILED (-42)
#define ESP32OS_HTTPS_CANCELLED (-43)
#define ESP32OS_HTTP_REQUEST_CANCELLED (-43)
#define ESP32OS_MEDIA_TOO_LARGE (-44)
#define ESP32OS_HTTP_PENDING 0u
#define ESP32OS_HTTP_READY 1u
#define ESP32OS_HTTP_FAILED 2u
#define ESP32OS_HTTP_CANCELLED 3u
#define ESP32OS_HTTP_TIMED_OUT 4u
#define ESP32OS_WS_CONNECTING 0u
#define ESP32OS_WS_CONNECTED 1u
#define ESP32OS_WS_CLOSED 2u
#define ESP32OS_WS_TIMED_OUT 3u
#define ESP32OS_WS_FAILED 4u
#define ESP32OS_WS_SEND_IDLE 0u
#define ESP32OS_WS_SEND_PENDING 1u
#define ESP32OS_WS_SEND_COMPLETE 2u
#define ESP32OS_WS_CANCELLED (-43)
#define ESP32OS_IPC_REQUEST 1u
#define ESP32OS_IPC_REPLY 2u
#define ESP32OS_IPC_EVENT 3u
#define ESP32OS_IPC_FAILURE 4u
#define ESP32OS_IPC_PEER_EXIT 5u
#define ESP32OS_IPC_MAX_PAYLOAD 2048u

typedef struct esp32os_event {
    uint32_t kind;
    uint32_t value;
    int32_t x;
    int32_t y;
    uint32_t buttons;
} esp32os_event;

typedef struct esp32os_clock_v1 {
    uint32_t version;
    uint32_t struct_size;
    uint64_t (*monotonic_ns)(void);
} esp32os_clock_v1;

typedef struct esp32os_clock_v2 {
    uint32_t version;
    uint32_t struct_size;
    uint64_t (*monotonic_ns)(void);
    int32_t (*sleep_ms)(uint32_t ms);
} esp32os_clock_v2;

typedef struct esp32os_text_websocket_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*connect)(const char *url, uint32_t url_len, const void *ca, uint32_t ca_len);
    int32_t (*send)(uint32_t handle, const void *data, uint32_t len);
    int32_t (*receive)(uint32_t handle, void *buffer, uint32_t capacity);
    int32_t (*close)(uint32_t handle);
} esp32os_text_websocket_v1;

typedef struct esp32os_async_websocket_info {
    uint32_t phase;
    int32_t error;
    uint32_t send_phase;
    int32_t send_error;
    uint32_t receive_length;
    uint32_t worker_running;
} esp32os_async_websocket_info;

/* Experimental; disabled in production firmware. Close/timeout do not imply
   worker termination. Timed-out send delivery is uncertain. */
typedef struct esp32os_text_websocket_v2 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*start)(const char *url, uint32_t url_len, const void *ca, uint32_t ca_len, uint32_t timeout_ms);
    int32_t (*poll)(uint32_t handle, esp32os_async_websocket_info *output);
    int32_t (*send)(uint32_t handle, const void *data, uint32_t len, uint32_t timeout_ms);
    int32_t (*take_send_result)(uint32_t handle);
    int32_t (*receive)(uint32_t handle, void *buffer, uint32_t capacity);
    int32_t (*close)(uint32_t handle);
    int32_t (*release)(uint32_t handle);
} esp32os_text_websocket_v2;

/* Experimental named slot is retained until its worker and socket exit. */
typedef struct esp32os_text_websocket_v3 {
    esp32os_text_websocket_v2 base;
    int32_t (*start_exclusive)(const char *key, uint32_t key_len, const char *url, uint32_t url_len,
                               const void *ca, uint32_t ca_len, uint32_t timeout_ms);
} esp32os_text_websocket_v3;

/* Experimental bounded receive buffer; ranges do not consume the message.
 * Acknowledge it explicitly to permit the next receive. */
typedef struct esp32os_text_websocket_v4 {
    esp32os_text_websocket_v3 base;
    int32_t (*start_bounded)(const char *key, uint32_t key_len, const char *url, uint32_t url_len,
                             const void *ca, uint32_t ca_len, uint32_t timeout_ms, uint32_t capacity);
    int32_t (*receive_part)(uint32_t handle, uint32_t offset, void *output, uint32_t capacity);
    int32_t (*acknowledge)(uint32_t handle);
} esp32os_text_websocket_v4;

/* Retry resize_receive after BUSY; consume any held message first. */
typedef struct esp32os_text_websocket_v5 {
    esp32os_text_websocket_v4 base;
    int32_t (*resize_receive)(uint32_t handle, uint32_t capacity);
} esp32os_text_websocket_v5;

#define ESP32OS_WS_CHUNK_START 1u
#define ESP32OS_WS_CHUNK_END 2u
/* Receive one chunk with a 1..4096-byte buffer; EMPTY means no chunk is ready.
 * The nonnegative return is the byte count; flags mark message boundaries.
 * Chunks may split UTF-8 characters. Switch modes explicitly, retrying BUSY
 * and draining pending messages; transitions occur at message boundaries. */
typedef struct esp32os_text_websocket_v6 {
    esp32os_text_websocket_v5 base;
    int32_t (*start_stream)(const char *key, uint32_t key_len, const char *url, uint32_t url_len,
                            const void *ca, uint32_t ca_len, uint32_t timeout_ms);
    int32_t (*receive_chunk)(uint32_t handle, void *output, uint32_t capacity, uint32_t *flags);
    int32_t (*set_streaming)(uint32_t handle, uint32_t enabled);
} esp32os_text_websocket_v6;

typedef struct esp32os_authenticated_get_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*get)(const char *url, uint32_t url_len, const char *token, uint32_t token_len,
                   const void *ca, uint32_t ca_len, uint32_t image,
                   void *output, uint32_t capacity, uint32_t *status);
} esp32os_authenticated_get_v1;

typedef struct esp32os_async_http_info {
    uint32_t phase;
    uint32_t http_status;
    uint32_t length;
    int32_t error;
    uint32_t worker_running;
} esp32os_async_http_info;

typedef struct esp32os_authenticated_get_v2 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*start)(const char *url, uint32_t url_len, const char *token, uint32_t token_len,
                     const void *ca, uint32_t ca_len, uint32_t image, uint32_t max_bytes, uint32_t timeout_ms);
    int32_t (*poll)(uint32_t handle, esp32os_async_http_info *output);
    int32_t (*read)(uint32_t handle, uint32_t offset, void *output, uint32_t capacity);
    int32_t (*cancel)(uint32_t handle);
    int32_t (*release)(uint32_t handle);
} esp32os_authenticated_get_v2;

/* Sequential reads may return BUSY until data arrives; zero means EOF.
 * Bytes delivered before failure/cancellation/timeout must be discarded.
 * Release does not guarantee that the backend worker has stopped. */
typedef struct esp32os_stream_http_info {
    uint32_t phase;
    uint32_t http_status; /* 0 until response headers arrive */
    uint32_t available;
    int32_t error;
    uint32_t worker_running;
} esp32os_stream_http_info;

typedef struct esp32os_authenticated_get_v3 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*start)(const char *url, uint32_t url_len, const char *token, uint32_t token_len,
                     const void *ca, uint32_t ca_len, uint32_t image, uint32_t max_bytes, uint32_t timeout_ms);
    int32_t (*poll)(uint32_t handle, esp32os_stream_http_info *output);
    int32_t (*read)(uint32_t handle, void *output, uint32_t capacity);
    int32_t (*cancel)(uint32_t handle);
    int32_t (*release)(uint32_t handle);
} esp32os_authenticated_get_v3;

/* Version 4 adds a separate streaming GET that sends no Authorization header.
 * Redirects are not followed. Completion and cleanup match version 3. */
typedef struct esp32os_authenticated_get_v4 {
    esp32os_authenticated_get_v3 base;
    int32_t (*start_public)(const char *url, uint32_t url_len, const void *ca, uint32_t ca_len,
                            uint32_t image, uint32_t max_bytes, uint32_t timeout_ms);
} esp32os_authenticated_get_v4;

/* Version 5 retains the v4 layout. Authenticated start uses a 32 KiB queue
 * and permits reads up to 32 KiB; public starts retain the v4 8 KiB queue. */
typedef esp32os_authenticated_get_v4 esp32os_authenticated_get_v5;

typedef struct esp32os_https_request {
    uint32_t id;
    uint32_t length;
} esp32os_https_request;

typedef struct esp32os_https_listener_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*start)(const void *headers, uint32_t length);
    int32_t (*stop)(uint32_t handle);
    int32_t (*claim)(uint32_t handle, esp32os_https_request *output);
    int32_t (*read)(uint32_t handle, uint32_t request, uint32_t offset, void *output, uint32_t capacity);
    int32_t (*begin_response)(uint32_t handle, uint32_t request, uint32_t status,
                              const void *headers, uint32_t length, uint32_t body_length);
    int32_t (*write_response)(uint32_t handle, uint32_t request, uint32_t offset,
                              const void *data, uint32_t length);
    int32_t (*finish_response)(uint32_t handle, uint32_t request);
} esp32os_https_listener_v1;

typedef struct esp32os_https_listener_v2 {
    esp32os_https_listener_v1 base;
    int32_t (*accept_body)(uint32_t handle, uint32_t request);
} esp32os_https_listener_v2;

typedef struct esp32os_wall_clock_v1 {
    uint32_t version;
    uint32_t struct_size;
    int64_t (*unix_seconds)(void);
    int32_t (*local_seconds)(int64_t utc, int64_t *output);
} esp32os_wall_clock_v1;

typedef struct esp32os_atomic_storage_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*read)(const char *name, uint32_t name_len, uint32_t offset, void *buffer, uint32_t capacity);
    int32_t (*replace)(const char *name, uint32_t name_len, const void *buffer, uint32_t length);
} esp32os_atomic_storage_v1;

/* Read-only image access under the ESP-IDF FAT SD mount. Handles are process-owned. */
typedef struct esp32os_sd_media_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*open)(const char *folder, uint32_t folder_len);
    int32_t (*count)(uint32_t handle);
    int32_t (*name)(uint32_t handle, uint32_t index, void *output, uint32_t capacity);
    int32_t (*read)(uint32_t handle, uint32_t index, uint32_t offset, void *output, uint32_t capacity);
    int32_t (*close)(uint32_t handle);
} esp32os_sd_media_v1;

/* Directory-only enumeration, including the SD root (empty folder path). */
typedef struct esp32os_sd_media_v2 {
    esp32os_sd_media_v1 base;
    int32_t (*open_directories)(const char *folder, uint32_t folder_len);
} esp32os_sd_media_v2;

/* Process-owned bounded scratch media. Append is sequential; read is available
 * only after seal. Close removes the scratch file. */
typedef struct esp32os_temp_media_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*create)(uint32_t max_bytes);
    int32_t (*append)(uint32_t handle, uint32_t offset, const void *data, uint32_t length);
    int32_t (*seal)(uint32_t handle);
    int32_t (*read)(uint32_t handle, uint32_t offset, void *output, uint32_t capacity);
    int32_t (*close)(uint32_t handle);
} esp32os_temp_media_v1;

typedef struct esp32os_named_storage_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*claim)(const char *name, uint32_t name_len);
    int32_t (*release)(uint32_t handle);
    int32_t (*read)(uint32_t handle, const char *name, uint32_t name_len, uint32_t offset,
                    void *buffer, uint32_t capacity);
    int32_t (*replace)(uint32_t handle, const char *name, uint32_t name_len,
                       const void *buffer, uint32_t length);
} esp32os_named_storage_v1;

typedef struct esp32os_named_settings_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*read)(uint32_t handle, const char *name, uint32_t name_len, void *buffer, uint32_t capacity);
    int32_t (*write)(uint32_t handle, const char *name, uint32_t name_len, const void *value, uint32_t length);
} esp32os_named_settings_v1;

typedef struct esp32os_device_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*read)(uint32_t key, int32_t *value);
    int32_t (*write)(uint32_t key, int32_t value);
} esp32os_device_v1;

typedef struct esp32os_rgb565_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*draw)(int32_t x, int32_t y, uint32_t width, uint32_t height,
                    const void *pixels, uint32_t length);
} esp32os_rgb565_v1;

/* Commit dirty pixels from a complete, window-sized process-owned image buffer.
 * The buffer must remain unchanged until present returns. Single-scanout mode
 * is unsupported; v1 strip drawing remains available to existing applications. */
typedef struct esp32os_rgb565_v2 {
    esp32os_rgb565_v1 base;
    int32_t (*present)(uint32_t width, uint32_t height, const void *pixels, uint32_t length,
                      int32_t x, int32_t y, uint32_t dirty_width, uint32_t dirty_height);
} esp32os_rgb565_v2;

#define ESP32OS_RGB565_BLEND_COLOR 0u
#define ESP32OS_RGB565_BLEND_IMAGE 1u
#define ESP32OS_RGB565_BLEND_XRGB8888 2u

/* Blend a solid RGB565 color or a little-endian RGB565/B,G,R,X image into the
 * current window using an optional 8-bit opacity mask and normal blend mode.
 * Buffer lengths include row padding and may not exceed 64 KiB each. Buffers
 * must remain valid and unchanged for the duration of the synchronous call. */
typedef struct esp32os_rgb565_blend {
    int32_t x, y;
    uint32_t width, height, format, color, opacity;
    const void *pixels;
    uint32_t pixels_length, pixels_stride;
    const void *mask;
    uint32_t mask_length, mask_stride;
} esp32os_rgb565_blend;

typedef struct esp32os_rgb565_v3 {
    esp32os_rgb565_v2 base;
    int32_t (*blend)(const esp32os_rgb565_blend *request);
} esp32os_rgb565_v3;

/* Process-owned image buffers; automatically reclaimed on process exit. */
typedef struct esp32os_image_buffer_v1 {
    uint32_t version;
    uint32_t struct_size;
    void *(*allocate)(uint32_t size);
    int32_t (*release)(void *pointer);
} esp32os_image_buffer_v1;

typedef struct esp32os_hardware_jpeg_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*decode)(const void *bytes, uint32_t length, uint32_t *pixels,
                      uint32_t count, uint32_t width, uint32_t height);
} esp32os_hardware_jpeg_v1;

typedef struct esp32os_frame_copy_timings {
    uint32_t width, height, bytes, samples, verified_copies;
    uint32_t copy_us[3], cache_us[3], ready_us[3];
} esp32os_frame_copy_timings;

typedef struct esp32os_frame_copy_benchmark_v1 {
    uint32_t version, struct_size;
    /* Methods: 0 CPU, 1 PPA SRM, 2 AXI-GDMA, 3 DMA2D. Statistics: min/median/max. */
    int32_t (*measure)(uint32_t method, esp32os_frame_copy_timings *timings);
} esp32os_frame_copy_benchmark_v1;

typedef struct esp32os_audio_v2 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*click)(void);
} esp32os_audio_v2;

typedef struct esp32os_audio_v3 {
    esp32os_audio_v2 base;
    int32_t (*switch_click)(void);
} esp32os_audio_v3;

typedef struct esp32os_audio_v4 {
    esp32os_audio_v3 base;
    int32_t (*knock)(void);
} esp32os_audio_v4;

/* Begin a partial repaint, preserving touch targets. Finish with redraw(0). */
typedef struct esp32os_partial_redraw_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*begin)(void);
} esp32os_partial_redraw_v1;

typedef struct esp32os_partial_redraw_v2 {
    esp32os_partial_redraw_v1 base;
    /* 0 restores the default; otherwise 100..60000 ms for this window. */
    int32_t (*set_timeout_ms)(uint32_t timeout_ms);
} esp32os_partial_redraw_v2;

typedef struct esp32os_single_framebuffer_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*enable)(void);
} esp32os_single_framebuffer_v1;

typedef struct esp32os_process_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*launch)(const char *path, uint32_t path_len, const char *arguments, uint32_t arguments_len);
    int32_t (*status)(uint32_t pid);
    int32_t (*window_layer)(uint32_t foreground);
} esp32os_process_v1;

typedef struct esp32os_process_v2 {
    esp32os_process_v1 base;
    int32_t (*close_window)(void);
} esp32os_process_v2;

/* Total accounting includes stack allocations. With global_heap set, peak_bytes
   combines separate peaks and excludes platform allocator metadata.
   Private-heap counters exclude stacks and all global-heap allocations.
   System free-byte snapshots are unattributed; UINT32_MAX means unavailable.
   A nonzero private_heap_reserve_uses invalidates the private-heap peak.
   WebSocket receive counters cover all broker buffers, not transport or TLS. */
typedef struct esp32os_process_memory {
    uint32_t current_bytes, peak_bytes, stack_bytes, global_heap;
    uint32_t private_heap_current_bytes, private_heap_peak_bytes;
    uint32_t system_psram_free_bytes, system_internal_free_bytes;
    uint32_t private_heap_reserve_uses;
    uint32_t websocket_receive_current_bytes, websocket_receive_peak_bytes;
} esp32os_process_memory;

typedef struct esp32os_process_v3 {
    esp32os_process_v2 base;
    int32_t (*memory)(esp32os_process_memory *output);
} esp32os_process_v3;

typedef struct esp32os_process_v4 {
    esp32os_process_v2 base;
    void (*terminate_out_of_memory)(void);
} esp32os_process_v4;

typedef struct esp32os_font_info {
    uint32_t size, height, format;
} esp32os_font_info;

typedef struct esp32os_font_metrics_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*measure)(const void *font, const char *text, uint32_t len);
    int32_t (*draw_clipped)(const void *font, int32_t x, int32_t y, uint32_t color,
                            const char *text, uint32_t len, int32_t clip_x, int32_t clip_y,
                            uint32_t clip_width, uint32_t clip_height);
    int32_t (*info)(const void *font, esp32os_font_info *output);
} esp32os_font_metrics_v1;

typedef struct esp32os_font_glyph {
    uint32_t advance, width, height;
    int32_t x, y;
} esp32os_font_glyph;

typedef struct esp32os_font_metrics_v2 {
    esp32os_font_metrics_v1 base;
    int32_t (*glyph)(const void *font, uint32_t codepoint, esp32os_font_glyph *info,
                     uint8_t *alpha, uint32_t capacity, uint32_t stride);
} esp32os_font_metrics_v2;

typedef struct esp32os_ipc_message {
    uint32_t kind, peer, request_id;
    int32_t status;
    uint32_t length;
} esp32os_ipc_message;

typedef struct esp32os_ipc_v1 {
    uint32_t version;
    uint32_t struct_size;
    int32_t (*publish)(const char *name, uint32_t len, uint32_t version);
    int32_t (*unpublish)(void);
    int32_t (*discover)(const char *name, uint32_t len, uint32_t version, uint32_t *peer);
    int32_t (*request)(uint32_t peer, uint32_t id, uint32_t timeout_ms, const void *data, uint32_t len);
    int32_t (*reply)(uint32_t peer, uint32_t id, const void *data, uint32_t len);
    int32_t (*event)(uint32_t peer, const void *data, uint32_t len);
    int32_t (*receive)(esp32os_ipc_message *info, void *data, uint32_t capacity);
    int32_t (*cancel)(uint32_t id);
} esp32os_ipc_v1;

typedef struct esp32os_ipc_v2 {
    esp32os_ipc_v1 base;
    int32_t (*watch)(uint32_t peer);
    int32_t (*unwatch)(uint32_t peer);
} esp32os_ipc_v2;

typedef struct esp32os_ipc_v3 {
    esp32os_ipc_v2 base;
    int32_t (*enable_event_wake)(void);
} esp32os_ipc_v3;

typedef struct esp32os_ipc_v4 {
    esp32os_ipc_v3 base;
    /* 1: ready, 0: timeout, negative: error. Does not consume UI events. */
    int32_t (*wait_ready)(uint32_t timeout_ms);
} esp32os_ipc_v4;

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
    /* ABI-1 font extension. Font pointers are opaque, process-owned handles.
       Updated kernels share bitmap data and evict it after 10 idle seconds or
       under memory pressure. Handles remain valid; later draw/metrics calls
       reload the file and can return storage, format or memory errors. */
    int32_t (*font_load)(const char *name, uint32_t len, void **font);
    int32_t (*font_draw)(const void *font, int32_t x, int32_t y, uint32_t color, const char *text, uint32_t len);
    void (*font_free)(void *font);
    /* Optional discovery; check struct_size before reading this field. */
    int32_t (*get_interface)(uint32_t id, uint32_t version, const void **output);
} esp32os_api;

#define ESP32OS_APP_BASE_API_SIZE offsetof(esp32os_api, font_load)
#define ESP32OS_APP_FONT_API_SIZE offsetof(esp32os_api, get_interface)

#if UINTPTR_MAX == UINT32_MAX
#ifdef __cplusplus
static_assert(ESP32OS_APP_BASE_API_SIZE == 52 && ESP32OS_APP_FONT_API_SIZE == 64 &&
              sizeof(esp32os_api) == 68 && sizeof(esp32os_event) == 20 &&
              sizeof(esp32os_ipc_message) == 20 && sizeof(esp32os_ipc_v1) == 40 &&
              sizeof(esp32os_ipc_v2) == 48 && sizeof(esp32os_ipc_v3) == 52 && sizeof(esp32os_ipc_v4) == 56 &&
              sizeof(esp32os_wall_clock_v1) == 16 && sizeof(esp32os_atomic_storage_v1) == 16 &&
              sizeof(esp32os_named_storage_v1) == 24 && sizeof(esp32os_named_settings_v1) == 16 &&
              sizeof(esp32os_sd_media_v1) == 28 && sizeof(esp32os_temp_media_v1) == 28 &&
              sizeof(esp32os_device_v1) == 16 && sizeof(esp32os_rgb565_v1) == 12 &&
              sizeof(esp32os_rgb565_v2) == 16 && sizeof(esp32os_rgb565_v3) == 20 &&
              sizeof(esp32os_rgb565_blend) == 52 &&
              sizeof(esp32os_audio_v2) == 12 &&
              sizeof(esp32os_audio_v3) == 16 && sizeof(esp32os_audio_v4) == 20 &&
              sizeof(esp32os_partial_redraw_v1) == 12 && sizeof(esp32os_partial_redraw_v2) == 16 &&
              sizeof(esp32os_single_framebuffer_v1) == 12 && sizeof(esp32os_image_buffer_v1) == 16 && sizeof(esp32os_hardware_jpeg_v1) == 12 &&
              sizeof(esp32os_frame_copy_benchmark_v1) == 12 && sizeof(esp32os_frame_copy_timings) == 56 &&
              sizeof(esp32os_process_v1) == 20 &&
              sizeof(esp32os_process_v2) == 24 &&
              sizeof(esp32os_process_v3) == 28 && sizeof(esp32os_process_v4) == 28 &&
              sizeof(esp32os_process_memory) == 44 &&
              sizeof(esp32os_clock_v2) == 16 && sizeof(esp32os_text_websocket_v1) == 24 &&
              sizeof(esp32os_font_glyph) == 20 && sizeof(esp32os_font_metrics_v2) == 24 &&
              sizeof(esp32os_text_websocket_v2) == 36 && sizeof(esp32os_text_websocket_v3) == 40 &&
              sizeof(esp32os_text_websocket_v4) == 52 && sizeof(esp32os_text_websocket_v5) == 56 &&
              sizeof(esp32os_text_websocket_v6) == 68 &&
              sizeof(esp32os_async_websocket_info) == 24 &&
              sizeof(esp32os_authenticated_get_v1) == 12 && sizeof(esp32os_authenticated_get_v2) == 28 &&
              sizeof(esp32os_async_http_info) == 20 && sizeof(esp32os_stream_http_info) == 20 &&
              sizeof(esp32os_authenticated_get_v3) == 28 && sizeof(esp32os_authenticated_get_v4) == 32 &&
              sizeof(esp32os_https_request) == 8 &&
              sizeof(esp32os_https_listener_v1) == 36 && sizeof(esp32os_https_listener_v2) == 40, "ESP32-OS ABI layout");
#else
_Static_assert(ESP32OS_APP_BASE_API_SIZE == 52 && ESP32OS_APP_FONT_API_SIZE == 64 &&
               sizeof(esp32os_api) == 68 && sizeof(esp32os_event) == 20 &&
               sizeof(esp32os_ipc_message) == 20 && sizeof(esp32os_ipc_v1) == 40 &&
               sizeof(esp32os_ipc_v2) == 48 && sizeof(esp32os_ipc_v3) == 52 && sizeof(esp32os_ipc_v4) == 56 &&
               sizeof(esp32os_wall_clock_v1) == 16 && sizeof(esp32os_atomic_storage_v1) == 16 &&
               sizeof(esp32os_named_storage_v1) == 24 && sizeof(esp32os_named_settings_v1) == 16 &&
               sizeof(esp32os_sd_media_v1) == 28 && sizeof(esp32os_temp_media_v1) == 28 &&
               sizeof(esp32os_device_v1) == 16 && sizeof(esp32os_rgb565_v1) == 12 &&
               sizeof(esp32os_rgb565_v2) == 16 && sizeof(esp32os_rgb565_v3) == 20 &&
               sizeof(esp32os_rgb565_blend) == 52 &&
               sizeof(esp32os_audio_v2) == 12 &&
               sizeof(esp32os_audio_v3) == 16 && sizeof(esp32os_audio_v4) == 20 &&
               sizeof(esp32os_partial_redraw_v1) == 12 && sizeof(esp32os_partial_redraw_v2) == 16 &&
               sizeof(esp32os_single_framebuffer_v1) == 12 && sizeof(esp32os_image_buffer_v1) == 16 && sizeof(esp32os_hardware_jpeg_v1) == 12 &&
               sizeof(esp32os_frame_copy_benchmark_v1) == 12 && sizeof(esp32os_frame_copy_timings) == 56 &&
               sizeof(esp32os_process_v1) == 20 &&
               sizeof(esp32os_process_v2) == 24 &&
               sizeof(esp32os_process_v3) == 28 && sizeof(esp32os_process_v4) == 28 &&
               sizeof(esp32os_process_memory) == 44 &&
               sizeof(esp32os_clock_v2) == 16 && sizeof(esp32os_text_websocket_v1) == 24 &&
               sizeof(esp32os_font_glyph) == 20 && sizeof(esp32os_font_metrics_v2) == 24 &&
               sizeof(esp32os_text_websocket_v2) == 36 && sizeof(esp32os_text_websocket_v3) == 40 &&
               sizeof(esp32os_text_websocket_v4) == 52 && sizeof(esp32os_text_websocket_v5) == 56 &&
               sizeof(esp32os_text_websocket_v6) == 68 &&
               sizeof(esp32os_async_websocket_info) == 24 &&
               sizeof(esp32os_authenticated_get_v1) == 12 && sizeof(esp32os_authenticated_get_v2) == 28 &&
               sizeof(esp32os_async_http_info) == 20 && sizeof(esp32os_stream_http_info) == 20 &&
               sizeof(esp32os_authenticated_get_v3) == 28 && sizeof(esp32os_authenticated_get_v4) == 32 &&
               sizeof(esp32os_https_request) == 8 &&
               sizeof(esp32os_https_listener_v1) == 36 && sizeof(esp32os_https_listener_v2) == 40, "ESP32-OS ABI layout");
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
