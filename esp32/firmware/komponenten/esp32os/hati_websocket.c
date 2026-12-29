#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include "esp_crt_bundle.h"
#include "esp_timer.h"
#include "esp_transport.h"
#include "esp_transport_ssl.h"
#include "esp_transport_tcp.h"
#include "esp_transport_ws.h"
#include "http_parser.h"
#include "native_dns.h"

typedef struct {
    esp_transport_handle_t tls;
    esp_transport_handle_t ws;
    esp_transport_handle_t bridge;
    char host[256];
    char address[64];
    int (*active)(void *);
    void *context;
    int receive_mode;
    bool stream_failed;
    bool stream_started;
    bool stream_first;
    bool stream_fin;
    int stream_remaining;
    int64_t stream_deadline;
    int64_t stream_delivered_at;
    bool stream_delivery_pending;
} hati_websocket;

static bool bridge_active(hati_websocket *socket) {
    return socket && (!socket->active || socket->active(socket->context));
}

static int bridge_poll(hati_websocket *socket, int timeout, bool write) {
    if (!socket) return -1;
    if (!socket->active) {
        return write ? esp_transport_poll_write(socket->tls, timeout) : esp_transport_poll_read(socket->tls, timeout);
    }
    int64_t deadline = timeout >= 0 ? esp_timer_get_time() + (int64_t)timeout * 1000 : 0;
    for (;;) {
        if (!bridge_active(socket)) return -1;
        int slice = 100;
        if (timeout >= 0) {
            int64_t remaining = deadline - esp_timer_get_time();
            if (remaining <= 0) slice = 0;
            else if (remaining < 100000) slice = (int)((remaining + 999) / 1000);
        }
        int result = write ? esp_transport_poll_write(socket->tls, slice) : esp_transport_poll_read(socket->tls, slice);
        if (!bridge_active(socket)) return -1;
        if (result != 0) return result;
        if (timeout >= 0 && esp_timer_get_time() >= deadline) return 0;
    }
}

static int bridge_remaining_timeout(int timeout, int64_t started) {
    if (timeout < 0) return timeout;
    int64_t remaining = (int64_t)timeout * 1000 - (esp_timer_get_time() - started);
    return remaining <= 0 ? 0 : (int)((remaining + 999) / 1000);
}

static int bridge_connect(esp_transport_handle_t transport, const char *host, int port, int timeout) {
    hati_websocket *socket = esp_transport_get_context_data(transport);
    if (!socket || !socket->active || !bridge_active(socket) || strcmp(host, socket->host)) return -1;
    int result = esp_transport_connect(socket->tls, socket->address, port, timeout);
    return bridge_active(socket) ? result : -1;
}

static int bridge_read(esp_transport_handle_t transport, char *buffer, int length, int timeout) {
    hati_websocket *socket = esp_transport_get_context_data(transport);
    if (!bridge_active(socket)) return -1;
    if (socket->active) {
        int64_t started = esp_timer_get_time();
        int ready = bridge_poll(socket, timeout, false);
        if (ready <= 0) return ready;
        int remaining = bridge_remaining_timeout(timeout, started);
        if (timeout > 0 && !remaining) return 0;
        timeout = remaining;
    }
    int result = esp_transport_read(socket->tls, buffer, length, timeout);
    return bridge_active(socket) ? result : -1;
}

static int bridge_write(esp_transport_handle_t transport, const char *buffer, int length, int timeout) {
    hati_websocket *socket = esp_transport_get_context_data(transport);
    if (!bridge_active(socket)) return -1;
    if (socket->active) {
        int64_t started = esp_timer_get_time();
        int ready = bridge_poll(socket, timeout, true);
        if (ready <= 0) return ready;
        int remaining = bridge_remaining_timeout(timeout, started);
        if (timeout > 0 && !remaining) return 0;
        timeout = remaining;
    }
    int result = esp_transport_write(socket->tls, buffer, length, timeout);
    return bridge_active(socket) ? result : -1;
}

