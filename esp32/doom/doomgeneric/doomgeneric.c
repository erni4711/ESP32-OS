#include <stdio.h>
#include <stdlib.h>

#include "m_argv.h"

#include "doomgeneric.h"

// ESP32-OS: Doom draws straight into it (see I_InitGraphics). The board puts it
// into fast memory before the start (DG_BildPlatz).
pixel_t* DG_ScreenBuffer = NULL;

void DG_BildPlatz(pixel_t *platz)
{
	DG_ScreenBuffer = platz;
}

void M_FindResponseFile(void);
void DG_TabellenKopieren(void);
void D_DoomMain (void);


void doomgeneric_Create(int argc, char **argv)
{
	// save arguments
    myargc = argc;
    myargv = argv;

	M_FindResponseFile();

	if (DG_ScreenBuffer == NULL)
		DG_ScreenBuffer = calloc(DOOMGENERIC_RESX * DOOMGENERIC_RESY, sizeof(pixel_t));

	DG_TabellenKopieren();

	DG_Init();

	D_DoomMain ();
}

