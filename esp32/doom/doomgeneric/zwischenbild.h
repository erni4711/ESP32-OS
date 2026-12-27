//
// Zwischenbilder: Doom rechnet 35 Tics je Sekunde, das Display wechselt 60-
// bis 66-mal. Ein Bild je Tic stuende mal einen, mal zwei Bildwechsel lang -
// Bewegungen ruckeln. Darum merkt sich jeder Tic, wo alles vorher war, und
// gezeichnet wird dazwischen. Nur das Zeichnen weiss davon: Spielablauf,
// Zufall und Vorfuehrungen bleiben gleich.
// Copyright(C) 2026 - GPL-2.0-or-later wie der uebrige Doom-Code hier.
//
#ifndef ZWISCHENBILD_H
#define ZWISCHENBILD_H

#include "m_fixed.h"
#include "tables.h"
#include "p_mobj.h"
#include "d_player.h"

// Neue Karte: Gemerktes gilt nicht mehr (P_SetupLevel).
void ZB_Vergessen(void);
// P_Ticker: Der Tic faellt aus (Pause, Menue) bzw. beginnt.
void ZB_Steht(void);
void ZB_Merken(void);

// Beim Zeichnen: Lage zwischen vorigem und letztem Tic.
void ZB_Blick(player_t *player, fixed_t *x, fixed_t *y, fixed_t *z, angle_t *winkel);
void ZB_Ding(mobj_t *ding, fixed_t *x, fixed_t *y, fixed_t *z, angle_t *winkel);
void ZB_Waffe(pspdef_t *psp, fixed_t *sx, fixed_t *sy);
// Boeden und Decken fuer die Dauer des Zeichnens verschieben.
void ZB_SektorenEin(void);
void ZB_SektorenAus(void);

// Von Rust: Anteil des laufenden Tics (0..FRACUNIT; FRACUNIT = Stand des
// letzten Tics) und ein Bild ohne neuen Tic (0: Es gibt nichts Neues).
void DG_Anteil(int anteil);
int DG_Zwischenbild(void);

// Pruefhilfe: Karte, Tic der Karte und eine Summe ueber alles, was den Ablauf
// bestimmt; `blick` = Kamera des letzten Bildes (x, y, z, Winkel) und die Lage
// des Spielers (x, y).
unsigned int DG_Zustand(int *karte, int *tic, int blick[6]);

#endif
