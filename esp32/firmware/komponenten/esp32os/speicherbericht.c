/* ESP32-OS, M1 (Messen statt raten): Bericht, wer wie viel Speicher hält –
 * Tasks mit Lage des Stapels (intern/PSRAM) und Restplatz, Heap je Task
 * (CONFIG_HEAP_TASK_TRACKING), Heap-Bereiche des internen RAM. Nur im
 * Mess-Build vollständig (werkzeuge/board/m1_lauf.ps1 schaltet die beiden
 * Optionen vorübergehend ein – Task-Verfolgung ist im normalen Betrieb zu
 * riskant: sie stürzt ab, wenn der Planer angehalten ist). */
#include <string.h>
#include <stdio.h>
#include <stdlib.h>
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_memory_utils.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "sdkconfig.h"
#if CONFIG_IDF_TARGET_ESP32P4
#include "esp_mmu_map.h"
#include "soc/ext_mem_defs.h"
#endif
#if CONFIG_HEAP_TASK_TRACKING
#include "esp_heap_task_info.h"
#endif
#if CONFIG_SPIRAM_FETCH_INSTRUCTIONS || CONFIG_SPIRAM_RODATA
#include "esp_private/mmu_psram_flash.h"
#endif

static const char *TAG = "speicher";

#if CONFIG_IDF_TARGET_ESP32P4
typedef struct {
    walker_heap_into_t ranges[16];
    size_t count;
    bool truncated;
} psram_regions_t;

static bool collect_psram_region(walker_heap_into_t heap, walker_block_info_t block, void *arg)
{
    (void)block;
    psram_regions_t *regions = arg;
    if (regions->count < sizeof(regions->ranges) / sizeof(regions->ranges[0])) {
        regions->ranges[regions->count++] = heap;
    } else {
        regions->truncated = true;
    }
    return false;
}

void esp32os_psram_address_report(uintptr_t fb0, uintptr_t fb1, size_t fb_bytes)
{
    psram_regions_t regions = { 0 };
    heap_caps_walk(MALLOC_CAP_SPIRAM, collect_psram_region, &regions);
    ESP_LOGW(TAG, "ADDR page=%u fb0=[%p,%p) fb1=[%p,%p) regions=%u truncated=%u",
             (unsigned)SOC_MMU_PAGE_SIZE, (void *)fb0, (void *)(fb0 + fb_bytes),
             (void *)fb1, (void *)(fb1 ? fb1 + fb_bytes : 0), (unsigned)regions.count, regions.truncated);
    uintptr_t frames[] = { fb0, fb1 };
    for (size_t i = 0; i < sizeof(frames) / sizeof(frames[0]); ++i) {
        if (frames[i] == 0) continue;
        uintptr_t v = frames[i], end = v + fb_bytes;
        esp_paddr_t first = 0, expected = 0;
        bool valid = true;
        while (v < end) {
            esp_paddr_t phys;
            mmu_target_t target;
            esp_err_t err = esp_mmu_vaddr_to_paddr((void *)v, &phys, &target);
            uintptr_t next = (v | (SOC_MMU_PAGE_SIZE - 1)) + 1;
            if (next > end) next = end;
            if (err != ESP_OK || target != MMU_TARGET_PSRAM0 ||
                (v != frames[i] && phys != expected)) {
                ESP_LOGE(TAG, "ADDR fb%u noncontiguous or unmapped at %p err=%d",
                         (unsigned)i, (void *)v, (int)err);
                valid = false;
                break;
            }
            if (v == frames[i]) first = phys;
            expected = phys + next - v;
            v = next;
        }
        if (valid) {
            ESP_LOGW(TAG, "ADDR fb%u psram_offset=[%p,%p)", (unsigned)i,
                     (void *)first, (void *)expected);
        }
    }
    for (size_t i = 0; i < regions.count; ++i) {
        uintptr_t start = (uintptr_t)regions.ranges[i].start;
        uintptr_t end = (uintptr_t)regions.ranges[i].end;
        ESP_LOGW(TAG, "ADDR heap=[%p,%p)", (void *)start, (void *)end);
        uintptr_t v = start;
        uintptr_t run_start = 0, run_phys = 0, previous_end = 0;
        while (v < end) {
            esp_paddr_t phys;
            mmu_target_t target;
            esp_err_t err = esp_mmu_vaddr_to_paddr((void *)v, &phys, &target);
            uintptr_t next = (v | (SOC_MMU_PAGE_SIZE - 1)) + 1;
            if (next > end) next = end;
            if (err != ESP_OK || target != MMU_TARGET_PSRAM0) {
                if (previous_end != 0) {
                    ESP_LOGW(TAG, "ADDR map v=[%p,%p) psram_offset=[%p,%p)",
                             (void *)run_start, (void *)v, (void *)run_phys, (void *)previous_end);
                    previous_end = 0;
                }
                ESP_LOGE(TAG, "ADDR translation failed v=%p err=%d target=%u", (void *)v,
                         (int)err, err == ESP_OK ? (unsigned)target : 0);
            } else {
                if (previous_end != 0 && previous_end != phys) {
                    ESP_LOGW(TAG, "ADDR map v=[%p,%p) psram_offset=[%p,%p)",
                             (void *)run_start, (void *)v, (void *)run_phys, (void *)previous_end);
                    previous_end = 0;
                }
                if (previous_end == 0) {
                    run_start = v;
                    run_phys = phys;
                }
                previous_end = phys + (next - v);
            }
            v = next;
        }
        if (previous_end != 0) {
            ESP_LOGW(TAG, "ADDR map v=[%p,%p) psram_offset=[%p,%p)",
                     (void *)run_start, (void *)end, (void *)run_phys, (void *)previous_end);
        }
    }
}
#endif

