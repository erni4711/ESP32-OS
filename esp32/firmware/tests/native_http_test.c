#include <assert.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "native_dns.h"

#define strlcpy test_strlcpy
static size_t test_strlcpy(char *destination, const char *source, size_t capacity) {
    size_t length = strlen(source);
    if (capacity) {
        size_t copied = length < capacity - 1 ? length : capacity - 1;
        memcpy(destination, source, copied);
        destination[copied] = '\0';
    }
    return length;
}

typedef int esp_err_t;
typedef void *esp_http_client_handle_t;
enum { HTTP_EVENT_ON_HEADER = 1 };
typedef struct {
    int event_id;
    void *user_data;
    const char *header_key, *header_value;
} esp_http_client_event_t;
typedef struct {
    const char *url, *cert_pem, *common_name, *user_agent;
    void *crt_bundle_attach;
    int timeout_ms, buffer_size, buffer_size_tx, max_redirection_count;
    bool disable_auto_redirect, keep_alive_enable;
    esp_err_t (*event_handler)(esp_http_client_event_t *);
    void *user_data;
} esp_http_client_config_t;

#define ESP_OK 0
#define ESP_ERR_HTTP_EAGAIN 0x7007
#define ESP_LOGW(...) ((void)0)
#define ESP_LOGE(...) ((void)0)
enum { NATIVE_GET_CANCELLED = -43, NATIVE_GET_READ_CHUNK = 8192, NATIVE_GET_READ_TIMEOUT_MS = 1000 };

static void *esp_crt_bundle_attach;
static int opens, cleanups, resolver_calls, missing_host, inactive, authorization_calls;
static const char *body = "ok";
static int body_length = 2, read_offset, reads, incomplete, cancel_on_read;
static int generated_body;
static int read_timeouts, configured_timeout, timeout_setup_fail;
static int response_status = 200;
static int64_t reported_length = 2;
static char configured_url[320], configured_name[256], host_header[256];
static char auth_header[256], accept_header[128], range_header[64];

esp_http_client_handle_t esp_http_client_init(const esp_http_client_config_t *config) {
    assert(config->disable_auto_redirect && config->max_redirection_count == 0);
    assert(config->crt_bundle_attach == esp_crt_bundle_attach);
    snprintf(configured_url, sizeof(configured_url), "%s", config->url);
    snprintf(configured_name, sizeof(configured_name), "%s", config->common_name);
    return &opens;
}
esp_err_t esp_http_client_set_header(esp_http_client_handle_t h, const char *name, const char *value) {
    assert(h == &opens);
    if (strcmp(name, "Host") == 0) snprintf(host_header, sizeof(host_header), "%s", value);
    if (strcmp(name, "Authorization") == 0) {
        authorization_calls++;
        snprintf(auth_header, sizeof(auth_header), "%s", value);
    }
    if (strcmp(name, "Accept") == 0) snprintf(accept_header, sizeof(accept_header), "%s", value);
    if (strcmp(name, "Range") == 0) snprintf(range_header, sizeof(range_header), "%s", value);
    return ESP_OK;
}
esp_err_t esp_http_client_get_header(esp_http_client_handle_t h, const char *name, char **value) {
    assert(h == &opens && strcmp(name, "Host") == 0);
    *value = missing_host ? NULL : host_header;
    return ESP_OK;
}
esp_err_t esp_http_client_open(esp_http_client_handle_t h, int length) {
    assert(h == &opens && length == 0);
    opens++;
    read_offset = 0;
    return ESP_OK;
}
int64_t esp_http_client_fetch_headers(esp_http_client_handle_t h) { (void)h; return reported_length; }
esp_err_t esp_http_client_set_timeout_ms(esp_http_client_handle_t h, int timeout) {
    (void)h;
    configured_timeout = timeout;
    return timeout_setup_fail ? -1 : ESP_OK;
}
int esp_http_client_get_status_code(esp_http_client_handle_t h) { (void)h; return response_status; }
esp_err_t esp_http_client_set_redirection(esp_http_client_handle_t h) { (void)h; assert(false); return ESP_OK; }
esp_err_t esp_http_client_set_url(esp_http_client_handle_t h, const char *url) {
    (void)h; (void)url; assert(false); return ESP_OK;
}
esp_err_t esp_http_client_set_user_data(esp_http_client_handle_t h, void *data) {
    assert(h == &opens && data == NULL); return ESP_OK;
}
void esp_http_client_close(esp_http_client_handle_t h) { (void)h; }
void esp_http_client_cleanup(esp_http_client_handle_t h) { (void)h; cleanups++; }
int esp_http_client_read(esp_http_client_handle_t h, char *buffer, int length) {
    (void)h;
    reads++;
    if (read_timeouts > 0) {
        read_timeouts--;
        if (cancel_on_read) inactive = 1;
        return -ESP_ERR_HTTP_EAGAIN;
    }
    int n = body_length - read_offset;
    if (n > length) n = length;
    if (generated_body) memset(buffer, 0x5a, n);
    else memcpy(buffer, body + read_offset, n);
    read_offset += n;
    if (cancel_on_read) inactive = 1;
    return n;
}
bool esp_http_client_is_complete_data_received(esp_http_client_handle_t h) { (void)h; return !incomplete; }
int native_http_resolve_target(const char *url, native_http_target *target,
                               int (*active)(void *), void *context) {
    assert(strcmp(url, "https://ha.example:8123/api") == 0 && active(context));
    resolver_calls++;
    strcpy(target->url, "https://192.0.2.1:8123/api");
    strcpy(target->hostname, "ha.example");
    strcpy(target->authority, "ha.example:8123");
    return 0;
}