static int bridge_close(esp_transport_handle_t transport) {
    hati_websocket *socket = esp_transport_get_context_data(transport);
    return esp_transport_close(socket->tls);
}

static int bridge_poll_read(esp_transport_handle_t transport, int timeout) {
    hati_websocket *socket = esp_transport_get_context_data(transport);
    return bridge_poll(socket, timeout, false);
}

static int bridge_poll_write(esp_transport_handle_t transport, int timeout) {
    hati_websocket *socket = esp_transport_get_context_data(transport);
    return bridge_poll(socket, timeout, true);
}

static int bridge_destroy(esp_transport_handle_t transport) {
    (void)transport;
    return 0;
}

void hati_ws_close(void *handle) {
    hati_websocket *socket = handle;
    if (!socket) return;
    if (socket->ws) {
        esp_transport_close(socket->ws);
        esp_transport_destroy(socket->ws);
    }
    if (socket->bridge) esp_transport_destroy(socket->bridge);
    if (socket->tls) esp_transport_destroy(socket->tls);
    free(socket);
}

static void *websocket_connect(const char *url, const char *ca, bool hati_path,
                               int (*active)(void *), void *context, int *error) {
    if (!url || strlen(url) > 269) return NULL;
    struct http_parser_url parsed;
    http_parser_url_init(&parsed);
    if (http_parser_parse_url(url, strlen(url), 0, &parsed) != 0 ||
        !(parsed.field_set & (1 << UF_SCHEMA)) ||
        !(parsed.field_set & (1 << UF_HOST)) ||
        (parsed.field_set & ((1 << UF_USERINFO) | (1 << UF_FRAGMENT))) ||
        (hati_path && (parsed.field_set & (1 << UF_QUERY)))) return NULL;
    const char *scheme = url + parsed.field_data[UF_SCHEMA].off;
    size_t scheme_len = parsed.field_data[UF_SCHEMA].len;
    bool secure = (scheme_len == 5 && strncmp(scheme, "https", 5) == 0) ||
                  (scheme_len == 3 && strncmp(scheme, "wss", 3) == 0);
    bool plain = (scheme_len == 4 && strncmp(scheme, "http", 4) == 0) ||
                 (scheme_len == 2 && strncmp(scheme, "ws", 2) == 0);
    if (!secure && !plain) return NULL;
    size_t host_len = parsed.field_data[UF_HOST].len;
    if (!host_len || host_len > 255) return NULL;
    char host[256];
    memcpy(host, url + parsed.field_data[UF_HOST].off, host_len);
    host[host_len] = 0;
    char path[272] = "";
    size_t path_len = 0;
    if (parsed.field_set & (1 << UF_PATH)) {
        path_len = parsed.field_data[UF_PATH].len;
        if (path_len >= sizeof(path)) return NULL;
        memcpy(path, url + parsed.field_data[UF_PATH].off, path_len);
    }
    if (hati_path) {
        while (path_len && path[path_len - 1] == '/') path_len--;
        if (path_len + sizeof("/api/websocket") > sizeof(path)) return NULL;
        memcpy(path + path_len, "/api/websocket", sizeof("/api/websocket"));
    } else {
        if (!path_len) path[path_len++] = '/';
        if (parsed.field_set & (1 << UF_QUERY)) {
            size_t query_len = parsed.field_data[UF_QUERY].len;
            if (path_len + 1 + query_len >= sizeof(path)) return NULL;
            path[path_len++] = '?';
            memcpy(path + path_len, url + parsed.field_data[UF_QUERY].off, query_len);
            path_len += query_len;
        }
        path[path_len] = 0;
    }
    int port = (parsed.field_set & (1 << UF_PORT)) ? parsed.port : (secure ? 443 : 80);
    if (!port) return NULL;

    hati_websocket *socket = calloc(1, sizeof(*socket));
    if (!socket) return NULL;
    memcpy(socket->host, host, host_len + 1);
    if (active) {
        int result = native_dns_resolve(socket->host, socket->address, sizeof(socket->address), active, context);
        if (result != 0) {
            if (error) *error = result;
            goto failed;
        }
        socket->active = active;
        socket->context = context;
    }
    socket->tls = secure ? esp_transport_ssl_init() : esp_transport_tcp_init();
    if (!socket->tls) goto failed;
    if (secure && ca) {
        esp_transport_ssl_set_cert_data(socket->tls, ca, strlen(ca));
    } else if (secure) {
        esp_transport_ssl_crt_bundle_attach(socket->tls, esp_crt_bundle_attach);
    }
    if (active) {
        if (secure) esp_transport_ssl_set_common_name(socket->tls, socket->host);
        socket->bridge = esp_transport_init();
        if (!socket->bridge ||
            esp_transport_set_context_data(socket->bridge, socket) != 0 ||
            esp_transport_set_func(socket->bridge, bridge_connect, bridge_read, bridge_write, bridge_close,
                                   bridge_poll_read, bridge_poll_write, bridge_destroy) != 0) goto failed;
    }
    socket->ws = esp_transport_ws_init(active ? socket->bridge : socket->tls);
    if (!socket->ws) goto failed;
    esp_transport_ws_config_t config = { .ws_path = path };
    if (esp_transport_ws_set_config(socket->ws, &config) != 0) goto failed;
    if (esp_transport_connect(socket->ws, host, port, 10000) != 0 || (active && !active(context))) {
        if (active && !active(context) && error) *error = NATIVE_DNS_CANCELLED;
        goto failed;
    }
    socket->active = NULL;
    socket->context = NULL;
    return socket;
failed:
    hati_ws_close(socket);
    return NULL;
}

