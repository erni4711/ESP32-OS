//! H5: Den Bildschirm in Kacheln ausgeben, ohne eigenes Vollbild im PSRAM.
//!
//! Die Anzeige hat `N` Bildspeicher im Wechsel. Je Bildspeicher steht hier,
//! was darin noch veraltet ist – je Kachel das kleinste Rechteck. Ein neues
//! Bild setzt genau das zusammen: Kachel für Kachel im schnellen internen
//! RAM, direkt aus den Fensterbildern. Beide Kerne können gleichzeitig
//! Kacheln zeichnen ([`Auftrag::zeichnen`] liest nur).

use crate::blaettern::NEU;
use crate::fenster::{self, Bilder, Grund, Schleier, Vorgeholt, Welt};
use crate::grafik::{Clip, Puffer, Zeichner};
use crate::prozess::kern_abschnitt;
use crate::schau::Laeufer;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::OnceLock;

/// Kachel in logischen Punkten. Beides ist durch 4 teilbar: So liegen ihre
/// Kanten in jedem Massstab genau auf einem Gerätepunkt. Im Massstab 2
/// hochkant: gedreht sind ihre Zeilen dann 128 Punkte lang, das schreibt die
/// DMA am schnellsten (gemessen am Waveshare: 64 × 128 Gerätepunkte 13,7 ms
/// für das ganze Bild, 128 × 64 Punkte 14,6 ms).
pub fn kachel() -> (i32, i32) {
    if crate::mass::display() == crate::mass::Mass::ZWEI { (32, 64) } else { (64, 32) }
}

const LEER: Clip = Clip { x0: 0, y0: 0, x1: 0, y1: 0 };

/// Die Stücke eines Bilds, der Reihe nach geplant: Was dasteht, kann schon
/// gezeichnet werden, während die übrigen noch entstehen.
#[derive(Default)]
struct Plan {
    /// (je Stück die Bilder dazu, einmal gesucht)
    stuecke: Vec<OnceLock<(Clip, Bilder)>>,
    anzahl: AtomicUsize,
    ende: AtomicBool,
}

impl Plan {
    /// Platz für `n` Stücke, alle noch offen.
    fn leeren(&mut self, n: usize) {
        let bisher = core::mem::take(self.anzahl.get_mut()).min(self.stuecke.len());
        // Bleibt für immer: nicht mitten in den Pool der Programme, dort teilte
        // es den Platz für das nächste grosse (Test `speicher_waveshare`,
        // 26.12.). War der Heap des Systems zu voll, zieht es um, sobald dort
        // wieder Platz ist
        let da = self.stuecke.capacity();
        let im_pool = crate::bereichspool::enthaelt(self.stuecke.as_ptr() as usize);
        if da < n {
            self.stuecke = Vec::new();
        }
        let platz = if da < n { n + n / 2 } else { da };
        match if da < n || im_pool { crate::alloc::im_system(platz) } else { None } {
            Some(neu) => self.stuecke = neu,
            None if da < n => self.stuecke = Vec::with_capacity(platz),
            None => self.stuecke[..bisher].iter_mut().for_each(|s| *s = OnceLock::new()),
        }
        if self.stuecke.len() < n {
            self.stuecke.resize_with(n, OnceLock::new);
        }
        *self.ende.get_mut() = false;
    }
}

/// Ein Bild, Stück für Stück zusammenzusetzen (jedes auf 4 Punkte
/// ausgerichtet, höchstens eine Kachel gross).
pub struct Auftrag<'a> {
    welt: &'a Welt,
    plan: &'a Plan,
    /// Woraus [`Auftrag::planen`] die Stücke macht.
    ganze: &'a [Clip],
    /// Inhalt, der rollt, ohne etwas darüber
    allein: Option<Laeufer<'a>>,
    /// Aus dem angezeigten Bildspeicher zu übernehmen: Dort zeichnet ein
    /// Programm gerade, zu sehen bleibt der bisherige Stand (Q2.2).
    pub halten: &'a [Clip],
    /// Alle Kacheln, die so stehen bleiben, auch wo es im Ziel schon steht
    /// (aufsteigend, für Tests).
    #[cfg(not(target_os = "espidf"))]
    pub gehalten: &'a [usize],
}

/// Ein zweites Bild mit weniger Gerätepunkten braucht keinen Platz in der
/// Kachel: Bis die DMA es geholt hat, ist die CPU damit über den Cache fertig.
pub const SCHLEIER_AB: usize = 512;

