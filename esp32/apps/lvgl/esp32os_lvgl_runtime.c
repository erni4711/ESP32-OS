#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>

static uint64_t divide_u64(uint64_t numerator, uint64_t denominator, uint64_t *remainder)
{
    if (denominator == 0) {
        if (remainder != NULL) *remainder = 0;
        return 0;
    }

    uint64_t quotient = 0;
    uint64_t residue = 0;
    for (int bit = 63; bit >= 0; --bit) {
        const uint64_t carry = residue >> 63;
        residue = (residue << 1) | ((numerator >> (uint32_t) bit) & 1u);
        if (carry != 0 || residue >= denominator) {
            residue -= denominator;
            quotient |= (uint64_t) 1u << (uint32_t) bit;
        }
    }
    if (remainder != NULL) *remainder = residue;
    return quotient;
}

uint64_t __ashldi3(uint64_t value, int shift)
{
    if (shift <= 0) return value;
    if (shift >= 64) return 0;
    const uint32_t high = (uint32_t) (value >> 32);
    const uint32_t low = (uint32_t) value;
    if (shift >= 32) return (uint64_t) (low << (shift - 32)) << 32;
    return ((uint64_t) ((high << shift) | (low >> (32 - shift))) << 32) |
           (uint64_t) (low << shift);
}

uint64_t __lshrdi3(uint64_t value, int shift)
{
    if (shift <= 0) return value;
    if (shift >= 64) return 0;
    const uint32_t high = (uint32_t) (value >> 32);
    const uint32_t low = (uint32_t) value;
    if (shift >= 32) return high >> (shift - 32);
    return ((uint64_t) (high >> shift) << 32) |
           ((uint64_t) ((low >> shift) | (high << (32 - shift))));
}

uint64_t __udivdi3(uint64_t numerator, uint64_t denominator)
{
    return divide_u64(numerator, denominator, NULL);
}

uint64_t __umoddi3(uint64_t numerator, uint64_t denominator)
{
    uint64_t remainder = 0;
    (void) divide_u64(numerator, denominator, &remainder);
    return remainder;
}

int64_t __divdi3(int64_t numerator, int64_t denominator)
{
    const bool negative = (numerator < 0) != (denominator < 0);
    const uint64_t n = numerator < 0 ? (uint64_t) (-(numerator + 1)) + 1u : (uint64_t) numerator;
    const uint64_t d = denominator < 0 ? (uint64_t) (-(denominator + 1)) + 1u : (uint64_t) denominator;
    const uint64_t quotient = divide_u64(n, d, NULL);
    return negative ? -(int64_t) quotient : (int64_t) quotient;
}

int __clzsi2(uint32_t value)
{
    if (value == 0) return 32;
    int count = 0;
    for (uint32_t mask = 0x80000000u; (value & mask) == 0; mask >>= 1) ++count;
    return count;
}

int __ffssi2(int value)
{
    uint32_t bits = (uint32_t) value;
    if (bits == 0) return 0;
    int index = 1;
    while ((bits & 1u) == 0) {
        bits >>= 1;
        ++index;
    }
    return index;
}

void *memcpy(void *destination, const void *source, size_t length)
{
    uint8_t *out = (uint8_t *) destination;
    const uint8_t *in = (const uint8_t *) source;
    for (size_t i = 0; i < length; ++i) out[i] = in[i];
    return destination;
}

void *memmove(void *destination, const void *source, size_t length)
{
    uint8_t *out = (uint8_t *) destination;
    const uint8_t *in = (const uint8_t *) source;
    if ((uintptr_t) out < (uintptr_t) in) {
        for (size_t i = 0; i < length; ++i) out[i] = in[i];
    } else if ((uintptr_t) out > (uintptr_t) in) {
        for (size_t i = length; i != 0; --i) out[i - 1] = in[i - 1];
    }
    return destination;
}

void *memset(void *destination, int value, size_t length)
{
    uint8_t *out = (uint8_t *) destination;
    for (size_t i = 0; i < length; ++i) out[i] = (uint8_t) value;
    return destination;
}

int memcmp(const void *left, const void *right, size_t length)
{
    const uint8_t *a = (const uint8_t *) left;
    const uint8_t *b = (const uint8_t *) right;
    for (size_t i = 0; i < length; ++i) {
        if (a[i] != b[i]) return a[i] < b[i] ? -1 : 1;
    }
    return 0;
}
