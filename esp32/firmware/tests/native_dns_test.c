#include <assert.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>

typedef int portMUX_TYPE;
typedef int TickType_t;
typedef int err_t;
typedef struct { const char *text; } ip_addr_t;
typedef void (*dns_found_callback)(const char *, const ip_addr_t *, void *);

#define portMUX_INITIALIZER_UNLOCKED 0
#define portENTER_CRITICAL(lock) ((void)(lock))
#define portEXIT_CRITICAL(lock) ((void)(lock))
#define pdMS_TO_TICKS(ms) (ms)
#define IPADDR_STRLEN_MAX 46
#define DNS_MAX_HOST_IP 1
#define LWIP_DNS_ADDRTYPE_IPV4_IPV6 0
#define ERR_OK 0
#define ERR_INPROGRESS 1

char *ipaddr_ntoa_r(const ip_addr_t *address, char *output, int capacity);
err_t tcpip_try_callback(void (*callback)(void *), void *argument);
err_t dns_gethostbyname_addrtype(const char *hostname, ip_addr_t *address,
                                 dns_found_callback callback, void *argument, int type);
void vTaskDelay(TickType_t ticks);

#include "native_dns.c"

static void (*queued[2])(void *);
static void *queued_argument[2];
static dns_found_callback pending;
static void *pending_argument;
static int invoke_queue, dns_mode, calls, cancel_at, queue_failure, deliver_pending;
static const char *expected_hostname = "ha.example";
static const char *resolved_address = "192.0.2.1";

char *ipaddr_ntoa_r(const ip_addr_t *address, char *output, int capacity) {
    size_t length = strlen(address->text) + 1;
    if (length > (size_t)capacity) return NULL;
    memcpy(output, address->text, length);
    return output;
}

err_t tcpip_try_callback(void (*callback)(void *), void *argument) {
    if (queue_failure) return -1;
    for (size_t i = 0; i < 2; i++) {
        if (!queued[i]) {
            queued[i] = callback;
            queued_argument[i] = argument;
            return ERR_OK;
        }
    }
    return -1;
}

err_t dns_gethostbyname_addrtype(const char *hostname, ip_addr_t *address,
                                 dns_found_callback callback, void *argument, int type) {
    assert(strcmp(hostname, expected_hostname) == 0);
    assert(type == LWIP_DNS_ADDRTYPE_IPV4_IPV6);
    if (dns_mode == 1) {
        pending = callback;
        pending_argument = argument;
        return ERR_INPROGRESS;
    }
    if (dns_mode == 2) return -1;
    address->text = resolved_address;
    return ERR_OK;
}

void vTaskDelay(TickType_t ticks) {
    assert(ticks > 0);
    if (invoke_queue) {
        for (size_t i = 0; i < 2; i++) {
            if (queued[i]) {
                void (*callback)(void *) = queued[i];
                void *argument = queued_argument[i];
                queued[i] = NULL;
                callback(argument);
            }
        }
        if (deliver_pending && pending) {
            dns_found_callback callback = pending;
            void *argument = pending_argument;
            pending = NULL;
            ip_addr_t address = { resolved_address };
            callback("ha.example", &address, argument);
        }
    }
}

static int active(void *context) {
    (void)context;
    calls++;
    return !cancel_at || calls < cancel_at;
}

static void reset_control(void) {
    calls = 0;
    cancel_at = 0;
    queue_failure = 0;
    deliver_pending = 0;
    invoke_queue = 1;
    dns_mode = 0;
    expected_hostname = "ha.example";
    resolved_address = "192.0.2.1";
}

