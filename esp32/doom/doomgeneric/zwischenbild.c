//
// Zwischenbilder, siehe zwischenbild.h.
// Copyright(C) 2026 - GPL-2.0-or-later wie der uebrige Doom-Code hier.
//

#include <stdlib.h>

#include "doomdef.h"
#include "doomstat.h"
#include "p_local.h"
#include "r_state.h"
#include "zwischenbild.h"

// Groessere Spruenge je Tic sind keine Bewegung (Teleporter): nicht dazwischen
// zeichnen. Das Schnellste im Spiel sind Geschosse mit 40 Einheiten.
#define SPRUNG (48 * FRACUNIT)
#define SPRUNG_BODEN (32 * FRACUNIT)

void D_Display(void);
boolean D_WipeLaeuft(void);

static fixed_t anteil = FRACUNIT;
// Nummer des Tics, fuer den das Gemerkte gilt (Dinge tragen dieselbe).
static int nummer;
static boolean gueltig;

static fixed_t alt_viewz;
static pspdef_t alt_psp[NUMPSPRITES];

typedef struct
{
    fixed_t boden, decke;
} hoehen_t;

static hoehen_t *alt_hoehen, *neu_hoehen;
static int platz;

void ZB_Vergessen(void)
{
    gueltig = false;
}

void ZB_Steht(void)
{
    gueltig = false;
}

void ZB_Merken(void)
{
    thinker_t *th;
    player_t *p = &players[displayplayer];
    int i;

    if (numsectors > platz)
    {
        free(alt_hoehen);
        free(neu_hoehen);
        alt_hoehen = malloc(numsectors * sizeof(hoehen_t));
        neu_hoehen = malloc(numsectors * sizeof(hoehen_t));
        platz = alt_hoehen != NULL && neu_hoehen != NULL ? numsectors : 0;
    }
    if (numsectors > platz || p->mo == NULL)
    {
        gueltig = false;
        return;
    }
    ++nummer;
    for (th = thinkercap.next; th != &thinkercap; th = th->next)
    {
        if (th->function.acp1 == (actionf_p1) P_MobjThinker)
        {
            mobj_t *m = (mobj_t *) th;
            m->alt_x = m->x;
            m->alt_y = m->y;
            m->alt_z = m->z;
            m->alt_winkel = m->angle;
            m->alt_nummer = nummer;
        }
    }
    for (i = 0; i < numsectors; i++)
    {
        alt_hoehen[i].boden = sectors[i].floorheight;
        alt_hoehen[i].decke = sectors[i].ceilingheight;
    }
    alt_viewz = p->viewz;
    for (i = 0; i < NUMPSPRITES; i++)
    {
        alt_psp[i] = p->psprites[i];
    }
    gueltig = true;
}

static boolean an(void)
{
    return gueltig && anteil < FRACUNIT;
}

static fixed_t dazwischen(fixed_t alt, fixed_t neu, fixed_t sprung)
{
    fixed_t d = neu - alt;
    return d > sprung || d < -sprung ? neu : alt + FixedMul(d, anteil);
}

// Ist `ding` im letzten Tic ein Stueck gewandert? Nicht, wenn es eben erst
// entstanden oder durch einen Teleporter gegangen ist.
static boolean gewandert(mobj_t *ding)
{
    return an() && ding->alt_nummer == nummer
        && abs(ding->x - ding->alt_x) <= SPRUNG && abs(ding->y - ding->alt_y) <= SPRUNG;
}

void ZB_Ding(mobj_t *ding, fixed_t *x, fixed_t *y, fixed_t *z, angle_t *winkel)
{
    *x = ding->x;
    *y = ding->y;
    *z = ding->z;
    *winkel = ding->angle;
    if (!gewandert(ding))
    {
        return;
    }
    *x = dazwischen(ding->alt_x, ding->x, SPRUNG);
    *y = dazwischen(ding->alt_y, ding->y, SPRUNG);
    *z = dazwischen(ding->alt_z, ding->z, SPRUNG);
    // (kuerzester Weg herum)
    *winkel = ding->alt_winkel + (angle_t) FixedMul((int) (ding->angle - ding->alt_winkel), anteil);
}

void ZB_Blick(player_t *player, fixed_t *x, fixed_t *y, fixed_t *z, angle_t *winkel)
{
    ZB_Ding(player->mo, x, y, z, winkel);
    *z = gewandert(player->mo) ? dazwischen(alt_viewz, player->viewz, SPRUNG) : player->viewz;
}

void ZB_Waffe(pspdef_t *psp, fixed_t *sx, fixed_t *sy)
{
    int i = psp - players[displayplayer].psprites;

    *sx = psp->sx;
    *sy = psp->sy;
    if (an() && i >= 0 && i < NUMPSPRITES && alt_psp[i].state != NULL)
    {
        *sx = dazwischen(alt_psp[i].sx, psp->sx, SPRUNG);
        *sy = dazwischen(alt_psp[i].sy, psp->sy, SPRUNG);
    }
}

static boolean verschoben;

void ZB_SektorenEin(void)
{
    int i;

    verschoben = an();
    for (i = 0; verschoben && i < numsectors; i++)
    {
        sector_t *s = &sectors[i];
        neu_hoehen[i].boden = s->floorheight;
        neu_hoehen[i].decke = s->ceilingheight;
        s->floorheight = dazwischen(alt_hoehen[i].boden, s->floorheight, SPRUNG_BODEN);
        s->ceilingheight = dazwischen(alt_hoehen[i].decke, s->ceilingheight, SPRUNG_BODEN);
    }
}

void ZB_SektorenAus(void)
{
    int i;

    for (i = 0; verschoben && i < numsectors; i++)
    {
        sectors[i].floorheight = neu_hoehen[i].boden;
        sectors[i].ceilingheight = neu_hoehen[i].decke;
    }
    verschoben = false;
}

void DG_Anteil(int a)
{
    anteil = a < 0 ? 0 : a > FRACUNIT ? FRACUNIT : a;
}

int DG_Zwischenbild(void)
{
    if (!gueltig || gamestate != GS_LEVEL || automapactive || D_WipeLaeuft())
    {
        return 0;
    }
    D_Display();
    return 1;
}

unsigned int DG_Zustand(int *karte, int *tic, int blick[6])
{
    extern int prndindex;
    unsigned int s = 2166136261u;
    thinker_t *th;
    int i;

    *karte = gamestate == GS_LEVEL ? gameepisode * 10 + gamemap : 0;
    *tic = leveltime;
    if (*karte == 0 || players[displayplayer].mo == NULL)
    {
        return 0;
    }
#define DAZU(w) (s = (s ^ (unsigned int) (w)) * 16777619u)
    for (th = thinkercap.next; th != &thinkercap; th = th->next)
    {
        if (th->function.acp1 == (actionf_p1) P_MobjThinker)
        {
            mobj_t *m = (mobj_t *) th;
            DAZU(m->x);
            DAZU(m->y);
            DAZU(m->z);
            DAZU(m->angle);
            DAZU(m->health);
        }
    }
    for (i = 0; i < numsectors; i++)
    {
        DAZU(sectors[i].floorheight);
        DAZU(sectors[i].ceilingheight);
    }
    DAZU(prndindex);
#undef DAZU
    blick[0] = viewx;
    blick[1] = viewy;
    blick[2] = viewz;
    blick[3] = (int) viewangle;
    blick[4] = players[displayplayer].mo->x;
    blick[5] = players[displayplayer].mo->y;
    return s;
}
