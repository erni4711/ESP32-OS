//! Zeichenprimitive der KolibriOS-Systemfunktionen auf RGB565-Puffern:
//! Pixel (1), Rechteck (13), Linie (38), Bild (7), Palettenbild (65),
//! 32-Bit-Blit (73). Farben im KolibriOS-Format 0x00RRGGBB.

use crate::glas::Acht;
use crate::mass::{Lage, Mass};

/// 0x00RRGGBB → RGB565.
#[inline]
pub fn zu565(c: u32) -> u16 {
    (((c >> 8) & 0xF800) | ((c >> 5) & 0x07E0) | ((c >> 3) & 0x001F)) as u16
}

/// RGB565 → 0x00RRGGBB (Bits aufgefüllt).
#[inline]
pub fn von565(p: u16) -> u32 {
    let r = u32::from(p >> 11) & 31;
    let g = u32::from(p >> 5) & 63;
    let b = u32::from(p) & 31;
    ((r << 3 | r >> 2) << 16) | ((g << 2 | g >> 4) << 8) | (b << 3 | b >> 2)
}

/// Bildpuffer RGB565, zeilenweise. `w` × `h` sind logische Punkte; `px`
/// enthält die Gerätepunkte ([`Puffer::gw`] × [`Puffer::gh`]).
#[derive(Clone)]
pub struct Puffer {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u16>,
    pub mass: Mass,
}

impl Puffer {
    pub fn neu(w: usize, h: usize, farbe: u32) -> Puffer {
        Puffer { w, h, px: vec![zu565(farbe); w * h], mass: Mass::EINS }
    }

    /// Puffer für `w` × `h` logische Punkte im Massstab `mass`.
    pub fn im_mass(w: usize, h: usize, farbe: u32, mass: Mass) -> Puffer {
        let (gw, gh) = (mass.kante(w as i32) as usize, mass.kante(h as i32) as usize);
        Puffer { w, h, px: vec![zu565(farbe); gw * gh], mass }
    }

    /// Breite und Höhe in Gerätepunkten.
    pub fn gw(&self) -> usize {
        self.mass.kante(self.w as i32) as usize
    }
    pub fn gh(&self) -> usize {
        self.mass.kante(self.h as i32) as usize
    }

    /// Wie [`Puffer::neu`] für Puffer, die ein Programm anfordert
    /// (Fenster): None, wenn der System-Heap dafür nicht reicht – mit
    /// [`RESERVE`] Luft für WLAN und Kern. Fehlerbericht 24.11.: Mit offenem
    /// Browser war der PSRAM knapp; das Startmenü forderte seinen
    /// Fensterpuffer an, die Belegung schlug fehl und brach die ganze
    /// Firmware ab (Neustart, „@menu“). Jetzt endet nur das Programm.
    ///
    /// Im Massstab des Displays, wie alles, was auf den Bildschirm kommt.
    pub fn versuche(w: usize, h: usize, farbe: u32, system_frei: usize) -> Option<Puffer> {
        let mut p = Puffer::versuche_leer(w, h, system_frei)?;
        let n = p.mass.anzahl(w, h)?;
        p.px.resize(n, zu565(farbe));
        Some(p)
    }

    /// Wie [`Puffer::versuche`] für ein Bild, das gleich darauf ganz
    /// überzeichnet wird bis auf einen Rand von `rand` Spalten und Zeilen: Nur
    /// der bekommt die Farbe. Ein Fensterbild zweimal zu schreiben kostet am
    /// Board 15 ms (Waveshare: 1,6 MB).
    pub(crate) fn versuche_rand(w: usize, h: usize, farbe: u32, system_frei: usize, rand: (i32, i32)) -> Option<Puffer> {
        let mut p = Puffer::versuche_leer(w, h, system_frei)?;
        let n = p.mass.anzahl(w, h)?;
        if cfg!(debug_assertions) {
            // Was doch niemand überzeichnet, fällt in den Tests auf
            p.px.resize(n, 0xF81F);
        } else {
            // SAFETY: So viel ist reserviert, und jedes Bitmuster ist ein
            // gültiger Punkt; gelesen wird erst, was darunter oder vom
            // Aufrufer geschrieben ist.
            unsafe { p.px.set_len(n) };
        }
        let c = zu565(farbe);
        let (gw, gh) = (p.gw(), p.gh());
        let (sx, sy) = (p.mass.laenge(rand.0).clamp(0, gw as i32) as usize, p.mass.laenge(rand.1).clamp(0, gh as i32) as usize);
        for (y, zeile) in p.px.chunks_exact_mut(gw.max(1)).enumerate() {
            if y < sy || y >= gh - sy {
                zeile.fill(c);
            } else {
                zeile[..sx].fill(c);
                zeile[gw - sx..].fill(c);
            }
        }
        Some(p)
    }

    /// Bild für ein Fenster wie `alt`, das gleich darauf ganz überzeichnet
    /// wird bis auf seinen Rand (`rand` wie bei [`Puffer::versuche_rand`]):
    /// Der bleibt wie dort, denn an den runden Ecken mischt sich der Rahmen
    /// mit dem, was darunter liegt.
    pub(crate) fn versuche_wie(alt: &Puffer, system_frei: usize, rand: (i32, i32)) -> Option<Puffer> {
        let mut p = Puffer::versuche_leer(alt.w, alt.h, system_frei).filter(|p| p.mass == alt.mass)?;
        if cfg!(debug_assertions) {
            p.px.resize(alt.px.len(), 0xF81F);
        } else {
            // SAFETY: wie in `versuche_rand` (`versuche_leer` hat für dieselbe
            // Grösse im selben Massstab reserviert).
            unsafe { p.px.set_len(alt.px.len()) };
        }
        let (gw, gh) = (p.gw(), p.gh());
        let [saum, ecke] = [rand.0, rand.1].map(|n| (p.mass.laenge(n).max(0) as usize).min(gw / 2).min(gh / 2));
        for (y, (neu, alt)) in p.px.chunks_exact_mut(gw.max(1)).zip(alt.px.chunks_exact(gw.max(1))).enumerate() {
            let n = match y.min(gh - 1 - y) {
                d if d < saum => gw - gw / 2,
                d if d < ecke => ecke,
                _ => saum,
            };
            neu[..n].copy_from_slice(&alt[..n]);
            neu[gw - n..].copy_from_slice(&alt[gw - n..]);
        }
        Some(p)
    }

    /// Platz für `w` × `h` Punkte im Massstab des Displays, noch ohne Punkte.
    pub(crate) fn versuche_leer(w: usize, h: usize, system_frei: usize) -> Option<Puffer> {
        let mass = crate::mass::display();
        let n = mass.anzahl(w, h)?;
        // (1 KB: Kopf und Ausrichtung des Blocks)
        if n.checked_mul(2)?.checked_add(RESERVE + 1024)? > system_frei {
            return None;
        }
        Some(Puffer { w, h, px: crate::alloc::platz_auf_zeit(n)?, mass })
    }

    /// Wie [`Puffer::neu`], im Massstab des Displays.
    pub fn fuer_display(w: usize, h: usize, farbe: u32) -> Puffer {
        Puffer::im_mass(w, h, farbe, crate::mass::display())
    }

    /// Farbe (RGB565) am logischen Punkt (x, y); er muss im Bild liegen.
    pub fn punkt(&self, x: i32, y: i32) -> u16 {
        self.px[self.mass.kante(y) as usize * self.gw() + self.mass.kante(x) as usize]
    }
}

/// Mindestens so viel System-Heap bleibt frei, wenn ein Programm einen
/// Puffer anfordert.
pub const RESERVE: usize = 256 * 1024;

/// Zusätzlich frei bleibender System-Heap, wenn ein gewöhnliches Programm
/// (nicht „@…“) einen Fensterpuffer anfordert: Platz für Startmenü,
/// Meldungen und Tastatur. Extremtest 6.12. (Guition, viele Programme
/// offen, dann ein grosses): die Programme nahmen den System-Heap bis auf
/// [`RESERVE`], danach bekam das Startmenü kein Fenster mehr („@menu:
/// Speicher voll“, 13-mal in 2 h) – der Nutzer konnte nichts mehr starten.
/// Gemessen am gesamten freien System-Heap, nicht am grössten Block:
/// Extremtest 7.12., nach den Speicher-Szenarien war der PSRAM zerstückelt
/// (2,7 MB frei, grösster Block 1,3 MB) – vom grössten Block abgezogen
/// blieb für den Dateimanager kein Fenster, der Nutzer konnte auch in Ruhe
/// nichts mehr öffnen.
pub const VORBEHALT_DIENSTE: usize = 768 * 1024;

/// Obergrenze für einen Fensterpuffer samt [`RESERVE`] (Wert für
/// [`Puffer::versuche`], der `Puffer + RESERVE ≤ Grenze` verlangt):
/// - Dienste (Startmenü, Meldung): der Puffer passt in den grössten freien
///   Block, und vom gesamten freien Heap bleibt danach [`RESERVE`].
///   Extremtest 7.12., Lauf 4: zerstückelter Heap (grösster Block 544 KB,
///   gesamt 1347 KB), das Menü (298 KB) verlangte Puffer plus Reserve am
///   Stück und bekam kein Fenster.
/// - gewöhnliche Programme: ebenso, und vom gesamten freien Heap bleibt danach
///   auch [`VORBEHALT_DIENSTE`]. (Messung 25.12., Waveshare in voller
///   Auflösung: Ein Fenster braucht 1560 KB, der grösste Block hatte 1568 KB,
///   frei waren 6 MB. Die Reserve am selben Stück verlangt hiess: Die
///   Einstellungen stürzten ab.)
pub fn fenster_grenze(dienst: bool, groesster_block: usize, gesamt: usize) -> usize {
    if dienst {
        groesster_block.saturating_add(RESERVE).min(gesamt)
    } else {
        groesster_block.saturating_add(RESERVE).min(gesamt.saturating_sub(VORBEHALT_DIENSTE))
    }
}

/// PC-Tests: grösster freier Block des System-Heaps vortäuschen
/// (Plattform `PC`, `system_frei`); Standard unbegrenzt.
pub static TEST_SYSTEM_FREI: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(usize::MAX);

/// PC-Tests: gesamten freien System-Heap vortäuschen (zerstückelt: grösser
/// als [`TEST_SYSTEM_FREI`]); Standard: gleich [`TEST_SYSTEM_FREI`].
pub static TEST_SYSTEM_GESAMT: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(usize::MAX);

/// PC-Tests: grösster Programmbereich, den die Plattform `PC` noch hergibt
/// (knapper Programm-Pool, X4); Standard unbegrenzt.
pub static TEST_BEREICH_MAX: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(usize::MAX);

/// Zeichenbereich in Pufferkoordinaten (Ende exklusiv).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Clip {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Clip {
    pub fn schnitt(self, o: Clip) -> Clip {
        Clip { x0: self.x0.max(o.x0), y0: self.y0.max(o.y0), x1: self.x1.min(o.x1), y1: self.y1.min(o.y1) }
    }
    /// Liegt der Punkt (x, y) darin?
    pub fn hat(self, x: i32, y: i32) -> bool {
        (self.x0..self.x1).contains(&x) && (self.y0..self.y1).contains(&y)
    }
    pub fn leer(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
}

/// Welche Umrechnung für Farben eines Programmfensters gilt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Farbwelt {
    /// Farben, wie sie sind (Dienste, neu gestaltete Programme, Browser)
    Echt,
    Hell,
    Dunkel,
    /// Stil „KolibriOS“ im dunklen Design (`dunkel`)
    AltDunkel,
}

/// Zeichnet in einen Puffer: Koordinaten relativ zum Ursprung (`ox`, `oy`),
/// beschnitten auf `clip`.
pub struct Zeichner<'a> {
    pub p: Zeichenflaeche<'a>,
    /// Fensterecke auf der Zeichenfläche, unabhängig vom Client-Ursprung.
    pub bx: i32,
    pub by: i32,
    pub ox: i32,
    pub oy: i32,
    pub clip: Clip,
    /// Umrandung aller geschriebenen Pixel (Pufferkoordinaten, Dirty-Rect).
    pub beruehrt: Clip,
    /// Umrechnung der Farben für dieses Fenster ([`crate::thema`]).
    pub welt: Farbwelt,
    /// Bildschirmlage des Puffers (Z81: Glas zeigt, was dort darunter liegt).
    pub schirm: (i32, i32),
    /// Grund des Fensters, wenn es eine Titelleiste hat (Stil „KolibriOS“:
    /// jedes Programm hat seinen eigenen Grauton).
    pub grund: Option<u32>,
    /// Hier steht ein Bildlauf (die Liste ist länger als ihre Sicht): nach
    /// einem schnellen Wisch rollt sie aus ([`crate::sys::schwung`]).
    pub rollt: bool,
    /// Um so viele Gerätepunkte versetzt ([`Zeichner::versetzt`])
    weg: (i32, i32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ausrichtung {
    Zeilen,
    Gedreht { flip: bool },
}

/// Eine ausgeliehene RGB565-Zeichenfläche; die Pixeldaten bleiben beim Besitzer.
pub struct Zeichenflaeche<'a> {
    pub w: usize,
    pub h: usize,
    pub px: &'a mut [u16],
    pub(crate) mass: Mass,
    ausrichtung: Ausrichtung,
}

#[derive(Clone, Copy)]
pub(crate) enum Rgb565Quelle<'a> {
    Farbe(u16),
    Bild(&'a [u8], usize),
    Xrgb8888(&'a [u8], usize),
}

impl Zeichenflaeche<'_> {
    /// Scale of this borrowed surface; it need not match the global display.
    pub fn mass(&self) -> Mass {
        self.mass
    }

    pub(crate) fn gw(&self) -> usize {
        self.mass.kante(self.w as i32) as usize
    }

    fn index(&self, x: usize, y: usize) -> usize {
        match self.ausrichtung {
            Ausrichtung::Zeilen => y * self.w + x,
            Ausrichtung::Gedreht { flip: false } => (self.w - 1 - x) * self.h + y,
            Ausrichtung::Gedreht { flip: true } => x * self.h + self.h - 1 - y,
        }
    }

    pub(crate) fn zeile_uebernehmen(&mut self, x: usize, y: usize, quelle: &[u16]) {
        if self.ausrichtung == Ausrichtung::Zeilen {
            let anfang = y * self.w + x;
            self.px[anfang..anfang + quelle.len()].copy_from_slice(quelle);
        } else {
            for (dx, &pixel) in quelle.iter().enumerate() {
                let i = self.index(x + dx, y);
                self.px[i] = pixel;
            }
        }
    }
}

/// Leere Umrandung (für `beruehrt`).
pub const LEER: Clip = Clip { x0: i32::MAX, y0: i32::MAX, x1: i32::MIN, y1: i32::MIN };

