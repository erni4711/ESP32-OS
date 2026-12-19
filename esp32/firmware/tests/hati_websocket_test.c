#include <assert.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

typedef void *esp_transport_handle_t;
enum {
    WS_TRANSPORT_OPCODES_CONT = 0,
    WS_TRANSPORT_OPCODES_TEXT = 1,
    WS_TRANSPORT_OPCODES_BINARY = 2,
    WS_TRANSPORT_OPCODES_CLOSE = 8,
    WS_TRANSPORT_OPCODES_PING = 9,
    WS_TRANSPORT_OPCODES_PONG = 10,
    WS_TRANSPORT_OPCODES_FIN = 128,
    WS_TRANSPORT_OPCODES_NONE = 256,
};
enum { UF_SCHEMA, UF_HOST, UF_PORT, UF_PATH, UF_QUERY, UF_FRAGMENT, UF_USERINFO };
struct http_parser_url {
    unsigned field_set;
    struct { unsigned off, len; } field_data[7];
    unsigned port;
};

int64_t esp_timer_get_time(void);
int esp_transport_poll_read(esp_transport_handle_t transport, int timeout);
int esp_transport_read(esp_transport_handle_t transport, char *buffer, int length, int timeout);
int esp_transport_ws_get_read_opcode(esp_transport_handle_t transport);
int esp_transport_ws_get_read_payload_len(esp_transport_handle_t transport);
bool esp_transport_ws_get_fin_flag(esp_transport_handle_t transport);
int esp_transport_ws_send_raw(esp_transport_handle_t transport, int opcode, const char *buffer, int length, int timeout);
void esp_transport_close(esp_transport_handle_t transport);
void esp_transport_destroy(esp_transport_handle_t transport);
esp_transport_handle_t esp_transport_ssl_init(void);
esp_transport_handle_t esp_transport_tcp_init(void);
void esp_transport_ssl_crt_bundle_attach(esp_transport_handle_t transport, void *attach);
void esp_transport_ssl_set_cert_data(esp_transport_handle_t transport, const char *data, int len);
extern void *esp_crt_bundle_attach;
esp_transport_handle_t esp_transport_ws_init(esp_transport_handle_t transport);
void esp_transport_ws_set_path(esp_transport_handle_t transport, const char *path);
int esp_transport_connect(esp_transport_handle_t transport, const char *host, int port, int timeout);
void http_parser_url_init(struct http_parser_url *url);
int http_parser_parse_url(const char *url, size_t length, int is_connect, struct http_parser_url *parsed);

#include "hati_websocket.c"

typedef struct {
    int result;
    int opcode;
    int payload_len;
    bool fin;
    const char *data;
    int64_t elapsed_us;
} read_step;

static const read_step *steps;
static size_t step_count, step_index;
static read_step current;
static int64_t now;
static int poll_result = 1;
static int bundle_used, ca_used, tcp_used, fake_transport, expected_port = 443;
static const char *expected_path = "/api/websocket";

static void scenario(const read_step *input, size_t count) {
    steps = input;
    step_count = count;
    step_index = 0;
    now = 0;
    poll_result = 1;
}

