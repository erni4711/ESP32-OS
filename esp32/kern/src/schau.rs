//! H6: Schauflächen – ein fertiges Bild hinter einem Ausschnitt des Fensters.
//!
//! Eine PDF-Seite oder ein Foto liegt ohnehin gerechnet im Speicher seines
//! Programms. Beim Schieben kopierte es daraus bei jedem Schritt den
//! Ausschnitt ins Fenster, und die Ausgabe holte ihn dort wieder ab (am
//! Waveshare 33 Bilder/s). Jetzt meldet es dem Kern das Bild selbst an
//! ([`Vorlage`], [`anmelden`]): Solange sich etwas bewegt, holt die Ausgabe
//! die Punkte beim Zusammensetzen der Kacheln direkt von dort. Finger,
//! Schwung und Gummiband führt der Kern in jedem Bild selbst, auf beiden
//! Achsen; das Programm tut derweil nichts, und einen zweiten Puffer gibt es
//! nicht.
//!
//! * Zur Ruhe gekommen, erfährt das Programm die Lage ([`Auftrag::Stand`]) und
//!   zeichnet sie wie immer ins Fenster; danach gilt wieder das Fensterbild.
//! * Reicht das Bild nicht weiter, obwohl der Inhalt weitergeht, bestellt der
//!   Kern das nächste Stück ([`Auftrag::Nachladen`]). Finger und Schwung
//!   laufen weiter, sobald es da ist.
//! * Übers Ende gezogen und losgelassen: [`Auftrag::Weiter`] (die nächste
//!   Seite).
//!
//! Sperren: Die Ausgabe liest das Bild nur unter der Sperre der Fensterwelt,
//! und die hält sie, bis alles geschrieben ist (auch die Aufträge der DMA).
//! Wer das Bild unter ihr abmeldet, darf es also gleich freigeben. Genau das
//! tut eine [`Vorlage`], bevor ihr Speicher verschwindet; endet das Programm,
//! geht sein Fenster unter derselben Sperre weg, bevor sein Speicher es tut.

use crate::bewegung::{Achse, FEDER};
use crate::fenster::{self, Bild, Bilder, Fenster, Grund as Stueck, Vorgeholt, Welt};
use crate::grafik::{Clip, Zeichner};
use crate::mass::{self, Mass};
use crate::prozess::{self, eigene_tid, kern_abschnitt};
use crate::rollflaeche::{self, Geholt, Griff, Grund, Kasten, Rolle, Rundung, Teil, Unten};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// Nie selbst schieben (Tests und Messung: der alte Weg).
pub static AUS: AtomicBool = AtomicBool::new(false);

/// Weiter reicht ein Bild nicht, das die DMA holen soll.
const KANTE_MAX: usize = 16_383;
/// Länger wartet die Ruhelage nicht auf ihr Programm.
const GEDULD_NS: u64 = 3_000_000_000;

// ----------------------------------------------------- was ein Programm sagt

/// Ein fertiges Bild (RGB565 wie der Bildschirm) im Speicher des Programms.
/// Es ändert sich nicht mehr, und solange es lebt, darf die Ausgabe daraus
/// lesen.
pub struct Vorlage {
    px: Vec<u16>,
    b: usize,
    h: usize,
    id: u32,
}

static NUMMER: AtomicU32 = AtomicU32::new(1);

impl Vorlage {
    /// `h` Zeilen zu `b` Punkten. Schnell holt sie die DMA, wenn `b` durch 64
    /// teilbar ist: So viele Punkte liefert der Speicher am Stück.
    pub fn neu(px: Vec<u16>, b: usize, h: usize) -> Vorlage {
        assert!(px.len() >= b * h);
        Vorlage { px, b, h, id: NUMMER.fetch_add(1, Relaxed) }
    }
    pub fn px(&self) -> &[u16] {
        &self.px
    }
    /// Breite und Höhe.
    pub fn masse(&self) -> (usize, usize) {
        (self.b, self.h)
    }

    /// Der Kern schiebt es ab jetzt nicht mehr. Steht der Inhalt woanders als
    /// im Fenster, kommt er dorthin; geliefert wird, wo.
    pub fn abmelden(&self) -> Option<(i32, i32)> {
        abmelden(self.id)
    }
}

impl Drop for Vorlage {
    fn drop(&mut self) {
        abmelden(self.id);
    }
}

/// Was von einem Inhalt zu sehen ist und wo sein Bild liegt, alles in
/// Gerätepunkten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ausschnitt {
    /// Was es ist (Seite, Datei …): Etwas anderes beginnt dort, wo das
    /// Programm sagt, und nicht, wo das Vorige gerade war.
    pub seite: u32,
    /// Sicht, ab der Ecke des Arbeitsbereichs
    pub l: Kasten,
    /// Grösse des ganzen Inhalts, mindestens so gross wie die Sicht
    pub ganz: (i32, i32),
    /// Diesen Teil davon zeigt das Bild (von seiner Ecke an). Rundherum liegt
    /// der Grund des Fensters – oder weiterer Inhalt, wenn es ein Stück ist.
    pub bild: Kasten,
    /// Das Bild ist nur ein Stück: links, oben, rechts, unten geht es weiter
    pub mehr: [bool; 4],
    /// So viele logische Punkte über das obere oder untere Ende hinaus
    /// gezogen, kommt [`Auftrag::Weiter`]; 0 = nie
    pub weiter: i32,
}

