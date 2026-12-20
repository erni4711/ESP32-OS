#include "native_dns.h"

#include <stdbool.h>
#include <stdio.h>
#include <string.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "lwip/dns.h"
#include "lwip/ip_addr.h"
#include "lwip/tcpip.h"

enum dns_state { DNS_FREE, DNS_QUEUED, DNS_RESOLVING, DNS_ABANDONED, DNS_READY, DNS_FAILED };

typedef struct {
    enum dns_state state;
    char hostname[256];
    char address[IPADDR_STRLEN_MAX];
} dns_slot;

static dns_slot slots[2];
static portMUX_TYPE lock = portMUX_INITIALIZER_UNLOCKED;

static void complete(dns_slot *slot, const ip_addr_t *address) {
    char text[IPADDR_STRLEN_MAX];
    bool valid = address && ipaddr_ntoa_r(address, text, sizeof(text));
    portENTER_CRITICAL(&lock);
    if (slot->state == DNS_ABANDONED) {
        slot->state = DNS_FREE;
    } else if (slot->state == DNS_RESOLVING) {
        if (valid) memcpy(slot->address, text, strlen(text) + 1);
        slot->state = valid ? DNS_READY : DNS_FAILED;
    }
    portEXIT_CRITICAL(&lock);
}

static void found(const char *name, const ip_addr_t *address, void *argument) {
    (void)name;
    complete(argument, address);
}

static void begin(void *argument) {
    dns_slot *slot = argument;
    portENTER_CRITICAL(&lock);
    if (slot->state == DNS_ABANDONED) {
        slot->state = DNS_FREE;
        portEXIT_CRITICAL(&lock);
        return;
    }
    if (slot->state != DNS_QUEUED) {
        portEXIT_CRITICAL(&lock);
        return;
    }
    slot->state = DNS_RESOLVING;
    portEXIT_CRITICAL(&lock);

    ip_addr_t address[DNS_MAX_HOST_IP];
    err_t result = dns_gethostbyname_addrtype(slot->hostname, address, found, slot,
                                              LWIP_DNS_ADDRTYPE_IPV4_IPV6);
    if (result != ERR_INPROGRESS) complete(slot, result == ERR_OK ? address : NULL);
}

int native_dns_resolve(const char *hostname, char *address, size_t capacity,
                       int (*active)(void *), void *context) {
    if (!hostname || !address || !capacity || !active) return NATIVE_DNS_INVALID;
    size_t length = strlen(hostname);
    if (!length || length >= sizeof(slots[0].hostname)) return NATIVE_DNS_INVALID;
    if (!active(context)) return NATIVE_DNS_CANCELLED;

    dns_slot *slot = NULL;
    portENTER_CRITICAL(&lock);
    for (size_t i = 0; i < sizeof(slots) / sizeof(slots[0]); i++) {
        if (slots[i].state == DNS_FREE) {
            slot = &slots[i];
            memcpy(slot->hostname, hostname, length + 1);
            slot->state = DNS_QUEUED;
            break;
        }
    }

    portEXIT_CRITICAL(&lock);
    if (!slot) return NATIVE_DNS_BUSY;

    if (tcpip_try_callback(begin, slot) != ERR_OK) {
        portENTER_CRITICAL(&lock);
        slot->state = DNS_FREE;
        portEXIT_CRITICAL(&lock);
        return NATIVE_DNS_FAILED;
    }

    for (;;) {
        bool cancelled = !active(context);
        int result = 1;
        portENTER_CRITICAL(&lock);
        if (cancelled) {
            slot->state = (slot->state == DNS_READY || slot->state == DNS_FAILED)
                ? DNS_FREE : DNS_ABANDONED;
            result = NATIVE_DNS_CANCELLED;
        } else if (slot->state == DNS_READY) {
            size_t needed = strlen(slot->address) + 1;
            if (needed <= capacity) {
                memcpy(address, slot->address, needed);
                result = 0;
            } else {
                result = NATIVE_DNS_INVALID;
            }
            slot->state = DNS_FREE;
        } else if (slot->state == DNS_FAILED) {
            slot->state = DNS_FREE;
            result = NATIVE_DNS_FAILED;
        }
        portEXIT_CRITICAL(&lock);
        if (result != 1) return result;
        TickType_t delay = pdMS_TO_TICKS(20);
        vTaskDelay(delay ? delay : 1);
    }
}

int native_http_resolve_target(const char *url, native_http_target *target,
                               int (*active)(void *), void *context) {
    if (!url || !target || !active) return NATIVE_DNS_INVALID;
    size_t url_len = strlen(url);
    if (!url_len || url_len > NATIVE_HTTP_MAX_URL || strchr(url, '#')) return NATIVE_DNS_INVALID;
    size_t prefix;
    if (strncmp(url, "https://", 8) == 0) prefix = 8;
    else if (strncmp(url, "http://", 7) == 0) prefix = 7;
    else return NATIVE_DNS_INVALID;
    for (size_t i = 0; i < url_len; i++) {
        if ((unsigned char)url[i] <= 0x20 || (unsigned char)url[i] > 0x7e) return NATIVE_DNS_INVALID;
    }

    const char *authority = url + prefix;
    const char *end = authority + strcspn(authority, "/?");
    size_t authority_len = (size_t)(end - authority);
    if (!authority_len || authority_len >= sizeof(target->authority) ||
        memchr(authority, '@', authority_len)) return NATIVE_DNS_INVALID;
    const char *host = authority;
    const char *host_end;
    const char *port;
    if (*host == '[') {
        host++;
        host_end = memchr(host, ']', (size_t)(end - host));
        if (!host_end || host_end == host || !memchr(host, ':', (size_t)(host_end - host))) return NATIVE_DNS_INVALID;
        port = host_end + 1;
    } else {
        host_end = memchr(host, ':', authority_len);
        if (!host_end) host_end = end;
        if (memchr(host, '[', (size_t)(host_end - host)) ||
            memchr(host, ']', (size_t)(host_end - host))) return NATIVE_DNS_INVALID;
        port = host_end;
    }
    if (host_end == host || host_end - host >= (ptrdiff_t)sizeof(target->hostname)) return NATIVE_DNS_INVALID;
    if (port != end) {
        if (*port != ':' || ++port == end) return NATIVE_DNS_INVALID;
        unsigned value = 0;
        for (const char *p = port; p < end; p++) {
            if (*p < '0' || *p > '9' || value > 6553) return NATIVE_DNS_INVALID;
            value = value * 10 + (unsigned)(*p - '0');
        }
        if (!value || value > 65535) return NATIVE_DNS_INVALID;
    }
    memcpy(target->hostname, host, (size_t)(host_end - host));
    target->hostname[host_end - host] = 0;
    memcpy(target->authority, authority, authority_len);
    target->authority[authority_len] = 0;

    char address[IPADDR_STRLEN_MAX];
    int result = native_dns_resolve(target->hostname, address, sizeof(address), active, context);
    if (result != 0) return result;
    bool ipv6 = strchr(address, ':') != NULL;
    const char *port_start = port == end ? end : port - 1;
    int written = snprintf(target->url, sizeof(target->url), "%.*s%s%s%s%.*s%s",
                           (int)prefix, url, ipv6 ? "[" : "", address, ipv6 ? "]" : "",
                           (int)(end - port_start), port_start, end);
    if (written < 0 || (size_t)written >= sizeof(target->url)) return NATIVE_DNS_INVALID;
    return 0;
}
