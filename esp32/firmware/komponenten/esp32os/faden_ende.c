/* ESP32-OS: Endet ein Faden, bekommt Rust seine Faden-Daten richtig zu Ende.
 *
 * ESP-IDF geht die Werte eines Fadens der Reihe nach durch und wirft jeden
 * gleich weg, auch die ohne Aufräumer. Nach POSIX bleiben die stehen, bis alle
 * Aufräumer durch sind: Der von Rust stellt sich absichtlich eine Runde
 * zurück und gibt erst dann das Objekt des Fadens frei. Den Zeiger darauf gab
 * es da schon nicht mehr, und mit jedem beendeten Faden blieben rund 190 Byte
 * im internen Speicher liegen.
 *
 * Hier laufen darum zuerst alle Aufräumer, in Runden wie bei POSIX; den Rest
 * gibt ESP-IDF frei. Der Aufbau der Listen steht in pthread_local_storage.c.
 */
#include <pthread.h>
#include <reent.h>
#include <stdlib.h>
#include <sys/queue.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "esp_idf_version.h"

#if ESP_IDF_VERSION != ESP_IDF_VERSION_VAL(5, 5, 5)
#error "Aufbau der Listen in pthread_local_storage.c vergleichen"
#endif

#define PTHREAD_TLS_INDEX 0
/* (so viele wie PTHREAD_DESTRUCTOR_ITERATIONS bei POSIX mindestens) */
#define RUNDEN 4
#define JE_RUNDE 24

typedef struct schluessel {
    pthread_key_t key;
    void (*aufraeumer)(void *);
    SLIST_ENTRY(schluessel) next;
} schluessel_t;

typedef struct wert {
    pthread_key_t key;
    void *value;
    SLIST_ENTRY(wert) next;
} wert_t;

SLIST_HEAD(werte, wert);

/* Alle Schlüssel (in ESP-IDF nicht `static`); neue kommen vorne dazu, weg
 * kommt hier keiner. */
extern SLIST_HEAD(schluessel_liste, schluessel) s_keys;

static void (*aufraeumer(pthread_key_t key))(void *)
{
    const schluessel_t *k;
    SLIST_FOREACH(k, &s_keys, next) {
        if (k->key == key) {
            return k->aufraeumer;
        }
    }
    return NULL;
}

void __real_pthread_internal_local_storage_destructor_callback(TaskHandle_t faden);
void __wrap_pthread_internal_local_storage_destructor_callback(TaskHandle_t faden)
{
    struct werte *liste = pvTaskGetThreadLocalStoragePointer(faden, PTHREAD_TLS_INDEX);
    if (liste != NULL && (faden == NULL || faden == xTaskGetCurrentTaskHandle())) {
        wert_t *w;
        for (int runde = 0; runde < RUNDEN; runde++) {
            /* Erst merken, wer dran ist: Ein Aufräumer darf Werte setzen (dann
             * ist er in der nächsten Runde wieder dran) und löschen. */
            pthread_key_t dran[JE_RUNDE];
            int n = 0;
            SLIST_FOREACH(w, liste, next) {
                if (n < JE_RUNDE && w->value != NULL && aufraeumer(w->key) != NULL) {
                    dran[n++] = w->key;
                }
            }
            if (n == 0) {
                break;
            }
            for (int i = 0; i < n; i++) {
                void *v = pthread_getspecific(dran[i]);
                if (v != NULL) {
                    SLIST_FOREACH(w, liste, next) {
                        if (w->key == dran[i]) {
                            w->value = NULL;
                        }
                    }
                    aufraeumer(dran[i])(v);
                }
            }
        }
        /* ESP-IDF riefe ihre Aufräumer sonst noch einmal mit NULL */
        wert_t *danach;
        SLIST_FOREACH_SAFE(w, liste, next, danach) {
            if (aufraeumer(w->key) != NULL) {
                SLIST_REMOVE(liste, w, wert, next);
                free(w);
            }
        }
    }
    __real_pthread_internal_local_storage_destructor_callback(faden);
}

/* Faden-Daten eines Programmfadens, den der Aufräumer des Kerns löscht: Die
 * Aufräumer von Rust greifen auf die Werte des laufenden Fadens zu. Darum
 * übernimmt der Aufräumer die Liste für diese Zeit; sonst überschriebe jeder
 * gelöschte Faden seine eigenen Werte, und sie blieben liegen. */
void esp32os_faden_werte_weg(TaskHandle_t tot)
{
    void *seine = pvTaskGetThreadLocalStoragePointer(tot, PTHREAD_TLS_INDEX);
    if (seine == NULL) {
        return;
    }
    void *meine = pvTaskGetThreadLocalStoragePointer(NULL, PTHREAD_TLS_INDEX);
    vTaskSetThreadLocalStoragePointerAndDelCallback(tot, PTHREAD_TLS_INDEX, NULL, NULL);
    vTaskSetThreadLocalStoragePointer(NULL, PTHREAD_TLS_INDEX, seine);
    __wrap_pthread_internal_local_storage_destructor_callback(NULL);
    /* (ohne Rückruf: Der Aufräumer des Kerns endet nie) */
    vTaskSetThreadLocalStoragePointer(NULL, PTHREAD_TLS_INDEX, meine);
}

/* Umrechnen zwischen Text und Kommazahl legt je Faden eine Kette mit den
 * Potenzen von 5 an (625, 625², …; im internen Speicher). newlib gibt beim
 * Ende des Fadens alles frei, nur diese Kette nicht. */
void __real__reclaim_reent(struct _reent *r);
void __wrap__reclaim_reent(struct _reent *r)
{
    if (r != _GLOBAL_REENT && r->_mp != NULL) {
        struct _Bigint *b = r->_mp->_p5s;
        r->_mp->_p5s = NULL;
        while (b != NULL) {
            struct _Bigint *danach = b->_next;
            _free_r(r, b);
            b = danach;
        }
    }
    __real__reclaim_reent(r);
}