void *hati_ws_connect(const char *url, const char *ca) {
    return websocket_connect(url, ca, true, NULL, NULL, NULL);
}

void *esp32os_ws_connect(const char *url, const char *ca) {
    return websocket_connect(url, ca, false, NULL, NULL, NULL);
}

int esp32os_ws_connect_controlled(const char *url, const char *ca, int (*active)(void *),
                                  void *context, void **output) {
    if (!active || !output) return NATIVE_DNS_INVALID;
    *output = NULL;
    int error = NATIVE_DNS_FAILED;
    *output = websocket_connect(url, ca, false, active, context, &error);
    return *output ? 0 : error;
}

int hati_ws_send(void *handle, char *message, int len) {
    hati_websocket *socket = handle;
    if (!socket || !message || len <= 0 || len > 8192) return -1;
    return esp_transport_ws_send_raw(socket->ws, WS_TRANSPORT_OPCODES_TEXT | WS_TRANSPORT_OPCODES_FIN,
                                     message, len, 5000) == len ? 0 : -1;
}

int esp32os_ws_send_controlled(void *handle, char *message, int len, int (*active)(void *), void *context) {
    if (!active) return NATIVE_DNS_INVALID;
    if (!active(context)) return NATIVE_DNS_CANCELLED;
    hati_websocket *socket = handle;
    if (!socket) return NATIVE_DNS_INVALID;
    socket->active = active;
    socket->context = context;
    int result = hati_ws_send(handle, message, len);
    socket->active = NULL;
    socket->context = NULL;
    return active(context) ? result : NATIVE_DNS_CANCELLED;
}

static int read_timeout_ms(int64_t deadline) {
    int64_t remaining = deadline - esp_timer_get_time();
    if (remaining <= 0) return 0;
    if (remaining >= 5000000) return 5000;
    return (int)((remaining + 999) / 1000);
}

int esp32os_ws_set_streaming(void *handle, int enabled) {
    hati_websocket *socket = handle;
    if (!socket || (enabled != 0 && enabled != 1)) return NATIVE_DNS_INVALID;
    if (socket->stream_failed || (socket->receive_mode == 2 && socket->stream_started)) return -1;
    socket->receive_mode = enabled ? 2 : 1;
    return 0;
}

