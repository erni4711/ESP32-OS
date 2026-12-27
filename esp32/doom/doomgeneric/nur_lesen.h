// Konsole: Messlauf ohne Spuren. Jede Datei, die Doom schreiben, löschen oder
// umbenennen will, geht über diese drei Funktionen (nur_lesen.c); mit
// DG_NurLesen(1) bleibt alles, wie es ist. Vor jeder Doom-Quelldatei
// eingebunden, siehe build.rs und CMakeLists.txt.
#ifndef NUR_LESEN_H
#define NUR_LESEN_H

#include <stdio.h>
#ifdef _WIN32
#include <io.h> // (deklariert remove und rename noch einmal)
#endif

FILE *DG_fopen(const char *pfad, const char *art);
int DG_remove(const char *pfad);
int DG_rename(const char *alt, const char *neu);
void DG_NurLesen(int an);
// Ist die Sperre an? (zählt den Versuch)
int DG_Gesperrt(void);
// Verhinderte Schreibversuche seit dem Start.
int DG_Verhindert(void);

#ifndef NUR_LESEN_C
#define fopen DG_fopen
#define remove DG_remove
#define rename DG_rename
#endif

#endif