/// Was das Programm als Nächstes tun soll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auftrag {
    /// Nichts (mehr).
    Nichts,
    /// Der Inhalt liegt jetzt hier: neu zeichnen.
    Stand((i32, i32)),
    /// Der Inhalt liegt jetzt hier und will in diese Richtung (−1, 0, 1)
    /// weiter, als das Bild reicht: das nächste Stück rechnen und zeichnen.
    Nachladen((i32, i32), (i32, i32)),
    /// Über das Ende (1) oder den Anfang (−1) hinausgezogen.
    Weiter(i32),
}

/// Das Fenster zeigt jetzt `v`, und zwar ab `versatz`. Nach jedem Zeichnen zu
/// rufen, zwischen 12.1 (oder 12.3) und 12.2.
pub fn anmelden(v: &Vorlage, a: Ausschnitt, versatz: (i32, i32)) {
    let (x, y, b, h) = a.bild;
    let passt = v.b <= KANTE_MAX && v.h <= KANTE_MAX && b > 0 && h > 0 && b as usize <= v.b && h as usize <= v.h && x >= 0 && y >= 0;
    if !passt || AUS.load(Relaxed) {
        v.abmelden();
        return;
    }
    let q = Quelle { px: v.px.as_ptr(), b: v.b, h: v.h, id: v.id };
    crate::sys::mit_eigenem(|w, s| {
        w.schau_gemeldet(s, q, a, versatz);
        Some(())
    });
}

/// Nächster Auftrag. Bei jedem Ereignis 6 rufen, bis [`Auftrag::Nichts`]
/// kommt.
pub fn auftrag() -> Auftrag {
    prozess::pruefe_ende();
    let Some(tid) = eigene_tid() else { return Auftrag::Nichts };
    kern_abschnitt(|| fenster::mit_welt(|w| w.schau_schritt(tid)))
}

fn abmelden(id: u32) -> Option<(i32, i32)> {
    kern_abschnitt(|| {
        let (lage, halt) = fenster::mit_welt(|w| w.schau_loesen(id));
        // Erst ins Fenster damit: Solange zeigt die Ausgabe noch das Bild
        // selbst, wartet also auf nichts.
        if let Some((puffer, f)) = halt {
            f.zeichnen(&mut Zeichner::neu(&mut puffer.lock().unwrap_or_else(|e| e.into_inner())), (0, 0), None);
            fenster::mit_welt(|w| w.schau_geloest(id));
        }
        lage
    })
}

/// Wie der Inhalt gerade steht (Tests, Messung).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stand {
    /// Versatz und der grösste, in Gerätepunkten
    pub versatz: (i32, i32),
    pub ende: (i32, i32),
    /// Sicht auf dem Bildschirm in Gerätepunkten
    pub sicht: Clip,
    /// Sein Bild steht statt des Fensterbilds auf dem Schirm
    pub zeigt: bool,
    pub ruht: bool,
}

pub fn stand() -> Option<Stand> {
    kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            let s = w.schau.as_deref()?;
            Some(Stand { versatz: s.f.versatz, ende: (s.x.max, s.y.max), sicht: s.f.auf_schirm(), zeigt: s.zeigt(), ruht: s.ruht() })
        })
    })
}

/// Liesse sich im aktiven Fenster etwas schieben (Tests)?
pub fn zu_schieben() -> bool {
    kern_abschnitt(|| fenster::mit_welt(|w| w.aktiv().and_then(|s| w.slots[s].as_ref()).is_some_and(|f| f.schau.is_some())))
}

// ----------------------------------------------------------------- Zustand

/// Das Bild einer [`Vorlage`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Quelle {
    px: *const u16,
    b: usize,
    h: usize,
    id: u32,
}

// SAFETY: Gelesen wird nur unter der Sperre der Welt und nur, solange die
// Vorlage angemeldet ist; geschrieben nie.
unsafe impl Send for Quelle {}
// SAFETY: wie eben.
unsafe impl Sync for Quelle {}

/// Was ein Programm angemeldet hat.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gemeldet {
    q: Quelle,
    a: Ausschnitt,
    /// Versatz im Fensterbild, und welchen das Programm kennt
    versatz: (i32, i32),
    bekannt: (i32, i32),
    /// Nach einem Abbruch: Hier steht der Inhalt jetzt.
    offen: Option<(i32, i32)>,
    /// seit dem letzten 12.1 neu gemeldet
    frisch: bool,
    /// wie [`Schau::sauber`]
    sauber: bool,
}

/// Alles, um den Ausschnitt zu zeichnen.
struct Flaeche {
    m: Mass,
    q: Quelle,
    a: Ausschnitt,
    versatz: (i32, i32),
    /// Lage des Fensters auf dem Bildschirm (logisch) und der Sicht darin
    /// (Gerätepunkte)
    fenster: (i32, i32),
    ecke: (i32, i32),
    /// was unter dem Bild liegt
    grund: Grund,
}

/// Der Inhalt, der gerade geschoben wird (höchstens einer auf dem Schirm).
pub(crate) struct Schau {
    pub(crate) slot: usize,
    tid: u32,
    f: Flaeche,
    /// Woran er hängt: Grösse und Bild des Fensters, Stil und Hintergrund
    masse: (i32, i32),
    /// Grund des Fensters im Stil „KolibriOS“
    alt: Option<u32>,
    puffer: Bild,
    aussehen: (u32, u8, bool),
    rund: Rundung,
    x: Achse,
    y: Achse,
    /// Das Bild ist angemeldet (sonst rechnet das Programm das nächste).
    da: bool,
    /// Versatz im Fensterbild, und welchen das Programm kennt
    gezeichnet: (i32, i32),
    bekannt: (i32, i32),
    /// Hat sich je bewegt: Zu sehen ist das Bild selbst.
    bewegt: bool,
    /// Gleich verschwindet das Bild; bis es im Fenster steht, bewegt sich
    /// nichts.
    halt: bool,
    stand_offen: bool,
    /// dorthin geht es nicht weiter ([`Auftrag::Nachladen`])
    fehlt: (i32, i32),
    weiter: i32,
    t: u64,
    ruht_seit: u64,
    /// Was die CPU am Bild geschrieben hat, steht im Speicher, wo die DMA
    /// liest (es ändert sich ja nicht mehr).
    pub(crate) sauber: AtomicBool,
}

