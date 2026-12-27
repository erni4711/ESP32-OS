/* u1·G + u2·Q auf P-384, nur für öffentliche Werte (p384.c) */
#pragma once
#include <stdbool.h>
#include <stdint.h>

/* Worte von unten nach oben; u1, u2 < 2^384, Q auf der Kurve.
 * 1 = Ergebnis in rx, ry; 0 = Punkt im Unendlichen; -1 = kein Speicher. */
int esp32os_p384(uint32_t rx[12], uint32_t ry[12], const uint32_t u1[12], const uint32_t u2[12], const uint32_t qx[12], const uint32_t qy[12]);