static int websocket_receive(void *handle, char *buffer, int capacity, int (*active)(void *), void *context) {
    hati_websocket *socket = handle;
    if (!socket || !buffer || capacity <= 0) return -1;
    if (socket->receive_mode == 2) return -1;
    socket->receive_mode = 1;
    if (active && !active(context)) return NATIVE_DNS_CANCELLED;
    int ready = esp_transport_poll_read(socket->ws, 250);
    if (active && !active(context)) return NATIVE_DNS_CANCELLED;
    if (ready <= 0) return ready;
    int used = 0;
    bool started = false;
    int64_t deadline = esp_timer_get_time() + (capacity > 32768 ? 60000000 : 10000000);
    for (;;) {
        if (active && !active(context)) return NATIVE_DNS_CANCELLED;
        int timeout = read_timeout_ms(deadline);
        if (!timeout) return -1;
        int space = capacity - used;
        // IDF may use four bytes of the read buffer while parsing a masked header.
        char scratch[4];
        char *destination = space < (int)sizeof(scratch) ? scratch : buffer + used;
        int n = esp_transport_read(socket->ws, destination, space, timeout);
        if (active && !active(context)) return NATIVE_DNS_CANCELLED;
        if (esp_timer_get_time() >= deadline) return -1;
        int opcode = esp_transport_ws_get_read_opcode(socket->ws);
        if (opcode == WS_TRANSPORT_OPCODES_CLOSE || n < 0) return -1;
        // IDF handles control frames internally and clears the opcode.
        if (n == 0 && opcode == WS_TRANSPORT_OPCODES_NONE) {
            if (!started) return 0;
            continue;
        }
        if (opcode == WS_TRANSPORT_OPCODES_PING || opcode == WS_TRANSPORT_OPCODES_PONG) {
            if (!started) return 0;
            continue;
        }
        if ((!started && opcode != WS_TRANSPORT_OPCODES_TEXT) ||
            (started && opcode != WS_TRANSPORT_OPCODES_CONT)) return -1;
        started = true;
        int frame_len = esp_transport_ws_get_read_payload_len(socket->ws);
        if (frame_len < n || frame_len > space || (n == 0 && frame_len != 0)) return -1;
        if (destination == scratch && n > 0) memcpy(buffer + used, scratch, n);
        used += n;
        while (n < frame_len) {
            if (active && !active(context)) return NATIVE_DNS_CANCELLED;
            timeout = read_timeout_ms(deadline);
            if (!timeout) return -1;
            space = capacity - used;
            destination = space < (int)sizeof(scratch) ? scratch : buffer + used;
            int next = esp_transport_read(socket->ws, destination, space, timeout);
            if (active && !active(context)) return NATIVE_DNS_CANCELLED;
            if (esp_timer_get_time() >= deadline) return -1;
            if (next <= 0 || next > frame_len - n) return -1;
            if (destination == scratch) memcpy(buffer + used, scratch, next);
            used += next;
            n += next;
        }
        if (esp_transport_ws_get_fin_flag(socket->ws)) return used;
    }
}

