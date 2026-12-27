/* ESP32-OS: Der grösste freie Block, ohne den Heap durchzugehen.
 *
 * ESP-IDF zählt dafür jeden Block des Heaps und sperrt so lange ihn und die
 * Unterbrechungen dieses Kerns. Im PSRAM liegen Tausende Blöcke; jede Abfrage
 * hielt einen Kern bis zu 17 ms an, mitten in einem Bild. Der Heap führt aber
 * Buch, in welchen Grössenklassen etwas frei ist: Der grösste Block steht in
 * der obersten davon, und die ist kurz.
 */
#include "esp_heap_caps.h"
#include "esp_memory_utils.h"
#include "heap_private.h"
#include "multi_heap_internal.h"
#include "tlsf.h"
#include "tlsf_block_functions.h"
#include "tlsf_control_functions.h"
#include "sdkconfig.h"

#if CONFIG_HEAP_TLSF_USE_ROM_IMPL
#error "Der Aufbau des Heaps im ROM ist ein anderer"
#endif

/* Kopf eines Heaps, wie in multi_heap.c (dort nicht nach aussen gegeben) */
typedef struct {
    void *lock;
    size_t free_bytes;
    size_t minimum_free_bytes;
    size_t pool_size;
    void *heap_data;
} kopf_t;

static size_t groesster(multi_heap_handle_t h)
{
    size_t max = 0;
    multi_heap_internal_lock(h);
    tlsf_t t = ((const kopf_t *)h)->heap_data;
    const control_t *c = t;
    if (c->fl_bitmap) {
        const int fl = tlsf_fls(c->fl_bitmap);
        const int sl = tlsf_fls(c->sl_bitmap[fl]);
        for (const block_header_t *b = c->blocks[fl * c->sl_index_count + sl]; b != &c->block_null; b = b->next_free) {
            const size_t n = block_size(b);
            if (n > max) {
                max = n;
            }
        }
    }
    max = tlsf_fit_size(t, max);
    multi_heap_internal_unlock(h);
    return max;
}

size_t __wrap_heap_caps_get_largest_free_block(uint32_t caps)
{
    size_t max = 0;
    heap_t *h;
    SLIST_FOREACH(h, &registered_heaps, next) {
        if (heap_caps_match(h, caps)) {
            const size_t n = groesster(h->heap);
            if (n > max) {
                max = n;
            }
        }
    }
    return max;
}

/* Ausgerichtetes holt fast immer die Vektoreinheit. Ist der interne Speicher
 * voll, nimmt ESP-IDF für kleine Blöcke auch den im LP-Teil und den beim Kern
 * (SPM); die beiden können keine 128 Bit auf einmal, und das Glas stürzte ab.
 * Dann lieber im PSRAM. */
void *__real_heap_caps_aligned_alloc_default(size_t ausrichtung, size_t n);
void *__wrap_heap_caps_aligned_alloc_default(size_t ausrichtung, size_t n)
{
    void *p = __real_heap_caps_aligned_alloc_default(ausrichtung, n);
    if (p != NULL && ausrichtung >= 16 && !esp_ptr_dma_capable(p) && !esp_ptr_external_ram(p)) {
        heap_caps_free(p);
        p = heap_caps_aligned_alloc(ausrichtung, n, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
    }
    return p;
}