impl Clip {
    /// Kleinstes Rechteck, das beide enthält (leere zählen nicht).
    pub fn vereinigung(self, o: Clip) -> Clip {
        if o.leer() {
            return self;
        }
        if self.leer() {
            return o;
        }
        Clip { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }
    pub fn flaeche(self) -> i64 {
        if self.leer() { 0 } else { i64::from(self.x1 - self.x0) * i64::from(self.y1 - self.y0) }
    }
    pub fn verschoben(self, dx: i32, dy: i32) -> Clip {
        if self.leer() {
            return self;
        }
        Clip { x0: self.x0 + dx, y0: self.y0 + dy, x1: self.x1 + dx, y1: self.y1 + dy }
    }

    /// Nicht von undurchsichtigen Rechtecken verdeckte Teile ohne Pixelpuffer ausgeben.
    pub fn sichtbare_teile<I: Iterator<Item = Clip> + Clone>(self, verdeckt: I, mut ausgabe: impl FnMut(Clip)) {
        if self.leer() {
            return;
        }
        let mut y = self.y0;
        while y < self.y1 {
            let mut naechstes_y = self.y1;
            for r in verdeckt.clone().map(|r| r.schnitt(self)).filter(|r| !r.leer()) {
                if r.y0 > y {
                    naechstes_y = naechstes_y.min(r.y0);
                } else if r.y1 > y {
                    naechstes_y = naechstes_y.min(r.y1);
                }
            }
            let mut x = self.x0;
            while x < self.x1 {
                let mut naechstes_x = self.x1;
                let mut bedeckt = false;
                for r in verdeckt.clone().map(|r| r.schnitt(self)).filter(|r| !r.leer() && r.y0 <= y && y < r.y1) {
                    if r.x0 > x {
                        naechstes_x = naechstes_x.min(r.x0);
                    } else if r.x1 > x {
                        naechstes_x = naechstes_x.min(r.x1);
                        bedeckt = true;
                    }
                }
                if !bedeckt {
                    ausgabe(Clip { x0: x, y0: y, x1: naechstes_x, y1: naechstes_y });
                }
                x = naechstes_x;
            }
            y = naechstes_y;
        }
    }
}

/// Invertier-Bit für Pixel/Linien (0x01xxxxxx).
pub const INVERT: u32 = 0x0100_0000;
/// Verlaufs-Bit für Rechtecke (0x80RRGGBB).
pub const VERLAUF: u32 = 0x8000_0000;

impl Zeichner<'_> {
    pub fn neu(p: &mut Puffer) -> Zeichner<'_> {
        let clip = Clip { x0: 0, y0: 0, x1: p.w as i32, y1: p.h as i32 };
        let p = Zeichenflaeche { w: p.w, h: p.h, px: &mut p.px, mass: p.mass, ausrichtung: Ausrichtung::Zeilen };
        Zeichner {
            p, bx: 0, by: 0, ox: 0, oy: 0, clip, beruehrt: LEER,
            welt: Farbwelt::Echt, schirm: (0, 0), grund: None, rollt: false, weg: (0, 0),
        }
    }

    /// Querformat-Koordinaten auf eine ausgeliehene, hochkant liegende Fläche abbilden.
    pub fn neu_gedreht(px: &mut [u16], w: usize, h: usize, flip: bool) -> Result<Zeichner<'_>, &'static str> {
        if w == 0 || h == 0 || w > i32::MAX as usize || h > i32::MAX as usize || w.checked_mul(h) != Some(px.len()) {
            return Err("invalid rotated surface dimensions");
        }
        let clip = Clip { x0: 0, y0: 0, x1: w as i32, y1: h as i32 };
        let p = Zeichenflaeche { w, h, px, mass: Mass::EINS, ausrichtung: Ausrichtung::Gedreht { flip } };
        Ok(Zeichner {
            p, bx: 0, by: 0, ox: 0, oy: 0, clip, beruehrt: LEER,
            welt: Farbwelt::Echt, schirm: (0, 0), grund: None, rollt: false, weg: (0, 0),
        })
    }

    fn begrenzter_clip(&self) -> Clip {
        self.clip.schnitt(Clip { x0: 0, y0: 0, x1: self.p.w as i32, y1: self.p.h as i32 })
    }

    /// In Gerätepunkten zeichnen: `f` bekommt einen Zeichner über denselben
    /// Puffer im Massstab 1 und die Umrechnung der Koordinaten. Alle
    /// Funktionen hier unten gelten darin unverändert.
    pub fn geraet<R>(&mut self, f: impl FnOnce(&mut Zeichner, Lage) -> R) -> R {
        let mass = self.p.mass;
        let lage = Lage { mass, ox: self.ox, oy: self.oy };
        // Wie beim Anlegen des Puffers zählen Kanten, nicht gerundete Längen.
        let (gw, gh) = (self.p.gw(), mass.kante(self.p.h as i32) as usize);
        let p = Zeichenflaeche {
            w: gw,
            h: gh,
            px: &mut *self.p.px,
            mass: Mass::EINS,
            ausrichtung: self.p.ausrichtung,
        };
        let mut g = Zeichner {
            p,
            bx: self.bx,
            by: self.by,
            ox: mass.kante(self.ox) + self.weg.0,
            oy: mass.kante(self.oy) + self.weg.1,
            weg: (0, 0),
            clip: mass.clip(self.clip),
            beruehrt: LEER,
            welt: self.welt,
            schirm: (mass.kante(self.schirm.0), mass.kante(self.schirm.1)),
            grund: self.grund,
            rollt: self.rollt,
        };
        let r = f(&mut g, lage);
        let (beruehrt, rollt) = (g.beruehrt, g.rollt);
        self.beruehrt = self.beruehrt.vereinigung(mass.clip_logisch(beruehrt));
        self.rollt = rollt;
        r
    }

    /// `f` zeichnet nur, was in `(x, y, w, h)` liegt, in Streifen und auf
    /// beiden Kernen zugleich ([`crate::zuzweit`]), wenn es wenigstens `ab`
    /// Punkte sind. Nur in Gerätepunkten. `f` bekommt je Streifen einen
    /// eigenen Zeichner, dessen Puffer nur dessen Zeilen hat: Es darf nichts
    /// von Höhe oder Zeilen des Puffers ableiten als über `oy` und `clip`.
    pub(crate) fn streifen(&mut self, (x, y, w, h): (i32, i32, i32, i32), ab: i32, f: &(dyn Fn(&mut Zeichner<'_>) + Sync)) {
        let s = self.sichtbar(x, y, w, h);
        let s = Clip { y0: s.y0.max(0), y1: s.y1.min(self.p.h as i32), ..s };
        if s.leer() {
            return;
        }
        let breit = self.p.w;
        if !self.p.mass.eins() || self.p.ausrichtung != Ausrichtung::Zeilen || (s.x1 - s.x0) * (s.y1 - s.y0) < ab || s.y1 - s.y0 < 16 || self.p.px.len() < s.y1 as usize * breit || !crate::zuzweit::moeglich() {
            return self.nur((x, y, w, h), |z| f(z));
        }
        // höchstens acht, in Reihen zu acht (so weit reicht eine Farbe des
        // weichen Bilds)
        let hoch = ((s.y1 - s.y0) / 8).max(8) + 7 & !7;
        struct Punkte(*mut u16);
        // SAFETY: Jeder Streifen schreibt nur in seine Zeilen.
        unsafe impl Sync for Punkte {}
        impl Punkte {
            fn ab(&self, i: usize) -> *mut u16 {
                // SAFETY: Der Aufrufer bleibt im Puffer.
                unsafe { self.0.add(i) }
            }
        }
        let px = Punkte(self.p.px.as_mut_ptr());
        let beruehrt = crate::schloss::Mutex::new(LEER);
        let (ox, oy, welt, schirm, grund) = (self.ox, self.oy, self.welt, self.schirm, self.grund);
        crate::zuzweit::verteilen((s.y1 - s.y0) as usize / hoch as usize + 1, &|i| {
            let von = s.y0 + i as i32 * hoch;
            let zeilen = (s.y1 - von).min(hoch);
            if zeilen <= 0 {
                return;
            }
            let n = zeilen as usize * breit;
            // SAFETY: Diese Zeilen liegen im Puffer (oben geprüft), gehören nur
            // diesem Streifen, und `verteilen` kehrt erst zurück, wenn alle
            // fertig sind. Freigegeben oder vergrössert wird der Vec nie.
            let mut px = core::mem::ManuallyDrop::new(unsafe { Vec::from_raw_parts(px.ab(von as usize * breit), n, n) });
            let p = Zeichenflaeche { w: breit, h: zeilen as usize, px: &mut *px, mass: Mass::EINS, ausrichtung: Ausrichtung::Zeilen };
            let mut z = Zeichner { p, bx: 0, by: 0, ox, oy: oy - von, clip: Clip { x0: s.x0, y0: 0, x1: s.x1, y1: zeilen }, beruehrt: LEER, welt, schirm, grund, rollt: false, weg: (0, 0) };
            f(&mut z);
            let hier = z.beruehrt.verschoben(0, von);
            let mut b = beruehrt.lock().unwrap_or_else(|e| e.into_inner());
            *b = b.vereinigung(hier);
        });
        self.beruehrt = self.beruehrt.vereinigung(beruehrt.into_inner().unwrap_or_else(|e| e.into_inner()));
    }

    /// `f` zeichnet nur, was in `(x, y, w, h)` liegt.
    pub fn nur<R>(&mut self, (x, y, w, h): (i32, i32, i32, i32), f: impl FnOnce(&mut Self) -> R) -> R {
        let (alt, nur) = (self.clip, self.sichtbar(x, y, w, h));
        self.clip = nur;
        let r = f(self);
        self.clip = alt;
        r
    }

    /// `f` zeichnet um `weg` Gerätepunkte versetzt. So gleitet etwas in der
    /// Auflösung des Displays und behält dabei seine Form (Kanten runden sich
    /// sonst an jeder Stelle anders). Gilt für alles, was über
    /// [`Zeichner::geraet`] zeichnet, also nicht für Glas und Lesen.
    pub fn versetzt<R>(&mut self, weg: (i32, i32), f: impl FnOnce(&mut Self) -> R) -> R {
        let alt = (self.ox, self.oy, self.weg);
        if self.p.mass.eins() {
            (self.ox, self.oy) = (self.ox + weg.0, self.oy + weg.1);
        } else {
            self.weg = (self.weg.0 + weg.0, self.weg.1 + weg.1);
        }
        let r = f(self);
        (self.ox, self.oy, self.weg) = alt;
        r
    }

    /// Farbe eines Zeichenaufrufs, in die Farbwelt des Fensters umgerechnet.
    pub fn farbe(&self, c: u32) -> u32 {
        crate::thema::umrechnen(c, self.welt)
    }

    /// Textfarbe auf dem Grund bei `(x, y)` (Zeichenkoordinaten).
    pub fn textfarbe(&self, c: u32, x: i32, y: i32) -> u32 {
        crate::thema::textfarbe(c, self.lesen(x, y), self.welt)
    }

    /// Der ganze Puffer hat sich geändert (direkt beschrieben).
    pub fn alles_beruehrt(&mut self) {
        self.beruehrt = Clip { x0: 0, y0: 0, x1: self.p.w as i32, y1: self.p.h as i32 };

    }

    /// Rechteck (Koordinaten wie Zeichenaufrufe) als berührt merken.
    fn merke(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let r = self.sichtbar(x, y, w, h);
        self.beruehrt = self.beruehrt.vereinigung(r);
    }

    /// Sichtbarer Teil (Pufferkoordinaten) des Rechtecks `x, y, w, h` –
    /// ohne Überlauf auch bei Werten nahe `i32::MAX` aus C-Programmen.
    pub(crate) fn sichtbar(&self, x: i32, y: i32, w: i32, h: i32) -> Clip {
        let (x0, y0) = (x.saturating_add(self.ox), y.saturating_add(self.oy));
        Clip { x0, y0, x1: x0.saturating_add(w.max(0)), y1: y0.saturating_add(h.max(0)) }.schnitt(self.clip)
    }

    #[inline]
    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (x + self.ox, y + self.oy);
        let clip = self.begrenzter_clip();
        (x >= clip.x0 && x < clip.x1 && y >= clip.y0 && y < clip.y1)
            .then(|| self.p.index(x as usize, y as usize))
    }

    /// Funktion 1: Pixel setzen (oder invertieren).
    pub fn pixel(&mut self, x: i32, y: i32, farbe: u32) {
        if !self.p.mass.eins() {
            unscharf("pixel");
            return self.geraet(|g, l| {
                let (gx, gy, w, h) = l.kasten(x, y, 1, 1);
                for v in 0..h {
                    for u in 0..w {
                        g.pixel(gx + u, gy + v, farbe);
                    }
                }
            });
        }
        if let Some(i) = self.index(x, y) {
            self.p.px[i] = if farbe & INVERT != 0 { !self.p.px[i] } else { zu565(farbe) };
            self.merke(x, y, 1, 1);
        }
    }

    /// Pixel lesen (0x00RRGGBB), ausserhalb 0.
    pub fn lesen(&self, x: i32, y: i32) -> u32 {
        let i = self.index(x, y);
        if !self.p.mass.eins() {
            let m = self.p.mass;
            let (gx, gy) = (m.kante(x + self.ox) as usize, m.kante(y + self.oy) as usize);
            return i.map_or(0, |_| von565(self.p.px[gy * self.p.gw() + gx]));
        }
        i.map_or(0, |i| von565(self.p.px[i]))
    }

    /// Blend RGB565 using LVGL's opacity thresholds and 8-bit mask semantics.
    pub(crate) fn rgb565_mischen(
        &mut self, x: i32, y: i32, w: usize, h: usize, quelle: Rgb565Quelle<'_>,
        maske: Option<(&[u8], usize)>, deckung: u8,
    ) -> Result<(), &'static str> {
        fn pruefe(data: &[u8], stride: usize, zeile: usize, h: usize) -> Result<(), &'static str> {
            if stride < zeile || h.checked_sub(1).and_then(|n| n.checked_mul(stride))
                .and_then(|n| n.checked_add(zeile)).is_none_or(|n| n > data.len())
            {
                return Err("invalid RGB565 blend buffer");
            }
            Ok(())
        }

        let w_i32 = i32::try_from(w).map_err(|_| "invalid RGB565 blend width")?;
        let h_i32 = i32::try_from(h).map_err(|_| "invalid RGB565 blend height")?;
        if w == 0 || h == 0 { return Err("empty RGB565 blend"); }
        let x0 = x.checked_add(self.ox).ok_or("invalid RGB565 blend origin")?;
        let y0 = y.checked_add(self.oy).ok_or("invalid RGB565 blend origin")?;
        match quelle {
            Rgb565Quelle::Bild(data, stride) => {
                pruefe(data, stride, w.checked_mul(2).ok_or("invalid RGB565 blend width")?, h)?;
            }
            Rgb565Quelle::Xrgb8888(data, stride) => {
                pruefe(data, stride, w.checked_mul(4).ok_or("invalid RGB565 blend width")?, h)?;
            }
            Rgb565Quelle::Farbe(_) => {}
        }
        if let Some((data, stride)) = maske { pruefe(data, stride, w, h)?; }
        if deckung <= 2 { return Ok(()); }
        let bereich = self.sichtbar(x, y, w_i32, h_i32).schnitt(self.begrenzter_clip());
        if bereich.leer() { return Ok(()); }
        let mut gezeichnet = false;
        for py in bereich.y0..bereich.y1 {
            let sy = (i64::from(py) - i64::from(y0)) as usize;
            for px in bereich.x0..bereich.x1 {
                let sx = (i64::from(px) - i64::from(x0)) as usize;
                let alpha = match maske {
                    Some((data, stride)) if deckung >= 253 => data[sy * stride + sx],
                    Some((data, stride)) => ((u16::from(data[sy * stride + sx]) * u16::from(deckung)) >> 8) as u8,
                    None if deckung >= 253 => 255,
                    None => deckung,
                };
                if alpha == 0 { continue; }
                let farbe = match &quelle {
                    Rgb565Quelle::Farbe(farbe) => *farbe,
                    Rgb565Quelle::Bild(data, stride) => {
                        let i = sy * stride + sx * 2;
                        u16::from_le_bytes([data[i], data[i + 1]])
                    }
                    Rgb565Quelle::Xrgb8888(data, stride) => {
                        let i = sy * stride + sx * 4;
                        zu565(u32::from(data[i + 2]) << 16 | u32::from(data[i + 1]) << 8 | u32::from(data[i]))
                    }
                };
                let i = self.p.index(px as usize, py as usize);
                self.p.px[i] = if alpha == 255 { farbe } else if matches!(quelle, Rgb565Quelle::Xrgb8888(..)) {
                    let alt = self.p.px[i];
                    let a = u32::from(alpha);
                    let component = |shift: u32, bits: u32| {
                        let mask = (1u32 << bits) - 1u32;
                        (((u32::from(farbe) >> shift & mask) * a +
                          (u32::from(alt) >> shift & mask) * (255 - a)) >> 8) as u16
                    };
                    component(11, 5) << 11 | component(5, 6) << 5 | component(0, 5)
                } else {
                    mischen565(self.p.px[i], farbe, (u32::from(alpha) + 4) >> 3)
                };
                gezeichnet = true;
            }
        }
        if gezeichnet { self.beruehrt = self.beruehrt.vereinigung(bereich); }
        Ok(())
    }

    /// Blend a tightly packed, high-nibble-first 4-bit alpha mask.
    pub fn maske4(&mut self, data: &[u8], x: i32, y: i32, w: usize, h: usize, farbe: u32, clip: Option<(i32, i32, i32, i32)>) {
        let Some(pixels) = w.checked_mul(h) else { return };
        if data.len() < pixels.div_ceil(2) { return; }
        for row in 0..h {
            for col in 0..w {
                let offset = row * w + col;
                let byte = data[offset / 2];
                let alpha = u32::from(if offset % 2 == 0 { byte >> 4 } else { byte & 15 });
                if alpha == 0 { continue; }
                let (px, py) = (x + col as i32, y + row as i32);
                if clip.is_some_and(|(cx, cy, cw, ch)| px < cx || py < cy || px >= cx + cw || py >= cy + ch) {
                    continue;
                }
                let Some(index) = self.index(px, py) else { continue };
                let background = von565(self.p.px[index]);
                let blend = |shift: u32| -> u32 {
                    let fg = (farbe >> shift) & 255u32;
                    let bg = (background >> shift) & 255u32;
                    ((fg * alpha + bg * (15 - alpha) + 7) / 15) << shift
                };
                self.p.px[index] = zu565(blend(16) | blend(8) | blend(0));
            }
        }
        self.merke(x, y, w as i32, h as i32);
    }

    /// Gefülltes Rechteck, Farbe direkt in RGB565.
    pub fn fuellen565(&mut self, x: i32, y: i32, w: i32, h: i32, c: u16) {
        if !self.p.mass.eins() {
            return self.geraet(|g, l| {
                let (x, y, w, h) = l.kasten(x, y, w, h);
                g.fuellen565(x, y, w, h, c)
            });
        }
        let r = self.sichtbar(x, y, w, h);
        if r.leer() {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(r);
        for yy in r.y0..r.y1 {
            if self.p.ausrichtung == Ausrichtung::Zeilen {
                let a = yy as usize * self.p.w;
                self.p.px[a + r.x0 as usize..a + r.x1 as usize].fill(c);
            } else {
                for xx in r.x0..r.x1 {
                    let i = self.p.index(xx as usize, yy as usize);
                    self.p.px[i] = c;
                }
            }
        }
    }

    /// Funktion 13: Rechteck `w`×`h`; mit Verlaufs-Bit wird die Farbe je
    /// Zeile um 1 je Kanal dunkler (wie der KolibriOS-Kern).
    pub fn rechteck(&mut self, x: i32, y: i32, w: i32, h: i32, farbe: u32) {
        if farbe & VERLAUF == 0 {
            self.fuellen565(x, y, w, h, zu565(farbe));
            return;
        }
        let mut c = farbe & 0xFF_FFFF;
        for k in 0..h {
            self.fuellen565(x, y + k, w, 1, zu565(c));
            let ab = |v: u32| v.saturating_sub(1);
            c = (ab(c >> 16 & 0xFF) << 16) | (ab(c >> 8 & 0xFF) << 8) | ab(c & 0xFF);
        }
    }

    /// Funktion 38: Linie inklusive Endpunkt (Bresenham), Invertieren möglich.
    pub fn linie(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, farbe: u32) {
        if !self.p.mass.eins() {
            if x0 == x1 || y0 == y1 || farbe & INVERT != 0 {
                return self.linie_punkte(x0, y0, x1, y1, farbe);
            }
            // schräg: geglättet durch die Mitte der Punkte
            let m = |v: i32| v.saturating_mul(10).saturating_add(5);
            return self.strich((m(x0), m(y0)), (m(x1), m(y1)), 10, farbe);
        }
        self.linie_punkte(x0, y0, x1, y1, farbe);
    }

    /// Punkt für Punkt (Bresenham), wie der KolibriOS-Kern.
    fn linie_punkte(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, farbe: u32) {
        let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
        let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
        let (mut x, mut y, mut err) = (x0, y0, dx + dy);
        loop {
            self.pixel(x, y, farbe);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    /// Funktion 65 (und 7 = 24 bpp, Zeilenabstand 0): Bild mit `bpp` Bit je
    /// Pixel, Palette für bpp ≤ 8, `zeilen_extra` Bytes nach jeder Zeile.
    #[allow(clippy::too_many_arguments)]
    pub fn bild(&mut self, data: &[u8], w: i32, h: i32, x: i32, y: i32, bpp: u32, palette: &[u32], zeilen_extra: i32) {
        // Sättigend: Auf 32 Bit wurde „4 · Breite“ sonst wieder klein und der
        // Griff in die Zeile unten lag ausserhalb (Absturz)
        let bytes = |n: usize| (w.max(0) as usize).saturating_mul(n);
        let schritt = match bpp {
            9 => bytes(1),
            15 | 16 => bytes(2),
            24 => bytes(3),
            32 => bytes(4),
            1 | 2 | 4 | 8 => bytes(bpp as usize).div_ceil(8),
            _ => return,
        };
        let pal = |i: usize| palette.get(i).copied().unwrap_or(0);
        self.merke(x, y, w, h);
        if !self.p.mass.eins() {
            unscharf("bild");
            let abstand = schritt as i64 + i64::from(zeilen_extra);
            return self.punktbild(x, y, (w, h), 1, &mut |yy, xa, aus| {
                let Some(off) = i64::from(yy).checked_mul(abstand).and_then(|o| usize::try_from(o).ok()) else {
                    aus.fill(DURCHSICHTIG);
                    return true;
                };
                let Some(z) = off.checked_add(schritt).and_then(|e| data.get(off..e)) else { return false };
                for (p, xx) in aus.iter_mut().zip(xa as usize..) {
                    *p = u32::from(if bpp == 16 { u16::from_le_bytes([z[2 * xx], z[2 * xx + 1]]) } else { zu565(quellfarbe(z, xx, bpp, &pal)) });
                }
                true
            });
        }
        // 16 bpp ist schon das Format des Puffers (RGB565): einmal je Bild
        // beschneiden, dann ganze Zeilen übernehmen (B5: Browser scrollt
        // flüssig – vorher Umweg über 24 Bit und Prüfung je Bildpunkt)
        if bpp == 16 && zeilen_extra >= 0 {
            self.bild565(data, w, h, x, y, schritt.saturating_add(zeilen_extra as usize));
            return;
        }
        // Z19: nur der sichtbare Teil – vorher liefen die Schleifen über das
        // ganze Bild (bis 32767 × 32767 aus einem C-Programm, unter der
        // Weltsperre) und lasen jeden Bildpunkt vor der Clip-Prüfung
        let r = self.sichtbar(x, y, w, h);
        if r.leer() {
            return;
        }
        let (ya, ye) = (r.y0 - y.saturating_add(self.oy), r.y1 - y.saturating_add(self.oy));
        let (xa, xe) = (r.x0 - x.saturating_add(self.ox), r.x1 - x.saturating_add(self.ox));
        let abstand = schritt as i64 + i64::from(zeilen_extra);
        for yy in ya..ye {
            let Some(off) = i64::from(yy).checked_mul(abstand).and_then(|o| usize::try_from(o).ok()) else { continue };
            let z = match off.checked_add(schritt).and_then(|e| data.get(off..e)) {
                Some(z) => z,
                None => return,
            };
            // Farbbilder (Malen, C-Programme): die Zeile am Stück
            let n = bpp as usize / 8;
            if n >= 3 {
                let ziel = (r.y0 + yy - ya) as usize * self.p.w + r.x0 as usize;
                let quelle = z[xa as usize * n..xe as usize * n].chunks_exact(n);
                for (p, q) in self.p.px[ziel..].iter_mut().zip(quelle) {
                    *p = zu565(u32::from(q[2]) << 16 | u32::from(q[1]) << 8 | u32::from(q[0]));
                }
                continue;
            }
            for xx in xa..xe {
                self.setzen565(x + xx, y + yy, zu565(quellfarbe(z, xx as usize, bpp, &pal)));
            }
        }
    }

    /// Funktion 65 mit 16 bpp: RGB565 (Little Endian) zeilenweise in den
    /// Puffer, `abstand` Bytes von Zeile zu Zeile. Wie der allgemeine Weg:
    /// fehlt einer Zeile ein Teil der Daten, endet das Bild dort.
    fn bild565(&mut self, data: &[u8], w: i32, h: i32, x: i32, y: i32, abstand: usize) {
        let r = self.sichtbar(x, y, w, h);
        if r.leer() {
            return;
        }
        let zeile = 2 * w as usize;
        let links = 2 * (r.x0 - x.saturating_add(self.ox)) as usize;
        let n = (r.x1 - r.x0) as usize;
        for zy in r.y0..r.y1 {
            let Some(off) = ((zy - y.saturating_add(self.oy)) as usize).checked_mul(abstand) else { return };
            let Some(z) = off.checked_add(zeile).and_then(|e| data.get(off..e)) else { return };
            if self.p.ausrichtung == Ausrichtung::Zeilen {
                let a = zy as usize * self.p.w + r.x0 as usize;
                #[cfg(target_endian = "little")]
                {
                    let source = &z[links..links + 2 * n];
                    let destination = &mut self.p.px[a..a + n];
                    // SAFETY: the source and destination rows are disjoint, and
                    // little-endian RGB565 bytes match the row-major u16 buffer.
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            source.as_ptr(),
                            destination.as_mut_ptr().cast::<u8>(),
                            source.len(),
                        );
                    }
                }
                #[cfg(target_endian = "big")]
                for (d, s) in self.p.px[a..a + n].iter_mut().zip(z[links..links + 2 * n].chunks_exact(2)) {
                    *d = u16::from_le_bytes([s[0], s[1]]);
                }
            } else {
                for (x, s) in (r.x0..r.x1).zip(z[links..links + 2 * n].chunks_exact(2)) {
                    let i = self.p.index(x as usize, zy as usize);
                    self.p.px[i] = u16::from_le_bytes([s[0], s[1]]);
                }
            }
        }
    }

    /// Funktion 73 (ROP 0 = Kopie): 32-bpp-Quelle (BGRX), Ziel- und
    /// Quellrechteck mit Beschnitt, `transparent`: Pixel mit Alpha 0 auslassen.
    #[allow(clippy::too_many_arguments)]
    pub fn blit32(
        &mut self,
        ziel: (i32, i32, i32, i32),
        quelle: (i32, i32, i32, i32),
        data: &[u8],
        zeile_bytes: usize,
        transparent: bool,
    ) {
        let (zx, zy, zw, zh) = ziel;
        let (qx, qy, qw, qh) = quelle;
        let w = zw.min(qw);
        let h = zh.min(qh);
        self.merke(zx, zy, w, h);
        // Z19: nur der sichtbare Teil des Ziels (vorher bis 2^62 Durchläufe
        // bei grossen Werten aus einem C-Programm, unter der Weltsperre)
        let r = self.sichtbar(zx, zy, w, h);
        if r.leer() {
            return;
        }
        if !self.p.mass.eins() {
            unscharf("blit32");
            return self.punktbild(zx, zy, (w, h), 1, &mut |yy, xa, aus| {
                let oben = qy.checked_add(yy).and_then(|s| usize::try_from(s).ok()).and_then(|s| s.checked_mul(zeile_bytes));
                for (p, xx) in aus.iter_mut().zip(xa..) {
                    let spalte = qx.checked_add(xx).and_then(|s| usize::try_from(s).ok()).filter(|&s| s < zeile_bytes / 4);
                    let q = oben.zip(spalte).and_then(|(o, s)| o.checked_add(4 * s)).and_then(|o| data.get(o..o.checked_add(4)?));
                    *p = match q {
                        Some(q) if !transparent || q[3] != 0 => u32::from(zu565(u32::from(q[2]) << 16 | u32::from(q[1]) << 8 | u32::from(q[0]))),
                        _ => DURCHSICHTIG,
                    };
                }
                true
            });
        }
        let (ya, ye) = (r.y0 - zy.saturating_add(self.oy), r.y1 - zy.saturating_add(self.oy));
        let (xa, xe) = (r.x0 - zx.saturating_add(self.ox), r.x1 - zx.saturating_add(self.ox));
        for yy in ya..ye {
            let Some(sy) = qy.checked_add(yy).filter(|&s| s >= 0) else { continue };
            for xx in xa..xe {
                let Some(sx) = qx.checked_add(xx).filter(|&s| s >= 0) else { continue };
                // nicht über das Zeilenende in die nächste Zeile der Quelle
                if sx as usize >= zeile_bytes / 4 {
                    break;
                }
                let Some(o) = (sy as usize).checked_mul(zeile_bytes).and_then(|o| o.checked_add(sx as usize * 4)) else { continue };
                let Some(p) = o.checked_add(4).and_then(|e| data.get(o..e)) else { continue };
                if transparent && p[3] == 0 {
                    continue;
                }
                let c = u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0]);
                self.setzen565(zx + xx, zy + yy, zu565(c));
            }
        }
    }

    /// Kleine Form aus `b` × `h` logischen Punkten in einer Farbe; `an(i, j)`:
    /// gehört der Punkt dazu? Vergrössert wie die Punktschrift, also mit
    /// gleich dicken Strichen in jedem Massstab.
    pub fn form(&mut self, x: i32, y: i32, (b, h): (i32, i32), farbe: u32, an: &dyn Fn(i32, i32) -> bool) {
        let c = u32::from(zu565(farbe));
        self.punktbild(x, y, (b, h), 1, &mut |j, i, aus| {
            aus.iter_mut().zip(i..).for_each(|(p, i)| *p = if an(i, j) { c } else { DURCHSICHTIG });
            true
        });
    }

    /// Feine Linie (`w` oder `h` = 1), an jeder Stelle gleich dick. Aus
    /// [`Zeichner::rechteck`] wäre sie bei krummem Massstab je nach Lage einen
    /// oder zwei Gerätepunkte dick.
    pub fn haarlinie(&mut self, x: i32, y: i32, w: i32, h: i32, farbe: u32) {
        self.haarschleier(x, y, w, h, farbe, 32);
    }

    /// Wie [`Zeichner::haarlinie`] mit `a`/32 Deckung (Trennlinien auf Glas).
    /// Auch dickere Striche behalten überall ihre Dicke; Flächen aus Reihen,
    /// die lückenlos aneinanderstossen sollen, gehören in
    /// [`Zeichner::schleier`].
    pub fn haarschleier(&mut self, x: i32, y: i32, w: i32, h: i32, farbe: u32, a: u32) {
        self.geraet(|g, l| {
            let (x, y, b, t) = l.kasten(x, y, w, h);
            // so viele Gerätepunkte hat der Strich an jeder Stelle mindestens:
            // Er bleibt in seinem Kasten
            let (b, t) = if w <= h { (l.mass.kante(w), t) } else { (b, l.mass.kante(h)) };
            g.schleier(x, y, b, t, farbe, a);
        });
    }


    /// Kasten mit einem Rand von `dick` Punkten, auf allen Seiten gleich
    /// dick; `flaeche` None: nur der Rand.
    #[allow(clippy::too_many_arguments)]
    pub fn kasten(&mut self, x: i32, y: i32, w: i32, h: i32, dick: i32, rand: u32, flaeche: Option<u32>) {
        if let Some(f) = flaeche {
            self.fuellen565(x, y, w, h, zu565(f));
        }
        self.rahmen((x, y, w, h), dick, rand, rand);
    }

    /// Nur der Rand eines Kastens, `dick` Punkte: oben und links in der einen
    /// Farbe, unten und rechts in der anderen (Kanten im Stil „KolibriOS“).
    pub fn rahmen(&mut self, (x, y, w, h): (i32, i32, i32, i32), dick: i32, oben: u32, unten: u32) {
        self.geraet(|g, l| {
            let ((x, y, w, h), d) = (l.kasten(x, y, w, h), l.l(dick));
            let (o, u) = (zu565(oben), zu565(unten));
            for (x, y, w, h, c) in [(x, y, w, d, o), (x, y, d, h, o), (x, y + h - d, w, d, u), (x + w - d, y, d, h, u)] {
                g.fuellen565(x, y, w, h, c);
            }
        });
    }


    /// Punktbild aus `b` × `h` Punkten (Bilder der C-Programme, Skin,
    /// Mauszeiger) an (x, y), jeder Punkt `fach` logische Punkte gross. Geht
    /// das im Gerät auf, wird er genau vervielfacht; sonst zählt an einer
    /// Kante zwischen zwei Gerätepunkten der Anteil. Am Rand gehört ein
    /// Gerätepunkt ganz zum Bild, wie bei allen Kästen: Stücke, die logisch
    /// aneinanderstossen, bleiben ohne Naht.
    ///
    /// `zeile(j, i, aus)` füllt `aus` mit den Punkten ab Spalte `i` der Zeile
    /// `j` (RGB565 oder [`DURCHSICHTIG`]); false: ab hier fehlen die Daten.
    /// Belegt nichts (läuft auch unter den Sperren des Kerns).
    pub(crate) fn punktbild(&mut self, x: i32, y: i32, (b, h): (i32, i32), fach: i32, zeile: &mut dyn FnMut(i32, i32, &mut [u32]) -> bool) {
        /// So viele Gerätepunkte breit ist ein Stück: Es passt auf den Stapel.
        const STUECK: i32 = 128;
        let r = self.sichtbar(x, y, b.saturating_mul(fach), h.saturating_mul(fach));
        if r.leer() || fach <= 0 {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(r);
        let m = self.p.mass;
        // gerechnet in Vierteln: ein Gerätepunkt ist 4 breit, ein Punkt der
        // Quelle `punkt` (nie weniger, also treffen höchstens zwei zusammen)
        let q = i64::from(m.viertel());
        let punkt = q * i64::from(fach);
        let (links, oben) = (q * i64::from(x.saturating_add(self.ox)), q * i64::from(y.saturating_add(self.oy)));
        // Gerätepunkt `g`: Punkt der Quelle und sein Anteil (von 4), den Rest
        // hat der nächste
        let anteil = |g: i32, ab: i64, n: i32| {
            let u = 4 * i64::from(g) - ab;
            let i = u.div_euclid(punkt);
            let a = (punkt * (i + 1) - u).min(4) as u32;
            match i {
                ..0 => (0, 4),
                _ if a < 4 && i + 1 < i64::from(n) => (i as i32, a),
                _ => ((i as i32).min(n - 1), 4),
            }
        };
        let gw = self.p.gw();
        let c = m.clip(r);
        let mut von = c.x0;
        while von < c.x1 {
            let bis = (von + STUECK).min(c.x1);
            let ab = anteil(von, links, b).0;
            let n = {
                let (i, a) = anteil(bis - 1, links, b);
                (i + i32::from(a < 4) + 1 - ab) as usize
            };
            // die zwei Zeilen der Quelle, die gerade gebraucht werden
            let mut reihen = [[0u32; STUECK as usize + 2]; 2];
            let mut nummern = [-1i32; 2];
            // so viele Zeilen hat die Quelle wirklich
            let mut da = h;
            let mut spalten = [(0u16, 0u8); STUECK as usize];
            for (s, g) in spalten.iter_mut().zip(von..bis) {
                let (i, a) = anteil(g, links, b);
                *s = ((i - ab) as u16, a as u8);
            }
            let spalten = &spalten[..(bis - von) as usize];
            for g in c.y0..c.y1 {
                let (j, mut ay) = anteil(g, oben, h);
                let mut holen = |j: i32, andere: i32| {
                    if j >= da {
                        return None;
                    }
                    let k = nummern.iter().position(|&n| n == j).unwrap_or_else(|| {
                        let k = usize::from(nummern[0] == andere);
                        nummern[k] = if zeile(j, ab, &mut reihen[k][..n]) { j } else { -1 };
                        k
                    });
                    if nummern[k] < 0 {
                        da = j;
                        return None;
                    }
                    Some(k)
                };
                let Some(k0) = holen(j, -2) else { break };
                let k1 = if ay < 4 { holen(j + 1, j) } else { None };
                if k1.is_none() {
                    ay = 4;
                }
                let (r0, r1) = (&reihen[k0], &reihen[k1.unwrap_or(k0)]);
                let ziel = &mut self.p.px[g as usize * gw + von as usize..][..spalten.len()];
                for (p, &(i, ax)) in ziel.iter_mut().zip(spalten) {
                    let i = usize::from(i);
                    if ax == 4 && ay == 4 {
                        if r0[i] & DURCHSICHTIG == 0 {
                            *p = r0[i] as u16;
                        }
                        continue;
                    }
                    let grund = weit(*p);
                    let farbe = |c: u32| if c & DURCHSICHTIG == 0 { weit(c as u16) } else { grund };
                    let i1 = i + usize::from(ax < 4);
                    let ax = u32::from(ax);
                    let paar = |r: &[u32]| farbe(r[i]) * ax + farbe(r[i1]) * (4 - ax);
                    let s = paar(r0) * ay + if ay < 4 { paar(r1) * (4 - ay) } else { 0 };
                    let s = ((s + 0x0100_4008) >> 4) & 0x07E0_F81F;
                    *p = (s | s >> 16) as u16;
                }
            }
            von = bis;
        }
    }

    /// Puffer `q` an (x, y) kopieren (Compositor).
    pub fn puffer(&mut self, q: &Puffer, x: i32, y: i32) {
        if !self.p.mass.eins() {
            return self.geraet(|g, l| {
                debug_assert_eq!(q.mass, l.mass, "Puffer in fremdem Massstab");
                g.puffer_geraet(q, l.kasten(x, y, q.w as i32, q.h as i32));
            });
        }
        self.gleiche_punkte(q, x, y);
    }

    /// Dasselbe in einem [`Zeichner::geraet`]: `q` in seinen Kasten dort.
    pub(crate) fn puffer_geraet(&mut self, q: &Puffer, (gx, gy, gb, gh): (i32, i32, i32, i32)) {
        // Bei krummem Massstab ist der Kasten hier je nach Lage einen
        // Punkt grösser oder kleiner als im eigenen Raster des
        // Puffers: dann zählt der Kasten, sein Rand wiederholt sich.
        let clip = self.clip;
        self.clip = self.sichtbar(gx, gy, gb, gh);
        self.gleiche_punkte(q, gx, gy);
        let (qb, qh) = (q.gw() as i32, q.gh() as i32);
        if gb > qb && qb > 0 {
            (0..gh.min(qh)).for_each(|j| self.fuellen565(gx + qb, gy + j, gb - qb, 1, q.px[(j * qb + qb - 1) as usize]));
        }
        if gh > qh && qh > 0 {
            let zeile = &q.px[((qh - 1) * qb) as usize..];
            (0..gb).for_each(|i| self.fuellen565(gx + i, gy + qh, 1, gh - qh, zeile[i.min(qb - 1) as usize]));
        }
        self.clip = clip;
    }

    /// Gerätepunkte von `q` unverändert an (x, y), beide in Gerätepunkten.
    fn gleiche_punkte(&mut self, q: &Puffer, x: i32, y: i32) {
        let (qw, qh) = (q.gw(), q.gh());
        let r = Clip { x0: x + self.ox, y0: y + self.oy, x1: x + self.ox + qw as i32, y1: y + self.oy + qh as i32 }
            .schnitt(self.clip);
        if r.leer() {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(r);
        let qx0 = (r.x0 - x - self.ox) as usize;
        let n = (r.x1 - r.x0) as usize;
        for yy in r.y0..r.y1 {
            let qy = (yy - y - self.oy) as usize;
            let b = qy * qw + qx0;
            if self.p.ausrichtung == Ausrichtung::Zeilen {
                let a = yy as usize * self.p.w + r.x0 as usize;
                self.p.px[a..a + n].copy_from_slice(&q.px[b..b + n]);
            } else {
                for (x, &pixel) in (r.x0..r.x1).zip(&q.px[b..b + n]) {
                    let i = self.p.index(x as usize, yy as usize);
                    self.p.px[i] = pixel;
                }
            }
        }
    }
}

/// Punkt einer Quelle von [`Zeichner::punktbild`], der nichts zeichnet.
pub(crate) const DURCHSICHTIG: u32 = 0x1_0000;

/// RGB565 mit Platz zwischen den Kanälen: bis 32-mal zu zählen.
fn weit(c: u16) -> u32 {
    let c = u32::from(c);
    (c | c << 16) & 0x07E0_F81F
}

/// Farbe des Punkts `x` in der Zeile `z` eines Bilds der Funktion 65.
fn quellfarbe(z: &[u8], x: usize, bpp: u32, pal: &dyn Fn(usize) -> u32) -> u32 {
    let rgb = |o: usize| u32::from(z[o + 2]) << 16 | u32::from(z[o + 1]) << 8 | u32::from(z[o]);
    match bpp {
        1 => pal(usize::from(z[x / 8] >> (7 - x % 8) & 1)),
        2 => pal(usize::from(z[x / 4] >> (6 - 2 * (x % 4)) & 3)),
        4 => pal(usize::from(z[x / 2] >> (4 - 4 * (x % 2)) & 15)),
        8 => pal(usize::from(z[x])),
        9 => u32::from(z[x]) * 0x01_0101,
        15 => {
            let v = u32::from(u16::from_le_bytes([z[2 * x], z[2 * x + 1]]));
            let (r, g, b) = (v >> 10 & 31, v >> 5 & 31, v & 31);
            (r << 3 | r >> 2) << 16 | (g << 3 | g >> 2) << 8 | (b << 3 | b >> 2)
        }
        24 => rgb(3 * x),
        32 => rgb(4 * x),
        _ => von565(u16::from_le_bytes([z[2 * x], z[2 * x + 1]])),
    }
}

// ------------------------------------------- Z81: glatte Kanten, Schatten

/// Bei einem Massstab über 1 wird hier etwas vergrössert, das nur in
/// logischen Punkten vorliegt. Im Test zählt jede Art: So zeigt sich, was
/// noch nicht in voller Auflösung gezeichnet wird.
#[cfg(debug_assertions)]
const UNSCHARF_ARTEN: [&str; 11] = ["bild", "bild565", "blit32", "deckung", "bild_alpha", "zeile565", "zeile_mischen", "pixel", "setzen565", "mischen565_bei", "mischen_px"];
#[cfg(debug_assertions)]
static UNSCHARF: [core::sync::atomic::AtomicU32; 11] = [const { core::sync::atomic::AtomicU32::new(0) }; 11];

/// Was seit dem letzten Aufruf so vergrössert wurde („bild 3“); gezählt wird
/// nur mit `debug_assertions`, mit `--release` bleibt es leer.
pub fn unscharf_seither() -> Vec<String> {
    #[cfg(debug_assertions)]
    let v = UNSCHARF_ARTEN.iter().zip(&UNSCHARF).map(|(a, n)| (a, n.swap(0, core::sync::atomic::Ordering::Relaxed))).filter(|(_, n)| *n > 0).map(|(a, n)| format!("{a} {n}")).collect();
    #[cfg(not(debug_assertions))]
    let v = Vec::new();
    v
}

#[inline]
fn unscharf(_art: &str) {
    #[cfg(debug_assertions)]
    if let Some(i) = UNSCHARF_ARTEN.iter().position(|a| *a == _art) {
        UNSCHARF[i].fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    }
}

/// Zwei RGB565-Farben mischen: `a` von 32 Teilen `f` über `u`.
#[inline]
pub fn mischen565(u: u16, f: u16, a: u32) -> u16 {
    let breit = |p: u16| (u32::from(p) | u32::from(p) << 16) & 0x07E0_F81F;
    let (u, f) = (breit(u), breit(f));
    let m = u.wrapping_add(f.wrapping_sub(u).wrapping_mul(a) >> 5) & 0x07E0_F81F;
    (m | m >> 16) as u16
}

/// Eine waagrechte Gerade, um `y` unter dem Anfang einer Strecke (`dx`, `dy`):
/// von wo bis wo (ab dem Anfang) liegt sie näher als `r` an der Strecke?
fn strecke_schnitt(y: f32, (dx, dy): (f32, f32), r: f32) -> Option<(f32, f32)> {
    let (mut a, mut b) = (f32::MAX, f32::MIN);
    // die runden Enden
    for (x, y) in [(0.0, y), (dx, y - dy)] {
        if y.abs() < r {
            let w = (r * r - y * y).sqrt();
            (a, b) = (a.min(x - w), b.max(x + w));
        }
    }
    // das Stück dazwischen: neben der Strecke und nicht weiter weg als `r`
    let l2 = dx * dx + dy * dy;
    let zwischen = |m: f32, d: f32, (u, v): (f32, f32)| match d {
        // `m` + x · `d` zwischen `u` und `v`
        0.0 => (u..=v).contains(&m).then_some((f32::MIN, f32::MAX)),
        _ => {
            let (p, q) = ((u - m) / d, (v - m) / d);
            Some((p.min(q), p.max(q)))
        }
    };
    let weit = r * l2.sqrt();
    if l2 > 0.0
        && let (Some(p), Some(q)) = (zwischen(y * dy, dx, (0.0, l2)), zwischen(-y * dx, dy, (-weit, weit)))
        && p.0.max(q.0) < p.1.min(q.1)
    {
        (a, b) = (a.min(p.0.max(q.0)), b.max(p.1.min(q.1)));
    }
    (a < b).then_some((a, b))
}

/// Eine Zeile: `a` von 32 Teilen `quelle` über `ziel`. Z123: zwei Punkte in
/// einem Zug. Achtel kommen ohne Multiplikation aus (Mittelwerte von
/// Mittelwerten statt rund zwanzig Rechenschritten) und dürfen dafür um eine
/// Farbstufe abweichen; alles andere ist je Punkt genau [`mischen565`].
pub fn mischen_zeile(ziel: &mut [u16], quelle: &[u16], a: u32) {
    match a {
        0 => {}
        4 | 8 | 12 | 16 | 20 | 24 | 28 => zeile_achtel(ziel, quelle, a / 4),
        32.. => {
            let n = ziel.len().min(quelle.len());
            ziel[..n].copy_from_slice(&quelle[..n]);
        }
        _ => zeile(ziel, quelle, |u, f| mischen_paar(u, f, a)),
    }
}

/// Wie [`mischen_zeile`], aber auch bei Achteln je Punkt genau
/// [`mischen565`].
pub fn mischen_zeile_genau(ziel: &mut [u16], quelle: &[u16], a: u32) {
    let laenge = ziel.len().min(quelle.len());
    let (ziel, quelle) = (&mut ziel[..laenge], &quelle[..laenge]);
    let Some((kopf, rest)) = gruppen_teilen(ziel.as_ptr(), quelle.as_ptr(), laenge) else { return zeile_anteil(ziel, quelle, a) };
    let ende = laenge - rest;
    zeile_anteil(&mut ziel[..kopf], &quelle[..kopf], a);
    (crate::glas::vektor().anteil)(Acht::gruppen_mut(&mut ziel[kopf..ende]), Acht::gruppen(&quelle[kopf..ende]), a);
    zeile_anteil(&mut ziel[ende..], &quelle[ende..], a);
}

/// [`mischen_zeile_genau`] ohne Vektorbefehle.
pub(crate) fn zeile_anteil(ziel: &mut [u16], quelle: &[u16], a: u32) {
    zeile(ziel, quelle, |u, f| mischen_paar(u, f, a.min(32)));
}

/// Dasselbe Ergebnis wie `mischen_zeile(unten, ziel, a)`, aber in `ziel`: Was
/// dort steht, liegt mit `a` von 32 Teilen über `unten`.
pub fn mischen_zeile_ueber(ziel: &mut [u16], unten: &[u16], a: u32) {
    match a {
        0 => {
            let n = ziel.len().min(unten.len());
            ziel[..n].copy_from_slice(&unten[..n]);
        }
        // (die Mittelwerte sind dieselben, wenn beide Seiten tauschen)
        4 | 8 | 12 | 16 | 20 | 24 | 28 => zeile_achtel(ziel, unten, 8 - a / 4),
        32.. => {}
        _ => zeile(ziel, unten, |f, u| mischen_paar(u, f, a)),
    }
}

/// Wie eine Zeile von `laenge` Punkten für Achtergruppen zu teilen ist: so
/// viele Punkte davor und so viele danach. None, wenn es sich nicht lohnt
/// oder `p` und `q` verschieden im Speicher liegen.
pub(crate) fn gruppen_teilen(p: *const u16, q: *const u16, laenge: usize) -> Option<(usize, usize)> {
    gruppen_teilen_ab(p, q, laenge, 2)
}

/// [`gruppen_teilen`], wenn es sich schon ab `gruppen` Achtergruppen lohnt.
#[inline]
pub(crate) fn gruppen_teilen_ab(p: *const u16, q: *const u16, laenge: usize, gruppen: usize) -> Option<(usize, usize)> {
    let rest = |p: *const u16| (p as usize % 16) / 2;
    let kopf = (8 - rest(p)) % 8;
    (rest(p) == rest(q) && laenge >= kopf + 8 * gruppen).then(|| (kopf, (laenge - kopf) % 8))
}

/// `n` Achtel `quelle` über `ziel`; in Achtergruppen, wo beide gleich im
/// Speicher liegen (Kacheln des Compositors).
fn zeile_achtel(ziel: &mut [u16], quelle: &[u16], n: u32) {
    let laenge = ziel.len().min(quelle.len());
    let (ziel, quelle) = (&mut ziel[..laenge], &quelle[..laenge]);
    let Some((kopf, rest)) = gruppen_teilen(ziel.as_ptr(), quelle.as_ptr(), laenge) else { return zeile_einzeln(ziel, quelle, n) };
    let ende = laenge - rest;
    zeile_einzeln(&mut ziel[..kopf], &quelle[..kopf], n);
    let gruppen = (ende - kopf) / 8;
    (crate::glas::vektor().mischen)(Acht::gruppen_mut(&mut ziel[kopf..ende]), Acht::gruppen(&quelle[kopf..ende]), (gruppen, gruppen, 1), n);
    zeile_einzeln(&mut ziel[ende..], &quelle[ende..], n);
}

/// Dasselbe wie [`mischen_zeile`] für ein ganzes Feld: `zeilen` Zeilen zu `b`
/// Punkten, jede `breit` Punkte nach der vorigen, in beiden Bildern gleich.
/// So kostet eine Zeile nur noch das Rechnen, nicht jedes Mal den Weg dahin.
pub(crate) fn mischen_feld(ziel: &mut [u16], quelle: &[u16], breit: usize, b: usize, zeilen: usize, a: u32) {
    if zeilen == 0 || b == 0 || a == 0 {
        return;
    }
    let bis = (zeilen - 1) * breit + b;
    let (ziel, quelle) = (&mut ziel[..bis], &quelle[..bis]);
    let teilen = if matches!(a, 4 | 8 | 12 | 16 | 20 | 24 | 28) && breit.is_multiple_of(8) { gruppen_teilen(ziel.as_ptr(), quelle.as_ptr(), b) } else { None };
    let Some((kopf, rest)) = teilen else {
        for (z, q) in ziel.chunks_mut(breit).zip(quelle.chunks(breit)) {
            mischen_zeile(&mut z[..b], &q[..b], a);
        }
        return;
    };
    if kopf + rest > 0 {
        for (z, q) in ziel.chunks_mut(breit).zip(quelle.chunks(breit)) {
            zeile_einzeln(&mut z[..kopf], &q[..kopf], a / 4);
            zeile_einzeln(&mut z[b - rest..b], &q[b - rest..b], a / 4);
        }
    }
    let r = kopf..bis - rest;
    (crate::glas::vektor().mischen)(Acht::gruppen_mut(&mut ziel[r.clone()]), Acht::gruppen(&quelle[r]), (breit / 8, (b - kopf - rest) / 8, zeilen), a / 4);
}

pub(crate) fn zeile_einzeln(ziel: &mut [u16], quelle: &[u16], n: u32) {
    match n {
        1 => zeile(ziel, quelle, achtel::<1>),
        2 => zeile(ziel, quelle, achtel::<2>),
        3 => zeile(ziel, quelle, achtel::<3>),
        4 => zeile(ziel, quelle, achtel::<4>),
        5 => zeile(ziel, quelle, achtel::<5>),
        6 => zeile(ziel, quelle, achtel::<6>),
        _ => zeile(ziel, quelle, achtel::<7>),
    }
}

/// `N` Achtel `f` über `u`, zwei Punkte: Mittelwerte je Farbanteil (dessen
/// unterstes Bit nicht in den nächsten rutscht), abwechselnd ab- und
/// aufgerundet, damit das Bild beim Überblenden nicht dunkler wird.
#[inline(always)]
fn achtel<const N: u32>(u: u32, f: u32) -> u32 {
    let ab = |a: u32, b: u32| (a & b).wrapping_add(((a ^ b) & 0xF7DE_F7DE) >> 1);
    let auf = |a: u32, b: u32| (a | b).wrapping_sub(((a ^ b) & 0xF7DE_F7DE) >> 1);
    match N {
        1 => ab(auf(ab(u, f), u), u),
        2 => auf(ab(u, f), u),
        3 => ab(auf(ab(u, f), f), u),
        4 => ab(u, f),
        5 => ab(auf(ab(u, f), u), f),
        6 => auf(ab(u, f), f),
        _ => ab(auf(ab(u, f), f), f),
    }
}

/// [`mischen565`] für zwei Punkte: Die sechs Farbanteile liegen abwechselnd in
/// zwei Hälften mit Platz für das Produkt.
#[inline(always)]
fn mischen_paar(u: u32, f: u32, a: u32) -> u32 {
    const M1: u32 = 0x07E0_F81F;
    const M2: u32 = 0xF81F_07E0;
    let (u1, f1) = (u & M1, f & M1);
    let (u2, f2) = ((u & M2) >> 5, (f & M2) >> 5);
    let m1 = u1.wrapping_add(f1.wrapping_sub(u1).wrapping_mul(a) >> 5) & M1;
    let m2 = (u2 << 5).wrapping_add(f2.wrapping_sub(u2).wrapping_mul(a)) & M2;
    m1 | m2
}

/// Eine Farbe mit `a` von 32 Teilen über viele Zeilen, je Punkt genau
/// [`mischen565`]: lange Stücke mit den Vektorbefehlen.
struct Farbband {
    c: u16,
    a: u32,
    gruppen: [Acht; Farbband::GRUPPEN],
}

impl Farbband {
    const GRUPPEN: usize = 8;

    fn neu(c: u16, a: u32) -> Farbband {
        Farbband { c, a, gruppen: [Acht([c as i16; 8]); Farbband::GRUPPEN] }
    }

    fn zeile(&self, ziel: &mut [u16]) {
        if self.a >= 32 {
            return ziel.fill(self.c);
        }
        let vorn = (8 - (ziel.as_ptr() as usize % 16) / 2) % 8;
        // (für zwei Gruppen lohnt der Weg dorthin nicht)
        if ziel.len() < vorn + 24 {
            return farbzeile(ziel, self.c, self.a);
        }
        let (vorn, rest) = ziel.split_at_mut(vorn);
        let (mitte, hinten) = rest.split_at_mut(rest.len() & !7);
        farbzeile(vorn, self.c, self.a);
        let anteil = crate::glas::vektor().anteil;
        Acht::gruppen_mut(mitte).chunks_mut(Farbband::GRUPPEN).for_each(|z| anteil(z, &self.gruppen[..z.len()], self.a));
        farbzeile(hinten, self.c, self.a);
    }
}

/// Eine Farbe mit `a` von 32 Teilen über eine Zeile, zwei Punkte in einem Zug.
fn farbzeile(ziel: &mut [u16], c: u16, a: u32) {
    let paar = u32::from(c) << 16 | u32::from(c);
    // SAFETY: Zwei u16 nebeneinander sind immer ein gültiges u32.
    let (kopf, mitte, ende) = unsafe { ziel.align_to_mut::<u32>() };
    kopf.iter_mut().chain(ende).for_each(|p| *p = mischen565(*p, c, a));
    mitte.iter_mut().for_each(|p| *p = mischen_paar(*p, paar, a));
}

/// `paar(ziel, quelle)` auf je zwei Punkte zugleich anwenden, einzelne am Rand
/// doppelt belegt.
#[inline(always)]
fn zeile(ziel: &mut [u16], quelle: &[u16], paar: impl Fn(u32, u32) -> u32) {
    let n = ziel.len().min(quelle.len());
    let (ziel, quelle) = (&mut ziel[..n], &quelle[..n]);
    // SAFETY: Zwei u16 nebeneinander sind immer ein gültiges u32.
    let (kopf, mitte, ende) = unsafe { ziel.align_to_mut::<u32>() };
    let (qk, rest) = quelle.split_at(kopf.len());
    let (qm, qe) = rest.split_at(mitte.len() * 2);
    for (p, q) in kopf.iter_mut().zip(qk).chain(ende.iter_mut().zip(qe)) {
        *p = paar(u32::from(*p), u32::from(*q)) as u16;
    }
    // SAFETY: wie oben
    match unsafe { qm.align_to::<u32>() } {
        ([], q, []) => {
            for (p, q) in mitte.iter_mut().zip(q) {
                *p = paar(*p, *q);
            }
        }
        // die Quelle beginnt um einen Punkt versetzt
        _ => {
            for (p, q) in mitte.iter_mut().zip(qm.chunks_exact(2)) {
                *p = paar(*p, u32::from(q[0]) | u32::from(q[1]) << 16);
            }
        }
    }
}

/// Radien der vier Ecken: oben links, oben rechts, unten rechts, unten links.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Ecken {
    pub ol: i32,
    pub or: i32,
    pub ur: i32,
    pub ul: i32,
}