impl Auftrag<'_> {
    /// Zu jedem Stück seine Bilder suchen. `vor` sieht jedes Bild, bevor das
    /// Stück freigegeben ist, `da` seine Nummer gleich danach. Genau einmal
    /// zu rufen (ausser [`Kachelschirm::aktualisieren`] hat es schon getan).
    pub fn planen(&self, mut vor: impl FnMut(&Grund), mut da: impl FnMut(usize)) {
        let mut n = 0;
        // Das Bild einer Schaufläche ändert sich nicht: Einmal gesehen, muss
        // es niemand mehr aus dem Cache holen (bei 4 MB dauert das)
        let schau = self.welt.schau_bild();
        let sauber = schau.filter(|s| s.1.load(Relaxed)).map(|s| s.0);
        let mut gesehen = false;
        let mut dazu = |r: Clip, b: Bilder| {
            for q in b.grund.iter().chain(b.schleier.iter().map(|s| &s.1)).filter(|q| Some(q.px) != sauber) {
                gesehen |= schau.is_some_and(|s| s.0 == q.px);
                vor(q);
            }
            if self.plan.stuecke[n].set((r, b)).is_ok() {
                n += 1;
                self.plan.anzahl.store(n, Release);
                da(n - 1);
            }
        };
        let bilder = |r| self.allein.and_then(|q| q.bilder(r)).unwrap_or_else(|| self.welt.bilder(r));
        for &r in self.ganze {
            dazu(r, bilder(r));
        }
        if let Some((_, s)) = schau.filter(|_| gesehen) {
            s.store(true, Relaxed);
        }
        self.plan.ende.store(true, Release);
    }

    /// Gibt es Stück `i`? None: Das steht noch nicht fest.
    pub fn gibt_es(&self, i: usize) -> Option<bool> {
        // (erst `ende`: Danach kommt keines mehr dazu)
        let ende = self.plan.ende.load(Acquire);
        let da = i < self.plan.anzahl.load(Acquire);
        (da || ende).then_some(da)
    }

    /// So viele Stücke sind es, wenn alles geplant ist.
    pub fn anzahl(&self) -> usize {
        self.plan.anzahl.load(Acquire)
    }

    /// Lohnt es sich, einen zweiten Kern zu wecken?
    pub fn viel(&self) -> bool {
        self.ganze.len() + self.halten.len() > 2
    }

    fn eintrag(&self, i: usize) -> &(Clip, Bilder) {
        self.plan.stuecke[i].get().expect("Stück ist geplant")
    }

    /// Stück `i` (logisch, auf dem Schirm).
    pub fn stueck(&self, i: usize) -> Clip {
        self.eintrag(i).0
    }

    /// Was bei Stück `i` übereinander liegt (für Fehlermeldungen der Tests).
    #[cfg(not(target_os = "espidf"))]
    pub fn beschreibung(&self, i: usize) -> String {
        format!("{:?} {}", self.eintrag(i).1, self.welt.beschreibung())
    }

    /// Stück `i` in `kachel` zeichnen; es beginnt dort in der Ecke (0, 0).
    pub fn zeichnen(&self, i: usize, kachel: &mut Puffer) {
        let r = self.stueck(i);
        let mut z = Zeichner::neu(kachel);
        (z.ox, z.oy) = (-r.x0, -r.y0);
        self.welt.komponieren_in(&mut z, r);
    }

    /// Das Rechteck `r` (höchstens eine Kachel), wie es jetzt aussehen muss,
    /// auch wo sich nichts geändert hat (für Tests).
    #[cfg(not(target_os = "espidf"))]
    pub fn vergleich(&self, r: Clip, kachel: &mut Puffer) {
        let mut z = Zeichner::neu(kachel);
        (z.ox, z.oy) = (-r.x0, -r.y0);
        self.welt.komponieren_ueber(&mut z, r, Vorgeholt { alles: true, ..Vorgeholt::default() });
    }

    /// Das Bild, das unter Stück `i` ganz allein den Grund bildet; es gilt,
    /// solange der Auftrag läuft.
    pub fn grund(&self, i: usize) -> Option<Grund> {
        self.eintrag(i).1.grund
    }

    /// Braucht das zweite Bild von Stück `i` eine Kachel für sich?
    pub fn zwei_kacheln(&self, i: usize) -> bool {
        self.schleier(i).is_some_and(|(s, q)| !matches!(s, Schleier::Direkt(_)) && q.masse.0 * q.masse.1 >= SCHLEIER_AB)
    }

    /// Das zweite Bild von Stück `i`: Es liegt halb durchsichtig über dem
    /// ganzen Stück (Fenster, das erscheint oder verschwindet) oder füllt
    /// einen Teil davon (Kante eines Fensters).
    pub fn schleier(&self, i: usize) -> Option<(Schleier, Grund)> {
        self.eintrag(i).1.schleier
    }

    /// Stück `i` fertig zeichnen: Sein Grund steht schon in `kachel`
    /// (`grund`), das Bild des Schleiers liegt im selben Raster in `schleier`
    /// ([`Schleier::Direkt`]: Es steht auch schon in `kachel`).
    pub fn zeichnen_ueber(&self, i: usize, kachel: &mut Puffer, grund: bool, schleier: Option<(Schleier, &[u16])>) {
        let r = self.stueck(i);
        let mut z = Zeichner::neu(kachel);
        (z.ox, z.oy) = (-r.x0, -r.y0);
        let b = &self.eintrag(i).1;
        let da = Vorgeholt { grund, schleier, rolle: b.rolle, karte: b.karte.filter(|_| grund), deckel: b.deckel, alles: false };
        match self.allein.filter(|_| b.allein) {
            Some(q) => q.allein_zeichnen(&mut z, r, da),
            None => self.welt.komponieren_ueber(&mut z, r, da),
        }
    }
}

