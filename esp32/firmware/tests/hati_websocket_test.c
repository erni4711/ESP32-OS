#include <assert.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

typedef void *esp_transport_handle_t;
typedef struct {
    const char *ws_path, *sub_protocol, *user_agent, *headers, *auth;
    bool propagate_control_frames;
} esp_transport_ws_config_t;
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
int esp_transport_poll_write(esp_transport_handle_t transport, int timeout);
int esp_transport_read(esp_transport_handle_t transport, char *buffer, int length, int timeout);
int esp_transport_write(esp_transport_handle_t transport, const char *buffer, int length, int timeout);
int esp_transport_ws_get_read_opcode(esp_transport_handle_t transport);
int esp_transport_ws_get_read_payload_len(esp_transport_handle_t transport);
bool esp_transport_ws_get_fin_flag(esp_transport_handle_t transport);
int esp_transport_ws_send_raw(esp_transport_handle_t transport, int opcode, const char *buffer, int length, int timeout);
int esp_transport_close(esp_transport_handle_t transport);
int esp_transport_destroy(esp_transport_handle_t transport);
esp_transport_handle_t esp_transport_init(void);
void *esp_transport_get_context_data(esp_transport_handle_t transport);
int esp_transport_set_context_data(esp_transport_handle_t transport, void *data);
int esp_transport_set_func(esp_transport_handle_t transport,
                           int (*connect)(esp_transport_handle_t, const char *, int, int),
                           int (*read)(esp_transport_handle_t, char *, int, int),
                           int (*write)(esp_transport_handle_t, const char *, int, int),
                           int (*close)(esp_transport_handle_t),
                           int (*poll_read)(esp_transport_handle_t, int),
                           int (*poll_write)(esp_transport_handle_t, int),
                           int (*destroy)(esp_transport_handle_t));
esp_transport_handle_t esp_transport_ssl_init(void);
esp_transport_handle_t esp_transport_tcp_init(void);
void esp_transport_ssl_crt_bundle_attach(esp_transport_handle_t transport, void *attach);
void esp_transport_ssl_set_cert_data(esp_transport_handle_t transport, const char *data, int len);
void esp_transport_ssl_set_common_name(esp_transport_handle_t transport, const char *name);
extern void *esp_crt_bundle_attach;
esp_transport_handle_t esp_transport_ws_init(esp_transport_handle_t transport);
int esp_transport_ws_set_config(esp_transport_handle_t transport, const esp_transport_ws_config_t *config);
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
static int last_timeout;
static int poll_result = 1, poll_write_result = 1, poll_read_calls, poll_write_calls, poll_timeout;
static int64_t poll_elapsed_us;
static int bundle_used, ca_used, tcp_used, fake_transport, expected_port = 443;
static int fake_bridge, fake_ws, dns_result, dns_count, connect_count, controlled, active_value = 1;
static int active_budget = -1;
static int connect_result, bridge_setup_result;
static int path_setup_result;
static const char *common_name;
static void *bridge_context;
static int (*mock_bridge_connect)(esp_transport_handle_t, const char *, int, int);
static int (*mock_bridge_close)(esp_transport_handle_t);
static int (*mock_bridge_write)(esp_transport_handle_t, const char *, int, int);
static int (*mock_bridge_poll_write)(esp_transport_handle_t, int);
static const char *expected_path = "/api/websocket";
static const char *expected_host = "ha.example";

static void scenario(const read_step *input, size_t count) {
    steps = input;
    step_count = count;
    step_index = 0;
    now = 0;
    last_timeout = 0;
    poll_result = 1;
    poll_write_result = 1;
    poll_read_calls = poll_write_calls = poll_timeout = 0;
    poll_elapsed_us = 0;
}

