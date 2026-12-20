#pragma once

#include <stddef.h>

enum {
    NATIVE_HTTP_MAX_URL = 528,
    NATIVE_DNS_INVALID = -33,
    NATIVE_DNS_BUSY = -35,
    NATIVE_DNS_CANCELLED = -43,
    NATIVE_DNS_FAILED = -9,
};

int native_dns_resolve(const char *hostname, char *address, size_t capacity,
                       int (*active)(void *), void *context);

typedef struct {
    char url[NATIVE_HTTP_MAX_URL + 50];
    char hostname[256];
    char authority[256];
} native_http_target;

int native_http_resolve_target(const char *url, native_http_target *target,
                               int (*active)(void *), void *context);