impl Flaeche {
    /// Die Sicht auf dem Bildschirm in Gerätepunkten.
    fn auf_schirm(&self) -> Clip {
        let (x, y) = (self.m.kante(self.fenster.0) + self.ecke.0, self.m.kante(self.fenster.1) + self.ecke.1);
        Clip { x0: x, y0: y, x1: x + self.a.l.2, y1: y + self.a.l.3 }
    }

    /// Die Sicht im Fenster, Gerätepunkte.
    fn geraet(&self) -> Clip {
        let ((x, y), (_, _, b, h)) = (self.ecke, self.a.l);
        Clip { x0: x, y0: y, x1: x + b, y1: y + h }
    }

    /// Dasselbe logisch.
    fn im_fenster(&self) -> Kasten {
        let c = self.m.clip_logisch(self.geraet());
        (c.x0, c.y0, c.x1 - c.x0, c.y1 - c.y0)
    }

    /// Wo das Bild jetzt in der Sicht liegt (auch darüber hinaus).
    fn bild(&self) -> Clip {
        let (x, y, b, h) = self.a.bild;
        let (x, y) = (x - self.versatz.0, y - self.versatz.1);
        Clip { x0: x, y0: y, x1: x + b, y1: y + h }
    }

    fn zeichnen(&self, z: &mut Zeichner<'_>, (fx, fy): (i32, i32), rund: Option<&Rundung>) {
        let (b, h) = (self.a.l.2, self.a.l.3);
        z.geraet(|g, l| {
            let (wx, wy) = (l.x(fx) + self.ecke.0, l.y(fy) + self.ecke.1);
            let s = g.sichtbar(wx, wy, b, h);
            if s.leer() {
                return;
            }
            g.beruehrt = g.beruehrt.vereinigung(s);
            // in der Sicht
            let (nx, ny) = (g.ox + wx, g.oy + wy);
            let v = s.verschoben(-nx, -ny);
            let bild = self.bild();
            let zu_sehen = bild.schnitt(Clip { x0: 0, y0: 0, x1: b, y1: h });
            let t = zu_sehen.schnitt(v);
            let gw = g.p.w;
            if t != v {
                // Neben dem Bild: der Grund und der Schatten, wie es das
                // Programm zeichnet
                let mut leser = self.grund.leser(self.ecke.0 + v.x0, (v.x1 - v.x0) as usize);
                let schatten = |g: &mut Zeichner<'_>| rand(g, (l.l(8), l.l(2), l.l(1)), (wx + zu_sehen.x0, wy + zu_sehen.y0, zu_sehen.x1 - zu_sehen.x0, zu_sehen.y1 - zu_sehen.y0));
                let (alt, frei) = (g.clip, rund.is_none_or(|r| r.frei(v, b)));
                let reihe = |y: i32| rund.map_or(Some((v.x0, v.x1)), |r| r.teil(y, b, (v.x0, v.x1)));
                let daneben = |y: i32| !(t.y0..t.y1).contains(&y) || (t.x0, t.x1) != (v.x0, v.x1);
                for y in (v.y0..v.y1).filter(|&y| daneben(y)) {
                    let Some((x0, x1)) = reihe(y) else { continue };
                    let ab = (y + ny) as usize * gw;
                    leser.legen(self.ecke.1 + y, (x0 - v.x0) as usize, &mut g.p.px[ab + (x0 + nx) as usize..ab + (x1 + nx) as usize]);
                    if !frei {
                        g.clip = Clip { x0: x0 + nx, x1: x1 + nx, y0: y + ny, y1: y + ny + 1 };
                        schatten(g);
                    }
                }
                if frei {
                    g.clip = s;
                    schatten(g);
                }
                g.clip = alt;
            }
            for y in t.y0..t.y1 {
                let Some((x0, x1)) = rund.map_or(Some((t.x0, t.x1)), |r| r.teil(y, b, (t.x0, t.x1))) else { continue };
                let ab = (y + ny) as usize * gw;
                let von = (y - bild.y0) as usize * self.q.b + (x0 - bild.x0) as usize;
                // SAFETY: `bild` liegt ganz in der Vorlage ([`anmelden`]), und
                // die ist angemeldet (siehe `Quelle`).
                let px = unsafe { core::slice::from_raw_parts(self.q.px.add(von), (x1 - x0) as usize) };
                g.p.px[ab + (x0 + nx) as usize..ab + (x1 + nx) as usize].copy_from_slice(px);
            }
        });
    }
}