/// So viele Gerätepunkte kamen aus gepackten Fensterbildern (für Tests).
#[cfg(not(target_os = "espidf"))]
pub static AUSGEPACKT: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// Wohin die Zeit beim Zusammensetzen geht: Takte beider Kerne seit dem
/// letzten Ablesen, nach [`Anteil`] (Messung am Board; am PC null).
pub static ANTEILE: [AtomicU32; 11] = [const { AtomicU32::new(0) }; 11];

#[derive(Clone, Copy)]
pub enum Anteil {
    Schatten,
    Rand,
    Kopieren,
    WartenHolen,
    Drehen,
    WartenBringen,
    /// Fenster, die erscheinen oder verschwinden
    Mischen,
    /// Inhalt, der rollt
    Rollen,
    /// auf ein Fensterbild, in das gerade jemand zeichnet
    WartenBild,
    /// auf den anderen Kern
    WartenKern,
    /// aus einem abgelegten Bild
    Auspacken,
}

fn takte() -> u32 {
    #[cfg(target_arch = "riscv32")]
    {
        let t: u32;
        // SAFETY: liest nur den Taktzähler dieses Kerns.
        unsafe { core::arch::asm!("csrr {}, mcycle", out(reg) t, options(nomem, nostack)) };
        t
    }
    #[cfg(not(target_arch = "riscv32"))]
    0
}

/// `f` ausführen und seine Zeit bei `a` verbuchen.
#[inline]
pub fn gemessen<T>(a: Anteil, f: impl FnOnce() -> T) -> T {
    let t = takte();
    let r = f();
    ANTEILE[a as usize].fetch_add(takte().wrapping_sub(t), Relaxed);
    r
}

/// Buch über die Bildspeicher der Anzeige.
pub struct Kachelschirm<const N: usize> {
    /// Je Bildspeicher und Kachel: was darin veraltet ist.
    offen: [Vec<Clip>; N],
    /// … und in welchen ihrer Bänder ([`BAND`]), ein Bit je Band: Beim Rollen
    /// bleiben die Lücken zwischen den Zeilen einer Liste, wie sie sind.
    baender: [Vec<u32>; N],
    /// Grösse in Kacheln.
    raster: (i32, i32),
    stuecke: Vec<Clip>,
    /// Stücke, bevor die Lücken herausgeschnitten sind
    roh: Vec<Clip>,
    /// Kacheln, die ein zeichnendes Programm hält (aufsteigend), und was davon
    /// aus dem gezeigten Bild zu kopieren ist.
    gehalten: Vec<usize>,
    halten: Vec<Clip>,
    /// Je Bildspeicher und Kachel eine Nummer für das, was darin steht: Bei
    /// derselben ist es dasselbe, und zu kopieren gibt es nichts.
    inhalt: [Vec<u32>; N],
    nummer: u32,
    /// Bildspeicher des letzten neuen Bilds.
    zuletzt: usize,
    plan: Plan,
    /// Beim letzten Mal blieb etwas stehen: auch ohne Änderung nachsehen.
    pub wartet: bool,
    /// Slot und Rechteck der Fenster, wie sie im letzten Bild standen.
    lagen: Vec<(usize, Clip)>,
    /// Ein Fenster ist in Bewegung, blieb aber stehen, weil sein Programm
    /// gerade zeichnet (Messung: Das ist ein Aussetzer, keine Pause).
    pub ruckelt: bool,
    /// Stand der Welt im letzten Bild (`sys::mitlesen` nennt denselben,
    /// solange sich nichts geändert hat).
    pub stand: u32,
    /// Fläche des letzten Bilds in logischen Punkten (Messung).
    pub letzte_flaeche: i64,
}