int main(void) {
    char address[IPADDR_STRLEN_MAX];
    reset_control();
    assert(native_dns_resolve("ha.example", address, sizeof(address), active, NULL) == 0);
    assert(strcmp(address, "192.0.2.1") == 0);

    reset_control();
    assert(native_dns_resolve("ha.example", address, 2, active, NULL) == NATIVE_DNS_INVALID);
    reset_control();
    dns_mode = 2;
    assert(native_dns_resolve("ha.example", address, sizeof(address), active, NULL) == NATIVE_DNS_FAILED);
    reset_control();
    queue_failure = 1;
    assert(native_dns_resolve("ha.example", address, sizeof(address), active, NULL) == NATIVE_DNS_FAILED);
    reset_control();
    cancel_at = 1;
    assert(native_dns_resolve("ha.example", address, sizeof(address), active, NULL) == NATIVE_DNS_CANCELLED);

    reset_control();
    invoke_queue = 0;
    cancel_at = 2;
    assert(native_dns_resolve("ha.example", address, sizeof(address), active, NULL) == NATIVE_DNS_CANCELLED);
    reset_control();
    invoke_queue = 0;
    cancel_at = 2;
    assert(native_dns_resolve("ha.example", address, sizeof(address), active, NULL) == NATIVE_DNS_CANCELLED);
    reset_control();
    assert(native_dns_resolve("ha.example", address, sizeof(address), active, NULL) == NATIVE_DNS_BUSY);
    vTaskDelay(1);
    assert(native_dns_resolve("ha.example", address, sizeof(address), active, NULL) == 0);

    reset_control();
    dns_mode = 1;
    deliver_pending = 1;
    assert(native_dns_resolve("ha.example", address, sizeof(address), active, NULL) == 0);
    assert(strcmp(address, "192.0.2.1") == 0);

    reset_control();
    dns_mode = 1;
    cancel_at = 3;
    assert(native_dns_resolve("ha.example", address, sizeof(address), active, NULL) == NATIVE_DNS_CANCELLED);
    assert(pending);
    ip_addr_t late = { "2001:db8::1" };
    pending("ha.example", &late, pending_argument);
    pending = NULL;
    reset_control();
    assert(native_dns_resolve("ha.example", address, sizeof(address), active, NULL) == 0);

    native_http_target target;
    reset_control();
    assert(native_http_resolve_target("https://ha.example:8123/base?q=1", &target, active, NULL) == 0);
    assert(strcmp(target.url, "https://192.0.2.1:8123/base?q=1") == 0);
    assert(strcmp(target.hostname, "ha.example") == 0);
    assert(strcmp(target.authority, "ha.example:8123") == 0);

    reset_control();
    assert(native_http_resolve_target("https://ha.example?x=1", &target, active, NULL) == 0);
    assert(strcmp(target.url, "https://192.0.2.1?x=1") == 0);
    assert(strcmp(target.authority, "ha.example") == 0);

    reset_control();
    expected_hostname = "2001:db8::1";
    resolved_address = "2001:db8::9";
    assert(native_http_resolve_target("http://[2001:db8::1]:8123?x=1", &target, active, NULL) == 0);
    assert(strcmp(target.url, "http://[2001:db8::9]:8123?x=1") == 0);
    assert(strcmp(target.hostname, "2001:db8::1") == 0);
    assert(strcmp(target.authority, "[2001:db8::1]:8123") == 0);

    reset_control();
    expected_hostname = "a";
    char long_url[NATIVE_HTTP_MAX_URL + 2] = "http://a/";
    memset(long_url + 9, 'x', NATIVE_HTTP_MAX_URL - 9);
    long_url[NATIVE_HTTP_MAX_URL] = 0;
    assert(native_http_resolve_target(long_url, &target, active, NULL) == 0);
    assert(strcmp(target.authority, "a") == 0);
    assert(strlen(target.url) == NATIVE_HTTP_MAX_URL + strlen("192.0.2.1") - 1);
    assert(strcmp(target.url + strlen("http://192.0.2.1"), long_url + 8) == 0);
    long_url[NATIVE_HTTP_MAX_URL] = 'x';
    long_url[NATIVE_HTTP_MAX_URL + 1] = 0;
    assert(native_http_resolve_target(long_url, &target, active, NULL) == NATIVE_DNS_INVALID);

    const char *invalid[] = {
        "https://", "https://user@ha.example/", "https://ha.example/#fragment",
        "https://ha.example:0/", "https://ha.example:65536/", "https://ha.example:abc/",
        "https://ha.example:/", "https://[2001:db8::1/", "https://a:b:c/",
        "https://[ha.example]/", "https://ha.example]/", "https://ha.example/white space", "ftp://ha.example/",
    };
    reset_control();
    for (size_t i = 0; i < sizeof(invalid) / sizeof(invalid[0]); i++) {
        assert(native_http_resolve_target(invalid[i], &target, active, NULL) == NATIVE_DNS_INVALID);
    }

    puts("Native DNS tests passed");
    return 0;
}