bool esp32os_ptr_in_psram(const void *p)
{
    return esp_ptr_external_ram(p);
}

void esp32os_psram_segments(size_t *text, size_t *rodata, size_t *bss)
{
    *text = 0;
    *rodata = 0;
    *bss = 0;
#if CONFIG_SPIRAM_FETCH_INSTRUCTIONS
    *text = mmu_psram_get_text_segment_length();
#endif
#if CONFIG_SPIRAM_RODATA
    *rodata = mmu_psram_get_rodata_segment_length();
#endif
#if CONFIG_SPIRAM_ALLOW_BSS_SEG_EXTERNAL_MEMORY
    extern char _ext_ram_bss_start, _ext_ram_bss_end;
    *bss = (uintptr_t)&_ext_ram_bss_end - (uintptr_t)&_ext_ram_bss_start;
#endif
}

void esp32os_speicherbericht(void)
{
    ESP_LOGW(TAG, "BERICHT intern frei %u KB (Block %u KB, Min %u KB), PSRAM frei %u KB (Block %u KB, Min %u KB)",
             (unsigned)(heap_caps_get_free_size(MALLOC_CAP_INTERNAL) / 1024),
             (unsigned)(heap_caps_get_largest_free_block(MALLOC_CAP_INTERNAL) / 1024),
             (unsigned)(heap_caps_get_minimum_free_size(MALLOC_CAP_INTERNAL) / 1024),
             (unsigned)(heap_caps_get_free_size(MALLOC_CAP_SPIRAM) / 1024),
             (unsigned)(heap_caps_get_largest_free_block(MALLOC_CAP_SPIRAM) / 1024),
             (unsigned)(heap_caps_get_minimum_free_size(MALLOC_CAP_SPIRAM) / 1024));
#if CONFIG_FREERTOS_USE_TRACE_FACILITY
    UBaseType_t n = uxTaskGetNumberOfTasks() + 4;
    TaskStatus_t *s = heap_caps_malloc(n * sizeof(TaskStatus_t), MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
    if (s != NULL) {
        n = uxTaskGetSystemState(s, n, NULL);
        unsigned intern = 0;
        for (UBaseType_t i = 0; i < n; i++) {
            void *basis = (void *)s[i].pxStackBase;
            bool ist_intern = esp_ptr_internal(basis);
            ESP_LOGW(TAG, "TASK %-16s Prio %2u Stapel %s bei %p, Rest %u Byte", s[i].pcTaskName,
                     (unsigned)s[i].uxCurrentPriority, ist_intern ? "INTERN" : "PSRAM ", basis,
                     (unsigned)s[i].usStackHighWaterMark * sizeof(StackType_t));
            intern += ist_intern;
        }
        ESP_LOGW(TAG, "TASKS: %u, davon %u mit internem Stapel", (unsigned)n, intern);
        heap_caps_free(s);
    }
#else
    ESP_LOGW(TAG, "Task-Liste nur im Mess-Build (CONFIG_FREERTOS_USE_TRACE_FACILITY)");
#endif
#if CONFIG_HEAP_TASK_TRACKING
    /* Heap je Task, getrennt nach internem RAM und PSRAM (Bytes, Blöcke);
     * Task 0 = vor dem Planer bzw. ohne Task */
    static heap_task_totals_t summen[48];
    size_t anzahl = 0;
    /* heap_caps_get_per_task_info addiert in totals – vor jedem Bericht
     * leeren (sonst wuchsen die Werte von Bericht zu Bericht) */
    memset(summen, 0, sizeof summen);
    heap_task_info_params_t q = { 0 };
    q.caps[0] = MALLOC_CAP_INTERNAL;
    q.mask[0] = MALLOC_CAP_INTERNAL;
    q.caps[1] = MALLOC_CAP_SPIRAM;
    q.mask[1] = MALLOC_CAP_SPIRAM;
    q.totals = summen;
    q.num_totals = &anzahl;
    q.max_totals = sizeof summen / sizeof summen[0];
    heap_caps_get_per_task_info(&q);
    size_t intern_summe = 0;
    /* Namen nur für lebende Tasks: die Liste enthält auch Handles beendeter
     * Tasks – pcTaskGetName darauf läse freigegebenen Speicher (Messlauf 2) */
#if CONFIG_FREERTOS_USE_TRACE_FACILITY
    UBaseType_t nl = uxTaskGetNumberOfTasks() + 4;
    TaskStatus_t *leben = heap_caps_malloc(nl * sizeof(TaskStatus_t), MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
    nl = leben ? uxTaskGetSystemState(leben, nl, NULL) : 0;
#endif
    for (size_t i = 0; i < anzahl; i++) {
        const char *name = summen[i].task ? "(beendet)" : "(vor Planer)";
#if CONFIG_FREERTOS_USE_TRACE_FACILITY
        for (UBaseType_t k = 0; k < nl && summen[i].task; k++) {
            if (leben[k].xHandle == summen[i].task) {
                name = leben[k].pcTaskName;
            }
        }
#endif
        ESP_LOGW(TAG, "HEAPTASK %-16s intern %7u B (%3u Blöcke)  PSRAM %8u B (%4u Blöcke)", name,
                 (unsigned)summen[i].size[0], (unsigned)summen[i].count[0], (unsigned)summen[i].size[1],
                 (unsigned)summen[i].count[1]);
        intern_summe += summen[i].size[0];
    }
    ESP_LOGW(TAG, "HEAPTASK Summe intern %u B in %u Tasks", (unsigned)intern_summe, (unsigned)anzahl);
    /* M6: die grössten Blöcke des Tasks „main“ (Bildspeicher, Caches …) */
    TaskHandle_t haupt = xTaskGetHandle("main");
    if (haupt != NULL) {
        static heap_task_block_t bloecke[700];
        static heap_task_totals_t summe_main[2];
        size_t n_main = 0;
        memset(summe_main, 0, sizeof summe_main);
        heap_task_info_params_t b = { 0 };
        b.caps[0] = MALLOC_CAP_INTERNAL;
        b.mask[0] = MALLOC_CAP_INTERNAL;
        b.caps[1] = MALLOC_CAP_SPIRAM;
        b.mask[1] = MALLOC_CAP_SPIRAM;
        b.tasks = &haupt;
        b.num_tasks = 1;
        b.totals = summe_main;
        b.num_totals = &n_main;
        b.max_totals = 2;
        b.blocks = bloecke;
        b.max_blocks = sizeof bloecke / sizeof bloecke[0];
        size_t nb = heap_caps_get_per_task_info(&b);
        /* die 25 grössten ausgeben (einfache Auswahl, nb ist klein) */
        for (int k = 0; k < 25; k++) {
            size_t beste = nb;
            for (size_t i = 0; i < nb; i++) {
                if (bloecke[i].size > 0 && (beste == nb || bloecke[i].size > bloecke[beste].size)) {
                    beste = i;
                }
            }
            if (beste == nb) {
                break;
            }
            ESP_LOGW(TAG, "MAINBLOCK %8u B bei %p (%s)", (unsigned)bloecke[beste].size, bloecke[beste].address,
                     esp_ptr_internal(bloecke[beste].address) ? "intern" : "PSRAM");
            bloecke[beste].size = 0;
        }
    }
#if CONFIG_FREERTOS_USE_TRACE_FACILITY
    heap_caps_free(leben);
#endif
#else
    ESP_LOGW(TAG, "Heap je Task nur im Mess-Build (CONFIG_HEAP_TASK_TRACKING)");
#endif
    heap_caps_print_heap_info(MALLOC_CAP_INTERNAL);
}