impl Ecken {
    pub const fn rund(r: i32) -> Ecken {
        Ecken { ol: r, or: r, ur: r, ul: r }
    }
    /// Federform, das Zeichen der Oberfläche: oben links und unten rechts
    /// gross, die beiden anderen Ecken klein.
    pub const fn feder(gross: i32, klein: i32) -> Ecken {
        Ecken { ol: gross, or: klein, ur: gross, ul: klein }
    }
    pub const fn oben(self) -> Ecken {
        Ecken { ur: 0, ul: 0, ..self }
    }
    pub fn kleiner(self, n: i32) -> Ecken {
        let k = |r: i32| (r - n).max(0);
        Ecken { ol: k(self.ol), or: k(self.or), ur: k(self.ur), ul: k(self.ul) }
    }
    pub fn max(self) -> i32 {
        self.ol.max(self.or).max(self.ur).max(self.ul)
    }
    /// So verkleinert, dass sich keine zwei Ecken einer Seite überschneiden.
    fn passend(self, w: i32, h: i32) -> Ecken {
        let teil = |a: i32, b: i32, n: i32| if a + b > n && a + b > 0 { n.max(0) as f32 / (a + b) as f32 } else { 1.0 };
        let f = teil(self.ol, self.or, w).min(teil(self.ul, self.ur, w)).min(teil(self.ol, self.ul, h)).min(teil(self.or, self.ur, h));
        if f >= 1.0 {
            return self;
        }
        let k = |r: i32| (r as f32 * f) as i32;
        Ecken { ol: k(self.ol), or: k(self.or), ur: k(self.ur), ul: k(self.ul) }
    }
}