int64_t esp_timer_get_time(void) { return now; }
int esp_transport_poll_read(esp_transport_handle_t transport, int timeout) {
    (void)transport; (void)timeout;
    return poll_result;
}
int esp_transport_read(esp_transport_handle_t transport, char *buffer, int length, int timeout) {
    (void)transport; (void)timeout;
    assert(step_index < step_count);
    current = steps[step_index++];
    now += current.elapsed_us;
    assert(current.result <= length);
    if (length < 4) memset(buffer, 0, 4);
    if (current.result > 0) memcpy(buffer, current.data, (size_t)current.result);
    return current.result;
}
int esp_transport_ws_get_read_opcode(esp_transport_handle_t transport) { (void)transport; return current.opcode; }
int esp_transport_ws_get_read_payload_len(esp_transport_handle_t transport) { (void)transport; return current.payload_len; }
bool esp_transport_ws_get_fin_flag(esp_transport_handle_t transport) { (void)transport; return current.fin; }
int esp_transport_ws_send_raw(esp_transport_handle_t t, int o, const char *b, int n, int timeout) {
    (void)t; (void)o; (void)b; (void)timeout; return n;
}
void esp_transport_close(esp_transport_handle_t t) { (void)t; }
void esp_transport_destroy(esp_transport_handle_t t) { (void)t; }
esp_transport_handle_t esp_transport_ssl_init(void) { return &fake_transport; }
esp_transport_handle_t esp_transport_tcp_init(void) { tcp_used++; return &fake_transport; }
void esp_transport_ssl_crt_bundle_attach(esp_transport_handle_t t, void *a) {
    (void)t; (void)a; bundle_used++;
}
void esp_transport_ssl_set_cert_data(esp_transport_handle_t t, const char *data, int len) {
    (void)t;
    assert(strcmp(data, "test CA") == 0);
    assert(len == (int)strlen(data));
    ca_used++;
}
void *esp_crt_bundle_attach;
esp_transport_handle_t esp_transport_ws_init(esp_transport_handle_t t) { return t; }
void esp_transport_ws_set_path(esp_transport_handle_t t, const char *p) { (void)t; assert(strcmp(p, expected_path) == 0); }
int esp_transport_connect(esp_transport_handle_t t, const char *h, int p, int timeout) {
    (void)t; (void)timeout;
    assert(strcmp(h, "ha.example") == 0 && p == expected_port);
    return 0;
}
void http_parser_url_init(struct http_parser_url *url) { memset(url, 0, sizeof(*url)); }
int http_parser_parse_url(const char *url, size_t length, int is_connect, struct http_parser_url *parsed) {
    (void)length; (void)is_connect;
    bool secure = strcmp(url, "https://ha.example") == 0;
    bool explicit_port = strcmp(url, "http://ha.example:8123/base/") == 0;
    if (!secure && !explicit_port && strcmp(url, "http://ha.example") != 0) return -1;
    parsed->field_set = (1 << UF_SCHEMA) | (1 << UF_HOST);
    parsed->field_data[UF_SCHEMA].off = 0;
    parsed->field_data[UF_SCHEMA].len = secure ? 5 : 4;
    parsed->field_data[UF_HOST].off = secure ? 8 : 7;
    parsed->field_data[UF_HOST].len = 10;
    if (explicit_port) {
        parsed->field_set |= (1 << UF_PORT) | (1 << UF_PATH);
        parsed->port = 8123;
        parsed->field_data[UF_PATH].off = 22;
        parsed->field_data[UF_PATH].len = 6;
    }
    return 0;
}

