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

typedef struct {
    esp_transport_handle_t tls;
    esp_transport_handle_t ws;
} hati_websocket;

void hati_ws_close(void *handle) {
    hati_websocket *socket = handle;
    if (!socket) return;
    if (socket->ws) {
        esp_transport_close(socket->ws);
        esp_transport_destroy(socket->ws);
    }
    if (socket->tls) esp_transport_destroy(socket->tls);
    free(socket);
}

void *hati_ws_connect(const char *url, const char *ca) {
    if (!url || strlen(url) > 255) return NULL;
    struct http_parser_url parsed;
    http_parser_url_init(&parsed);
    if (http_parser_parse_url(url, strlen(url), 0, &parsed) != 0 ||
        !(parsed.field_set & (1 << UF_SCHEMA)) ||
        !(parsed.field_set & (1 << UF_HOST)) ||
        (parsed.field_set & ((1 << UF_USERINFO) | (1 << UF_QUERY) | (1 << UF_FRAGMENT)))) return NULL;
    const char *scheme = url + parsed.field_data[UF_SCHEMA].off;
    bool secure = parsed.field_data[UF_SCHEMA].len == 5 && strncmp(scheme, "https", 5) == 0;
    bool plain = parsed.field_data[UF_SCHEMA].len == 4 && strncmp(scheme, "http", 4) == 0;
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
        if (path_len > 255) return NULL;
        memcpy(path, url + parsed.field_data[UF_PATH].off, path_len);
    }
    while (path_len && path[path_len - 1] == '/') path_len--;
    memcpy(path + path_len, "/api/websocket", sizeof("/api/websocket"));
    int port = (parsed.field_set & (1 << UF_PORT)) ? parsed.port : (secure ? 443 : 80);
    if (!port) return NULL;

    hati_websocket *socket = calloc(1, sizeof(*socket));
    if (!socket) return NULL;
    socket->tls = secure ? esp_transport_ssl_init() : esp_transport_tcp_init();
    if (!socket->tls) goto failed;
    if (secure && ca) {
        esp_transport_ssl_set_cert_data(socket->tls, ca, strlen(ca));
    } else if (secure) {
        esp_transport_ssl_crt_bundle_attach(socket->tls, esp_crt_bundle_attach);
    }
    socket->ws = esp_transport_ws_init(socket->tls);
    if (!socket->ws) goto failed;
    esp_transport_ws_set_path(socket->ws, path);
    if (esp_transport_connect(socket->ws, host, port, 10000) != 0) goto failed;
    return socket;
failed:
    hati_ws_close(socket);
    return NULL;
}

int hati_ws_send(void *handle, char *message, int len) {
    hati_websocket *socket = handle;
    if (!socket || !message || len <= 0 || len > 8192) return -1;
    return esp_transport_ws_send_raw(socket->ws, WS_TRANSPORT_OPCODES_TEXT | WS_TRANSPORT_OPCODES_FIN,
                                     message, len, 5000) == len ? 0 : -1;
}

int hati_ws_receive(void *handle, char *buffer, int capacity) {
    hati_websocket *socket = handle;
    if (!socket || !buffer || capacity <= 0) return -1;
    int ready = esp_transport_poll_read(socket->ws, 250);
    if (ready <= 0) return ready;
    int used = 0;
    bool started = false;
    int64_t deadline = esp_timer_get_time() + 10000000;
    for (;;) {
        if (esp_timer_get_time() >= deadline) return -1;
        int space = capacity - used;
        // IDF may use four bytes of the read buffer while parsing a masked header.
        char scratch[4];
        char *destination = space < (int)sizeof(scratch) ? scratch : buffer + used;
        int n = esp_transport_read(socket->ws, destination, space, 5000);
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
            if (esp_timer_get_time() >= deadline) return -1;
            int next = esp_transport_read(socket->ws, buffer + used, capacity - used, 5000);
            if (next <= 0 || next > frame_len - n) return -1;
            used += next;
            n += next;
        }
        if (esp_transport_ws_get_fin_flag(socket->ws)) return used;
    }
}