/// Deckung (0–32) eines Bildpunkts in der Ecke eines runden Rechtecks:
/// `dx`, `dy` = Abstand des Punkts von den Kanten, `r` = Radius. Gerechnet
/// mit der Punktmitte gegen den Kreis, also eine Kante von einem Punkt
/// Breite.
#[inline]
pub fn eckendeckung(dx: i32, dy: i32, r: i32) -> u32 {
    if dx >= r || dy >= r {
        return 32;
    }
    let (x, y) = ((r - dx) as f32 - 0.5, (r - dy) as f32 - 0.5);
    let d = r as f32 + 0.5 - (x * x + y * y).sqrt();
    (d.clamp(0.0, 1.0) * 32.0 + 0.5) as u32
}

/// Spalten einer Ecke, zwischen denen [`eckendeckung`] nachzusehen lohnt:
/// davor deckt sie nichts, dahinter alles (jeweils ohne Knausern gerechnet).
pub fn eckensaum(dy: i32, r: i32) -> (i32, i32) {
    if dy >= r {
        return (0, 0);
    }
    let (r_, y) = (r as f32, (r - dy) as f32 - 0.5);
    let bei = |k: f32| r_ - 0.5 - (k * k - y * y).max(0.0).sqrt();
    ((bei(r_ + 0.5) as i32 - 1).max(0), (bei(r_ - 0.5) as i32 + 2).min(r))
}

/// Gerätepunkt `u` von `n` in einem Bild aus `m` Punkten: Punkt davor und
/// Rest in 256steln (Mitten auf Mitten).
fn stelle(u: i32, n: i32, m: i32) -> (i32, u32) {
    let s = ((2 * u + 1) * m * 128 / n.max(1) - 128).max(0);
    (s >> 8, (s & 255) as u32)
}

/// Zwei Farben 0xAARRGGBB, `f` von 256 Teilen `b`; die Farben zählen mit
/// ihrer Deckung (durchsichtige Punkte färben die Kante nicht).
fn zwischen(a: u32, b: u32, f: u32) -> u32 {
    let (ga, gb) = ((a >> 24) * (256 - f), (b >> 24) * f);
    let d = ga + gb;
    if d == 0 {
        return 0;
    }
    let k = |s: u32| (((a >> s & 255) * ga + (b >> s & 255) * gb + d / 2) / d) << s;
    (d + 128) >> 8 << 24 | k(16) | k(8) | k(0)
}