// Returns one bounded chunk with start/end flags, zero while idle, or an error.
int esp32os_ws_receive_chunk_controlled(void *handle, char *buffer, int capacity,
                                        int *length, int *flags,
                                        int (*active)(void *), void *context) {
    hati_websocket *socket = handle;
    if (!socket || !buffer || capacity < 4 || capacity > 4096 || !length || !flags || !active) return NATIVE_DNS_INVALID;
    if (socket->receive_mode == 1 || socket->stream_failed) return -1;
    socket->receive_mode = 2;
    *length = 0;
    *flags = 0;
    if (!active(context)) return NATIVE_DNS_CANCELLED;
    if (socket->stream_delivery_pending) {
        int64_t elapsed = esp_timer_get_time() - socket->stream_delivered_at;
        if (elapsed > 0) socket->stream_deadline += elapsed;
        socket->stream_delivery_pending = false;
    }
    if (socket->stream_started && esp_timer_get_time() >= socket->stream_deadline) {
        socket->stream_failed = true;
        return -1;
    }
    socket->active = active;
    socket->context = context;
    int ready = esp_transport_poll_read(socket->ws, 250);
    if (!active(context)) {
        socket->active = NULL;
        socket->context = NULL;
        return NATIVE_DNS_CANCELLED;
    }
    if (ready <= 0) {
        socket->active = NULL;
        socket->context = NULL;
        if (ready < 0 || (socket->stream_started && esp_timer_get_time() >= socket->stream_deadline)) {
            socket->stream_failed = true;
            return -1;
        }
        return 0;
    }
    int timeout = socket->stream_started ? read_timeout_ms(socket->stream_deadline) : 5000;
    if (!timeout) {
        socket->stream_failed = true;
        socket->active = NULL;
        socket->context = NULL;
        return -1;
    }
    bool new_frame = socket->stream_remaining == 0;
    int n = esp_transport_read(socket->ws, buffer, capacity, timeout);
    socket->active = NULL;
    socket->context = NULL;
    if (!active(context)) {
        socket->stream_failed = true;
        return NATIVE_DNS_CANCELLED;
    }
    if (n < 0 || n > capacity ||
        (socket->stream_started && esp_timer_get_time() >= socket->stream_deadline)) {
        socket->stream_failed = true;
        return -1;
    }
    if (new_frame) {
        int opcode = esp_transport_ws_get_read_opcode(socket->ws);
        if (n == 0 && (opcode == WS_TRANSPORT_OPCODES_NONE || opcode == WS_TRANSPORT_OPCODES_PING ||
                       opcode == WS_TRANSPORT_OPCODES_PONG)) return 0;
        if ((!socket->stream_started && opcode != WS_TRANSPORT_OPCODES_TEXT) ||
            (socket->stream_started && opcode != WS_TRANSPORT_OPCODES_CONT)) {
            socket->stream_failed = true;
            return -1;
        }
        int frame_len = esp_transport_ws_get_read_payload_len(socket->ws);
        if (frame_len < n) {
            socket->stream_failed = true;
            return -1;
        }
        if (!socket->stream_started) {
            socket->stream_started = true;
            socket->stream_first = true;
            socket->stream_deadline = esp_timer_get_time() + 60000000;
        }
        socket->stream_fin = esp_transport_ws_get_fin_flag(socket->ws);
        socket->stream_remaining = frame_len - n;
    } else {
        if (n > socket->stream_remaining) {
            socket->stream_failed = true;
            return -1;
        }
        socket->stream_remaining -= n;
    }
    if (n == 0 && socket->stream_remaining != 0) return 0;
    *length = n;
    if (socket->stream_first) {
        *flags |= 1;
        socket->stream_first = false;
    }
    if (socket->stream_remaining == 0 && socket->stream_fin) {
        *flags |= 2;
        socket->stream_started = false;
    } else {
        socket->stream_delivered_at = esp_timer_get_time();
        socket->stream_delivery_pending = true;
    }
    return 1;
}

int hati_ws_receive(void *handle, char *buffer, int capacity) {
    return websocket_receive(handle, buffer, capacity, NULL, NULL);
}

int esp32os_ws_receive_controlled(void *handle, char *buffer, int capacity,
                                  int (*active)(void *), void *context) {
    if (!active) return NATIVE_DNS_INVALID;
    hati_websocket *socket = handle;
    if (!socket) return NATIVE_DNS_INVALID;
    socket->active = active;
    socket->context = context;
    int result = websocket_receive(handle, buffer, capacity, active, context);
    socket->active = NULL;
    socket->context = NULL;
    return result;
}