#include "native_http_under_test.inc"

static int active(void *context) { (void)context; return !inactive; }

#if CONFIG_LOG_MAXIMUM_LEVEL > 3
static int unused_headers(void *context, int status, int64_t length) {
    (void)context; (void)status; (void)length; return 0;
}
static int unused_data(void *context, const void *data, int length) {
    (void)context; (void)data; (void)length; return 0;
}
#endif

#if CONFIG_LOG_MAXIMUM_LEVEL <= 3
static int headers_seen, data_seen, data_calls, callback_error;
static char received[5000];
static int receive_headers(void *context, int status, int64_t length) {
    (void)context;
    assert(status == response_status && length == reported_length && read_offset == 0);
    headers_seen++;
    return 0;
}
static int receive_data(void *context, const void *data, int length) {
    (void)context;
    assert(headers_seen == 1);
    if (generated_body) {
        const unsigned char *bytes = data;
        for (int i = 0; i < length; ++i) assert(bytes[i] == 0x5a);
    } else {
        assert(data_seen + length <= (int)sizeof(received));
        memcpy(received + data_seen, data, length);
    }
    data_seen += length;
    data_calls++;
    return callback_error;
}
#endif

int main(void) {
    char output[8] = {0};
    int status = 0;
    int result = esp32os_https_bearer_controlled(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 0,
        output, sizeof(output), &status, active, NULL);
#if CONFIG_LOG_MAXIMUM_LEVEL > 3
    assert(result == -34 && status == -34);
    assert(resolver_calls == 0 && opens == 0);
    assert(esp32os_https_public_stream(
        "https://ha.example:8123/api", NULL, 0, 1, 16, &status, active,
        unused_headers, unused_data, NULL) == -34);
    assert(status == -34 && resolver_calls == 0 && opens == 0);
#else
    assert(result == 2 && status == 200 && strcmp(output, "ok") == 0);
    assert(range_header[0] == '\0');
    assert(strcmp(configured_url, "https://192.0.2.1:8123/api") == 0);
    assert(strcmp(configured_name, "ha.example") == 0);
    assert(strcmp(host_header, "ha.example:8123") == 0);
    assert(strcmp(auth_header, "Bearer token") == 0);
    assert(configured_timeout == NATIVE_GET_READ_TIMEOUT_MS);
    assert(resolver_calls == 1 && opens == 1 && cleanups == 1);
    missing_host = 1;
    assert(esp32os_https_bearer_controlled(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 0,
        output, sizeof(output), &status, active, NULL) < 0);
    assert(opens == 1 && cleanups == 2);
    inactive = 1;
    assert(esp32os_https_bearer_controlled(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 0,
        output, sizeof(output), &status, active, NULL) == NATIVE_GET_CANCELLED);
    assert(opens == 1);

    missing_host = 0;
    inactive = 0;
    body = "abcde";
    body_length = 5;
    reported_length = 0;
    int closed_before = cleanups;
    headers_seen = data_seen = reads = 0;
    read_timeouts = 2;
    assert(esp32os_https_bearer_stream(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 0,
        5, &status, active, receive_headers, receive_data, NULL) == 0);
    assert(status == 200 && headers_seen == 1 && data_seen == 5 && reads == 4);
    assert(memcmp(received, "abcde", 5) == 0 && cleanups == closed_before + 1);

    int auth_before = authorization_calls;
    headers_seen = data_seen = reads = 0;
    assert(esp32os_https_public_stream(
        "https://ha.example:8123/api", NULL, 0, 1,
        5, &status, active, receive_headers, receive_data, NULL) == 0);
    assert(status == 200 && headers_seen == 1 && data_seen == 5);
    assert(authorization_calls == auth_before);
    assert(strcmp(accept_header, "image/jpeg, image/png, image/gif") == 0);

    response_status = 302;
    headers_seen = data_seen = reads = 0;
    assert(esp32os_https_public_stream(
        "https://ha.example:8123/api", NULL, 0, 1,
        5, &status, active, receive_headers, receive_data, NULL) == 0);
    assert(status == 302 && headers_seen == 1 && authorization_calls == auth_before);
    response_status = 200;

    static char large_body[5000];
    memset(large_body, 'x', sizeof(large_body));
    body = large_body;
    body_length = sizeof(large_body);
    headers_seen = data_seen = data_calls = reads = 0;
    assert(esp32os_https_bearer_stream(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 0,
        sizeof(large_body), &status, active, receive_headers, receive_data, NULL) == 0);
    assert(data_calls == 3 && data_seen == sizeof(large_body) && reads == 4);
    assert(memcmp(received, large_body, sizeof(large_body)) == 0);

    generated_body = 1;
    body_length = 32 * 1024 * 1024;
    reported_length = body_length;
    headers_seen = data_seen = data_calls = reads = 0;
    assert(esp32os_https_bearer_stream(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 1,
        body_length, &status, active, receive_headers, receive_data, NULL) == 0);
    assert(status == 200 && data_seen == body_length);
    body_length++;
    reported_length = 0;
    headers_seen = data_seen = 0;
    assert(esp32os_https_bearer_stream(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 1,
        32 * 1024 * 1024, &status, active, receive_headers, receive_data, NULL) == -3);
    assert(status == -3 && data_seen == 32 * 1024 * 1024);
    generated_body = 0;

    body = "abcde";
    body_length = 5;
    headers_seen = data_seen = 0;
    assert(esp32os_https_bearer_stream(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 0,
        4, &status, active, receive_headers, receive_data, NULL) == -3);
    assert(status == -3 && headers_seen == 1 && data_seen == 4);

    headers_seen = data_seen = 0;
    reported_length = 5;
    assert(esp32os_https_bearer_stream(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 0,
        4, &status, active, receive_headers, receive_data, NULL) == -3);
    assert(headers_seen == 0 && data_seen == 0);

    reported_length = 0;
    headers_seen = data_seen = 0;
    incomplete = 1;
    assert(esp32os_https_bearer_stream(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 0,
        6, &status, active, receive_headers, receive_data, NULL) == -1);
    assert(data_seen == 5 && status == -1);
    incomplete = 0;

    headers_seen = data_seen = 0;
    callback_error = -9;
    assert(esp32os_https_bearer_stream(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 0,
        6, &status, active, receive_headers, receive_data, NULL) == -9);
    assert(status == -9);
    callback_error = 0;

    headers_seen = data_seen = 0;
    cancel_on_read = 1;
    assert(esp32os_https_bearer_stream(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 0,
        6, &status, active, receive_headers, receive_data, NULL) == NATIVE_GET_CANCELLED);
    assert(status == NATIVE_GET_CANCELLED && data_seen == 0);
    inactive = 0;
    headers_seen = data_seen = 0;
    read_timeouts = 1;
    assert(esp32os_https_bearer_stream(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 0,
        6, &status, active, receive_headers, receive_data, NULL) == NATIVE_GET_CANCELLED);
    assert(status == NATIVE_GET_CANCELLED && data_seen == 0 && read_timeouts == 0);
    inactive = cancel_on_read = 0;
    headers_seen = data_seen = 0;
    reported_length = -1;
    closed_before = cleanups;
    assert(esp32os_https_bearer_stream(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 0,
        6, &status, active, receive_headers, receive_data, NULL) == -1);
    assert(headers_seen == 0 && data_seen == 0 && cleanups == closed_before + 1);
    reported_length = 0;
    timeout_setup_fail = 1;
    closed_before = cleanups;
    assert(esp32os_https_bearer_stream(
        "https://ha.example:8123/api", "Bearer token", NULL, 0, 0,
        6, &status, active, receive_headers, receive_data, NULL) == -1);
    assert(headers_seen == 0 && data_seen == 0 && cleanups == closed_before + 1);
    timeout_setup_fail = 0;
    response_status = 200;
    int authorization_before = authorization_calls;
    int64_t length = 0;
    esp_http_client_handle_t resumed = oeffnen(
        "https://ha.example:8123/api", 0, NULL, NULL, &length, &status,
        NULL, NULL, "ha.example", "ha.example:8123", true, 4096);
    assert(resumed && strcmp(range_header, "bytes=4096-") == 0);
    assert(authorization_calls == authorization_before);
    esp_http_client_close(resumed);
    esp_http_client_cleanup(resumed);
#endif
    puts("Native HTTP tests passed");
    return 0;
}