impl Zeichner<'_> {
    /// Fläche mit 4 Bit Deckung je Punkt einfärben (geglättete Schrift,
    /// einfarbige Symbole); Zeilen von `px` auf Byte gerundet.
    pub fn deckung(&mut self, x: i32, y: i32, b: i32, h: i32, px: &[u8], farbe: u16) {
        if !self.p.mass.eins() {
            unscharf("deckung");
            let zb = (b.max(0) as usize).div_ceil(2);
            for (k, q) in (0..h).zip(px.chunks_exact(zb.max(1))) {
                for i in 0..b {
                    let a = u32::from(q[i as usize / 2] >> (4 * (i & 1)) & 15);
                    if a != 0 {
                        self.mischen565_bei(x + i, y + k, farbe, (a * 32 + 7) / 15);
                    }
                }
            }
            return;
        }
        let r = self.sichtbar(x, y, b, h);
        if r.leer() {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(r);
        let zb = (b as usize).div_ceil(2);
        let (ab, n) = ((r.x0 - x - self.ox) as usize, (r.x1 - r.x0) as usize);
        let punkt = |p: &mut u16, a: u8| match a {
            0 => {}
            15 => *p = farbe,
            _ => *p = mischen565(*p, farbe, (u32::from(a) * 32 + 7) / 15),
        };
        for yy in r.y0..r.y1 {
            let q = &px[(yy - y - self.oy) as usize * zb..][..zb];
            let (vorn, rest) = self.p.px[yy as usize * self.p.w + r.x0 as usize..][..n].split_at_mut(ab & 1);
            vorn.iter_mut().for_each(|p| punkt(p, q[ab / 2] >> 4));
            for (ziel, q) in rest.chunks_mut(8).zip(q[ab.div_ceil(2)..].chunks(4)) {
                // acht Punkte auf einmal: Meist decken sie nichts oder ganz
                match q.first_chunk().filter(|_| ziel.len() == 8).map(|q| u32::from_ne_bytes(*q)) {
                    Some(0) => continue,
                    Some(u32::MAX) => ziel.fill(farbe),
                    _ => {
                        for (zwei, &q) in ziel.chunks_mut(2).zip(q).filter(|(_, q)| **q != 0) {
                            zwei.iter_mut().zip([q & 15, q >> 4]).for_each(|(p, a)| punkt(p, a));
                        }
                    }
                }
            }
        }
    }

    /// Bildpunkt zu `d`/32 behalten, den Rest aus `unten` (Z81, Fensterecken).
    pub fn mischen_px(&mut self, x: i32, y: i32, unten: u16, d: u32) {
        if !self.p.mass.eins() {
            unscharf("mischen_px");
            return self.geraet(|g, l| {
                let (gx, gy, w, h) = l.kasten(x, y, 1, 1);
                (0..w * h).for_each(|k| g.mischen_px(gx + k % w, gy + k / w, unten, d));
            });
        }
        if let Some(i) = self.index(x, y) {
            self.p.px[i] = mischen565(unten, self.p.px[i], d);
        }
    }

    /// Bildpunkt setzen (Farbe schon in RGB565).
    pub fn setzen565(&mut self, x: i32, y: i32, c: u16) {
        if !self.p.mass.eins() {
            unscharf("setzen565");
            return self.fuellen565(x, y, 1, 1, c);
        }
        if let Some(i) = self.index(x, y) {
            self.p.px[i] = c;
            self.merke(x, y, 1, 1);
        }
    }

    /// Bildpunkt mit `a`/32 Deckung über den Grund legen.
    pub fn mischen565_bei(&mut self, x: i32, y: i32, c: u16, a: u32) {
        if !self.p.mass.eins() {
            unscharf("mischen565_bei");
            return self.geraet(|g, l| {
                let (gx, gy, w, h) = l.kasten(x, y, 1, 1);
                (0..w * h).for_each(|k| g.mischen565_bei(gx + k % w, gy + k / w, c, a));
            });
        }
        if let Some(i) = self.index(x, y) {
            self.p.px[i] = if a >= 32 { c } else { mischen565(self.p.px[i], c, a) };
            self.merke(x, y, 1, 1);
        }
    }

    /// Rechteck mit `a`/32 Deckung über den Grund legen.
    pub fn schleier(&mut self, x: i32, y: i32, w: i32, h: i32, farbe: u32, a: u32) {
        if !self.p.mass.eins() {
            return self.geraet(|g, l| {
                let (x, y, w, h) = l.kasten(x, y, w, h);
                g.schleier(x, y, w, h, farbe, a)
            });
        }
        let r = self.sichtbar(x, y, w, h);
        if r.leer() || a == 0 {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(r);
        let band = Farbband::neu(zu565(farbe), a);
        for yy in r.y0..r.y1 {
            let z = yy as usize * self.p.w;
            band.zeile(&mut self.p.px[z + r.x0 as usize..z + r.x1 as usize]);
        }
    }

    /// Kasten mit runden Ecken: je Zeile eine Farbe (`farbe(zeile)`), Kanten
    /// geglättet, insgesamt `a`/32 deckend.
    #[allow(clippy::too_many_arguments)]
    pub fn rund_mit(&mut self, x: i32, y: i32, w: i32, h: i32, e: Ecken, a: u32, farbe: &dyn Fn(i32) -> u16) {
        if !self.p.mass.eins() {
            return self.geraet(|g, l| {
                let (gx, gy, w, h) = l.kasten(x, y, w, h);
                let e = Ecken { ol: l.l(e.ol), or: l.l(e.or), ul: l.l(e.ul), ur: l.l(e.ur) };
                let oben = l.mass.kante(l.oy) + gy;
                g.rund_mit(gx, gy, w, h, e, a, &|v| farbe(l.mass.logisch(oben + v) - l.oy - y));
            });
        }
        let s = self.sichtbar(x, y, w, h);
        if s.leer() || a == 0 {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(s);
        let e = e.passend(w, h);
        let (x0, y0) = (x + self.ox, y + self.oy);
        let mut band = Farbband::neu(farbe(s.y0 - y0), a);
        let mut wie_links = [0u8; 48];
        for yy in s.y0..s.y1 {
            let v = yy - y0;
            let c = farbe(v);
            if c != band.c {
                band = Farbband::neu(c, a);
            }
            // Radius und Abstand zur Kante links und rechts in dieser Zeile
            let (rl, dl) = if v < e.ol { (e.ol, v) } else if h - 1 - v < e.ul { (e.ul, h - 1 - v) } else { (0, 0) };
            let (rr, dr) = if v < e.or { (e.or, v) } else if h - 1 - v < e.ur { (e.ur, h - 1 - v) } else { (0, 0) };
            let zeile = &mut self.p.px[yy as usize * self.p.w..][..self.p.w];
            // links die Rundung (davor deckt sie nichts, dahinter ist sie
            // voll), die Mitte am Stück, rechts die Rundung
            let ((l0, l1), (r0, r1)) = (eckensaum(dl, rl), eckensaum(dr, rr));
            // (ist die Rundung rechts dieselbe, zählt dort, was hier schon
            // gerechnet ist: Die Wurzeln sind das Teure daran)
            let gleich = (rl, dl) == (rr, dr) && x0 + l0 >= s.x0 && x0 + l1 <= s.x1 && l1 - l0 <= 48;
            for xx in (x0 + l0).max(s.x0)..(x0 + l1).min(s.x1) {
                let p = &mut zeile[xx as usize];
                let d = eckendeckung(xx - x0, dl, rl) * a.min(32) / 32;
                *p = mischen565(*p, c, d);
                if gleich {
                    wie_links[(xx - x0 - l0) as usize] = d as u8;
                }
            }
            let (m0, m1) = ((x0 + l1).max(s.x0), (x0 + w - r1).min(s.x1));
            if m1 > m0 {
                band.zeile(&mut zeile[m0 as usize..m1 as usize]);
            }
            for xx in (x0 + w - r1).max(s.x0)..(x0 + w - r0).min(s.x1) {
                let (p, u) = (&mut zeile[xx as usize], x0 + w - 1 - xx);
                let d = if gleich { wie_links[(u - r0) as usize].into() } else { eckendeckung(u, dr, rr) * a.min(32) / 32 };
                *p = mischen565(*p, c, d);
            }
        }
    }

    /// Kasten mit runden Ecken (`r`), Verlauf von `oben` nach `unten`,
    /// gerastert: mit einer Farbe je Zeile sind die 32 Stufen von RGB565 als
    /// Streifen zu sehen. Kaum teurer als [`Self::rund_mit`]: je Zeile vier
    /// Farben, die sich wiederholen. Das Raster beginnt an der Ecke des
    /// Kastens: So sieht er überall gleich aus und flimmert beim Rollen nicht.
    pub fn verlauf(&mut self, (x, y, w, h): (i32, i32, i32, i32), r: i32, oben: u32, unten: u32) {
        if !self.p.mass.eins() {
            return self.geraet(|g, l| g.verlauf(l.kasten(x, y, w, h), l.l(r), oben, unten));
        }
        let s = self.sichtbar(x, y, w, h);
        if s.leer() {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(s);
        let r = r.min(w / 2).min(h / 2);
        let (x0, y0) = (x + self.ox, y + self.oy);
        for yy in s.y0..s.y1 {
            let v = yy - y0;
            let k = |s: u32| {
                let (a, b) = ((oben >> s & 255) as i32, (unten >> s & 255) as i32);
                a + (b - a) * v / h.max(1)
            };
            let (rot, gruen, blau) = (k(16), k(8), k(0));
            let muster: [u16; 4] = core::array::from_fn(|i| crate::glas::raster565(rot, gruen, blau, i as i32, v));
            let zeile = &mut self.p.px[yy as usize * self.p.w..][..self.p.w];
            let ecke = v.min(h - 1 - v);
            let (leer, voll) = eckensaum(ecke, r);
            for xx in (x0 + leer).max(s.x0)..(x0 + w - leer).min(s.x1) {
                let rand = (xx - x0).min(x0 + w - 1 - xx);
                let c = muster[((xx - x0) & 3) as usize];
                let p = &mut zeile[xx as usize];
                *p = if rand < voll { mischen565(*p, c, eckendeckung(rand, ecke, r)) } else { c };
            }
        }
    }

    /// Rahmen mit runden Ecken (`r` aussen), `dicke` Punkte; innen bleibt
    /// alles, wie es ist.
    pub fn ring(&mut self, (x, y, w, h): (i32, i32, i32, i32), r: i32, dicke: i32, farbe: u32) {
        if !self.p.mass.eins() {
            return self.geraet(|g, l| g.ring(l.kasten(x, y, w, h), l.l(r), l.l(dicke).max(1), farbe));
        }
        let s = self.sichtbar(x, y, w, h);
        if s.leer() {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(s);
        let c = zu565(farbe);
        let r = r.min(w / 2).min(h / 2);
        let (x0, y0, innen) = (x + self.ox, y + self.oy, (r - dicke).max(0));
        for yy in s.y0..s.y1 {
            let v = (yy - y0).min(y0 + h - 1 - yy);
            // die beiden Ränder, in der Mitte nur oben und unten etwas
            let band = r.max(dicke).min(w - w / 2);
            if v < dicke {
                let (a, b) = ((x0 + band).max(s.x0), (x0 + w - band).min(s.x1));
                if b > a {
                    self.p.px[yy as usize * self.p.w..][a as usize..b as usize].fill(c);
                }
            }
            let band = if v < r.max(dicke) { band } else { dicke.min(band) };
            for xx in (s.x0..(x0 + band).min(s.x1)).chain((x0 + w - band).max(x0 + band).max(s.x0)..s.x1) {
                let u = (xx - x0).min(x0 + w - 1 - xx);
                let drin = if u < dicke || v < dicke { 0 } else { eckendeckung(u - dicke, v - dicke, innen) };
                let a = eckendeckung(u, v, r).saturating_sub(drin);
                if a > 0 {
                    let p = &mut self.p.px[yy as usize * self.p.w + xx as usize];
                    *p = mischen565(*p, c, a);
                }
            }
        }
    }

    /// Kasten mit runden Ecken in einer Farbe.
    pub fn rund(&mut self, x: i32, y: i32, w: i32, h: i32, e: Ecken, farbe: u32) {
        let c = zu565(farbe);
        self.rund_mit(x, y, w, h, e, 32, &|_| c);
    }

    /// Kasten mit runden Ecken und 1 Punkt Rand.
    pub fn rund_rand(&mut self, x: i32, y: i32, w: i32, h: i32, e: Ecken, flaeche: u32, rand: u32) {
        if !self.p.mass.eins() {
            // der Rand ist auf allen Seiten gleich dick
            return self.geraet(|g, l| {
                let (x, y, w, h) = l.kasten(x, y, w, h);
                let e = Ecken { ol: l.l(e.ol), or: l.l(e.or), ul: l.l(e.ul), ur: l.l(e.ur) };
                g.rand_und_flaeche((x, y, w, h), e, l.l(1), flaeche, rand);
            });
        }
        self.rand_und_flaeche((x, y, w, h), e, 1, flaeche, rand);
    }

    fn rand_und_flaeche(&mut self, (x, y, w, h): (i32, i32, i32, i32), e: Ecken, d: i32, flaeche: u32, rand: u32) {
        // zwischen den Ecken nur links und rechts ein Strich: Was unter der
        // Fläche läge, wäre doppelt gemalt
        let (oben, unten) = (e.ol.max(e.or).max(d), e.ul.max(e.ur).max(d));
        let mitte = h - oben - unten;
        if mitte > 0 && w > 2 * d {
            self.nur((x, y, w, oben), |g| g.rund(x, y, w, h, e, rand));
            self.nur((x, y + h - unten, w, unten), |g| g.rund(x, y, w, h, e, rand));
            for x in [x, x + w - d] {
                self.rund(x, y + oben, d, mitte, Ecken::default(), rand);
            }
        } else {
            self.rund(x, y, w, h, e, rand);
        }
        self.rund(x + d, y + d, w - 2 * d, h - 2 * d, e.kleiner(d), flaeche);
    }

    /// Reihe ab (x, y) lesen; was nicht zu sehen ist, bleibt in `aus` stehen.
    pub fn zeile_lesen(&self, x: i32, y: i32, aus: &mut [u16]) {
        if !self.p.mass.eins() {
            let s = self.sichtbar(x, y, aus.len() as i32, 1);
            return (0i32..).zip(aus).for_each(|(i, p)| {
                if !s.leer() && (s.x0..s.x1).contains(&(x + i + self.ox)) {
                    *p = zu565(self.lesen(x + i, y));
                }
            });
        }
        let s = self.sichtbar(x, y, aus.len() as i32, 1);
        if !s.leer() {
            let (ab, q) = ((s.x0 - self.ox - x) as usize, s.y0 as usize * self.p.w + s.x0 as usize);
            let n = (s.x1 - s.x0) as usize;
            aus[ab..ab + n].copy_from_slice(&self.p.px[q..q + n]);
        }
    }

    /// Ausschnitt ab (x, y) in den Puffer `aus` holen, Punkt für Punkt; was
    /// nicht zu sehen ist, bleibt darin stehen.
    pub fn lesen_in(&mut self, x: i32, y: i32, aus: &mut Puffer) {
        let b = aus.gw();
        self.geraet(|g, l| {
            let (gx, gy) = (l.x(x), l.y(y));
            (gy..).zip(aus.px.chunks_exact_mut(b.max(1))).for_each(|(j, zeile)| g.zeile_lesen(gx, j, zeile));
        });
    }

    /// Was in `x, y, w, h` steht, um `weg` verschieben (nur Gerätepunkte). Der
    /// Streifen, von dem es wegrückt, bleibt stehen. `false`: Das Rechteck
    /// ist nicht ganz zu sehen, nichts ist geschehen.
    pub fn verschieben(&mut self, (x, y, w, h): (i32, i32, i32, i32), (dx, dy): (i32, i32)) -> bool {
        let s = self.sichtbar(x, y, w, h);
        if !self.p.mass.eins() || (s.x1 - s.x0, s.y1 - s.y0) != (w, h) {
            return false;
        }
        self.beruehrt = self.beruehrt.vereinigung(s);
        let n = (w - dx.abs()).max(0) as usize;
        let (von, nach) = ((s.x0 - dx.min(0)) as usize, (s.x0 + dx.max(0)) as usize);
        let (ab, bis) = (s.y0 + dy.max(0), s.y1 + dy.min(0));
        for i in 0..bis - ab {
            // nie über eine Reihe, die noch gebraucht wird
            let y = if dy > 0 { bis - 1 - i } else { ab + i };
            let quelle = (y - dy) as usize * self.p.w + von;
            self.p.px.copy_within(quelle..quelle + n, y as usize * self.p.w + nach);
        }
        true
    }

    /// Reihe `px` ab (x, y) mit `a`/32 Deckung über das legen, was dort steht.
    pub fn zeile_mischen(&mut self, x: i32, y: i32, px: &[u16], a: u32) {
        if !self.p.mass.eins() {
            unscharf("zeile_mischen");
            return (0i32..).zip(px).for_each(|(i, &c)| self.mischen565_bei(x + i, y, c, a.min(32)));
        }
        let s = self.sichtbar(x, y, px.len() as i32, 1);
        if s.leer() || a == 0 {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(s);
        let (ab, ziel) = ((s.x0 - self.ox - x) as usize, s.y0 as usize * self.p.w + s.x0 as usize);
        let n = (s.x1 - s.x0) as usize;
        mischen_zeile_genau(&mut self.p.px[ziel..ziel + n], &px[ab..ab + n], a);
    }

    /// Reihe fertiger Bildpunkte ab (x, y).
    pub fn zeile565(&mut self, x: i32, y: i32, px: &[u16]) {
        if !self.p.mass.eins() {
            unscharf("zeile565");
            return (0i32..).zip(px).for_each(|(i, &c)| self.fuellen565(x + i, y, 1, 1, c));
        }
        let s = self.sichtbar(x, y, px.len() as i32, 1);
        if s.leer() {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(s);
        let ab = (s.x0 - self.ox - x) as usize;
        let ziel = s.y0 as usize * self.p.w + s.x0 as usize;
        let n = (s.x1 - s.x0) as usize;
        self.p.px[ziel..ziel + n].copy_from_slice(&px[ab..ab + n]);
    }

    /// Bild `px` an (x, y), Ecken mit Radius `r` geglättet. `w` ist die
    /// logische Breite; das Bild selbst besteht aus Gerätepunkten
    /// ([`Mass::laenge`] von `w` breit).
    pub fn bild_rund(&mut self, x: i32, y: i32, w: i32, px: &[u16], r: i32) {
        if !self.p.mass.eins() {
            return self.geraet(|g, l| g.bild_rund(l.x(x), l.y(y), l.l(w), px, l.l(r)));
        }
        if w <= 0 {
            return;
        }
        let h = px.len() as i32 / w;
        for (j, zeile) in (0..h).zip(px.chunks_exact(w as usize)) {
            let dy = j.min(h - 1 - j);
            if dy >= r {
                self.zeile565(x, y + j, zeile);
                continue;
            }
            // zwischen den Rundungen am Stück, davor deckt nichts
            let (leer, voll) = eckensaum(dy, r);
            let (leer, ecke) = (leer.min(w / 2), voll.min(w / 2));
            self.zeile565(x + ecke, y + j, &zeile[ecke as usize..(w - ecke) as usize]);
            for i in (leer..ecke).chain(w - ecke..w - leer) {
                self.mischen565_bei(x + i, y + j, zeile[i as usize], eckendeckung(i.min(w - 1 - i), dy, r));
            }
        }
    }

    /// Puffer im Massstab des Ziels an (x, y), Ecken mit Radius `r`.
    pub fn puffer_rund(&mut self, q: &Puffer, x: i32, y: i32, r: i32) {
        self.geraet(|g, l| g.bild_rund(l.x(x), l.y(y), q.gw() as i32, &q.px, l.l(r)));
    }

    /// Bild aus Gerätepunkten mit Alpha, die linke obere Ecke bei (x, y).
    pub fn bild_geraet(&mut self, px: &[u32], b: i32, h: i32, x: i32, y: i32) {
        self.geraet(|g, l| g.bild_alpha(px, b, h, l.x(x), l.y(y)));
    }

    /// Bild aus Gerätepunkten mit Alpha, mittig um (cx, cy).
    pub fn bild_mitte(&mut self, px: &[u32], b: i32, h: i32, cx: i32, cy: i32) {
        self.geraet(|g, l| g.bild_alpha(px, b, h, l.x(cx) - b / 2, l.y(cy) - h / 2));
    }

    /// Bild mit Alpha (0xAARRGGBB, `b` breit) über den Grund mischen.
    pub fn bild_alpha(&mut self, px: &[u32], b: i32, h: i32, x: i32, y: i32) {
        if !self.p.mass.eins() {
            unscharf("bild_alpha");
            return self.bild_alpha_gross(px, b, h, x, y);
        }
        let r = self.sichtbar(x, y, b, h);
        if r.leer() || px.len() < (b * h) as usize {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(r);
        let (x0, y0) = (x + self.ox, y + self.oy);
        for yy in r.y0..r.y1 {
            let q = &px[((yy - y0) * b) as usize..][..b as usize];
            let ziel = &mut self.p.px[yy as usize * self.p.w..][..self.p.w];
            for xx in r.x0..r.x1 {
                let c = q[(xx - x0) as usize];
                match c >> 24 {
                    0 => {}
                    255 => ziel[xx as usize] = zu565(c),
                    a => {
                        // in voller Tiefe mischen: feine Kanten der Symbole
                        // (Rot und Blau zusammen; a auf 256 gestreckt)
                        let u = von565(ziel[xx as usize]);
                        let a = a + (a >> 7);
                        let rb = ((c & 0xFF_00FF) * a + (u & 0xFF_00FF) * (256 - a) + 0x80_0080) >> 8 & 0xFF_00FF;
                        let g = ((c & 0xFF00) * a + (u & 0xFF00) * (256 - a) + 0x8000) >> 8 & 0xFF00;
                        ziel[xx as usize] = zu565(rb | g);
                    }
                }
            }
        }
    }

    /// Bild aus logischen Punkten im Massstab des Puffers: zwischen den
    /// Punkten gemittelt (Symbole, die es nur in einer Grösse gibt).
    fn bild_alpha_gross(&mut self, px: &[u32], b: i32, h: i32, x: i32, y: i32) {
        if b <= 0 || h <= 0 || px.len() < (b * h) as usize {
            return;
        }
        self.geraet(|g, l| {
            let (gx, gy, gb, gh) = l.kasten(x, y, b, h);
            let mut reihe = vec![0u32; gb.max(0) as usize];
            for v in 0..gh {
                let (y0, fy) = stelle(v, gh, h);
                for (u, p) in (0..).zip(&mut reihe) {
                    let (x0, fx) = stelle(u, gb, b);
                    let q = |i: i32, j: i32| px[((y0 + j).min(h - 1) * b + (x0 + i).min(b - 1)) as usize];
                    *p = zwischen(zwischen(q(0, 0), q(1, 0), fx), zwischen(q(0, 1), q(1, 1), fx), fy);
                }
                g.bild_alpha(&reihe, gb, 1, gx, gy + v);
            }
        });
    }

    /// Strich mit runden Enden, geglättet; Koordinaten in Zehntelpunkten.
    /// (Punkt für Punkt nur am Rand: Daraus besteht alles, was sich bei
    /// jedem Bild bewegt – Wettersymbol, Schlange, Kurven.)
    pub fn strich(&mut self, von: (i32, i32), nach: (i32, i32), dicke: i32, farbe: u32) {
        if !self.p.mass.eins() {
            return self.geraet(|g, l| g.strich(l.zehntel(von), l.zehntel(nach), (dicke * l.mass.viertel()) >> 2, farbe));
        }
        let k = |v: i32| v as f32 / 10.0;
        let (x0, y0, x1, y1, r) = (k(von.0), k(von.1), k(nach.0), k(nach.1), k(dicke) / 2.0);
        let (ax, ay) = ((x0.min(x1) - r - 1.0).floor() as i32, (y0.min(y1) - r - 1.0).floor() as i32);
        let (bx, by) = ((x0.max(x1) + r + 1.0).ceil() as i32, (y0.max(y1) + r + 1.0).ceil() as i32);
        let s = self.sichtbar(ax, ay, bx - ax, by - ay);
        if s.leer() {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(s);
        let c = zu565(farbe);
        let (dx, dy) = (x1 - x0, y1 - y0);
        let l2 = dx * dx + dy * dy;
        for yy in s.y0..s.y1 {
            let py = (yy - self.oy) as f32 + 0.5;
            // Spalten, die der Strich berührt, und die, die er ganz deckt
            let spalte = |x: f32| (x - 0.5).floor() as i32 + self.ox;
            let Some((a, b)) = strecke_schnitt(py - y0, (dx, dy), r + 0.5) else { continue };
            let (a, b) = ((spalte(x0 + a) - 1).max(s.x0), (spalte(x0 + b) + 3).min(s.x1));
            if a >= b {
                continue;
            }
            let voll = if r > 0.5 { strecke_schnitt(py - y0, (dx, dy), r - 0.5) } else { None };
            let (va, vb) = voll.map_or((b, b), |(u, v)| ((spalte(x0 + u) + 2).clamp(a, b), (spalte(x0 + v)).clamp(a, b)));
            let (va, vb) = if va < vb { (va, vb) } else { (b, b) };
            let zeile = &mut self.p.px[yy as usize * self.p.w..][..self.p.w];
            zeile[va as usize..vb as usize].fill(c);
            for xx in (a..va).chain(vb..b) {
                let px = (xx - self.ox) as f32 + 0.5;
                // Abstand zur Strecke
                let t = if l2 > 0.0 { (((px - x0) * dx + (py - y0) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let (ex, ey) = (px - x0 - t * dx, py - y0 - t * dy);
                let d = r + 0.5 - (ex * ex + ey * ey).sqrt();
                if d > 0.0 {
                    let p = &mut zeile[xx as usize];
                    *p = mischen565(*p, c, (d.min(1.0) * 32.0 + 0.5) as u32);
                }
            }
        }
    }

    /// Bogen mit runden Enden, geglättet: um `mitte` mit Radius `r` (Mitte
    /// des Strichs) und `dicke`, von `teil.0` bis `teil.1` (0 = oben, im
    /// Uhrzeigersinn, 1 = ganz herum), `deckung` von 256.
    pub fn bogen(&mut self, mitte: (f32, f32), r: f32, dicke: f32, teil: (f32, f32), farbe: u32, deckung: i32) {
        if !self.p.mass.eins() {
            return self.geraet(|g, l| {
                let f = l.mass.faktor();
                g.bogen(l.genau(mitte), r * f, dicke * f, teil, farbe, deckung);
            });
        }
        let aussen = r + dicke / 2.0 + 1.0;
        let (ax, ay) = ((mitte.0 - aussen).floor() as i32, (mitte.1 - aussen).floor() as i32);
        let g = (2.0 * aussen).ceil() as i32 + 1;
        let s = self.sichtbar(ax, ay, g, g);
        let weite = teil.1 - teil.0;
        if s.leer() || weite <= 0.0 {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(s);
        let c = zu565(farbe);
        let winkel = [teil.0, teil.1].map(|t| (t * core::f32::consts::TAU).sin_cos());
        let enden = winkel.map(|(sin, cos)| (r * sin, -r * cos));
        // Seite des Punkts zu den Geraden durch Anfang und Ende
        let daneben = |x: f32, y: f32| {
            let [(s0, c0), (s1, c1)] = winkel;
            let (vor, nach) = (x * c0 + y * s0 < 0.0, x * c1 + y * s1 > 0.0);
            weite < 1.0 && if weite <= 0.5 { vor || nach } else { vor && nach }
        };
        let halb = dicke / 2.0 + 0.5;
        for yy in s.y0..s.y1 {
            let y = (yy - self.oy) as f32 + 0.5 - mitte.1;
            // nur der Ring: links und rechts von der leeren Mitte
            let breite = |r: f32| (r > y.abs()).then(|| (r * r - y * y).sqrt());
            let Some(aussen) = breite(r + halb) else { continue };
            let innen = breite(r - halb).unwrap_or(0.0);
            let spalte = |x: f32| (x + mitte.0 - 0.5).floor() as i32 + self.ox;
            let links = (spalte(-aussen) - 1).max(s.x0)..(spalte(-innen) + 2).min(s.x1);
            let rechts = (spalte(innen) - 1).max(links.end).max(s.x0)..(spalte(aussen) + 3).min(s.x1);
            for xx in links.chain(rechts) {
                let x = (xx - self.ox) as f32 + 0.5 - mitte.0;
                let mut d = halb - ((x * x + y * y).sqrt() - r).abs();
                if d <= 0.0 {
                    continue;
                }
                if daneben(x, y) {
                    // neben dem Bogen: nur noch die runden Enden
                    let ab = |(ex, ey): (f32, f32)| ((x - ex) * (x - ex) + (y - ey) * (y - ey)).sqrt();
                    d = halb - ab(enden[0]).min(ab(enden[1]));
                    if d <= 0.0 {
                        continue;
                    }
                }
                let p = &mut self.p.px[yy as usize * self.p.w + xx as usize];
                *p = mischen565(*p, c, (d.min(1.0) * deckung as f32 / 8.0 + 0.5) as u32);
            }
        }
    }

    /// Kreis um die Mitte (`cx`, `cy`) in halben Punkten genau: `d` =
    /// Durchmesser.
    pub fn scheibe(&mut self, cx: i32, cy: i32, d: i32, farbe: u32) {
        self.rund(cx - d / 2, cy - d / 2, d, d, Ecken::rund(d / 2), farbe);
    }

    /// Weicher Schatten um den Kasten `x, y, w, h` (Radius `r`): `n` Punkte
    /// breit, innen `staerke`/32, nach aussen auslaufend. Der Kasten selbst
    /// bleibt frei; `versatz` schiebt den Schatten nach unten.
    ///
    /// In Gerätepunkten gerastert: `staerke` ist klein, ohne wären ihre paar
    /// Stufen als Ringe um das Fenster zu sehen. (Im Massstab 1 fiele das
    /// Muster mehr auf als die Stufen.)
    pub fn schatten(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, n: i32, versatz: i32, staerke: u32) {
        if self.p.mass.eins() {
            return self.schatten_punkte((x, y, w, h), r, n, versatz, staerke, false);
        }
        self.geraet(|g, l| g.schatten_punkte(l.kasten(x, y, w, h), l.l(r), l.l(n), l.l(versatz), staerke, true));
    }

    fn schatten_punkte(&mut self, (x, y, w, h): (i32, i32, i32, i32), r: i32, n: i32, versatz: i32, staerke: u32, fein: bool) {
        let Some(tafel) = Schattentafel::holen(r, n, staerke).filter(|_| w >= 2 * r && h >= 2 * r) else {
            return self.schatten_einzeln((x, y, w, h), r, n, versatz, staerke, fein);
        };
        let s = self.sichtbar(x - n, y - n + versatz, w + 2 * n, h + 2 * n);
        let (x0, y0) = (x + self.ox, y + self.oy);
        // (ganz unter dem Kasten, neben seinen Ecken: nichts zu tun)
        let unter = |a: i32, b: i32, von: i32, n: i32| a >= von + n && b <= von - n;
        let (in_x, in_y) = (|e: i32| unter(s.x0, s.x1 - w, x0, e), |e: i32| unter(s.y0, s.y1 - h, y0, e));
        if s.leer() || in_x(0) && in_y(0) && (in_x(r) || in_y(r)) {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(s);
        // Achtergruppen, wo der Puffer es erlaubt (Kacheln des Compositors)
        let gerade = self.p.w.is_multiple_of(8) && (self.p.px.as_ptr() as usize).is_multiple_of(16);
        let (ab, bis) = if gerade { (s.x0 & !7, (s.x1 + 7) & !7) } else { (s.x0, s.x1) };
        let crate::glas::Vektor { abdunkeln, abdunkeln_feld, .. } = crate::glas::vektor();
        let schwellen = |vv: i32| -> [u16; 4] { if fein { crate::glas::BAYER[(vv & 3) as usize].map(|t| 15 - u16::from(t)) } else { [7; 4] } };
        let mitte = (r + n) as usize;
        // H6: Zwischen zwei Ecken bleibt je Zeile überall gleich viel; so
        // dunkelt die ganze Kachel in einem Zug ab
        if gerade && s.x0 - x0 >= r && s.x1 - x0 <= w - r {
            // ganze Achtergruppen, und was links und rechts davon übrig ist
            let (von, zu) = (((s.x0 + 7) / 8) as usize, (s.x1 / 8) as usize);
            let rand = if von < zu { [s.x0 as usize..von * 8, zu * 8..s.x1 as usize] } else { [s.x0 as usize..s.x1 as usize, 0..0] };
            let breit = self.p.w / 8;
            let mut yy = s.y0;
            while yy < s.y1 {
                // (unter dem Kasten nichts)
                let ende = if yy < y0 { s.y1.min(y0) } else if yy < y0 + h { yy = s.y1.min(y0 + h); s.y1 } else { s.y1 };
                let mut masken = [Acht([32; 8]); 32];
                let zeilen = (ende - yy).min(32) as usize;
                for (m, yy) in masken[..zeilen].iter_mut().zip(yy..) {
                    let (v, vv) = (yy - y0 - versatz, yy - y0);
                    let ey = (r - v).max(v - (h - 1 - r)).max(0);
                    let (wert, stufen) = (tafel.zeile(ey)[mitte], schwellen(vv));
                    let vier: [i16; 4] = core::array::from_fn(|j| ((wert + stufen[((j as i32 - x0) & 3) as usize]) >> 4) as i16);
                    *m = Acht(core::array::from_fn(|j| vier[j & 3]));
                    for x in rand.iter().cloned().flatten() {
                        let p = &mut self.p.px[yy as usize * self.p.w + x];
                        *p = mischen565(*p, 0, 32 - vier[x & 3] as u32);
                    }
                }
                if zeilen > 0 && von < zu {
                    abdunkeln_feld(&mut Acht::gruppen_mut(&mut self.p.px[yy as usize * self.p.w..][..zeilen * self.p.w])[von..], breit, zu - von, &masken[..zeilen], false);
                }
                yy += zeilen.max(1) as i32;
            }
            return;
        }
        // Neben dem Kasten, wo er keine Ecken hat, wiederholt sich alles nach
        // vier Zeilen: auch am Stück
        let (glatt_ab, glatt_bis) = (y0 + r.max(r + versatz), y0 + (h - r).min(h - r + versatz));
        // Was je Spalte vom Grund bleibt (Zweiunddreissigstel), je Zeile des
        // Musters: Zwischen den Ecken gilt es für alle Zeilen
        struct Reihe<'a> {
            art: Option<(bool, i32, i32)>,
            bleibt: &'a mut [Acht],
            teile: [(usize, usize); 2],
        }
        let gruppen = ((bis - ab) as usize).div_ceil(8);
        // (für eine Kachel ohne Umweg über den Heap)
        const KACHEL: usize = 17;
        let mut klein = [Acht([32; 8]); 4 * KACHEL];
        let mut gross = vec![Acht([32; 8]); if gruppen > KACHEL { 4 * gruppen } else { 0 }];
        let mut platz = if gruppen > KACHEL { &mut gross[..] } else { &mut klein[..] }.chunks_exact_mut(gruppen);
        let mut reihen: [Reihe; 4] = core::array::from_fn(|_| Reihe { art: None, bleibt: platz.next().unwrap_or_default(), teile: [(0, 0); 2] });
        let mut yy = s.y0 - 1;
        while yy + 1 < s.y1 {
            yy += 1;
            // Abstand zur Kante des (verschobenen) Kastens, mit runden Ecken
            let v = yy - y0 - versatz;
            let ey = (r - v).max(v - (h - 1 - r)).max(0);
            let vv = yy - y0;
            // unter dem Kasten nichts: was darüber kommt, kann durchscheinen –
            // ausser in seinen runden Ecken
            let im_kasten = (0..h).contains(&vv);
            let tief = if im_kasten { tafel.tief.get(vv.min(h - 1 - vv) as usize).copied().unwrap_or(0) } else { 0 };
            let reihe = &mut reihen[(vv & 3) as usize];
            if reihe.art != Some((im_kasten, tief, ey)) {
                reihe.art = Some((im_kasten, tief, ey));
                let schwellen = schwellen(vv);
                let zeile = tafel.zeile(ey);
                reihe.bleibt.fill(Acht([32; 8]));
                // zwischen den Ecken überall dasselbe, bis auf das Muster
                let fest = |u: i32| ((zeile[mitte] + schwellen[(u & 3) as usize]) >> 4) as i16;
                let gruppe = Acht(core::array::from_fn(|j| fest(ab - x0 + j as i32)));
                let bereiche = if im_kasten { [(-n, tief), (w - tief, w + n)] } else { [(-n, w + n), (0, 0)] };
                for ((von, zu), teil) in bereiche.into_iter().zip(&mut reihe.teile) {
                    let (von, zu) = (von.max(s.x0 - x0), zu.min(s.x1 - x0));
                    *teil = if von < zu { ((von + x0 - ab) as usize, (zu + x0 - ab) as usize) } else { (0, 0) };
                    let stelle = |u: i32| (u + x0 - ab) as usize;
                    // Spalten der Tafel ab `t`
                    let mut ecke = |von: i32, zu: i32, t: i32| {
                        if von < zu {
                            let aus = &mut Acht::flach_mut(reihe.bleibt)[stelle(von)..stelle(zu)];
                            for ((b, w), u) in aus.iter_mut().zip(&zeile[t as usize..]).zip(von..) {
                                *b = ((w + schwellen[(u & 3) as usize]) >> 4) as i16;
                            }
                        }
                    };
                    ecke(von, zu.min(r), von + n);
                    let rechts = von.max(w - r);
                    ecke(rechts, zu, rechts - (w - 1 - r) + mitte as i32);
                    let (von, zu) = (von.max(r), zu.min(w - r));
                    if von < zu {
                        let (a, b) = (stelle(von), stelle(zu));
                        let (ga, gb) = (a.div_ceil(8), b / 8);
                        if ga < gb {
                            reihe.bleibt[ga..gb].fill(gruppe);
                        }
                        let flach = Acht::flach_mut(reihe.bleibt);
                        for i in (a..b.min(ga * 8)).chain((gb * 8).max(a.max(ga * 8))..b) {
                            flach[i] = gruppe.0[i & 7];
                        }
                    }
                }
            }
            // vier Zeilen vorbereitet, mitten neben dem Kasten: der Rest am Stück
            if gerade && gruppen <= KACHEL && yy >= glatt_ab + 3 && yy < glatt_bis && yy - 3 >= s.y0 && reihen.iter().all(|z| z.art == Some((true, 0, 0))) {
                let ende = glatt_bis.min(s.y1);
                let breit = self.p.w / 8;
                for (von, zu) in reihen[(vv & 3) as usize].teile.map(|(von, zu)| (von / 8, zu.div_ceil(8))) {
                    let k = zu.saturating_sub(von);
                    if von >= zu {
                        continue;
                    }
                    let mut masken = [Acht([32; 8]); 4 * KACHEL];
                    for i in 0..4 {
                        masken[i * k..][..k].copy_from_slice(&reihen[(vv as usize + i) & 3].bleibt[von..zu]);
                    }
                    let feld = &mut self.p.px[yy as usize * self.p.w..ende as usize * self.p.w];
                    abdunkeln_feld(&mut Acht::gruppen_mut(feld)[ab as usize / 8 + von..], breit, k, &masken[..4 * k], true);
                }
                yy = ende - 1;
                continue;
            }
            let reihe = &mut reihen[(vv & 3) as usize];
            let ziel = &mut self.p.px[yy as usize * self.p.w + ab as usize..][..(bis - ab) as usize];
            for (von, zu) in reihe.teile {
                if gerade {
                    let (von, zu) = (von / 8, zu.div_ceil(8));
                    abdunkeln(&mut Acht::gruppen_mut(ziel)[von..zu], &reihe.bleibt[von..zu]);
                } else {
                    for (p, &m) in ziel[von..zu].iter_mut().zip(&Acht::flach(reihe.bleibt)[von..zu]) {
                        *p = mischen565(*p, 0, 32 - m as u32);
                    }
                }
            }
        }
    }

    /// Punkt für Punkt: für Kästen, deren Ecken sich berühren, und seltene
    /// Masse ohne eigene Tafel.
    fn schatten_einzeln(&mut self, (x, y, w, h): (i32, i32, i32, i32), r: i32, n: i32, versatz: i32, staerke: u32, fein: bool) {
        let s = self.sichtbar(x - n, y - n + versatz, w + 2 * n, h + 2 * n);
        if s.leer() || n <= 0 {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(s);
        let (x0, y0) = (x + self.ox, y + self.oy);
        // Deckung im Abstand `d` vom geraden Teil der Kante (r = Kante) in
        // Sechzehnteln; unter einer halben Stufe nichts
        let deckung = |d: f32| {
            let d = d - r as f32;
            if d >= n as f32 {
                return 0;
            }
            let t = 1.0 - d.max(0.0) / n as f32;
            let a = (staerke as f32 * 16.0 * t * t) as u32;
            if a < 8 { 0 } else { a }
        };
        // Schwellen einer Zeile, am Kasten verankert (und nicht am Puffer:
        // jede Kachel des Compositors muss dasselbe Muster zeichnen)
        let schwellen = |v: i32| -> [u32; 4] {
            if fein { crate::glas::BAYER[(v & 3) as usize].map(u32::from) } else { [8; 4] }
        };
        // Der Compositor zeichnet den Schatten bei jedem Bild: gerechnet wird
        // nur in den Ecken, an den Kanten gilt ein Wert je Spalte bzw. Zeile
        let gerade: Vec<u32> = (0..=r + n).map(|d| deckung(d as f32)).collect();
        let bei = |d: i32| gerade.get(d.max(0) as usize).copied().unwrap_or(0);
        for yy in s.y0..s.y1 {
            // Abstand zur Kante des (verschobenen) Kastens, mit runden Ecken
            let v = yy - y0 - versatz;
            let ey = (r - v).max(v - (h - 1 - r)).max(0);
            let vv = yy - y0;
            let raster = schwellen(vv);
            let ziel = &mut self.p.px[yy as usize * self.p.w..][..self.p.w];
            // unter dem Kasten nichts: was darüber kommt, kann durchscheinen –
            // ausser in seinen runden Ecken
            let im_kasten = (0..h).contains(&vv);
            let eckzeile = im_kasten && vv.min(h - 1 - vv) < r;
            let frei = |u: i32| {
                let du = u.min(w - 1 - u);
                im_kasten && du >= 0 && !(eckzeile && du < r && eckendeckung(du, vv.min(h - 1 - vv), r) < 16)
            };
            // Spalten ohne Rundung: links und rechts davon einzeln
            let (m0, m1) = ((x0 + r).clamp(s.x0, s.x1), (x0 + w - r).clamp(s.x0, s.x1));
            let (m0, m1) = if m1 > m0 { (m0, m1) } else { (s.x1, s.x1) };
            for xx in (s.x0..m0).chain(m1..s.x1) {
                let u = xx - x0;
                if frei(u) {
                    continue;
                }
                let ex = (r - u).max(u - (w - 1 - r)).max(0);
                let a = if ex == 0 {
                    bei(ey)
                } else if ey == 0 {
                    bei(ex)
                } else {
                    deckung(((ex * ex + ey * ey) as f32).sqrt())
                };
                let a = (a + raster[(u & 3) as usize]) >> 4;
                if a > 0 {
                    ziel[xx as usize] = mischen565(ziel[xx as usize], 0, a);
                }
            }
            let a = bei(ey);
            if m1 > m0 && !im_kasten && a > 0 {
                let vier = raster.map(|t| (a + t) >> 4);
                for (u, p) in (m0 - x0..).zip(&mut ziel[m0 as usize..m1 as usize]) {
                    *p = mischen565(*p, 0, vier[(u & 3) as usize]);
                }
            }
        }
    }
}

/// Schatten um eine Ecke, einmal gerechnet: Der Compositor zeichnet ihn bei
/// jedem Bild, in dem sich ein Fenster bewegt.
struct Schattentafel {
    masse: (i32, i32, u32),
    /// Was vom Grund bleibt, in 512steln: je Abstand von der geraden Kante
    /// (0 bis r + n) eine Zeile, waagrecht −(r + n) bis r + n.
    px: Vec<u16>,
    /// So viele Spalten einer Zeile des Kastens liegen ausserhalb seiner
    /// runden Ecke.
    tief: Vec<i32>,
}

impl Schattentafel {
    /// Grösster Radius samt Breite des Schattens und grösste Zahl der Tafeln
    /// (je höchstens 21 KB); die am längsten unbenutzte weicht einer neuen.
    const WEIT: i32 = 80;
    const TAFELN: usize = 12;

    fn holen(r: i32, n: i32, staerke: u32) -> Option<std::sync::Arc<Schattentafel>> {
        static TAFELN: std::sync::Mutex<Vec<std::sync::Arc<Schattentafel>>> = std::sync::Mutex::new(Vec::new());
        if r < 0 || n <= 0 || r + n > Self::WEIT || staerke > 32 {
            return None;
        }
        crate::prozess::kern_abschnitt(|| {
            let mut alle = TAFELN.lock().unwrap_or_else(|e| e.into_inner());
            let t = match alle.iter().position(|t| t.masse == (r, n, staerke)) {
                Some(i) => alle.remove(i),
                None => {
                    if alle.len() >= Self::TAFELN {
                        alle.remove(0);
                    }
                    std::sync::Arc::new(Schattentafel::neu(r, n, staerke)?)
                }
            };
            alle.push(t.clone());
            Some(t)
        })
    }

    /// None: kein Speicher dafür frei.
    fn neu(r: i32, n: i32, staerke: u32) -> Option<Schattentafel> {
        let weit = r + n;
        // Deckung im Abstand `d` vom geraden Teil der Kante (r = Kante) in
        // Sechzehnteln; unter einer halben Stufe nichts
        let bleibt = |d: f32| {
            let t = 1.0 - (d - r as f32).max(0.0) / n as f32;
            let a = if t <= 0.0 { 0 } else { (staerke as f32 * 16.0 * t * t) as u16 };
            512 - if a < 8 { 0 } else { a }
        };
        let mut px = crate::alloc::im_system(((weit + 1) * (2 * weit + 1)) as usize)?;
        px.extend((0..=weit).flat_map(|ey| (-weit..=weit).map(move |ex| (ex, ey))).map(|(ex, ey)| bleibt(if ex == 0 { ey as f32 } else if ey == 0 { ex.abs() as f32 } else { ((ex * ex + ey * ey) as f32).sqrt() })));
        let tief = (0..r).map(|dv| (0..r).take_while(|&du| eckendeckung(du, dv, r) < 16).count() as i32).collect();
        Some(Schattentafel { masse: (r, n, staerke), px, tief })
    }

    /// Zeile im Abstand `ey` von der geraden Kante; die Mitte steht bei r + n.
    fn zeile(&self, ey: i32) -> &[u16] {
        let weit = self.masse.0 + self.masse.1;
        let n = 2 * weit as usize + 1;
        &self.px[ey.clamp(0, weit) as usize * n..][..n]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb565_blend_preserves_clipping_and_rotation() {
        let source = [0x00, 0xf8, 0xe0, 0x07, 0x1f, 0x00, 0xff, 0xff];
        let mask = [255, 128, 0, 255];
        let mut reference = Puffer::neu(4, 3, 0x000000);
        let draw = |z: &mut Zeichner<'_>| {
            z.clip = Clip { x0: 1, y0: 0, x1: 3, y1: 3 };
            z.rgb565_mischen(0, 1, 2, 2, Rgb565Quelle::Bild(&source, 4), Some((&mask, 2)), 255).unwrap();
        };
        draw(&mut Zeichner::neu(&mut reference));
        assert_eq!(reference.px[4], 0);
        assert_eq!(reference.px[5], mischen565(0, 0x07e0, 16));
        assert_eq!(reference.px[9], 0xffff);
        for flip in [false, true] {
            let mut px = vec![0; 12];
            draw(&mut Zeichner::neu_gedreht(&mut px, 4, 3, flip).unwrap());
            for y in 0..3 {
                for x in 0..4 {
                    let i = if flip { x * 3 + 2 - y } else { (3 - x) * 3 + y };
                    assert_eq!(px[i], reference.px[y * 4 + x]);
                }
            }
        }
    }

    #[test]
    fn rgb565_blend_rejects_short_buffers_without_drawing() {
        let mut image = Puffer::neu(3, 2, 0);
        let mut z = Zeichner::neu(&mut image);
        assert!(z.rgb565_mischen(0, 0, 2, 2, Rgb565Quelle::Bild(&[0; 7], 4), None, 255).is_err());
        assert!(z.rgb565_mischen(0, 0, 2, 2, Rgb565Quelle::Bild(&[0; 8], 3), None, 255).is_err());
        assert!(z.rgb565_mischen(0, 0, 2, 2, Rgb565Quelle::Farbe(0xffff), Some((&[255; 3], 2)), 255).is_err());
        assert_eq!(z.beruehrt, LEER);
        assert!(image.px.iter().all(|pixel| *pixel == 0));
    }

    #[test]
    fn rgb565_blend_applies_mask_and_opacity() {
        let mut image = Puffer::neu(3, 1, 0);
        let mut z = Zeichner::neu(&mut image);
        z.rgb565_mischen(0, 0, 3, 1, Rgb565Quelle::Farbe(0xf800), Some((&[0, 128, 255], 3)), 128).unwrap();
        assert_eq!(z.p.px, &[0, mischen565(0, 0xf800, 8), mischen565(0, 0xf800, 16)]);
        z.rgb565_mischen(0, 0, 1, 1, Rgb565Quelle::Farbe(0x07e0), None, 253).unwrap();
        assert_eq!(z.p.px[0], 0x07e0);
        z.rgb565_mischen(0, 0, 1, 1, Rgb565Quelle::Farbe(0xffff), None, 2).unwrap();
        assert_eq!(z.p.px[0], 0x07e0);
    }

    #[test]
    fn rgb565_blend_matches_lvgl_mask_boundaries() {
        let mask = [0, 1, 2, 3, 4, 63, 64, 127, 128, 252, 253, 254, 255];
        let expected = [0x1234, 0x1234, 0x1234, 0x1234, 0x0a53, 0x0b8f, 0x0b8f,
                        0x0d0a, 0x0d0a, 0x07e0, 0x07e0, 0x07e0, 0x07e0];
        let mut image = Puffer::neu(mask.len(), 1, 0);
        image.px.fill(0x1234);
        Zeichner::neu(&mut image).rgb565_mischen(
            0, 0, mask.len(), 1, Rgb565Quelle::Farbe(0x07e0), Some((&mask, mask.len())), 255,
        ).unwrap();
        assert_eq!(image.px, expected);
    }

    /// Z123: Zwei Punkte in einem Zug ergeben genau dasselbe wie einzeln, bei
    /// jeder Deckung, Länge und Lage im Speicher; Achtel bis auf eine Stufe.
    #[test]
    fn zeile_mischt_wie_einzeln() {
        let mut z = 0x1234_5678u32;
        let mut wuerfel = || {
            z = z.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (z >> 13) as u16
        };
        let rand = [0, 0xFFFF, 0xF800, 0x07E0, 0x001F, 0x0821];
        let mut werte = |n: usize| (0..n).map(|i| if i % 5 == 0 { rand[wuerfel() as usize % 6] } else { wuerfel() }).collect::<Vec<u16>>();
        for a in 0..=32 {
            for (von, versatz, n) in [(0, 0, 64), (1, 1, 61), (0, 1, 62), (1, 0, 63), (2, 3, 1), (1, 2, 2), (0, 0, 0)] {
                let (alt, quelle) = (werte(80), werte(80));
                let mut neu = alt.clone();
                mischen_zeile(&mut neu[von..von + n], &quelle[versatz..versatz + n], a);
                for i in 0..80 {
                    let soll = if (von..von + n).contains(&i) { mischen565(alt[i], quelle[i - von + versatz], a) } else { alt[i] };
                    let teile = |c: u16| [c >> 11, c >> 5 & 63, c & 31].map(i32::from);
                    let ab = teile(neu[i]).iter().zip(teile(soll)).map(|(a, b)| (a - b).abs()).max().unwrap();
                    let darf = i32::from(a % 4 == 0);
                    assert!(ab <= darf, "a {a}, Stelle {i}, ab {von}/{versatz}, {n} Punkte: {:04X} statt {soll:04X}", neu[i]);
                }
                let mut andersrum = quelle[versatz..versatz + n].to_vec();
                mischen_zeile_ueber(&mut andersrum, &alt[von..von + n], a);
                assert_eq!(andersrum, neu[von..von + n], "a {a}: im Bild darüber gemischt");
            }
        }
    }

    /// Schatten Punkt für Punkt, wie er gemeint ist.
    impl Zeichner<'_> {
        #[allow(clippy::too_many_arguments)]
        fn schatten_genau(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, n: i32, versatz: i32, staerke: u32) {
            let s = self.sichtbar(x - n, y - n + versatz, w + 2 * n, h + 2 * n);
            if s.leer() || n <= 0 {
                return;
            }
            self.beruehrt = self.beruehrt.vereinigung(s);
            let (x0, y0) = (x + self.ox, y + self.oy);
            for yy in s.y0..s.y1 {
                // Abstand zur Kante des (verschobenen) Kastens, mit runden Ecken
                let v = yy - y0 - versatz;
                let ey = (r - v).max(v - (h - 1 - r)).max(0);
                let innen_y = (y0 + r..y0 + h - r).contains(&yy);
                let a0 = yy as usize * self.p.w;
                for xx in s.x0..s.x1 {
                    let u = xx - x0;
                    // unter dem Kasten nichts: was darüber kommt, kann
                    // durchscheinen
                    if (0..w).contains(&u) {
                        if innen_y {
                            continue;
                        }
                        let vv = yy - y0;
                        if (0..h).contains(&vv) && !(u.min(w - 1 - u) < r && vv.min(h - 1 - vv) < r && eckendeckung(u.min(w - 1 - u), vv.min(h - 1 - vv), r) < 16) {
                            continue;
                        }
                    }
                    let ex = (r - u).max(u - (w - 1 - r)).max(0);
                    let d = if ex == 0 { ey as f32 } else if ey == 0 { ex as f32 } else { ((ex * ex + ey * ey) as f32).sqrt() };
                    let d = d - r as f32;
                    if d >= n as f32 {
                        continue;
                    }
                    let t = 1.0 - d.max(0.0) / n as f32;
                    let a = (staerke as f32 * t * t + 0.5) as u32;
                    let p = &mut self.p.px[a0 + xx as usize];
                    *p = mischen565(*p, 0, a);
                }
            }
        }
    }

    #[test]
    fn schatten_wie_punkt_fuer_punkt() {
        for (x, y, w, h, r, n, v, a) in [(20, 16, 90, 50, 16, 18, 6, 12), (-10, 5, 60, 70, 20, 9, 3, 6), (40, 30, 20, 20, 10, 6, 3, 9), (3, 3, 150, 90, 8, 18, 6, 6), (100, 60, 48, 48, 12, 3, 1, 5)] {
            let (mut p, mut q) = (Puffer::neu(150, 110, 0xC0D0E0), Puffer::neu(150, 110, 0xC0D0E0));
            Zeichner::neu(&mut p).schatten(x, y, w, h, r, n, v, a);
            Zeichner::neu(&mut q).schatten_genau(x, y, w, h, r, n, v, a);
            let anders = p.px.iter().zip(&q.px).filter(|(a, b)| a != b).count();
            assert_eq!(anders, 0, "{x},{y} {w}x{h} r{r} n{n}");
        }
    }

    #[test]
    fn clip_ausserhalb_der_flaeche_bleibt_begrenzt() {
        let ausgabe = |z: &mut Zeichner<'_>| {
            z.clip = Clip { x0: -20, y0: -20, x1: 20, y1: 20 };
            z.pixel(-1, 0, 0xff0000);
            z.pixel(4, 3, 0x00ff00);
            z.fuellen565(-2, -2, 4, 4, zu565(0x0000ff));
            z.bild(&[0x34, 0x12, 0x78, 0x56, 0xbc, 0x9a, 0xf0, 0xde], 2, 2, 3, 2, 16, &[], 0);
            z.puffer(&Puffer::neu(2, 2, 0xabcdef), -1, 2);
            assert_eq!(z.beruehrt, Clip { x0: 0, y0: 0, x1: 4, y1: 3 });
        };
        let mut referenz = Puffer::neu(4, 3, 0);
        ausgabe(&mut Zeichner::neu(&mut referenz));
        for flip in [false, true] {
            let mut px = vec![0; 12];
            ausgabe(&mut Zeichner::neu_gedreht(&mut px, 4, 3, flip).unwrap());
            for y in 0..3 {
                for x in 0..4 {
                    let index = if flip { x * 3 + 2 - y } else { (3 - x) * 3 + y };
                    assert_eq!(px[index], referenz.px[y * 4 + x]);
                }
            }
        }
    }

    #[test]
    fn runde_formen_wie_punkt_fuer_punkt() {
        let grund = |w: usize, h: usize| {
            let mut p = Puffer::neu(w, h, 0);
            p.px.iter_mut().enumerate().for_each(|(i, p)| *p = (i as u32).wrapping_mul(40_503) as u16);
            p
        };
        let farbe = |i: i32| (i as u32).wrapping_mul(0x9E37) as u16;
        for clip in [Clip { x0: 0, y0: 0, x1: 90, y1: 70 }, Clip { x0: 17, y0: 11, x1: 44, y1: 52 }] {
            for (w, h) in [(1, 1), (3, 40), (31, 30), (32, 33), (64, 20), (80, 60)] {
                for r in [0, 1, 4, 9, 16, 40] {
                    let r = r.min(w / 2).min(h / 2);
                    let malen = |f: &dyn Fn(&mut Zeichner<'_>)| {
                        let mut p = grund(90, 70);
                        let mut z = Zeichner::neu(&mut p);
                        z.clip = clip;
                        f(&mut z);
                        p.px
                    };
                    // (x, y) der Form, Abstand zu den nächsten Kanten
                    let einzeln = |f: &dyn Fn(i32, i32, i32, i32) -> (u16, u32)| {
                        let mut p = grund(90, 70);
                        for (y, x) in (0..h).flat_map(|y| (0..w).map(move |x| (y, x))) {
                            let (c, a) = f(x, y, x.min(w - 1 - x), y.min(h - 1 - y));
                            if (clip.x0..clip.x1).contains(&(x + 5)) && (clip.y0..clip.y1).contains(&(y + 6)) {
                                let p = &mut p.px[((y + 6) * 90 + x + 5) as usize];
                                *p = mischen565(*p, c, a);
                            }
                        }
                        p.px
                    };
                    for a in [5, 13, 31, 32] {
                        let ist = malen(&|z| z.rund_mit(5, 6, w, h, Ecken::rund(r), a, &farbe));
                        assert!(ist == einzeln(&|_, y, dx, dy| (farbe(y), eckendeckung(dx, dy, r) * a / 32)), "rund {w}x{h} r{r} a{a}");
                    }
                    let px: Vec<u16> = (0..w * h).map(farbe).collect();
                    let ist = malen(&|z| z.bild_rund(5, 6, w, &px, r));
                    assert!(ist == einzeln(&|x, y, dx, dy| (px[(y * w + x) as usize], eckendeckung(dx, dy, r))), "Bild {w}x{h} r{r}");
                    for dicke in [1, 2, 5] {
                        let ist = malen(&|z| z.ring((5, 6, w, h), r, dicke, 0xFF8040));
                        let drin = |u: i32, v: i32| if u < dicke || v < dicke { 0 } else { eckendeckung(u - dicke, v - dicke, (r - dicke).max(0)) };
                        let soll = einzeln(&|_, _, dx, dy| (zu565(0xFF8040), eckendeckung(dx, dy, r).saturating_sub(drin(dx, dy))));
                        assert!(ist == soll, "Ring {w}x{h} r{r} dick {dicke}");
                    }
                    let ist = malen(&|z| z.verlauf((5, 6, w, h), r, 0x204060, 0xF0A010));
                    let k = |s: u32, v: i32| (0x204060 >> s & 255) + ((0xF0A010 >> s & 255) - (0x204060 >> s & 255)) * v / h;
                    let soll = einzeln(&|x, y, dx, dy| (crate::glas::raster565(k(16, y), k(8, y), k(0, y), x & 3, y), eckendeckung(dx, dy, r)));
                    assert!(ist == soll, "Verlauf {w}x{h} r{r}");

                }
            }
        }
    }

    #[test]
    fn sichtbare_teile_sind_lueckenlos_und_ueberlappen_nicht() {
        let bereich = Clip { x0: 0, y0: 0, x1: 7, y1: 6 };
        let verdeckt = [
            Clip { x0: -2, y0: 1, x1: 3, y1: 4 },
            Clip { x0: 2, y0: 2, x1: 6, y1: 5 },
            Clip { x0: 4, y0: -1, x1: 8, y1: 3 },
            Clip { x0: 4, y0: 4, x1: 4, y1: 6 },
        ];
        let mut gezeichnet = [0u8; 42];
        bereich.sichtbare_teile(verdeckt.iter().copied(), |teil| {
            for y in teil.y0..teil.y1 {
                for x in teil.x0..teil.x1 {
                    gezeichnet[y as usize * 7 + x as usize] += 1;
                }
            }
        });
        for y in 0..6 {
            for x in 0..7 {
                let soll = !verdeckt.iter().any(|r| !r.leer() && x >= r.x0 && x < r.x1 && y >= r.y0 && y < r.y1);
                assert_eq!(gezeichnet[y as usize * 7 + x as usize], u8::from(soll), "x={x}, y={y}");
            }
        }
        let mut aufrufe = 0;
        bereich.sichtbare_teile([bereich].into_iter(), |_| aufrufe += 1);
        assert_eq!(aufrufe, 0);
        LEER.sichtbare_teile([bereich].into_iter(), |_| aufrufe += 1);
        assert_eq!(aufrufe, 0);
    }

    #[test]
    fn sichtbare_teile_stimmen_fuer_verschiedene_ueberdeckungen() {
        let basis = Clip { x0: 0, y0: 0, x1: 4, y1: 3 };
        let rechtecke: Vec<_> = (-1..=4).flat_map(|x0| {
            (-1..=3).flat_map(move |y0| {
                (x0..=4).flat_map(move |x1| (y0..=3).map(move |y1| Clip { x0, y0, x1, y1 }))
            })
        }).collect();
        for &a in &rechtecke {
            for &b in &rechtecke {
                let mut pixel = [0u8; 12];
                basis.sichtbare_teile([a, b].into_iter(), |r| {
                    for y in r.y0..r.y1 {
                        for x in r.x0..r.x1 {
                            pixel[y as usize * 4 + x as usize] += 1;
                        }
                    }
                });
                for y in 0..3 {
                    for x in 0..4 {
                        let verdeckt = [a, b].iter().any(|r| !r.leer() && r.x0 <= x && x < r.x1 && r.y0 <= y && y < r.y1);
                        assert_eq!(pixel[y as usize * 4 + x as usize], u8::from(!verdeckt), "{a:?} {b:?} at {x},{y}");
                    }
                }
            }
        }
    }

    /// Der Rand nur, wo man ihn sieht: wie zwei ganze Kästen übereinander.
    #[test]
    fn rund_rand_wie_zwei_kaesten() {
        for mass in [Mass::EINS, Mass::FUENF_VIERTEL, Mass::ZWEI] {
            for (w, h) in [(1, 1), (2, 40), (31, 30), (40, 12), (64, 50)] {
                for e in [Ecken::default(), Ecken::rund(6), Ecken::rund(40), Ecken { ol: 9, or: 2, ur: 14, ul: 0 }] {
                    let bild = |f: &dyn Fn(&mut Zeichner<'_>)| {
                        let mut p = Puffer::im_mass(80, 60, 0x40C080, mass);
                        f(&mut Zeichner::neu(&mut p));
                        p.px
                    };
                    let ist = bild(&|z| z.rund_rand(5, 4, w, h, e, 0xFFF0E0, 0x203040));
                    let soll = bild(&|z| {
                        z.geraet(|g, l| {
                            let ((x, y, w, h), d) = (l.kasten(5, 4, w, h), l.l(1));
                            let e = Ecken { ol: l.l(e.ol), or: l.l(e.or), ul: l.l(e.ul), ur: l.l(e.ur) };
                            g.rund(x, y, w, h, e, 0x203040);
                            g.rund(x + d, y + d, w - 2 * d, h - 2 * d, e.kleiner(d), 0xFFF0E0);
                        });
                    });
                    assert!(ist == soll, "{w}x{h}, {e:?}, {mass:?}");
                }
            }
        }
    }

    /// Achterweise gemalt wie Punkt für Punkt, auch angeschnitten.
    #[test]
    fn deckung_wie_punkt_fuer_punkt() {
        for (b, h) in [(1, 3), (7, 5), (8, 4), (23, 9), (40, 12)] {
            let zb = (b as usize + 1) / 2;
            // lange Stücke ohne und mit voller Deckung, dazwischen Kanten
            let px: Vec<u8> = (0..zb * h as usize).map(|i| match i / 5 % 4 { 0 => 0, 1 => 0xFF, _ => (i * 37 + 11) as u8 }).collect();
            for clip in [Clip { x0: 0, y0: 0, x1: 50, y1: 20 }, Clip { x0: 6, y0: 4, x1: 21, y1: 9 }, Clip { x0: 7, y0: 0, x1: 8, y1: 20 }] {
                for x in [-3, 0, 3, 4] {
                    let mut p = Puffer::neu(50, 20, 0);
                    p.px.iter_mut().enumerate().for_each(|(i, p)| *p = (i as u32).wrapping_mul(40_503) as u16);
                    let mut soll = p.px.clone();
                    for (j, i) in (0..h).flat_map(|j| (0..b).map(move |i| (j, i))) {
                        let a = u32::from(px[j as usize * zb + i as usize / 2] >> (4 * (i & 1)) & 15);
                        if clip.hat(x + i, 3 + j) {
                            let p = &mut soll[((3 + j) * 50 + x + i) as usize];
                            *p = mischen565(*p, 0xC5A3, (a * 32 + 7) / 15);
                        }
                    }
                    let mut z = Zeichner::neu(&mut p);
                    z.clip = clip;
                    z.deckung(x, 3, b, h, &px, 0xC5A3);
                    assert!(p.px == soll, "{b}x{h} ab {x}");
                }
            }
        }
    }

    /// Striche und Bögen rechnen nur am Rand – dasselbe Bild wie Punkt für
    /// Punkt über die ganze Umgebung, auch in Ausschnitten.
    #[test]
    fn striche_und_boegen_wie_punkt_fuer_punkt() {
        let mut z = 7u32;
        let mut zufall = |n: i32| {
            z = z.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (z >> 8) as i32 % n
        };
        let grund = || {
            let mut p = Puffer::neu(120, 90, 0);
            p.px.iter_mut().enumerate().for_each(|(i, p)| *p = (i as u32).wrapping_mul(40_503) as u16);
            p
        };
        let c = zu565(0xF6B73C);
        for lauf in 0..600 {
            let clip = if lauf % 2 == 0 { Clip { x0: 0, y0: 0, x1: 120, y1: 90 } } else { Clip { x0: 23, y0: 17, x1: 81, y1: 60 } };
            let malen = |f: &dyn Fn(&mut Zeichner<'_>)| {
                let mut p = grund();
                let mut z = Zeichner::neu(&mut p);
                z.clip = clip;
                f(&mut z);
                p.px
            };
            let einzeln = |f: &dyn Fn(f32, f32) -> u32| {
                let mut p = grund();
                for (y, x) in (clip.y0..clip.y1).flat_map(|y| (clip.x0..clip.x1).map(move |x| (y, x))) {
                    let p = &mut p.px[(y * 120 + x) as usize];
                    *p = mischen565(*p, c, f(x as f32 + 0.5, y as f32 + 0.5));
                }
                p.px
            };
            let anders = |ist: &[u16], soll: &[u16]| ist.iter().zip(soll).filter(|(a, b)| a != b).count();
            // Strich: beliebig, waagrecht, senkrecht, nur ein Punkt
            let von = (zufall(1400) - 100, zufall(1100) - 100);
            let mut nach = (zufall(1400) - 100, zufall(1100) - 100);
            match lauf % 7 {
                0 => nach.0 = von.0,
                1 => nach.1 = von.1,
                2 => nach = von,
                _ => {}
            }
            let dicke = 3 + zufall(if lauf % 3 == 0 { 400 } else { 60 });
            let ist = malen(&|z| z.strich(von, nach, dicke, 0xF6B73C));
            let k = |v: i32| v as f32 / 10.0;
            let (x0, y0, r) = (k(von.0), k(von.1), k(dicke) / 2.0);
            let (dx, dy) = (k(nach.0) - x0, k(nach.1) - y0);
            let l2 = dx * dx + dy * dy;
            let soll = einzeln(&|px, py| {
                let t = if l2 > 0.0 { (((px - x0) * dx + (py - y0) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let (ex, ey) = (px - x0 - t * dx, py - y0 - t * dy);
                ((r + 0.5 - (ex * ex + ey * ey).sqrt()).clamp(0.0, 1.0) * 32.0 + 0.5) as u32
            });
            assert_eq!(anders(&ist, &soll), 0, "Strich {von:?} {nach:?} dick {dicke}, {clip:?}");
            // Bogen: ganz herum, kurz, lang
            let mitte = (k(zufall(1200)), k(zufall(900)));
            let (r, dicke) = (2.0 + k(zufall(450)), 1.0 + k(zufall(120)));
            let anfang = k(zufall(10)) + zufall(97) as f32 / 970.0;
            let teil = (anfang, anfang + if lauf % 5 == 0 { 1.0 } else { (1 + zufall(998)) as f32 / 1000.0 });
            let deckung = [256, 130][lauf % 2];
            let ist = malen(&|z| z.bogen(mitte, r, dicke, teil, 0xF6B73C, deckung));
            let ende = |t: f32| {
                let (sin, cos) = (t * core::f32::consts::TAU).sin_cos();
                (r * sin, -r * cos)
            };
            let (enden, weite) = ([ende(teil.0), ende(teil.1)], teil.1 - teil.0);
            let soll = einzeln(&|x, y| {
                let (x, y) = (x - mitte.0, y - mitte.1);
                let halb = dicke / 2.0 + 0.5;
                let mut d = halb - ((x * x + y * y).sqrt() - r).abs();
                if weite < 1.0 && (x.atan2(-y) / core::f32::consts::TAU - teil.0).rem_euclid(1.0) > weite {
                    let ab = |(ex, ey): (f32, f32)| ((x - ex) * (x - ex) + (y - ey) * (y - ey)).sqrt();
                    d = d.min(halb - ab(enden[0]).min(ab(enden[1])));
                }
                if d > 0.0 { (d.min(1.0) * deckung as f32 / 8.0 + 0.5) as u32 } else { 0 }
            });
            assert_eq!(anders(&ist, &soll), 0, "Bogen {mitte:?} r{r} dick {dicke} {teil:?}, {clip:?}");
        }
    }

    #[test]
    fn eckensaum_laesst_nichts_aus() {
        for r in 0..80 {
            for dy in 0..r + 2 {
                let (leer, voll) = eckensaum(dy, r);
                assert!((0..leer).all(|dx| eckendeckung(dx, dy, r) == 0), "r{r}, Zeile {dy}: vor {leer}");
                assert!((voll..r + 1).all(|dx| eckendeckung(dx, dy, r) == 32), "r{r}, Zeile {dy}: ab {voll}");
                assert!(dy >= r || voll - leer <= 5 + (2.0 * r as f32).sqrt() as i32, "r{r}, Zeile {dy}: {leer} bis {voll}");
            }
        }
    }

    /// Aus der Tafel und in Achtergruppen genau wie Punkt für Punkt, auch in
    /// Ausschnitten und Puffern, die auf keine Gruppe aufgehen.
    #[test]
    fn schatten_aus_der_tafel() {
        for breite in [160usize, 157] {
            for (kasten, r, n, v, a) in [((40, 30, 80, 60), 32, 36, 12, 12), ((-20, 10, 120, 70), 20, 22, 7, 6), ((30, -40, 91, 73), 16, 18, 6, 9), ((9, 50, 141, 200), 16, 18, 6, 12), ((50, 50, 30, 30), 16, 9, 3, 9), ((20, 20, 60, 50), 0, 8, 2, 12)] {
                for clip in [Clip { x0: 0, y0: 0, x1: breite as i32, y1: 120 }, Clip { x0: 13, y0: 7, x1: 85, y1: 101 }, Clip { x0: 90, y0: 40, x1: 91, y1: 120 }, Clip { x0: 0, y0: 0, x1: 64, y1: 120 }, Clip { x0: 64, y0: 0, x1: 128, y1: 120 }, Clip { x0: 96, y0: 10, x1: 157, y1: 118 }, Clip { x0: 72, y0: 2, x1: 78, y1: 119 }] {
                    for fein in [true, false] {
                        let malen = |tafel: bool| {
                            let mut p = Puffer::neu(breite, 120, 0);
                            p.px.iter_mut().enumerate().for_each(|(i, p)| *p = (i as u32).wrapping_mul(40_503) as u16);
                            let mut z = Zeichner::neu(&mut p);
                            z.clip = clip;
                            (z.ox, z.oy) = (3, -5);
                            if tafel { z.schatten_punkte(kasten, r, n, v, a, fein) } else { z.schatten_einzeln(kasten, r, n, v, a, fein) }
                            p
                        };
                        assert!(malen(true).px == malen(false).px, "{kasten:?} r{r} n{n} in {clip:?}, {breite} breit");

                    }
                }
            }
        }
    }

    #[test]
    fn gedrehte_flaeche_ordnet_panelpixel_und_prueft_groesse() {
        for (flip, erwartet) in [
            (false, [2, 5, 1, 4, 0, 3]),
            (true, [3, 0, 4, 1, 5, 2]),
        ] {
            let mut px = [0; 6];
            let mut z = Zeichner::neu_gedreht(&mut px, 3, 2, flip).unwrap();
            for y in 0..2 {
                for x in 0..3 {
                    z.fuellen565(x, y, 1, 1, (y * 3 + x) as u16);
                }
            }
            assert_eq!(px, erwartet);
        }
        assert!(Zeichner::neu_gedreht(&mut [0; 5], 3, 2, false).is_err());
        assert!(Zeichner::neu_gedreht(&mut [], 0, 0, false).is_err());
    }

    #[test]
    fn gedrehte_flaeche_zeichnet_wie_zeilenpuffer() {
        fn zeichnen(z: &mut Zeichner<'_>) {
            z.ox = 1;
            z.oy = 1;
            z.clip = Clip { x0: 1, y0: 1, x1: 6, y1: 4 };
            z.rechteck(0, 0, 5, 3, 0x385676);
            z.linie(-1, 0, 4, 2, 0xFF0000);
            z.pixel(1, 1, INVERT);
            z.maske4(&[0xF8, 0x40], 1, 0, 3, 1, 0xFFFFFF, None);
            z.bild(&[0x00, 0xF8, 0xE0, 0x07, 0x1F, 0x00, 0xFF, 0xFF], 2, 2, 2, 1, 16, &[], 0);
            z.blit32((0, 2, 2, 1), (0, 0, 2, 1), &[0, 0, 255, 255, 255, 0, 0, 255], 8, false);
            z.puffer(&Puffer::neu(2, 2, 0x00FFFF), -1, 1);
        }
        let (w, h) = (7, 5);
        let mut reference = Puffer::neu(w, h, 0x102030);
        zeichnen(&mut Zeichner::neu(&mut reference));
        for flip in [false, true] {
            let mut pixels = vec![zu565(0x102030); w * h];
            let mut z = Zeichner::neu_gedreht(&mut pixels, w, h, flip).unwrap();
            zeichnen(&mut z);
            z.ox = 0;
            z.oy = 0;
            z.clip = Clip { x0: 0, y0: 0, x1: w as i32, y1: h as i32 };
            for y in 0..h {
                for x in 0..w {
                    assert_eq!(z.lesen(x as i32, y as i32), von565(reference.px[y * w + x]), "flip={flip}, x={x}, y={y}");
                }
            }
        }
    }

    /// Nach vielen verschiedenen Schatten kommt der nächste noch immer aus
    /// der Tafel. (Waveshare 28.12.: Nach zwölf rechnete der Compositor jeden
    /// weiteren bei jedem Bild Punkt für Punkt, 4 ms, bis zum Neustart.)
    #[test]
    fn schattentafel_nie_voll() {
        for n in 1..=40 {
            assert!(Schattentafel::holen(10, n, 5).is_some_and(|t| t.masse == (10, n, 5)), "Schatten {n}");
        }
    }

    /// Gerastert stimmt der Schatten im Mittel, ohne Ringe, und jede Kachel
    /// zeichnet dasselbe Muster.
    #[test]
    fn schatten_gerastert_ohne_ringe() {
        let malen = |clip: Option<Clip>, dx: i32| {
            let mut p = Puffer::neu(160, 120, 0xFFFFFF);
            let mut z = Zeichner::neu(&mut p);
            if let Some(c) = clip {
                z.clip = c;
            }
            z.ox = dx;
            z.schatten_punkte((40, 40, 80, 40), 16, 36, 6, 6, true);
            p
        };
        let ganz = malen(None, 0);
        // Mittel über 4 × 4 Punkte: von aussen zur Kante nie wieder heller,
        // und nirgends springt es um zwei Stufen (zu je 32: 2 × 16 Punkte)
        let gruen = |p: &Puffer, x: usize, y: usize| (0..16).map(|i| i32::from(p.px[(y + i / 4) * 160 + x + i % 4] >> 5 & 63)).sum::<i32>();
        let mittel: Vec<i32> = (0..10).map(|k| gruen(&ganz, 76, k * 4)).collect();
        assert!(mittel.windows(2).all(|m| m[1] <= m[0] && m[0] - m[1] < 48), "{mittel:?}");
        // dazwischen liegen Werte, die keine ganze Stufe sind
        assert!(mittel.iter().any(|m| (1008 - m) % 32 != 0), "{mittel:?}");
        // Kacheln: linke und rechte Hälfte einzeln, Puffer um 3 verschoben
        let rechts = malen(Some(Clip { x0: 77, y0: 0, x1: 160, y1: 120 }), 0);
        let verschoben = malen(None, 3);
        for y in 0..120 {
            for x in 77..157 {
                assert_eq!(ganz.px[y * 160 + x], rechts.px[y * 160 + x], "{x},{y}");
                assert_eq!(ganz.px[y * 160 + x], verschoben.px[y * 160 + x + 3], "{x},{y}");

            }
        }
    }

    #[test]
    fn gedrehte_flaeche_schont_ueberlappende_fenster() {
        let (w, h) = (8usize, 5usize);
        let ganz = Clip { x0: 0, y0: 0, x1: w as i32, y1: h as i32 };
        let oben = Clip { x0: 2, y0: 1, x1: 6, y1: 4 };
        for flip in [false, true] {
            let mut px = vec![0; w * h];
            let mut z = Zeichner::neu_gedreht(&mut px, w, h, flip).unwrap();
            z.fuellen565(oben.x0, oben.y0, oben.x1 - oben.x0, oben.y1 - oben.y0, zu565(0x0000FF));
            ganz.sichtbare_teile([oben].into_iter(), |clip| {
                z.clip = clip;
                z.fuellen565(0, 0, w as i32, h as i32, zu565(0xFF0000));
            });
            z.clip = ganz;
            for y in 0..h as i32 {
                for x in 0..w as i32 {
                    let in_oben = x >= oben.x0 && x < oben.x1 && y >= oben.y0 && y < oben.y1;
                    assert_eq!(z.lesen(x, y), if in_oben { 0x0000FF } else { 0xFF0000 }, "flip={flip}, x={x}, y={y}");
                }
            }
        }
    }

    #[test]
    fn maske4_blends_and_clips() {
        let mut p = Puffer::neu(3, 1, 0x0000FF);
        let mut z = Zeichner::neu(&mut p);
        z.maske4(&[0x0F, 0x80], -1, 0, 3, 1, 0xFF0000, None);
        assert_eq!(z.lesen(0, 0), 0xFF0000);
        let mixed = z.lesen(1, 0);
        assert!((mixed >> 16) > 100 && (mixed & 255) > 100);
        assert_eq!(z.lesen(2, 0), 0x0000FF);
        z.maske4(&[0xFF, 0xF0], 0, 0, 3, 1, 0x00FF00, Some((1, 0, 1, 1)));
        assert_eq!(z.lesen(0, 0), 0xFF0000);
        assert_eq!(z.lesen(1, 0), 0x00FF00);
        assert_eq!(z.lesen(2, 0), 0x0000FF);
    }

    #[test]
    fn bild_16bpp_zeilen_beschnitten() {
        // 5×4-Bild mit 2 Byte Zeilen-Zusatz, teils ausserhalb (links, unten)
        // und mit Versatz des Arbeitsbereichs – Ergebnis wie je Bildpunkt
        let (w, h, extra) = (5i32, 4i32, 2usize);
        let mut data = Vec::new();
        for yy in 0..h {
            for xx in 0..w {
                data.extend_from_slice(&(0x1234u16.wrapping_mul((yy * 7 + xx + 1) as u16)).to_le_bytes());
            }
            data.extend_from_slice(&[0xEE; 2]);
        }
        let mut p = Puffer::neu(8, 6, 0);
        let mut z = Zeichner::neu(&mut p);
        z.ox = 1;
        z.oy = 1;
        z.clip = Clip { x0: 1, y0: 1, x1: 8, y1: 4 };
        z.bild(&data, w, h, -2, 1, 16, &[], extra as i32);
        let beruehrt = z.beruehrt;
        for py in 0..6i32 {
            for px in 0..8i32 {
                let (bx, by) = (px - 1 + 2, py - 1 - 1);
                let innen = (1..8).contains(&px) && (1..4).contains(&py) && (0..w).contains(&bx) && (0..h).contains(&by);
                let soll = if innen {
                    let o = by as usize * (2 * w as usize + extra) + 2 * bx as usize;
                    u16::from_le_bytes([data[o], data[o + 1]])
                } else {
                    zu565(0)
                };
                assert_eq!(p.px[py as usize * 8 + px as usize], soll, "Bildpunkt {px},{py}");
            }
        }
        assert_eq!(beruehrt, Clip { x0: 1, y0: 2, x1: 4, y1: 4 });
        // 24 und 32 bpp: dieselbe Lage und derselbe Beschnitt
        for n in [3usize, 4] {
            let data: Vec<u8> = (0..h as usize * (w as usize * n + extra)).map(|i| (i * 37 + 11) as u8).collect();
            let mut p = Puffer::neu(8, 6, 0);
            let mut z = Zeichner::neu(&mut p);
            (z.ox, z.oy) = (1, 1);
            z.clip = Clip { x0: 1, y0: 1, x1: 8, y1: 4 };
            z.bild(&data, w, h, -2, 1, 8 * n as u32, &[], extra as i32);
            assert_eq!(z.beruehrt, beruehrt);
            for py in 0..6i32 {
                for px in 0..8i32 {
                    let (bx, by) = (px - 1 + 2, py - 1 - 1);
                    let innen = (1..8).contains(&px) && (1..4).contains(&py) && (0..w).contains(&bx) && (0..h).contains(&by);
                    let o = if innen { by as usize * (w as usize * n + extra) + n * bx as usize } else { 0 };
                    let soll = if innen { u32::from(data[o + 2]) << 16 | u32::from(data[o + 1]) << 8 | u32::from(data[o]) } else { 0 };
                    assert_eq!(p.px[py as usize * 8 + px as usize], zu565(soll), "{n} Byte: Bildpunkt {px},{py}");
                }
            }
        }
        // zu wenig Daten: endet an der ersten unvollständigen Zeile
        let mut p = Puffer::neu(4, 4, 0);
        let mut z = Zeichner::neu(&mut p);
        z.bild(&[0xFF; 2 * 4 + 3], 4, 2, 0, 0, 16, &[], 0);
        assert_eq!(&p.px[..4], &[0xFFFF; 4]);
        assert_eq!(&p.px[4..8], &[0; 4]);
    }

    /// Z19: riesige Masse aus einem C-Programm (Funktion 65/73) – nur der
    /// sichtbare Teil wird gelesen und gezeichnet, kein Überlauf, schnell.
    #[test]
    fn riesige_masse_nur_sichtbarer_teil() {
        let t = std::time::Instant::now();
        let mut p = Puffer::neu(8, 4, 0);
        let mut z = Zeichner::neu(&mut p);
        // 32-bpp-Quelle 2×2 (weiss), Ziel und Quelle „0x7FFFFFFF“ gross
        let q = [0xFFu8; 16];
        z.blit32((1, 1, i32::MAX, i32::MAX), (0, 0, i32::MAX, i32::MAX), &q, 8, false);
        assert_eq!((z.lesen(1, 1), z.lesen(2, 2), z.lesen(3, 1)), (0xFFFFFF, 0xFFFFFF, 0), "nur die 2×2 Daten");
        // Ziel am Rand von i32
        z.blit32((i32::MAX - 1, i32::MAX - 1, i32::MAX, i32::MAX), (0, 0, 2, 2), &q, 8, false);
        z.blit32((-5, -5, 10, 10), (i32::MAX - 3, i32::MAX - 3, 10, 10), &q, 8, false);
        // Bild 32767 × 32767 mit 24 bpp, aber nur 4 Zeilen à 3 Byte Daten
        let mut p = Puffer::neu(8, 4, 0);
        let mut z = Zeichner::neu(&mut p);
        z.bild(&[0xFF; 3 * 32767 * 2], 32767, 32767, 0, 0, 24, &[], 0);
        assert_eq!((z.lesen(7, 1), z.lesen(0, 2)), (0xFFFFFF, 0), "zwei volle Zeilen, dann Ende");
        z.bild(&[0xFF; 16], i32::MAX, i32::MAX, i32::MAX - 1, 0, 32, &[], 0);
        z.bild(&[0xFF; 16], 4, 4, 0, 0, 16, &[], i32::MIN);
        // 32 Bit: Breite mal Bytes je Bildpunkt lief über und wurde klein,
        // der Griff in die Zeile ging daneben
        z.bild(&[0xFF; 64], 0x4000_0001, 2, 0, 0, 32, &[], 0);
        z.bild(&[0xFF; 64], 0x5555_5556, 2, 0, 0, 24, &[], 0);
        z.bild(&[0xFF; 64], i32::MAX, 2, 0, 0, 16, &[], i32::MAX);
        assert!(t.elapsed() < std::time::Duration::from_secs(1), "{:?}", t.elapsed());
    }

    #[test]
    fn bild_16bpp_zeilenkopie_behandelt_unaligned_source_und_padding() {
        let mut storage = vec![0; 11];
        let start = if (storage.as_ptr() as usize) & 1 == 0 { 1 } else { 2 };
        let pixels = [0x34, 0x12, 0x78, 0x56, 0xBB, 0xEF, 0xCD, 0xCD, 0xAB];
        storage[start..start + pixels.len()].copy_from_slice(&pixels);
        let data = &storage[start..start + pixels.len()];
        assert_eq!((data.as_ptr() as usize) & 1, 1);

        let mut p = Puffer::neu(2, 2, 0);
        Zeichner::neu(&mut p).bild(data, 2, 2, 0, 0, 16, &[], 1);
        assert_eq!(p.px, [0x1234, 0x5678, 0xCDEF, 0xABCD]);
    }

    #[test]
    fn farben_hin_und_zurueck() {
        for c in [0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF] {
            assert_eq!(von565(zu565(c)), c);
        }
    }

    #[test]
    fn linie_mit_endpunkt_und_clip() {
        let mut p = Puffer::neu(10, 10, 0);
        let mut z = Zeichner::neu(&mut p);
        z.linie(0, 0, 9, 9, 0xFFFFFF);
        z.linie(-5, 2, 20, 2, 0xFF0000);
        assert_eq!(z.lesen(9, 9), 0xFFFFFF);
        assert_eq!(z.lesen(0, 2), 0xFF0000);
        assert_eq!(z.lesen(9, 2), 0xFF0000);
        assert_eq!(z.lesen(3, 4), 0);
    }

    #[test]
    fn palettenbild_1bit_msb_zuerst() {
        let mut p = Puffer::neu(8, 1, 0);
        let mut z = Zeichner::neu(&mut p);
        z.bild(&[0b1000_0001], 8, 1, 0, 0, 1, &[0x000000, 0xFFFFFF], 0);
        assert_eq!(z.lesen(0, 0), 0xFFFFFF);
        assert_eq!(z.lesen(1, 0), 0);
        assert_eq!(z.lesen(7, 0), 0xFFFFFF);
    }
}