/// Was ein Bild neben sich auf den Grund wirft: ein Schatten, im Stil
/// „KolibriOS“ ein Strich. In Gerätepunkten: `n` breit, um `versatz` nach
/// unten, der Strich `d` breit.
pub fn rand(z: &mut Zeichner<'_>, (n, versatz, d): (i32, i32, i32), (x, y, w, h): Kasten) {
    let f = crate::thema::farben();
    if f.schatten > 0 {
        z.schatten(x, y, w, h, 0, n, versatz, f.schatten);
        return;
    }
    for (x, y, w, h) in [(x - d, y - d, w + 2 * d, d), (x - d, y + h, w + 2 * d, d), (x - d, y, d, h), (x + w, y, d, h)] {
        z.schleier(x, y, w, h, f.text, 10);
    }
}

impl Schau {
    fn neu(w: &Welt, slot: usize, g: &Gemeldet, t: u64) -> Option<Schau> {
        let fz = w.slots[slot].as_ref()?;
        // (ein abgelegtes Bild packt das Programm aus, wenn es selbst schiebt)
        let f = fz.fenster.as_ref().filter(|f| !f.abgelegt())?;
        let m = mass::display();
        let (ox, oy) = f.ursprung(&w.skin);
        let (x, y, b, h) = g.a.l;
        let ecke = (m.kante(ox) + x, m.kante(oy) + y);
        let max = ((g.a.ganz.0 - b).max(0), (g.a.ganz.1 - h).max(0));
        let passt = b > 0 && h > 0 && ecke.0 >= 0 && ecke.1 >= 0 && ecke.0 + b <= m.kante(f.w) && ecke.1 + h <= m.kante(f.h);
        if !passt || max == (0, 0) && g.a.weiter == 0 {
            return None;
        }
        let rund = Rundung::neu(m, (ecke.0, ecke.1, b, h), (f.w, f.h), f.umriss(w.w), 1)?;
        let alt = matches!(f.stil, 3 | 4).then_some(f.arbeit & 0xFF_FFFF);
        let versatz = (g.versatz.0.clamp(0, max.0), g.versatz.1.clamp(0, max.1));
        let achse = |d: i32, max: i32, sicht: i32, fest: bool| {
            let mut a = Achse::neu(d, max, 1, sicht, m.faktor());
            a.fest = fest;
            a
        };
        Some(Schau {
            slot,
            tid: fz.tid,
            f: Flaeche { m, q: g.q, a: g.a, versatz, fenster: (f.x, f.y), ecke, grund: rollflaeche::fenstergrund(m, (f.x, f.y), alt, Clip { x0: ecke.0, y0: ecke.1, x1: ecke.0 + b, y1: ecke.1 + h }) },
            masse: (f.w, f.h),
            alt,
            puffer: f.buf.clone(),
            aussehen: rollflaeche::aussehen(),
            rund,
            x: achse(versatz.0, max.0, b, max.0 == 0),
            y: achse(versatz.1, max.1, h, max.1 == 0 && g.a.weiter == 0),
            da: true,
            gezeichnet: versatz,
            bekannt: g.bekannt,
            bewegt: false,
            halt: false,
            stand_offen: false,
            fehlt: (0, 0),
            weiter: 0,
            t,
            ruht_seit: 0,
            sauber: AtomicBool::new(g.sauber),
        })
    }

    fn passt(&self, w: &Welt) -> bool {
        self.aussehen == rollflaeche::aussehen() && self.fenster(w).is_some_and(|f| !f.minimiert && (f.x, f.y) == self.f.fenster)
    }