impl<const N: usize> Default for Kachelschirm<N> {
    fn default() -> Self {
        Kachelschirm { offen: [const { Vec::new() }; N], baender: [const { Vec::new() }; N], raster: (0, 0), stuecke: Vec::new(), roh: Vec::new(), gehalten: Vec::new(), halten: Vec::new(), inhalt: [const { Vec::new() }; N], nummer: 0, zuletzt: 0, plan: Plan::default(), wartet: false, lagen: Vec::new(), ruckelt: false, stand: 0, letzte_flaeche: 0 }
    }
}

/// Höhe eines Bands in logischen Punkten.
const BAND: i32 = 4;
/// So viele Bänder ohne Änderung trennen ein Stück in zwei: Ein Stück mehr
/// kostet so viel wie rund 20 Reihen.
const LUECKE: u32 = 4;

/// Bits der Bänder einer Kachel, die bei `oben` beginnt, für `y0..y1`.
fn baender(oben: i32, y0: i32, y1: i32) -> u32 {
    let (ab, bis) = ((y0 - oben) / BAND, (y1 - oben + BAND - 1) / BAND);
    ((1u64 << bis) - (1u64 << ab)) as u32
}

/// Das Stück `r` ohne seine Lücken: `baender` sagt, wo in der Kachel, die bei
/// `oben` beginnt, sich etwas ändert.
fn ohne_luecken(r: Clip, oben: i32, mut baender: u32, dazu: &mut dyn FnMut(Clip)) {
    while baender != 0 {
        let ab = baender.trailing_zeros();
        // Bis zur ersten Lücke, die sich lohnt
        let mut bis = ab;
        loop {
            bis += (baender >> bis).trailing_ones();
            let weiter = baender.checked_shr(bis).unwrap_or(0);
            if weiter == 0 || weiter.trailing_zeros() >= LUECKE {
                break;
            }
            bis += weiter.trailing_zeros();
        }
        dazu(Clip { y0: r.y0.max(oben + ab as i32 * BAND), y1: r.y1.min(oben + bis as i32 * BAND), ..r });
        baender &= !(((1u64 << bis) - 1) as u32);
    }
}

/// Auf ganze Bänder erweitert, und wo der Massstab nicht aufgeht, auch quer
/// auf Vielfache von 4. Sonst bleibt es dort genau: Neben einer Liste, die
/// rollt, zeichnete jedes Bild sonst Streifen von drei Punkten mit, die sich nie
/// ändern (am Waveshare rund 1,5 ms je Bild).
fn ausgerichtet(r: Clip, m: crate::mass::Mass) -> Clip {
    let q = if m.viertel() % 4 == 0 { 0 } else { 3 };
    Clip { x0: r.x0 & !q, y0: r.y0 & !3, x1: (r.x1 + q) & !q, y1: (r.y1 + 3) & !3 }
}

impl<const N: usize> Kachelschirm<N> {
    /// Rechteck in jedem Bildspeicher als veraltet merken.
    fn dazu(&mut self, r: Clip, ganz: Clip) {
        let r = ausgerichtet(r.schnitt(ganz), crate::mass::display()).schnitt(ganz);
        if r.leer() {
            return;
        }
        let (kw, kh) = kachel();
        for ky in r.y0 / kh..=(r.y1 - 1) / kh {
            for kx in r.x0 / kw..=(r.x1 - 1) / kw {
                let k = Clip { x0: kx * kw, y0: ky * kh, x1: (kx + 1) * kw, y1: (ky + 1) * kh };
                let teil = r.schnitt(k);
                let (i, bits) = ((ky * self.raster.0 + kx) as usize, baender(k.y0, teil.y0, teil.y1));
                for (o, b) in self.offen.iter_mut().zip(&mut self.baender) {
                    o[i] = o[i].vereinigung(teil);
                    b[i] |= bits;
                }
            }
        }
    }

