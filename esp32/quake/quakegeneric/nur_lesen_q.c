// Konsole: Messlauf ohne Spuren, siehe qnamen.h.
#undef fopen
#undef remove
#include <stdio.h>
#include <string.h>

static int gesperrt, verhindert;

void QG_NurLesen(int an)
{
	gesperrt = an;
}

int QG_Gesperrt(void)
{
	return gesperrt;
}

int QG_Verhindert(void)
{
	return verhindert;
}

FILE *QG_fopen(const char *pfad, const char *art)
{
	if (gesperrt && strpbrk(art, "wa+"))
	{
		verhindert++;
		return NULL;
	}
	return fopen(pfad, art);
}

int QG_remove(const char *pfad)
{
	if (gesperrt)
	{
		verhindert++;
		return -1;
	}
	return remove(pfad);
}