    /// Das Fenster, solange es noch dasselbe Bild hat (verschoben oder nicht).
    fn fenster<'a>(&self, w: &'a Welt) -> Option<&'a Fenster> {
        let fz = w.slots.get(self.slot)?.as_ref().filter(|f| f.tid == self.tid)?;
        fz.fenster.as_ref().filter(|f| (f.w, f.h) == self.masse && std::sync::Arc::ptr_eq(&f.buf, &self.puffer))
    }

    /// Steht das Bild selbst statt des Fensterbilds auf dem Schirm?
    fn zeigt(&self) -> bool {
        self.bewegt && self.da
    }

    fn ruht(&self) -> bool {
        self.x.ruht() && self.y.ruht()
    }

    /// Bewegt sich etwas von selbst, das ein Finger anhalten kann?
    fn laeuft(&self) -> bool {
        self.x.laeuft() || self.y.laeuft()
    }

    pub(crate) fn gegriffen(&self) -> bool {
        self.x.gegriffen()
    }

    fn greifen(&mut self, weg: (f32, f32)) {
        self.x.greifen(weg.0);
        self.y.greifen(weg.1);
        self.weiter = 0;
    }

    /// Geht es jetzt zur nächsten Seite? (Erst muss er am Ende stehen: Solange
    /// das Programm sie rechnet, bleibt er dort.)
    fn weiter_bereit(&self) -> bool {
        self.weiter != 0 && self.y.drin()
    }

    /// Soll das Programm jetzt das nächste Stück rechnen? (Über den Rand
    /// gezogen, kann es den Inhalt nicht zeichnen: erst zurück.)
    fn nachladen_bereit(&self) -> bool {
        self.fehlt != (0, 0) && self.x.drin() && self.y.drin()
    }

    /// Bis hierhin lässt sich der Versatz jetzt schieben, je Achse.
    fn grenzen(&self) -> [(f32, f32); 2] {
        if !self.da || self.halt {
            return [(self.x.ist, self.x.ist), (self.y.ist, self.y.ist)];
        }
        let ((x, y, b, h), mehr) = (self.f.a.bild, self.f.a.mehr);
        let eine = |ab: i32, n: i32, sicht: i32, (vor, nach): (bool, bool)| (if vor { ab as f32 } else { f32::MIN }, if nach { (ab + n - sicht) as f32 } else { f32::MAX });
        [eine(x, b, self.f.a.l.2, (mehr[0], mehr[2])), eine(y, h, self.f.a.l.3, (mehr[1], mehr[3]))]
    }

    /// Eine Zeit `dt` (ms) weiter.
    fn vor(&mut self, dt: f32) {
        let [gx, gy] = self.grenzen();
        let fehlt = (self.x.weiter(dt, gx), self.y.weiter(dt, gy));
        if fehlt != (0, 0) && dt > 0.0 {
            crate::bewegung::GEBREMST.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }
        self.f.versatz = (self.x.d, self.y.d);
        if self.da && !self.halt {
            self.fehlt = fehlt;
        }
    }

    /// Dorthin, wo das Programm es zeichnen kann: nicht über den Rand hinaus.
    fn einrasten(&mut self) {
        for a in [&mut self.x, &mut self.y] {
            a.setzen(a.d.clamp(0, a.max));
        }
        self.f.versatz = (self.x.d, self.y.d);
    }

    // --------------------------------------------------------- Ausgabe

    pub(crate) fn auf_schirm(&self) -> Clip {
        self.f.auf_schirm()
    }

    /// Liegt das Rechteck `r` des Bildschirms (logisch) ganz in der Sicht?
    pub(crate) fn deckt(&self, r: Clip) -> bool {
        let (g, s) = (self.f.m.clip(r), self.auf_schirm());
        self.zeigt() && !r.leer() && s.schnitt(g) == g && self.rund.frei(g.verschoben(-s.x0, -s.y0), self.f.a.l.2)
    }

    /// Alles, was sich beim Schieben ändert, auf dem Bildschirm (logisch).
    fn bereich(&self) -> Clip {
        self.f.m.clip_logisch(self.auf_schirm())
    }

    /// Was davon im Rechteck `r` des Bildschirms (logisch) fertig bereit
    /// liegt; None, wenn es kaum in der Sicht liegt oder das Bild dort endet.
    pub(crate) fn teil(&self, r: Clip) -> Option<Teil> {
        if !self.zeigt() {
            return None;
        }
        let (g, s) = (self.f.m.clip(r), self.auf_schirm());
        let t = s.schnitt(g);
        let v = t.verschoben(-s.x0, -s.y0);
        let bild = self.f.bild();
        if t.leer() || 2 * t.flaeche() < g.flaeche() || bild.schnitt(v) != v || !self.rund.frei(v, self.f.a.l.2) {
            return None;
        }
        let q = self.f.q;
        let stueck = Stueck {
            px: q.px,
            b: q.b,
            h: q.h,
            x: (v.x0 - bild.x0) as usize,
            y: (v.y0 - bild.y0) as usize,
            nach: ((t.x0 - g.x0) as usize, (t.y0 - g.y0) as usize),
            masse: ((t.x1 - t.x0) as usize, (t.y1 - t.y0) as usize),
            mager: None,
        };
        Some(Teil { unten: Some((stueck, Unten::Inhalt)), oben: None, leer: false })
    }

    /// Wie viele Punkte nach einer geraden Stelle im Speicher das Bild beim
    /// Punkt (x, y) des Bildschirms steht.
    pub(crate) fn krumm(&self, x: i32, y: i32) -> i32 {
        let (s, bild) = (self.auf_schirm(), self.f.bild());
        let (x, y) = (x - s.x0 - bild.x0, (y - s.y0 - bild.y0).max(0));
        ((self.f.q.px as usize / 2 + y as usize * self.f.q.b) as i32).wrapping_add(x) & 63
    }

    /// Alles, was es für das Rechteck `r` braucht, wenn der Inhalt dort allein
    /// ist; None: Das Bild deckt es nicht ganz.
    pub(crate) fn bilder(&self, r: Clip) -> Option<Bilder> {
        let t = self.deckt(r).then(|| self.teil(r))??;
        let (grund, unten) = t.unten?;
        Some(Bilder { grund: Some(grund), schleier: None, rolle: Some((unten, false)), allein: true, karte: None, deckel: None })
    }

    /// Ein solches Rechteck `r` zeichnen; `da`: was davon schon in `z` steht.
    pub(crate) fn allein_zeichnen(&self, z: &mut Zeichner<'_>, r: Clip, da: Vorgeholt<'_>) {
        if !da.grund {
            z.clip = z.clip.schnitt(r.verschoben(z.ox, z.oy));
            self.zeichnen(z, self.f.fenster, Geholt::default());
        }
    }

    /// Den Inhalt an seiner Lage zeichnen; das Fenster liegt in `z` bei
    /// `fenster`. `da`: was davon schon dort steht.
    pub(crate) fn zeichnen(&self, z: &mut Zeichner<'_>, fenster: (i32, i32), da: Geholt<'_>) {
        if da.unten != Unten::Inhalt {
            self.f.zeichnen(z, fenster, Some(&self.rund));
        }
    }

    /// Sicht auf dem Bildschirm (logisch).
    pub(crate) fn sicht_logisch(&self) -> Clip {
        self.bereich()
    }
}