    /// Was in nebeneinander liegenden Kacheln veraltet ist (`streifen` umfasst
    /// alles davon), in Stücke schneiden.
    fn zerlegen(&mut self, w: &Welt, ziel: usize, streifen: Clip, (kw, kh): (i32, i32)) {
        if streifen.leer() {
            return;
        }
        let ky = streifen.y0 / kh;
        self.roh.clear();
        // Schmale Kacheln passend zu den Bildern neu schneiden
        if kw < 64 { w.schneiden(streifen, kw, &mut self.roh) } else { self.roh.push(streifen) }
        let kanten = kw < 64 && w.kante_in(streifen);
        for &r in &self.roh {
            let zeile = (ky * self.raster.0) as usize;
            let bits = self.baender[ziel][zeile + (r.x0 / kw) as usize..=zeile + ((r.x1 - 1) / kw) as usize].iter().fold(0, |a, b| a | b);
            ohne_luecken(r, ky * kh, bits, &mut |r| {
                // (was von einer Karte der App-Übersicht dazugehört, ist
                // grösser als das Stück und muss auch in eine Kachel)
                let y = if kanten { w.teilen(r) } else { None }.unwrap_or(r.y1);
                for r in [Clip { y1: y, ..r }, Clip { y0: y, ..r }].into_iter().filter(|r| !r.leer()) {
                    let hoch = (r.y1 - r.y0 + 3) / 4;
                    let n = w.karten_stuecke(r).min(hoch);
                    let y = |i: i32| r.y0 + hoch * i / n * 4;
                    self.stuecke.extend((0..n).map(|i| Clip { y0: y(i), y1: y(i + 1).min(r.y1), ..r }));
                }
            });
        }
    }