int main(void) {
    void *connected = hati_ws_connect("https://ha.example", NULL);
    assert(connected && bundle_used == 1 && ca_used == 0);
    hati_ws_close(connected);
    connected = hati_ws_connect("https://ha.example", "test CA");
    assert(connected && bundle_used == 1 && ca_used == 1);
    hati_ws_close(connected);
    expected_port = 80;
    connected = hati_ws_connect("http://ha.example", NULL);
    assert(connected && tcp_used == 1 && bundle_used == 1 && ca_used == 1);
    hati_ws_close(connected);
    expected_port = 8123;
    expected_path = "/base/api/websocket";
    connected = hati_ws_connect("http://ha.example:8123/base/", NULL);
    assert(connected && tcp_used == 2 && bundle_used == 1 && ca_used == 1);
    hati_ws_close(connected);
    hati_websocket socket = {0};
    char buffer[12] = {0};
    const read_step control[] = {{0, WS_TRANSPORT_OPCODES_NONE, 0, true, NULL, 0}};
    scenario(control, 1);
    assert(hati_ws_receive(&socket, buffer, 8) == 0);

    const read_step fragmented[] = {
        {2, WS_TRANSPORT_OPCODES_TEXT, 2, false, "he", 0},
        {0, WS_TRANSPORT_OPCODES_NONE, 0, true, NULL, 0},
        {3, WS_TRANSPORT_OPCODES_CONT, 3, true, "llo", 0},
    };
    scenario(fragmented, 3);
    assert(hati_ws_receive(&socket, buffer, 8) == 5);
    assert(memcmp(buffer, "hello", 5) == 0);

    const read_step partial[] = {
        {1, WS_TRANSPORT_OPCODES_TEXT, 3, true, "a", 0},
        {2, WS_TRANSPORT_OPCODES_TEXT, 3, true, "bc", 0},
    };
    scenario(partial, 2);
    assert(hati_ws_receive(&socket, buffer, 8) == 3);
    assert(memcmp(buffer, "abc", 3) == 0);

    const read_step empty_fragments[] = {
        {0, WS_TRANSPORT_OPCODES_TEXT, 0, false, NULL, 0},
        {3, WS_TRANSPORT_OPCODES_CONT, 3, false, "abc", 0},
        {0, WS_TRANSPORT_OPCODES_CONT, 0, true, NULL, 0},
    };
    scenario(empty_fragments, 3);
    assert(hati_ws_receive(&socket, buffer, 8) == 3);
    assert(memcmp(buffer, "abc", 3) == 0);

    const read_step full_buffer[] = {
        {7, WS_TRANSPORT_OPCODES_TEXT, 7, false, "1234567", 0},
        {1, WS_TRANSPORT_OPCODES_CONT, 1, false, "8", 0},
        {0, WS_TRANSPORT_OPCODES_CONT, 0, true, NULL, 0},
    };
    memset(buffer, '!', sizeof(buffer));
    scenario(full_buffer, 3);
    assert(hati_ws_receive(&socket, buffer, 8) == 8);
    assert(memcmp(buffer, "12345678!!!!", sizeof(buffer)) == 0);

    const read_step full_then_overflow[] = {
        {8, WS_TRANSPORT_OPCODES_TEXT, 8, false, "12345678", 0},
        {0, WS_TRANSPORT_OPCODES_CONT, 1, true, NULL, 0},
    };
    memset(buffer, '!', sizeof(buffer));
    scenario(full_then_overflow, 2);
    assert(hati_ws_receive(&socket, buffer, 8) == -1);
    assert(memcmp(buffer + 8, "!!!!", 4) == 0);

    const read_step oversized[] = {{1, WS_TRANSPORT_OPCODES_TEXT, 9, true, "a", 0}};
    scenario(oversized, 1);
    assert(hati_ws_receive(&socket, buffer, 8) == -1);

    static char large_payload[32768], large_buffer[32768];
    memset(large_payload, 'x', sizeof(large_payload));
    const read_step large[] = {
        {16384, WS_TRANSPORT_OPCODES_TEXT, 16384, false, large_payload, 0},
        {16384, WS_TRANSPORT_OPCODES_CONT, 16384, true, large_payload + 16384, 0},
    };
    scenario(large, 2);
    assert(hati_ws_receive(&socket, large_buffer, sizeof(large_buffer)) == (int)sizeof(large_buffer));
    assert(memcmp(large_buffer, large_payload, sizeof(large_buffer)) == 0);
    const read_step large_overflow[] = {{1, WS_TRANSPORT_OPCODES_TEXT, 32769, true, "x", 0}};
    scenario(large_overflow, 1);
    assert(hati_ws_receive(&socket, large_buffer, sizeof(large_buffer)) == -1);

    const read_step binary[] = {{1, WS_TRANSPORT_OPCODES_BINARY, 1, true, "a", 0}};
    scenario(binary, 1);
    assert(hati_ws_receive(&socket, buffer, 8) == -1);

    const read_step timeout[] = {
        {1, WS_TRANSPORT_OPCODES_TEXT, 1, false, "a", 0},
        {0, WS_TRANSPORT_OPCODES_NONE, 0, true, NULL, 10000000},
    };
    scenario(timeout, 2);
    assert(hati_ws_receive(&socket, buffer, 8) == -1);

    scenario(control, 1);
    poll_result = -1;
    assert(hati_ws_receive(&socket, buffer, 8) == -1);
    const read_step closed[] = {
        {0, WS_TRANSPORT_OPCODES_NONE, 0, true, NULL, 0},
        {-1, WS_TRANSPORT_OPCODES_NONE, 0, true, NULL, 0},
    };
    scenario(closed, 2);
    assert(hati_ws_receive(&socket, buffer, 8) == 0);
    assert(hati_ws_receive(&socket, buffer, 8) == -1);
    puts("HATi WebSocket transport tests passed");
    return 0;
}