/// Was gerade statt eines Teils eines Fensterbilds zu sehen ist: eine
/// Rollfläche oder eine Schaufläche.
#[derive(Clone, Copy)]
pub(crate) enum Laeufer<'a> {
    Rolle(&'a Rolle),
    Schau(&'a Schau),
}

impl Laeufer<'_> {
    pub fn slot(&self) -> usize {
        match self {
            Laeufer::Rolle(r) => r.slot,
            Laeufer::Schau(s) => s.slot,
        }
    }
    /// Seine Sicht auf dem Bildschirm in Gerätepunkten …
    pub fn auf_schirm(&self) -> Clip {
        match self {
            Laeufer::Rolle(r) => r.auf_schirm(),
            Laeufer::Schau(s) => s.auf_schirm(),
        }
    }
    /// … und logisch.
    pub fn sicht_logisch(&self) -> Clip {
        match self {
            Laeufer::Rolle(r) => r.sicht_logisch(),
            Laeufer::Schau(s) => s.sicht_logisch(),
        }
    }
    pub fn deckt(&self, r: Clip) -> bool {
        match self {
            Laeufer::Rolle(q) => q.deckt(r),
            Laeufer::Schau(q) => q.deckt(r),
        }
    }
    pub fn teil(&self, r: Clip) -> Option<Teil> {
        match self {
            Laeufer::Rolle(q) => q.teil(r),
            Laeufer::Schau(q) => q.teil(r),
        }
    }
    pub fn bilder(&self, r: Clip) -> Option<Bilder> {
        match self {
            Laeufer::Rolle(q) => q.bilder(r),
            Laeufer::Schau(q) => q.bilder(r),
        }
    }
    pub fn krumm(&self, x: i32, y: i32) -> i32 {
        match self {
            Laeufer::Rolle(r) => x - r.auf_schirm().x0,
            Laeufer::Schau(s) => s.krumm(x, y),
        }
    }
    pub fn allein_zeichnen(&self, z: &mut Zeichner<'_>, r: Clip, da: Vorgeholt<'_>) {
        match self {
            Laeufer::Rolle(q) => q.allein_zeichnen(z, r, da),
            Laeufer::Schau(q) => q.allein_zeichnen(z, r, da),
        }
    }
    pub fn zeichnen(&self, z: &mut Zeichner<'_>, fenster: (i32, i32), da: Geholt<'_>) {
        match self {
            Laeufer::Rolle(r) => r.zeichnen(z, fenster, da),
            Laeufer::Schau(s) => s.zeichnen(z, fenster, da),
        }
    }
}

// ------------------------------------------------------- in der Fensterwelt

impl Welt {
    /// Das Programm in Slot `s` hat den Ausschnitt gezeichnet.
    fn schau_gemeldet(&mut self, s: usize, q: Quelle, a: Ausschnitt, versatz: (i32, i32)) {
        let Some(fz) = self.slots[s].as_mut() else { return };
        let sauber = fz.schau.is_some_and(|g| g.sauber && g.q.id == q.id);
        fz.schau = Some(Gemeldet { q, a, versatz, bekannt: versatz, offen: None, frisch: true, sauber });
        let Some(r) = self.schau.as_mut().filter(|r| r.slot == s) else { return };
        let gleich = Ausschnitt { bild: a.bild, mehr: a.mehr, ..r.f.a } == a;
        if !gleich || versatz != r.bekannt {
            // etwas anderes, oder das Programm hat es selbst versetzt
            self.schau_weg();
            return;
        }
        if r.f.q.id != q.id {
            *r.sauber.get_mut() = false;
        }
        (r.f.q, r.f.a) = (q, a);
        (r.da, r.halt, r.gezeichnet, r.fehlt) = (true, false, versatz, (0, 0));
    }

    /// 12.1: Was bis 12.2 nicht wiederkommt, gibt es nicht mehr.
    pub(crate) fn schau_zeichnen_beginnt(&mut self, s: usize) {
        if let Some(g) = self.slots[s].as_mut().and_then(|f| f.schau.as_mut()) {
            g.frisch = false;
        }
    }

    /// 12.2: Zeigt das Fensterbild jetzt dasselbe, braucht es das andere
    /// nicht mehr.
    pub(crate) fn schau_zeichnen_fertig(&mut self, s: usize, ganz: bool) {
        let Some(fz) = self.slots[s].as_mut() else { return };
        fz.schau = fz.schau.filter(|g| g.frisch || !ganz);
        let da = fz.schau.is_some();
        let Some(r) = self.schau.as_ref().filter(|r| r.slot == s) else { return };
        if !da || r.ruht() && !r.stand_offen && r.gezeichnet == r.f.versatz {
            self.schau_weg();
        } else {
            self.schau_wecken();
        }
    }

    fn schau_nehmen(&mut self) -> Option<Box<Schau>> {
        let r = self.schau.take()?;
        if let Some(g) = self.slots[r.slot].as_mut().and_then(|f| f.schau.as_mut()).filter(|g| g.q.id == r.f.q.id) {
            g.sauber |= r.sauber.load(Relaxed);
        }
        Some(r)
    }

    /// Zu sehen ist wieder das Fensterbild.
    fn schau_weg(&mut self) {
        if let Some(r) = self.schau_nehmen()
            && r.zeigt()
        {
            self.markiere(r.bereich());
        }
    }

    /// Wie [`Welt::rolle_abbrechen`]: Der Inhalt kommt ins Fensterbild, wie er
    /// gerade steht, und das Programm erfährt die Lage.
    pub(crate) fn schau_abbrechen(&mut self, s: usize) {
        if self.schau.as_ref().is_none_or(|r| r.slot != s) {
            return;
        }
        let Some(mut r) = self.schau_nehmen() else { return };
        if !r.zeigt() {
            return;
        }
        r.einrasten();
        if r.fenster(self).is_some() {
            let p = match r.puffer.try_lock() {
                Ok(p) => Some(p),
                Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => None,
            };
            if let Some(mut p) = p {
                r.f.zeichnen(&mut Zeichner::neu(&mut p), (0, 0), None);
            }
        }
        self.stuecke_weg(r.slot, r.f.im_fenster());
        self.markiere(r.bereich());
        if let Some(fz) = self.slots.get_mut(r.slot).and_then(Option::as_mut).filter(|f| f.tid == r.tid) {
            if let Some(g) = &mut fz.schau {
                (g.versatz, g.offen) = (r.f.versatz, Some(r.f.versatz));
            }
            fz.maus_ev = true;
        }
        fenster::wecken();
    }