int64_t esp_timer_get_time(void) { return now; }
int esp_transport_poll_read(esp_transport_handle_t transport, int timeout) {
    (void)transport;
    poll_read_calls++;
    poll_timeout = timeout;
    now += poll_elapsed_us;
    return poll_result;
}
int esp_transport_poll_write(esp_transport_handle_t transport, int timeout) {
    (void)transport;
    poll_write_calls++;
    poll_timeout = timeout;
    now += poll_elapsed_us;
    return poll_write_result;
}
int esp_transport_write(esp_transport_handle_t transport, const char *buffer, int length, int timeout) {
    (void)transport; (void)buffer; last_timeout = timeout; return length;
}
int esp_transport_read(esp_transport_handle_t transport, char *buffer, int length, int timeout) {
    (void)transport;
    last_timeout = timeout;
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
int esp_transport_close(esp_transport_handle_t t) {
    if (t == &fake_ws) return mock_bridge_close(&fake_bridge);
    return 0;
}
int esp_transport_destroy(esp_transport_handle_t t) { (void)t; return 0; }
esp_transport_handle_t esp_transport_init(void) { return &fake_bridge; }
void *esp_transport_get_context_data(esp_transport_handle_t t) { assert(t == &fake_bridge); return bridge_context; }
int esp_transport_set_context_data(esp_transport_handle_t t, void *data) {
    assert(t == &fake_bridge); bridge_context = data; return 0;
}
int esp_transport_set_func(esp_transport_handle_t t,
                           int (*connect)(esp_transport_handle_t, const char *, int, int),
                           int (*read)(esp_transport_handle_t, char *, int, int),
                           int (*write)(esp_transport_handle_t, const char *, int, int),
                           int (*close)(esp_transport_handle_t),
                           int (*poll_read)(esp_transport_handle_t, int),
                           int (*poll_write)(esp_transport_handle_t, int),
                           int (*destroy)(esp_transport_handle_t)) {
    assert(t == &fake_bridge && read && write && poll_read && poll_write && destroy);
    mock_bridge_connect = connect; mock_bridge_close = close;
    mock_bridge_write = write; mock_bridge_poll_write = poll_write; return bridge_setup_result;
}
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
void esp_transport_ssl_set_common_name(esp_transport_handle_t t, const char *name) {
    assert(t == &fake_transport); common_name = name;
}
void *esp_crt_bundle_attach;
esp_transport_handle_t esp_transport_ws_init(esp_transport_handle_t t) { return t == &fake_bridge ? &fake_ws : t; }
int esp_transport_ws_set_config(esp_transport_handle_t t, const esp_transport_ws_config_t *config) {
    (void)t;
    assert(strcmp(config->ws_path, expected_path) == 0 && !config->propagate_control_frames);
    return path_setup_result;
}
int esp_transport_connect(esp_transport_handle_t t, const char *h, int p, int timeout) {
    if (t == &fake_ws) {
        assert(controlled && strcmp(h, expected_host) == 0 && p == expected_port);
        return mock_bridge_connect(&fake_bridge, h, p, timeout);
    }
    assert(t == &fake_transport && p == expected_port);
    assert(strcmp(h, controlled ? "192.0.2.4" : expected_host) == 0);
    connect_count++;
    return connect_result;
}
int native_dns_resolve(const char *hostname, char *address, size_t capacity,
                       int (*active)(void *), void *context) {
    assert(strcmp(hostname, expected_host) == 0 && capacity >= sizeof("192.0.2.4"));
    dns_count++;
    if (!active(context)) return NATIVE_DNS_CANCELLED;
    if (dns_result) return dns_result;
    memcpy(address, "192.0.2.4", sizeof("192.0.2.4"));
    return 0;
}
static int active(void *context) {
    assert(context == &active_value);
    if (active_budget == 0) return 0;
    if (active_budget > 0) active_budget--;
    return active_value;
}
void http_parser_url_init(struct http_parser_url *url) { memset(url, 0, sizeof(*url)); }
int http_parser_parse_url(const char *url, size_t length, int is_connect, struct http_parser_url *parsed) {
    (void)length; (void)is_connect;
    bool secure = strcmp(url, "https://ha.example") == 0;
    bool explicit_port = strcmp(url, "http://ha.example:8123/base/") == 0;
    bool long_url = length == 269 && strncmp(url, "http://a/", 9) == 0;
    if (!secure && !explicit_port && !long_url && strcmp(url, "http://ha.example") != 0) return -1;
    parsed->field_set = (1 << UF_SCHEMA) | (1 << UF_HOST);
    parsed->field_data[UF_SCHEMA].off = 0;
    parsed->field_data[UF_SCHEMA].len = secure ? 5 : 4;
    parsed->field_data[UF_HOST].off = secure ? 8 : 7;
    parsed->field_data[UF_HOST].len = 10;
    if (long_url) {
        parsed->field_data[UF_HOST].len = 1;
        parsed->field_set |= 1 << UF_PATH;
        parsed->field_data[UF_PATH].off = 8;
        parsed->field_data[UF_PATH].len = length - 8;
    }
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
    controlled = 1;
    expected_port = 443;
    expected_path = "/";
    void *native = NULL;
    assert(esp32os_ws_connect_controlled("https://ha.example", NULL, active, &active_value, &native) == 0);
    assert(native && dns_count == 1 && strcmp(common_name, "ha.example") == 0);
    hati_websocket *connected_native = native;
    assert(!connected_native->active && !connected_native->context);
    assert(mock_bridge_connect(&fake_bridge, "ha.example", 443, 1) == -1);
    assert(mock_bridge_write(&fake_bridge, "abc", 3, 5) == 3);
    assert(mock_bridge_poll_write(&fake_bridge, 5) == 1);
    hati_ws_close(native);
    common_name = NULL;
    expected_port = 80;
    assert(esp32os_ws_connect_controlled("http://ha.example", NULL, active, &active_value, &native) == 0);
    assert(native && dns_count == 2 && common_name == NULL);
    hati_ws_close(native);
    int previous_connects = connect_count;
    active_value = 0;
    assert(esp32os_ws_connect_controlled("https://ha.example", NULL, active, &active_value, &native) == NATIVE_DNS_CANCELLED);
    assert(native == NULL && connect_count == previous_connects);
    active_value = 1;
    dns_result = NATIVE_DNS_BUSY;
    assert(esp32os_ws_connect_controlled("https://ha.example", NULL, active, &active_value, &native) == NATIVE_DNS_BUSY);
    assert(native == NULL && connect_count == previous_connects);
    dns_result = 0;
    expected_port = 443;
    active_budget = 1;
    assert(esp32os_ws_connect_controlled("https://ha.example", NULL, active, &active_value, &native) == NATIVE_DNS_CANCELLED);
    assert(native == NULL && connect_count == previous_connects);
    active_budget = 2;
    assert(esp32os_ws_connect_controlled("https://ha.example", NULL, active, &active_value, &native) == NATIVE_DNS_CANCELLED);
    assert(native == NULL && connect_count == previous_connects + 1);
    active_budget = -1;
    previous_connects = connect_count;
    bridge_setup_result = -1;
    assert(esp32os_ws_connect_controlled("https://ha.example", NULL, active, &active_value, &native) == NATIVE_DNS_FAILED);
    assert(native == NULL && connect_count == previous_connects);
    bridge_setup_result = 0;
    connect_result = -1;
    assert(esp32os_ws_connect_controlled("https://ha.example", NULL, active, &active_value, &native) == NATIVE_DNS_FAILED);
    assert(native == NULL && connect_count == previous_connects + 1);
    connect_result = 0;
    previous_connects = connect_count;
    path_setup_result = -1;
    assert(esp32os_ws_connect_controlled("https://ha.example", NULL, active, &active_value, &native) == NATIVE_DNS_FAILED);
    assert(native == NULL && connect_count == previous_connects);
    path_setup_result = 0;
    char long_url[271] = "http://a/";
    memset(long_url + 9, 'x', 246);
    memcpy(long_url + 255, "/api/websocket", sizeof("/api/websocket"));
    assert(strlen(long_url) == 269);
    expected_host = "a";
    expected_port = 80;
    expected_path = long_url + 8;
    assert(esp32os_ws_connect_controlled(long_url, NULL, active, &active_value, &native) == 0);
    assert(native != NULL);
    hati_ws_close(native);
    long_url[269] = 'x';
    long_url[270] = 0;
    assert(esp32os_ws_connect_controlled(long_url, NULL, active, &active_value, &native) == NATIVE_DNS_FAILED);
    expected_host = "ha.example";
    hati_websocket bridge_socket = { .tls = &fake_transport, .active = active, .context = &active_value };
    bridge_context = &bridge_socket;
    char bridge_buffer[4];
    const read_step bridge_data[] = {{1, WS_TRANSPORT_OPCODES_TEXT, 1, true, "x", 0}};
    scenario(bridge_data, 1);
    active_budget = 0;
    assert(bridge_read(&fake_bridge, bridge_buffer, sizeof(bridge_buffer), 5) == -1);
    assert(step_index == 0);
    active_budget = 3;
    assert(bridge_read(&fake_bridge, bridge_buffer, sizeof(bridge_buffer), 5) == -1);
    assert(step_index == 1);
    active_budget = 0;
    assert(bridge_write(&fake_bridge, "x", 1, 5) == -1);
    assert(bridge_poll_read(&fake_bridge, 5) == -1);
    assert(bridge_poll_write(&fake_bridge, 5) == -1);
    active_budget = 1;
    assert(bridge_write(&fake_bridge, "x", 1, 5) == -1);
    active_budget = 1;
    assert(bridge_poll_read(&fake_bridge, 5) == -1);
    active_budget = 1;
    assert(bridge_poll_write(&fake_bridge, 5) == -1);
    scenario(NULL, 0);
    poll_result = 0;
    poll_elapsed_us = 100000;
    active_budget = -1;
    assert(bridge_poll_read(&fake_bridge, 250) == 0);
    assert(poll_read_calls == 3 && poll_timeout == 50);
    scenario(NULL, 0);
    poll_write_result = 0;
    poll_elapsed_us = 100000;
    assert(bridge_poll_write(&fake_bridge, 250) == 0);
    assert(poll_write_calls == 3 && poll_timeout == 50);
    scenario(NULL, 0);
    poll_result = 0;
    poll_elapsed_us = 100000;
    active_budget = 3;
    assert(bridge_poll_read(&fake_bridge, 1000) == -1);
    assert(poll_read_calls == 2);
    scenario(bridge_data, 1);
    poll_elapsed_us = 60000;
    active_budget = -1;
    assert(bridge_read(&fake_bridge, bridge_buffer, sizeof(bridge_buffer), 200) == 1);
    assert(last_timeout == 140);
    scenario(NULL, 0);
    poll_elapsed_us = 60000;
    assert(bridge_write(&fake_bridge, "x", 1, 200) == 1);
    assert(last_timeout == 140);
    scenario(bridge_data, 1);
    poll_elapsed_us = 200000;
    assert(bridge_read(&fake_bridge, bridge_buffer, sizeof(bridge_buffer), 200) == 0);
    assert(step_index == 0);
    scenario(NULL, 0);
    bridge_socket.active = NULL;
    assert(bridge_write(&fake_bridge, "x", 1, 5) == 1);
    assert(bridge_poll_read(&fake_bridge, 5) == 1);
    assert(bridge_poll_write(&fake_bridge, 5) == 1);
    hati_websocket socket = {0};
    char buffer[12] = {0};
    char send_buffer[] = "message";
    active_budget = 0;
    assert(esp32os_ws_send_controlled(&socket, send_buffer, 7, active, &active_value) == NATIVE_DNS_CANCELLED);
    active_budget = 1;
    assert(esp32os_ws_send_controlled(&socket, send_buffer, 7, active, &active_value) == NATIVE_DNS_CANCELLED);
    assert(!socket.active && !socket.context);
    active_budget = -1;
    assert(esp32os_ws_send_controlled(&socket, send_buffer, 7, active, &active_value) == 0);
    const read_step control[] = {{0, WS_TRANSPORT_OPCODES_NONE, 0, true, NULL, 0}};
    scenario(control, 1);
    active_budget = 1;
    assert(esp32os_ws_receive_controlled(&socket, buffer, 8, active, &active_value) == NATIVE_DNS_CANCELLED);
    assert(step_index == 0);
    active_budget = 3;
    assert(esp32os_ws_receive_controlled(&socket, buffer, 8, active, &active_value) == NATIVE_DNS_CANCELLED);
    assert(step_index == 1);
    assert(!socket.active && !socket.context);
    active_budget = -1;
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

    static char large_source[1024 * 1024], large_output[1024 * 1024];
    memset(large_source, 'x', sizeof(large_source));
    const read_step large_media[] = {
        {262144, WS_TRANSPORT_OPCODES_TEXT, 1048576, true, large_source, 4000000},
        {262144, WS_TRANSPORT_OPCODES_TEXT, 1048576, true, large_source, 4000000},
        {524288, WS_TRANSPORT_OPCODES_TEXT, 1048576, true, large_source, 4000000},
    };
    scenario(large_media, 3);
    assert(hati_ws_receive(&socket, large_output, sizeof(large_output)) == sizeof(large_output));
    assert(memcmp(large_output, large_source, sizeof(large_output)) == 0);
    const read_step too_large[] = {{1, WS_TRANSPORT_OPCODES_TEXT, 1048577, true, "x", 0}};
    scenario(too_large, 1);
    assert(hati_ws_receive(&socket, large_output, sizeof(large_output)) == -1);

    const read_step partial[] = {
        {1, WS_TRANSPORT_OPCODES_TEXT, 3, true, "a", 0},
        {2, WS_TRANSPORT_OPCODES_TEXT, 3, true, "bc", 0},
    };
    scenario(partial, 2);
    assert(hati_ws_receive(&socket, buffer, 8) == 3);
    assert(memcmp(buffer, "abc", 3) == 0);

    memset(buffer, '!', sizeof(buffer));
    scenario(partial, 2);
    assert(hati_ws_receive(&socket, buffer, 3) == 3);
    assert(memcmp(buffer, "abc!!!!!!!!!", sizeof(buffer)) == 0);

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

    const read_step late_final[] = {
        {1, WS_TRANSPORT_OPCODES_TEXT, 1, false, "a", 9998500},
        {1, WS_TRANSPORT_OPCODES_CONT, 1, true, "b", 1500},
    };
    scenario(late_final, 2);
    assert(hati_ws_receive(&socket, buffer, 8) == -1);
    assert(last_timeout == 2);

    const read_step timely_partial[] = {
        {1, WS_TRANSPORT_OPCODES_TEXT, 2, true, "a", 9998500},
        {1, WS_TRANSPORT_OPCODES_TEXT, 2, true, "b", 1000},
    };
    scenario(timely_partial, 2);
    assert(hati_ws_receive(&socket, buffer, 8) == 2);
    assert(last_timeout == 2 && memcmp(buffer, "ab", 2) == 0);

    const read_step late_partial[] = {
        {1, WS_TRANSPORT_OPCODES_TEXT, 2, true, "a", 9998500},
        {1, WS_TRANSPORT_OPCODES_TEXT, 2, true, "b", 1500},
    };
    scenario(late_partial, 2);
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

    hati_websocket stream = {0};
    int length, flags;
    const read_step chunks[] = {
        {4, WS_TRANSPORT_OPCODES_TEXT, 10, false, "abcd", 0},
        {4, WS_TRANSPORT_OPCODES_TEXT, 10, false, "efgh", 0},
        {2, WS_TRANSPORT_OPCODES_TEXT, 10, false, "ij", 0},
        {0, WS_TRANSPORT_OPCODES_NONE, 0, true, NULL, 0},
        {1, WS_TRANSPORT_OPCODES_CONT, 1, true, "k", 0},
    };
    scenario(chunks, 5);
    assert(esp32os_ws_receive_chunk_controlled(&stream, buffer, 4, &length, &flags, active, &active_value) == 1);
    assert(length == 4 && flags == 1 && memcmp(buffer, "abcd", 4) == 0);
    assert(esp32os_ws_set_streaming(&stream, 0) == -1);
    assert(esp32os_ws_receive_chunk_controlled(&stream, buffer, 4, &length, &flags, active, &active_value) == 1);
    assert(length == 4 && flags == 0 && memcmp(buffer, "efgh", 4) == 0);
    assert(esp32os_ws_receive_chunk_controlled(&stream, buffer, 4, &length, &flags, active, &active_value) == 1);
    assert(length == 2 && flags == 0 && memcmp(buffer, "ij", 2) == 0);
    assert(esp32os_ws_receive_chunk_controlled(&stream, buffer, 4, &length, &flags, active, &active_value) == 0);
    assert(esp32os_ws_receive_chunk_controlled(&stream, buffer, 4, &length, &flags, active, &active_value) == 1);
    assert(length == 1 && flags == 2 && buffer[0] == 'k');
    assert(hati_ws_receive(&stream, buffer, 8) == -1);
    assert(esp32os_ws_receive_chunk_controlled(&socket, buffer, 4, &length, &flags, active, &active_value) == -1);
    assert(esp32os_ws_set_streaming(&stream, 0) == 0);
    scenario(empty_fragments, 3);
    assert(hati_ws_receive(&stream, buffer, 8) == 3);
    assert(esp32os_ws_set_streaming(&stream, 1) == 0);

    static char source_5000[5000], chunk_4096[4096];
    memset(source_5000, 'z', sizeof(source_5000));
    const read_step oversized_frame[] = {
        {4096, WS_TRANSPORT_OPCODES_TEXT, 5000, true, source_5000, 0},
        {904, WS_TRANSPORT_OPCODES_TEXT, 5000, true, source_5000 + 4096, 0},
    };
    hati_websocket large_stream = {0};
    scenario(oversized_frame, 2);
    assert(esp32os_ws_receive_chunk_controlled(&large_stream, chunk_4096, sizeof(chunk_4096), &length, &flags, active, &active_value) == 1);
    assert(length == 4096 && flags == 1 && memcmp(chunk_4096, source_5000, 4096) == 0);
    assert(esp32os_ws_receive_chunk_controlled(&large_stream, chunk_4096, sizeof(chunk_4096), &length, &flags, active, &active_value) == 1);
    assert(length == 904 && flags == 2 && memcmp(chunk_4096, source_5000 + 4096, 904) == 0);
    assert(esp32os_ws_receive_chunk_controlled(&large_stream, chunk_4096, 4097, &length, &flags, active, &active_value) == NATIVE_DNS_INVALID);

    hati_websocket empty_stream = {0};
    const read_step empty[] = {{0, WS_TRANSPORT_OPCODES_TEXT, 0, true, NULL, 0}};
    scenario(empty, 1);
    assert(esp32os_ws_receive_chunk_controlled(&empty_stream, buffer, 4, &length, &flags, active, &active_value) == 1);
    assert(length == 0 && flags == 3);
    assert(esp32os_ws_receive_chunk_controlled(&empty_stream, buffer, 3, &length, &flags, active, &active_value) == NATIVE_DNS_INVALID);

    hati_websocket delayed_stream = {0};
    const read_step delayed_payload[] = {
        {0, WS_TRANSPORT_OPCODES_TEXT, 1, true, NULL, 0},
        {1, WS_TRANSPORT_OPCODES_TEXT, 1, true, "x", 0},
    };
    scenario(delayed_payload, 2);
    assert(esp32os_ws_receive_chunk_controlled(&delayed_stream, buffer, 4, &length, &flags, active, &active_value) == 0);
    assert(esp32os_ws_receive_chunk_controlled(&delayed_stream, buffer, 4, &length, &flags, active, &active_value) == 1);
    assert(length == 1 && flags == 3 && buffer[0] == 'x');

    hati_websocket cancelled_stream = {0};
    scenario(chunks, 5);
    active_budget = 2;
    assert(esp32os_ws_receive_chunk_controlled(&cancelled_stream, buffer, 4, &length, &flags, active, &active_value) == NATIVE_DNS_CANCELLED);
    assert(step_index == 1 && !cancelled_stream.active && !cancelled_stream.context);
    active_budget = -1;
    assert(esp32os_ws_receive_chunk_controlled(&cancelled_stream, buffer, 4, &length, &flags, active, &active_value) == -1);

    hati_websocket failed_stream = {0};
    scenario(binary, 1);
    assert(esp32os_ws_receive_chunk_controlled(&failed_stream, buffer, 4, &length, &flags, active, &active_value) == -1);
    assert(esp32os_ws_receive_chunk_controlled(&failed_stream, buffer, 4, &length, &flags, active, &active_value) == -1);
    hati_websocket timed_stream = {0};
    scenario(chunks, 5);
    assert(esp32os_ws_receive_chunk_controlled(&timed_stream, buffer, 4, &length, &flags, active, &active_value) == 1);
    now = 60000000;
    assert(esp32os_ws_receive_chunk_controlled(&timed_stream, buffer, 4, &length, &flags, active, &active_value) == 1);
    poll_result = 0;
    assert(esp32os_ws_receive_chunk_controlled(&timed_stream, buffer, 4, &length, &flags, active, &active_value) == 0);
    now = 120000000;
    assert(esp32os_ws_receive_chunk_controlled(&timed_stream, buffer, 4, &length, &flags, active, &active_value) == -1);
    puts("HATi WebSocket transport tests passed");
    return 0;
}