    /// Hat sich etwas geändert, das nächste Bild für Bildspeicher `ziel`
    /// zusammensetzen: `ausgeben` zeichnet die Stücke und kehrt erst zurück,
    /// wenn sie alle dort stehen. Während es läuft, ist die Welt gesperrt.
    /// Liefert, ob es ein neues Bild gibt.
    pub fn aktualisieren(&mut self, ziel: usize, ausgeben: &mut dyn FnMut(&Auftrag<'_>)) -> bool {
        self.aktualisieren_nebenher(ziel, self.zuletzt, &mut |a| {
            a.planen(|_| (), |_| ());
            ausgeben(a);
        })
    }

    /// Dasselbe, aber `ausgeben` ruft selbst [`Auftrag::planen`], während ein
    /// anderer Kern schon zeichnet. `gezeigt` = der Bildspeicher, der gerade
    /// zu sehen ist.
    pub fn aktualisieren_nebenher(&mut self, ziel: usize, gezeigt: usize, ausgeben: &mut dyn FnMut(&Auftrag<'_>)) -> bool {
        kern_abschnitt(|| {
            fenster::mit_welt(|w| {
                let jetzt = crate::zeit::nanos();
                let dran = crate::bildtakt::dran(jetzt);
                w.leuchten_takt(dran);
                w.einblenden_takt(dran);
                w.abgang_takt(dran);
                let ganz = Clip { x0: 0, y0: 0, x1: w.w, y1: w.h };
                let (kw, kh) = kachel();
                let raster = ((w.w + kw - 1) / kw, (w.h + kh - 1) / kh);
                let neu = raster != self.raster;
                // Z115: der Vorhang zeigt, was schon auf dem Bildschirm steht
                if w.vorhang_wartet() && !neu {
                    w.fertiges_genommen(jetzt, &[]);
                    return false;
                }
                if neu {
                    self.raster = raster;
                    let n = (raster.0 * raster.1) as usize;
                    self.offen.iter_mut().for_each(|o| *o = vec![LEER; n]);
                    self.baender.iter_mut().for_each(|b| *b = vec![0; n]);
                    // (was da steht, weiss niemand)
                    self.inhalt.iter_mut().enumerate().for_each(|(i, k)| *k = vec![i as u32; n]);
                    self.nummer = N as u32;
                    self.dazu(ganz, ganz);
                }
                // (auch wenn sich sonst nichts rührt: Ein gepacktes Bild sieht nur
                // ungefähr so aus, wie es soll)
                w.abgelegte_wecken();
                // (Wo beim Rollen vorher und nachher nichts steht, bleibt es)
                let rollte = w.rolle_gerollt((kw, kh), &mut |r| self.dazu(r, ganz)) | w.blatt_gewandert((kw, kh), &mut |r| self.dazu(r, ganz));
                let rects = core::mem::take(&mut w.schmutz);
                self.ruckelt = false;
                if rects.is_empty() && !rollte && !neu && !self.wartet {
                    w.fertiges_genommen(jetzt, &[]);
                    return false;
                }
                rects.iter().for_each(|r| self.dazu(*r, ganz));
                // Q2.2: Über Fenstern, deren Programm gerade neu zeichnet,
                // bleibt der bisherige Stand stehen, bis es fertig ist
                let mut arbeit = w.in_arbeit_slots(jetzt);
                let mut bilder = w.sichtbare_bilder();
                bilder.extend(w.blatt_neues());
                let sperren = if neu {
                    fenster::alle_bilder_sperren(&bilder)
                } else {
                    let (frei, besetzt) = fenster::bilder_sperren(&bilder);
                    arbeit.extend(besetzt);
                    frei
                };
                w.fertiges_genommen(jetzt, &arbeit);
                // Wo ein solches Fenster zuletzt stand und wo es hin soll:
                // Es springt nachher als Ganzes, statt halb zu fehlen
                let vorher = |s: usize| self.lagen.iter().find(|l| l.0 == s).map_or(LEER, |l| l.1);
                self.ruckelt = arbeit.iter().any(|&s| !vorher(s).leer() && vorher(s) != w.fenster_rechteck(s));
                let seite = w.blatt_in_arbeit(arbeit.contains(&NEU), jetzt).map(|r| (NEU, r));
                let arbeit: Vec<(usize, Clip)> = arbeit.iter().flat_map(|&s| w.karten_halten(s, [vorher(s), w.fenster_rechteck(s), w.einblenden_unten(s)]).map(|r| (s, r))).chain(seite).filter(|r| !r.1.leer()).collect();
                self.stuecke.clear();
                self.gehalten.clear();
                self.halten.clear();
                w.fest = sperren.iter().map(|(s, g)| (*s, &**g as *const Puffer as usize)).collect();
                w.rolle_quelle();
                // (schmale Kacheln, die nebeneinander liegen, in einem Zug)
                let schmal = kw < 64;
                let mut streifen = LEER;
                // (hängt das Fenster am Finger?)
                let gezogen: Vec<bool> = arbeit.iter().map(|&(s, _)| vorher(s) != w.fenster_rechteck(s)).collect();
                let stehen_still: Vec<usize> = if arbeit.is_empty() { Vec::new() } else { self.lagen.iter().filter(|l| l.1 == w.fenster_rechteck(l.0)).map(|l| l.0).collect() };
                for i in 0..self.offen[ziel].len() {
                    let r = &self.offen[ziel][i].clone();
                    if r.leer() {
                        continue;
                    }
                    // (H6: Ein Inhalt, der rollt, steht nicht im Fensterbild. Aber
                    // wird das Fenster gezogen, springt er mit dem Rahmen)
                    let gehalten = !neu && arbeit.iter().zip(&gezogen).any(|((s, a), gezogen)| !a.schnitt(*r).leer() && (*gezogen || !w.rolle_deckt(*s, *r) || w.rolle_wandert(*s) || w.einblenden_laeuft(*s)) && !w.davor_gedeckt(*s, *r, &stehen_still));
                    if gehalten {
                        self.gehalten.push(i);
                        // (nebeneinander am Stück: Jeder Auftrag an die DMA
                        // kostet für sich rund 37 µs)
                        if self.inhalt[ziel][i] != self.inhalt[gezeigt][i] {
                            match self.halten.last_mut() {
                                Some(l) if (l.x1, l.y0, l.y1) == (r.x0, r.y0, r.y1) => l.x1 = r.x1,
                                _ => self.halten.push(*r),
                            }
                        }
                    } else if schmal && !streifen.leer() && (streifen.x1, streifen.y0 / kh) == (r.x0, r.y0 / kh) {
                        streifen = streifen.vereinigung(*r);
                    } else {
                        self.zerlegen(w, ziel, core::mem::replace(&mut streifen, *r), (kw, kh));
                    }
                }
                self.zerlegen(w, ziel, streifen, (kw, kh));
                self.wartet = !self.gehalten.is_empty();
                if self.stuecke.is_empty() {
                    w.fest.clear();
                    w.rolle_quelle();
                    return false;
                }
                // Gehaltenes bleibt offen: Dieser Bildspeicher bekommt dort
                // vorerst nur, was gerade zu sehen ist
                self.nummer = self.nummer.wrapping_add(1);
                let mut stehen = self.gehalten.iter().peekable();
                for i in 0..self.offen[ziel].len() {
                    if stehen.next_if(|&&g| g == i).is_some() {
                        self.inhalt[ziel][i] = self.inhalt[gezeigt][i];
                    } else if !self.offen[ziel][i].leer() {
                        (self.offen[ziel][i], self.baender[ziel][i]) = (LEER, 0);
                        self.inhalt[ziel][i] = self.nummer;
                    }
                }
                self.zuletzt = ziel;
                let gehalten = |s: usize| arbeit.iter().any(|a| a.1 == w.fenster_rechteck(s));
                self.lagen.retain(|l| gehalten(l.0));
                for s in bilder.iter().map(|b| b.0).chain(w.alte_bilder()) {
                    if !self.lagen.iter().any(|l| l.0 == s) {
                        self.lagen.push((s, w.fenster_rechteck(s)));
                    }
                }
                self.letzte_flaeche = self.stuecke.iter().map(|r| r.flaeche()).sum();
                self.stand = w.aenderungen;
                self.plan.leeren(self.stuecke.len());
                ausgeben(&Auftrag {
                    welt: w,
                    plan: &self.plan,
                    ganze: &self.stuecke,
                    allein: w.rollt_allein(),
                    halten: &self.halten,
                    #[cfg(not(target_os = "espidf"))]
                    gehalten: &self.gehalten,
                });
                w.fest.clear();
                w.rolle_quelle();
                crate::bildtakt::bild(dran);
                true
            })
        })
    }

    /// Wo sich im letzten Bild etwas geändert hat (Messung).
    pub fn letzter_kasten(&self) -> Clip {
        self.stuecke.iter().fold(crate::grafik::LEER, |c, r| c.vereinigung(*r))
    }

    /// Im Leerlauf: Was im Bildspeicher `ziel` veraltet ist, steht im
    /// gezeigten (`quelle`) schon richtig. Liefert Stücke (zusammen rund
    /// `flaeche` Punkte), die der Aufrufer jetzt von dort hinüberkopiert.
    /// Danach zeichnet das nächste Bild nur noch, was sich wirklich ändert –
    /// sonst holte schon ein Tipp nach einem grossen Neuzeichnen alles nach.
    pub fn nachziehen(&mut self, ziel: usize, quelle: usize, flaeche: i64) -> &[Clip] {
        self.stuecke.clear();
        let mut n = 0;
        let breit = self.raster.0.max(1) as usize;
        for i in 0..self.offen[ziel].len() {
            let r = self.offen[ziel][i];
            // (was auch im gezeigten fehlt, hält ein Programm: Das bleibt
            // offen, aber das Bild dazwischen muss es nicht mehr kopieren)
            let gehalten = !self.offen[quelle][i].leer();
            if r.leer() || gehalten && self.inhalt[ziel][i] == self.inhalt[quelle][i] {
                continue;
            }
            if n >= flaeche {
                break;
            }
            if !gehalten {
                (self.offen[ziel][i], self.baender[ziel][i]) = (LEER, 0);
            }
            self.inhalt[ziel][i] = self.inhalt[quelle][i];
            n += r.flaeche();
            match self.stuecke.last_mut() {
                Some(l) if i % breit != 0 && (l.x1, l.y0, l.y1) == (r.x0, r.y0, r.y1) => l.x1 = r.x1,
                _ => self.stuecke.push(r),
            }
        }
        &self.stuecke
    }

    /// Alles neu ausgeben (Bild gedreht, Bildspeicher anders benutzt).
    pub fn alles(&mut self) {
        self.raster = (0, 0);
    }
}