    /// Die Vorlage `id` gilt gleich nicht mehr. Liefert die Lage, wenn das
    /// Programm sie noch nicht kennt, und was noch ins Fensterbild muss (dann
    /// folgt [`Welt::schau_geloest`]).
    fn schau_loesen(&mut self, id: u32) -> (Option<(i32, i32)>, Option<(Bild, Flaeche)>) {
        let mut lage = None;
        for fz in self.slots.iter_mut().flatten() {
            if let Some(g) = fz.schau.take_if(|g| g.q.id == id) {
                lage = g.offen;
            }
        }
        let Some(r) = self.schau.as_mut().filter(|r| r.f.q.id == id && r.da) else { return (lage, None) };
        if !r.bewegt {
            r.da = false;
            return (lage, None);
        }
        r.einrasten();
        lage = Some(r.f.versatz);
        (r.gezeichnet, r.bekannt, r.stand_offen, r.halt) = (r.f.versatz, r.f.versatz, false, true);
        let f = Flaeche { grund: rollflaeche::fenstergrund(r.f.m, r.f.fenster, r.alt, r.f.geraet()), ..r.f };
        let c = (r.puffer.clone(), f);
        let (slot, l, bereich) = (r.slot, r.f.im_fenster(), r.bereich());
        self.stuecke_weg(slot, l);
        self.markiere(bereich);
        (lage, Some(c))
    }

    fn schau_geloest(&mut self, id: u32) {
        if let Some(r) = self.schau.as_mut().filter(|r| r.f.q.id == id && r.halt) {
            (r.da, r.halt) = (false, false);
            let c = r.bereich();
            self.markiere(c);
        }
        // (beim Einsetzen war das Bild gesperrt)
        if let Some(s) = eigene_tid().and_then(|t| self.slot_von(t)) {
            self.rahmen_nachholen(s);
        }
    }

    /// Programm wecken, wenn es etwas zu tun gibt.
    fn schau_wecken(&mut self) {
        let Some(r) = &self.schau else { return };
        let etwas = r.da && !r.halt && (r.nachladen_bereit() || r.weiter_bereit() || r.stand_offen && r.ruht());
        if let Some(fz) = self.slots.get_mut(r.slot).and_then(Option::as_mut).filter(|_| etwas) {
            fz.maus_ev = true;
            fenster::wecken();
        }
    }

    /// Kennt das Programm in Slot `s` die Lage noch nicht?
    pub(crate) fn schau_stand_offen(&self, s: usize) -> bool {
        self.schau.as_ref().is_some_and(|r| r.slot == s && r.stand_offen && r.ruht()) || self.slots[s].as_ref().and_then(|f| f.schau.as_ref()).is_some_and(|g| g.offen.is_some())
    }

    fn schau_schritt(&mut self, tid: u32) -> Auftrag {
        let Some(s) = self.slot_von(tid) else { return Auftrag::Nichts };
        let Some(g) = self.slots[s].as_mut().and_then(|f| f.schau.as_mut()) else { return Auftrag::Nichts };
        if let Some(o) = g.offen.take() {
            g.bekannt = o;
            return Auftrag::Stand(o);
        }
        let Some(r) = self.schau.as_mut().filter(|r| r.slot == s && r.da && !r.halt) else { return Auftrag::Nichts };
        if r.weiter_bereit() {
            return Auftrag::Weiter(core::mem::take(&mut r.weiter));
        }
        if r.nachladen_bereit() {
            // (bis das Programm so weit ist, bleibt der Inhalt hier stehen)
            let vorher = r.f.versatz;
            r.einrasten();
            let jetzt = r.f.versatz;
            (g.bekannt, r.bekannt, r.halt) = (jetzt, jetzt, true);
            let (fehlt, bereich) = (core::mem::take(&mut r.fehlt), r.bereich());
            if jetzt != vorher {
                // (er lag noch etwas über dem Rand)
                self.markiere(bereich);
            }
            return Auftrag::Nachladen(jetzt, fehlt);
        }
        if r.stand_offen && r.ruht() {
            let jetzt = r.f.versatz;
            r.stand_offen = false;
            (g.bekannt, r.bekannt) = (jetzt, jetzt);
            return Auftrag::Stand(jetzt);
        }
        Auftrag::Nichts
    }

    // --------------------------------------------------------- Finger

    /// Ein Finger setzt über dem Fenster in Slot `hier` auf: Bewegt sich dort
    /// etwas, hält er es an.
    pub(crate) fn schau_anhalten(&mut self, hier: Option<usize>, (x, y): (i32, i32), t: u64) -> bool {
        let Some(r) = self.schau.as_deref().filter(|r| r.laeuft()) else { return false };
        let greifen = hier == Some(r.slot) && r.bereich().hat(x, y) && r.passt(self);
        if let Some(r) = self.schau.as_mut() {
            if greifen {
                r.greifen((0.0, 0.0));
                return true;
            }
            r.x.anhalten();
            r.y.anhalten();
            r.f.versatz = (r.x.d, r.y.d);
            let c = r.bereich();
            self.markiere(c);
            self.schau_weiter(t);
        }
        false
    }

