// Konsole: Messlauf ohne Spuren, siehe nur_lesen.h.
#define NUR_LESEN_C
#include "nur_lesen.h"
#undef fopen
#undef remove
#undef rename
#include <string.h>

static int gesperrt, verhindert;

void DG_NurLesen(int an)
{
    gesperrt = an;
}

int DG_Gesperrt(void)
{
    verhindert += gesperrt;
    return gesperrt;
}

int DG_Verhindert(void)
{
    return verhindert;
}

FILE *DG_fopen(const char *pfad, const char *art)
{
    if (strpbrk(art, "wa+") && DG_Gesperrt())
        return NULL;
    return fopen(pfad, art);
}

int DG_remove(const char *pfad)
{
    return DG_Gesperrt() ? -1 : remove(pfad);
}

int DG_rename(const char *alt, const char *neu)
{
    return DG_Gesperrt() ? -1 : rename(alt, neu);
}