    /// Was das Fenster in Slot `s` zeigt, lässt sich ab jetzt schieben.
    pub(crate) fn schau_fassen(&mut self, s: usize, t: u64) -> Griff {
        if let Some(r) = self.schau.as_deref() {
            if r.slot == s && r.passt(self) {
                return Griff::Da;
            }
            self.schau_abbrechen(r.slot);
        }
        let Some(g) = self.slots[s].as_ref().and_then(|f| f.schau) else { return Griff::Nichts };
        self.schau = Schau::neu(self, s, &g, t).map(Box::new);
        if self.schau.is_some() { Griff::Da } else { Griff::Nichts }
    }

    /// Der Finger hat seit dem Aufsetzen `weg` logische Punkte gewischt.
    pub(crate) fn schau_ziehen(&mut self, weg: (i32, i32), neu: bool, weich: bool, t: u64) -> Zug {
        let Some(r) = self.schau.as_mut() else { return Zug::Nichts };
        (r.x.weich, r.y.weich) = (weich, weich);
        let k = r.f.m.faktor();
        let weg = (weg.0 as f32 * k, weg.1 as f32 * k);
        if !r.gegriffen() {
            // mitten im Wischen (der Inhalt ist ein anderer): ab hier
            r.greifen(if neu { (0.0, 0.0) } else { weg });
        }
        r.x.ziehen(weg.0);
        r.y.ziehen(weg.1);
        let zug = if r.x.fest { Zug::Hoch } else { Zug::Beide };
        self.schau_weiter(t);
        zug
    }

    pub(crate) fn schau_los(&mut self, v: (f32, f32), t: u64) {
        let Some(r) = self.schau.as_mut() else { return };
        // Über das Ende hinaus: weiter zur nächsten Seite, sobald er dort ist
        // (ohne Gummiband bewegt sich dabei nichts)
        let (ueber, ab) = (r.y.ueber(), r.f.a.weiter as f32 * r.f.m.faktor());
        let am_ende = if ueber > 0.0 { r.y.d >= r.y.max } else { r.y.d <= 0 };
        if r.f.a.weiter > 0 && ueber.abs() >= ab && am_ende {
            r.weiter = ueber.signum() as i32;
        }
        if !r.bewegt && r.weiter == 0 {
            return self.schau_weg();
        }
        let k = r.f.m.faktor();
        r.x.los(v.0 * k);
        r.y.los(if r.weiter == 0 { v.1 * k } else { 0.0 });
        if r.weiter != 0 {
            r.y.feder = 3.0 * FEDER;
        }
        r.t = t;
        self.schau_weiter(t);
    }

    /// Vor jedem Bild, siehe [`Welt::rolle_takt`].
    pub(crate) fn schau_takt(&mut self, t: u64, wischt: bool) {
        let Some(r) = self.schau.as_deref() else { return };
        let s = r.slot;
        if !wischt && r.x.liegt() {
            return self.schau_los((0.0, 0.0), t);
        }
        let zu_lange = r.zeigt() && r.ruht() && r.ruht_seit != 0 && crate::zeit::nanos().saturating_sub(r.ruht_seit) > GEDULD_NS;
        if !r.passt(self) || zu_lange {
            return self.schau_abbrechen(s);
        }
        self.schau_weiter(t);
    }

    fn schau_weiter(&mut self, t: u64) {
        let Some(r) = self.schau.as_mut() else { return };
        let dt = t.saturating_sub(core::mem::replace(&mut r.t, t)).min(50) as f32;
        let vorher = r.f.versatz;
        r.vor(dt);
        let anders = r.f.versatz != vorher;
        r.bewegt |= anders;
        if !r.ruht() {
            r.ruht_seit = 0;
        } else if r.ruht_seit == 0 {
            r.ruht_seit = crate::zeit::nanos();
            r.stand_offen = r.bewegt && r.f.versatz != r.gezeichnet;
        }
        // Zurück, wo das Fensterbild ihn ohnehin zeigt?
        if r.ruht() && r.da && !r.halt && !r.stand_offen && r.weiter == 0 && r.f.versatz == r.gezeichnet {
            return self.schau_weg();
        }
        if anders && r.zeigt() {
            let c = r.bereich();
            self.markiere(c);
        }
        self.schau_wecken();
    }

    // -------------------------------------------------------- Ausgabe

    /// Was gerade statt eines Teils eines Fensterbilds zu sehen ist.
    pub(crate) fn laeufer(&self) -> Option<Laeufer<'_>> {
        let schau = || self.schau.as_deref().filter(|r| r.zeigt() && r.passt(self)).map(Laeufer::Schau);
        self.rolle_zeigt().map(Laeufer::Rolle).or_else(schau)
    }

    /// Slot, über dem eine Schaufläche liegt.
    pub(crate) fn schau_slot(&self) -> Option<usize> {
        self.schau.as_deref().filter(|r| r.zeigt()).map(|r| r.slot)
    }

    /// Das Bild der Schaufläche und ob es schon im Speicher steht.
    pub(crate) fn schau_bild(&self) -> Option<(*const u16, &AtomicBool)> {
        self.schau.as_deref().filter(|r| r.zeigt()).map(|r| (r.f.q.px, &r.sauber))
    }
}

/// Was der Kern von einem Wisch selbst übernimmt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zug {
    Nichts,
    /// Nur auf und ab; quer erfährt es das Programm.
    Hoch,
    Beide,
}
