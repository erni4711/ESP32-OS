//! H6: Rollflächen – Inhalt rollt mit der Bildrate des Displays, auch wenn
//! sein Programm für ein ganzes Bild viel länger braucht.
//!
//! Vorher zeichnete ein Programm bei jedem Schritt seine ganze Liste neu (am
//! Guition 5 bis 34 Bilder/s). Jetzt meldet es nur, wo der Inhalt liegt und
//! wie hoch er ist ([`anmelden`]). Setzt ein Finger auf, kopiert der Kern den
//! sichtbaren Teil aus dem Fensterbild in einen Ring mit Reserve oben und
//! unten. Der Finger und der Schwung ändern danach nur den Versatz, der
//! Compositor setzt den Ring an seine neue Stelle; das Programm zeichnet
//! nebenher die Streifen, die als Nächstes kommen ([`auftrag`]).
//!
//! * Unter dem Inhalt liegt das Glas des Fensters, und das bleibt stehen: Der
//!   Ring kennt nur den Inhalt. Punkte, die genau dem Grund an ihrer Stelle
//!   gleichen, sind durchsichtig ([`FREI`]); eine Zeichenroutine muss davon
//!   nichts wissen.
//! * Den Ring zu füllen dauert am Waveshare rund 100 ms. So lange wandert das
//!   Fensterbild selbst mit dem Finger, die Lücke am Rand zeigt den Grund
//!   ([`Rolle::mitwandern`]).
//! * Fehlt ein Streifen noch, wird der Lauf davor langsamer, statt Leeres zu
//!   zeigen.
//! * Ring und Glas liegen als fertige Bilder bereit, auf die Kacheln des
//!   Compositors ausgerichtet: Am Board holt sie die DMA ([`Rolle::teil`]),
//!   die CPU legt nur noch das eine über das andere.
//! * Zur Ruhe gekommen, zeichnet das Programm dieselben Streifen noch einmal
//!   an ihrer endgültigen Stelle, der Kern setzt sie ins Fensterbild ein und
//!   gibt den Ring frei. So stimmt jeder Punkt mit einem frisch gezeichneten
//!   Fenster überein, und bis dahin geht jeder neue Wisch sofort weiter.
//! * Ohne Platz für den Ring rollt alles wie früher (`sys::rollen`).
//! * Liegt kein Finger auf und zeichnet das Programm gerade nichts, entsteht
//!   der Ring schon vorher, so gross, wie der Speicher es hergibt
//!   ([`Welt::rolle_vorbereiten`]): Dann steht alles schon da, wenn der Finger
//!   kommt, und nichts erscheint erst beim Rollen. Er weicht, sobald jemand
//!   den Platz braucht ([`bereite_weg`]).
//!
//! Sperren: Der Zustand steht in der Fensterwelt, der Compositor liest ihn
//! und den Ring unter ihrer Sperre. Das Programm schreibt in den Ring ohne sie,
//! aber nur Reihen, die noch nicht gelten; was schon gilt, ändert es nur mit
//! ihr. So wartet die Anzeige nie auf ein Programm.

use crate::alloc::Platz;
use crate::bewegung::Achse;
use crate::fenster::{self, Bild, Bilder, Fenster, Grund as Stueck, Knopf, RAHMEN, Schleier, Umriss, Vorgeholt, Welt, schmutz_rand};
use crate::glas::{Fensterglas, Fensterreihen};
use crate::grafik::{Clip, Ecken, Farbwelt, Puffer, Zeichner, zu565};
use crate::kacheln::{Anteil, gemessen};
use crate::mass::{self, Mass};
use crate::pinsel::{self, Pinsel};
use crate::prozess::{self, eigene_tid, kern_abschnitt};
use crate::schau::{Laeufer, Zug};
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;

/// x, y, Breite, Höhe in logischen Punkten
pub(crate) type Kasten = (i32, i32, i32, i32);

/// Nie einen Ring anlegen (Tests und Messung: der alte Weg).
pub static AUS: AtomicBool = AtomicBool::new(false);
/// Keinen auf Vorrat anlegen (Tests und Messung: wie es vorher war).
pub static BEREIT_AUS: AtomicBool = AtomicBool::new(false);

/// Messung: Bilder, in denen der Inhalt rollte, und die davon, in denen eine
/// Reihe noch nicht gezeichnet war (dort stand nur Grund).
pub static GEROLLT: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

/// Messung: wie lange der letzte Ring auf sich warten liess (µs): vom
/// Aufsetzen bis zum Auftrag, dann Platz, Grund, Inhalt.
static ANGELEGT: [AtomicU32; 5] = [const { AtomicU32::new(0) }; 5];

fn us() -> u32 {
    (crate::zeit::nanos() / 1000) as u32
}

/// Zeile fürs Messprotokoll, danach von vorn.
pub(crate) fn angelegt_nehmen() -> Option<String> {
    let [ab, warten, platz, grund, inhalt] = ANGELEGT.each_ref().map(|a| a.swap(0, Relaxed) as f32 / 1000.0);
    (ab > 0.0 && inhalt > 0.0).then(|| format!("Ring: {warten:.1} ms bis zum Auftrag, Platz {platz:.1}, Grund {grund:.1}, Inhalt {inhalt:.1}"))
}

/// PC: So lange (µs) braucht ein Programm für jeden Streifen, damit Tests
/// sehen, was am Board geschieht.
#[cfg(not(target_os = "espidf"))]
pub static BREMSE_US: AtomicU32 = AtomicU32::new(0);

// ------------------------------------------------- was alle gleich zeichnen

/// Höhe des weichen Auslaufs oben und unten an einer Liste.
pub const KANTE: i32 = 12;
/// Anteil des Grunds je Reihe, von der Kante nach innen (von 32).
const AUSLAUF: [u32; KANTE as usize] = [31, 29, 26, 22, 18, 14, 11, 8, 5, 3, 2, 1];

/// Hat eine Sicht dieser Grösse weiche Kanten?
pub fn kanten_da(b: i32, h: i32) -> bool {
    !crate::thema::oldschool() && b > 0 && h >= 4 * KANTE
}

/// Anteil des Grunds (von 32) in der Reihe `d` von `n` Gerätepunkten, wenn
/// dahinter noch `rest` logische Punkte verborgen sind: zwischen den Stufen
/// von [`AUSLAUF`] gerade verbunden, gerade erst angerollt noch schwach.
pub fn kante_anteil(d: i32, n: i32, rest: i32) -> u32 {
    let bei = |j: i32| AUSLAUF[j.clamp(0, KANTE - 1) as usize] as i32;
    // Mitte der Reihe in 256steln einer Stufe
    let p = (2 * d + 1) * KANTE * 128 / n.max(1) - 128;
    let (j, f) = (p >> 8, p & 255);
    let a = (bei(j) * (256 - f) + bei(j + 1) * f + 128) >> 8;
    (a * rest.clamp(0, KANTE) / KANTE) as u32
}

/// Griff der Bildlaufleiste in `l`: `n` Punkte Inhalt, davon `sichtbar` ab
/// `erste`; None, wenn alles hineinpasst.
pub fn griff(l: Kasten, n: i32, sichtbar: i32, erste: i32) -> Option<Kasten> {
    griff_ab(l, n, sichtbar, erste, 24)
}

/// Dasselbe, mindestens `min` hoch.
fn griff_ab((x, y, w, h): Kasten, n: i32, sichtbar: i32, erste: i32, min: i32) -> Option<Kasten> {
    if n <= sichtbar || sichtbar <= 0 {
        return None;
    }
    let g = (h * sichtbar / n).max(min).min(h);
    let o = (h - g) * erste.clamp(0, n - sichtbar) / (n - sichtbar).max(1);
    Some((x, y + o, w, g))
}

/// Deckung des Griffs (von 256, in der Farbe der Schrift).
pub const GRIFF_DECKUNG: i32 = 90;

/// In diesen Schritten kommt ein Inhalt zur Ruhe (logische Punkte): Nur dort
/// liegen alle Kanten auf denselben Gerätepunkten wie an jeder anderen
/// solchen Stelle.
pub fn raster() -> i32 {
    if mass::display().viertel() % 4 == 0 { 1 } else { 4 }
}

fn aufgerundet(v: i32, r: i32) -> i32 {
    (v + r - 1).div_euclid(r) * r
}

/// So weit lässt sich ein Inhalt der Höhe `inhalt` in der Sicht `sicht`
/// rollen.
pub fn hoechstens(inhalt: i32, sicht: i32) -> i32 {
    aufgerundet((inhalt - sicht).max(0), raster())
}

// ----------------------------------------------------- was ein Programm sagt

/// Wo Zeilen verschiedener Höhe beginnen (im Inhalt, aufsteigend).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grenzen {
    n: u8,
    y: [u16; 40],
}

impl Grenzen {
    pub const KEINE: Grenzen = Grenzen { n: 0, y: [0; 40] };

    /// Noch eine (was nicht mehr hineinpasst, darf ein Streifen teilen).
    pub fn dazu(&mut self, y: i32) {
        if let (Some(p), Ok(y)) = (self.y.get_mut(usize::from(self.n)), u16::try_from(y)) {
            *p = y;
            self.n += 1;
        }
    }
    fn alle(&self) -> &[u16] {
        &self.y[..self.n.into()]
    }
}

/// Eine Liste (oder ein Text) mit Bildlauf im Fenster eines Programms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sicht {
    /// welche, wenn ein Fenster mehrere hat; 0 = die Hauptsache (sie rollt
    /// auch, wenn der Finger anderswo im Fenster wischt)
    pub nr: u32,
    /// Was sie gerade zeigt (Seite, Ordner …): Etwas anderes beginnt dort,
    /// wo das Programm sagt, und nicht, wo das Vorige gerade war.
    pub seite: u32,
    /// Lage im Arbeitsbereich
    pub l: Kasten,
    /// Höhe des ganzen Inhalts
    pub inhalt: i32,
    /// Zeilen gleicher Höhe: wo die erste beginnt und wie hoch sie sind
    /// (0 = keine). Ein Streifen endet dann zwischen zwei Zeilen: Mitten in
    /// einem durchscheinenden Knopf sähe man die Naht.
    pub zeilen: (i32, i32),
    /// Dasselbe für Zeilen verschiedener Höhe.
    pub grenzen: Grenzen,
    /// Bildlaufleiste, neben der Sicht oder darin; Breite 0 = keine
    pub leiste: Kasten,
    /// So viele Punkte Rand zählt sie zu Sicht und Inhalt dazu
    pub leiste_rand: i32,
    /// Ihr Griff ist eckig und hat diese Farbe (Stil „KolibriOS“)
    pub leiste_alt: Option<u32>,
    /// Unter dem Inhalt liegt nicht einfach das Glas des Fensters: Das
    /// Programm zeichnet den Grund selbst ([`Auftrag::Grund`]).
    pub eigener_grund: bool,
    /// Wo der Inhalt weitergeht, läuft er weich aus (bei genug Höhe).
    pub kanten: bool,
    /// Der Inhalt deckt alles zu (eine Webseite): kein Glas darunter, keine
    /// weichen Kanten, und die Bildlaufleiste liegt darüber
    /// ([`crate::aufsatz`]).
    pub deckend: Option<Deckend>,
}

/// Eine Seite, die alles zudeckt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deckend {
    /// Farbe hinter ihrem Rand (0xRRGGBB)
    pub farbe: u32,
    /// Griff der waagrechten Bildlaufleiste, im Arbeitsbereich
    pub quer: Option<Kasten>,
}

impl Sicht {
    fn weich(&self) -> bool {
        self.kanten && self.deckend.is_none() && kanten_da(self.l.2, self.l.3)
    }
    /// Griff der Bildlaufleiste beim Versatz `oben`, im Arbeitsbereich.
    pub fn griff(&self, oben: i32) -> Option<Kasten> {
        let rand = self.leiste_rand;
        let min = if self.leiste_alt.is_some() { 12 } else { 24 };
        (self.leiste.2 > 0).then(|| griff_ab(self.leiste, self.inhalt + rand, self.l.3 + rand, oben, min))?
    }
    /// … wenn er im Fensterbild steht.
    fn griff_im_bild(&self, oben: i32) -> Option<Kasten> {
        self.griff(oben).filter(|_| self.deckend.is_none())
    }
}

/// Gemeldete Sicht eines Fensters.
#[derive(Clone, Copy, Debug)]
pub struct Gemeldet {
    pub sicht: Sicht,
    /// Versatz im Fensterbild, und welchen das Programm kennt
    pub oben: i32,
    pub bekannt: i32,
    /// seit dem letzten 12.1 neu gemeldet
    pub frisch: bool,
}

/// Was das Programm als Nächstes tun soll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auftrag {
    /// Nichts (mehr).
    Nichts,
    /// Den Grund der Sicht und ihrer Leiste zeichnen, ohne Inhalt.
    Grund,
    /// Einen Streifen des Inhalts zeichnen, ohne Grund.
    Streifen(Streifen),
    /// Der Inhalt liegt jetzt hier; zu zeichnen ist nichts.
    Stand(i32),
    /// Der Inhalt liegt jetzt hier, und das Fenster zeigt es noch nicht:
    /// neu zeichnen wie früher.
    Neu(i32),
}

/// Punkte `von..bis` des Inhalts, gezeichnet, als begänne die Sicht bei
/// `oben`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Streifen {
    pub oben: i32,
    pub von: i32,
    pub bis: i32,
}

/// Die Sicht ist gezeichnet, ihr Inhalt beginnt bei `oben`. Nach jedem
/// Zeichnen zu rufen, zwischen 12.1 (oder 12.3) und 12.2.
pub fn anmelden(sicht: Sicht, oben: i32) {
    crate::sys::mit_eigenem(|w, s| {
        w.mit_griffen(s, |w| w.rolle_gemeldet(s, sicht, oben));
        w.ecken_neu(s);
        Some(())
    });
}

/// Welchen Versatz das Programm zeichnen soll, das selbst `oben` zeichnen
/// würde: Schiebt der Finger gerade, liegt der Inhalt schon anderswo. Hat das
/// Programm ihn selbst versetzt, gilt das. Vor dem Zeichnen zu fragen.
pub fn lage(nr: u32, seite: u32, oben: i32) -> i32 {
    crate::sys::mit_eigenem(|w, s| Some(w.rolle_lage(s, nr, seite, oben))).unwrap_or(oben)
}

/// Ein Stück, das nie fertig wurde (das Programm tat zwischendurch etwas
/// anderes), wegwerfen.
pub(crate) fn verwerfen() {
    if pinsel::mit(|p| p.fuer_rollflaeche()) != Some(true) {
        return;
    }
    kern_abschnitt(|| {
        let weg = pinsel::arbeit_nehmen();
        if let (Some((Arbeit::Streifen(a), ..)), Some(tid)) = (&weg, eigene_tid()) {
            fenster::mit_welt(|w| {
                if w.rolle_ist(a.id, tid)
                    && let Some(r) = &mut w.rolle
                {
                    (r.einsetzen, r.ruht_seit) = (0, crate::zeit::nanos());
                    r.neue_knoepfe.clear();
                    w.rolle_wecken();
                }
            });
        }
        drop(weg);
    });
}

/// Wo der Inhalt der Sicht `nr` gerade steht, solange er rollt.
pub fn versatz(nr: u32) -> Option<i32> {
    crate::sys::mit_eigenem(|w, s| w.rolle.as_ref().filter(|r| r.slot == s && r.sicht.nr == nr && r.zeigt()).map(|r| r.lage()))
}

/// Hat das aktive Fenster etwas zu rollen (Tests)?
pub fn zu_rollen() -> bool {
    fenster::mit_welt(|w| w.aktiv().and_then(|s| w.slots[s].as_ref()).is_some_and(|f| f.sichten.iter().any(|g| g.sicht.inhalt > g.sicht.l.3)))
}

/// Lage, an der das aktive Fenster die Sicht gezeichnet hat, die ein Finger bei
/// (x, y) rollt (Tests).
pub fn gezeichnet(x: i32, y: i32) -> Option<i32> {
    fenster::mit_welt(|w| w.aktiv().and_then(|s| w.sicht_bei(s, x, y)).map(|g| g.oben))
}

/// Rollt gerade etwas im eigenen Fenster? Was nur ab und zu nachzusehen ist,
/// kann so lange warten.
pub fn rollt() -> bool {
    crate::sys::mit_eigenem(|w, s| w.rolle.as_ref().map(|r| r.slot == s && r.unterwegs())).unwrap_or(false)
}

/// Punkte `von..bis` des Inhalts sehen jetzt anders aus (ein Vorschaubild ist
/// da). true: Die Rollfläche holt sie neu; false: selbst zeichnen.
pub fn erneuern(nr: u32, von: i32, bis: i32) -> bool {
    crate::sys::mit_eigenem(|w, s| {
        let r = w.rolle.as_mut().filter(|r| r.slot == s && r.sicht.nr == nr)?;
        r.veraltet(von, bis);
        if !r.zeigt() || r.ruht() {
            return None;
        }
        w.rolle_wecken();
        Some(())
    })
    .is_some()
}

/// Der Inhalt der Sicht `nr` ist jetzt so hoch (die Seite lädt noch), ohne
/// dass das Programm sein Fenster neu gezeichnet hat. Mit [`erneuern`] sagt
/// es, was sich darin ändert.
pub fn inhalt_setzen(nr: u32, inhalt: i32) {
    crate::sys::mit_eigenem(|w, s| {
        w.mit_griffen(s, |w| {
            w.slots[s].as_mut()?.sichten.iter_mut().find(|g| g.sicht.nr == nr)?.sicht.inhalt = inhalt;
            Some(())
        })?;
        w.rolle.as_mut().filter(|r| r.slot == s && r.sicht.nr == nr)?.hoehe(inhalt);
        w.rolle_wecken();
        Some(())
    });
}

/// Ein Finger liegt auf der Sicht `nr`, und noch rollt nichts: der wievielte
/// er ist und wo er liegt (im Arbeitsbereich). Rollt dort etwas für sich, sagt
/// das Programm [`selbst`]; sonst holt es sich wie immer den ersten
/// [`auftrag`].
pub fn gefasst(nr: u32) -> Option<(u32, (i32, i32))> {
    crate::sys::mit_eigenem(|w, s| {
        let r = w.rolle.as_ref().filter(|r| r.slot == s && r.sicht.nr == nr && r.ring.is_none() && !r.klassisch && !r.bereit)?;
        Some((FINGER.load(Relaxed), (r.bei.0 - r.fenster.0 - r.masse.ursprung.0, r.bei.1 - r.fenster.1 - r.masse.ursprung.1)))
    })
}

/// Diesen Wisch rollt das Programm selbst (`sys::rollen`).
pub fn selbst(nr: u32) {
    crate::sys::mit_eigenem(|w, s| {
        w.rolle.as_ref().filter(|r| r.slot == s && r.sicht.nr == nr && r.ring.is_none())?;
        w.rolle_klassisch();
        Some(())
    });
}

#[cfg(not(target_os = "espidf"))]
fn bremsen() {
    if pinsel::mit(|p| p.fuer_rollflaeche()) == Some(true) {
        std::thread::sleep(std::time::Duration::from_micros(BREMSE_US.load(Relaxed).into()));
    }
}

/// Den eben gezeichneten Streifen abgeben, ohne gleich den nächsten zu holen;
/// für den kommt noch ein Ereignis 6. true: Etwas anderes wartet (Tippen,
/// Taste, neu zeichnen).
pub fn abgeben() -> bool {
    prozess::pruefe_ende();
    let Some(tid) = eigene_tid() else { return false };
    #[cfg(not(target_os = "espidf"))]
    bremsen();
    kern_abschnitt(|| {
        if let Some((Arbeit::Streifen(a), p, k)) = pinsel::arbeit_nehmen() {
            a.ablegen(p, k, tid);
        }
    });
    crate::sys::mit_eigenem(|w, s| {
        w.rolle_wecken();
        w.slots[s].as_ref().map(|f| f.redraw || !f.tasten.is_empty() || !f.gedrueckte_knoepfe.is_empty() || f.maus_neu & 0x7_0700 != 0)
    })
    .unwrap_or(false)
}

/// Nächster Auftrag für die Sicht `nr`; der vorige ist damit erledigt. Bei
/// jedem Ereignis 6 rufen, bis [`Auftrag::Nichts`] kommt.
pub fn auftrag(nr: u32) -> Auftrag {
    prozess::pruefe_ende();
    let Some(tid) = eigene_tid() else { return Auftrag::Nichts };
    #[cfg(not(target_os = "espidf"))]
    bremsen();
    kern_abschnitt(|| {
        let mut plan = None;
        match pinsel::arbeit_nehmen() {
            Some((Arbeit::Streifen(a), p, k)) => a.ablegen(p, k, tid),
            Some((Arbeit::Grund(g), p, _)) => plan = Some((g.plan, Some(Grund::Bild { p, x: g.x, y: g.y }))),
            None => {}
        }
        pinsel::weg();
        loop {
            // Der Grund ist da: den Ring anlegen
            if let Some((p, grund)) = plan.take() {
                let grund = match grund {
                    Some(g) => Some(g),
                    None => match p.grund() {
                        Some(g) => Some(g),
                        None => match p.grund_malen_lassen() {
                            Some(pinsel) => {
                                pinsel::zurueck(pinsel);
                                return Auftrag::Grund;
                            }
                            None => None,
                        },
                    },
                };
                // Der Puffer für die Streifen zuerst: Der Ring nimmt, was
                // daneben Platz hat (sonst nach ihm: Er macht sich Platz)
                let puffer = p.masse.puffer();
                let ring = grund.and_then(|g| p.bauen(g)).and_then(|r| Some((r, puffer.or_else(|| p.masse.puffer())?)));
                fenster::mit_welt(|w| {
                    w.rolle_angelegt(&p, ring);
                    // (beim Kopieren in den Ring war das Bild gesperrt)
                    if let Some(s) = w.slot_von(tid) {
                        w.rahmen_nachholen(s);
                    }
                });
            }
            match fenster::mit_welt(|w| w.rolle_schritt(tid, nr)) {
                None => return Auftrag::Nichts,
                Some(Schritt::Anlegen(p)) => plan = Some((p, None)),
                Some(Schritt::Stand(o)) => return Auftrag::Stand(o),
                Some(Schritt::Neu(o)) => return Auftrag::Neu(o),
                Some(Schritt::Streifen(a, p)) => {
                    let s = Streifen { oben: a.oben, von: a.von, bis: a.bis };
                    let Some(pinsel) = a.beginnen(p) else {
                        fenster::mit_welt(|w| w.rolle_ohne_puffer(tid));
                        return Auftrag::Nichts;
                    };
                    pinsel::zurueck(pinsel);
                    return Auftrag::Streifen(s);
                }
            }
        }
    })
}

/// Speicher wird gebraucht: hergeben, was nur bereitliegt.
pub(crate) fn bereite_weg() -> bool {
    kern_abschnitt(|| {
        let Some(r) = fenster::mit_welt(|w| w.rolle.take_if(|r| r.bereit)) else { return false };
        let (ring, tid) = (r.ring.clone(), r.tid);
        drop(r);
        // (zeichnet sein Programm gerade einen Streifen, hält der den Ring noch)
        let andere = eigene_tid() != Some(tid);
        if let Some(ring) = ring {
            for _ in 0..20 {
                if !andere || Arc::strong_count(&ring) == 1 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        true
    })
}

/// Fehlt der Seite vorne noch etwas, das gleich vorbereitet wird? Bis dahin
/// soll niemand den Platz dafür nehmen (das Bild des Startmenüs entstand am
/// 27.12. zugleich mit einer eben geöffneten Seite, die danach ruckelte).
pub fn steht_an() -> bool {
    fehlt_noch(true)
}

/// Hat die Seite vorne noch gar keine Rollfläche?
pub fn ohne_ring() -> bool {
    fehlt_noch(false)
}

/// (`leer`: Auch was noch nicht gezeichnet ist, zählt.)
fn fehlt_noch(leer: bool) -> bool {
    fenster::mit_welt(|w| {
        let Some((s, fz)) = w.aktiv().and_then(|s| Some((s, w.slots[s].as_ref()?))) else { return false };
        let rollt = fz.maske & 32 != 0 && fz.sichten.iter().any(|g| g.sicht.inhalt > g.sicht.l.3 && bereit_geht(&g.sicht));
        rollt && fz.bereit_umsonst < BEREIT_UMSONST && w.rolle.as_ref().is_none_or(|r| r.slot == s && r.bereit && (r.ring.is_none() || leer && r.naechster().is_some()))
    })
}

/// Liegt sie bereit, aber unter ihr fehlt das fertige Glas? Es zu rechnen
/// kostet beim Rollen jedes zweite Bild (Waveshare 28.12., Einstellungen über
/// drei Programmen: 51 von 100 fielen aus, 903 KB fehlten). So viele Byte am
/// Stück braucht es dafür.
pub fn ohne_grund() -> Option<usize> {
    fenster::mit_welt(|w| {
        let r = w.rolle.as_deref().filter(|r| r.bereit)?;
        let ring = r.ring.as_ref()?;
        (!ring.grund.fertig(r.masse.x)).then(|| GRUND_FEHLT.load(Relaxed) + IM_POOL_NOT)
    })
}

/// So viele Byte fehlten zuletzt.
static GRUND_FEHLT: AtomicUsize = AtomicUsize::new(0);
/// … und dem kleinsten Ring, der bereitliegen sollte (0: Er fand Platz).
static RING_FEHLT: AtomicUsize = AtomicUsize::new(0);

/// So viel am Stück braucht die Rollfläche vorn, die es noch nicht gibt.
pub(crate) fn ring_fehlt() -> usize {
    if ohne_ring() { RING_FEHLT.load(Relaxed) } else { 0 }
}

/// Liegt unter der Rollfläche fertiges Glas oder eine Farbe (Tests)?
pub fn grund_fertig() -> Option<bool> {
    fenster::mit_welt(|w| {
        let r = w.rolle.as_deref()?;
        Some(r.ring.as_ref()?.grund.fertig(r.masse.x))
    })
}

/// Was bereitliegt (Tests): Einheiten im Ring, und wie viele davon schon
/// gezeichnet sind.
pub fn bereit() -> Option<(i32, i32)> {
    fenster::mit_welt(|w| {
        let r = w.rolle.as_deref().filter(|r| r.bereit && r.ring.is_some())?;
        let (von, bis) = r.ganze();
        Some((r.frisch.len() as i32, (von..bis).filter(|u| r.frisch[u.rem_euclid(r.frisch.len() as i32) as usize]).count() as i32))
    })
}

/// Wie der Inhalt gerade steht (Tests, Messung).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stand {
    /// Versatz in Gerätepunkten, und der am Ende des Inhalts
    pub versatz: i32,
    pub ende: i32,
    /// Sicht auf dem Bildschirm in Gerätepunkten
    pub sicht: Clip,
    /// Alles Sichtbare hat das Programm für den Ring gezeichnet
    pub frisch: bool,
    /// Der Ring steht statt des Fensterbilds auf dem Schirm
    pub zeigt: bool,
    pub ruht: bool,
}

pub fn stand() -> Option<Stand> {
    kern_abschnitt(|| {
        fenster::mit_welt(|w| {
            let r = w.rolle.as_deref().filter(|r| !r.bereit)?;
            let k = r.frisch.len() as i32;
            let (lo, hi) = r.masse.sichtbar(r.a.d);
            let (von, bis) = r.ganze();
            let frisch = k > 0 && lo >= von && hi <= bis && (lo..hi).all(|u| r.frisch[u.rem_euclid(k) as usize]);
            Some(Stand { versatz: r.a.d, ende: r.masse.max, sicht: r.auf_schirm(), frisch, zeigt: r.zeigt(), ruht: r.ruht() })
        })
    })
}

// ------------------------------------------------------------- Grund und Ring

/// Was unter dem Inhalt liegt und beim Rollen stehen bleibt. Koordinaten:
/// Gerätepunkte im Fenster.
pub(crate) enum Grund {
    Farbe(u16),
    /// Glas des Fensters; das Fenster liegt bei (x, y) auf dem Display
    Glas { g: Fensterglas, x: i32, y: i32 },
    /// vom Programm gezeichnet; (x, y) = Ecke des Bilds
    Bild { p: Puffer, x: i32, y: i32 },
    /// eins von beiden, fertig ausgerechnet; (x, y) = Ecke des Felds
    Feld { f: Arc<Feld>, x: i32, y: i32 },
}

/// `h` Reihen zu `b` Punkten im langsamen Speicher. Jede beginnt mit ihrer
/// Spalte `gerade` auf einer Grenze von 128 Byte: So viel liefert der Speicher
/// am Stück, und so breit ist eine Kachel.
pub(crate) struct Feld {
    /// Platz für alle Punkte; er bleibt, wie er war, weil nichts gelesen
    /// wird, was nicht vorher geschrieben ist (2 MB zu löschen dauerte am
    /// Board länger als ein Bild)
    px: Platz,
    ab: usize,
    b: usize,
    h: usize,
    /// Punkte von Reihe zu Reihe
    schritt: usize,
}

/// So viel (Byte, am Stück) bleibt neben einem Ring im Pool für ein Programm,
/// das inzwischen startet.
const IM_POOL_REST: usize = 1536 * 1024;

/// So viel mindestens. Ein Programmstart mitten im Rollen ist selten, Rollen
/// ohne Ring dagegen folgt dem Finger 5 Bilder zu spät.
const IM_POOL_NOT: usize = 256 * 1024;

/// … und neben dem Grund unter dem Ring. Ohne ihn rechnet jedes Bild das Glas
/// zwischen den Zeilen neu: am Guition mit offenem Browser und Download 18
/// statt 6 ms je Bild, 10 von 76 Bildern fielen aus.
const IM_POOL_GRUND: usize = 96 * 1024;

/// So viel behält ein Programm, das den Ring oder seinen Grund selbst hält.
const IM_PROGRAMM_REST: usize = 2 * 1024 * 1024;

/// So viel bleibt im Pool neben einem Ring, der nur bereitliegt.
const BEREIT_REST: usize = 2 * 1024 * 1024;

/// Bei dieser Berührung ([`fenster::BERUEHRT`]) räumte zuletzt
/// [`Feld::mit_raeumen`].
static GERAEUMT: AtomicU32 = AtomicU32::new(u32::MAX);

/// Als hätte es bei dieser Berührung schon geräumt (Tests).
#[cfg(not(target_os = "espidf"))]
pub fn test_geraeumt() {
    GERAEUMT.store(fenster::BERUEHRT.load(Relaxed).wrapping_add(FINGER.load(Relaxed)), Relaxed);
}

/// Punkte je Zugriff auf den Speicher
const ZUG: usize = 64;

impl Feld {
    /// So viele Byte braucht es.
    pub(crate) fn bytes(b: usize, h: usize) -> usize {
        2 * (b.next_multiple_of(ZUG) * h + ZUG)
    }

    /// Platz für eines im System, wenn daneben genug frei bleibt.
    fn platz(b: usize, h: usize) -> Option<Platz> {
        let n = Feld::bytes(b, h);
        crate::sys::system_platz_fuer(n, n + 700 * 1024).then(|| Platz::im_system(n / 2))?
    }

    /// Platz für etwas, das nur bereitliegt, wenn im Pool daneben noch `rest`
    /// Byte am Stück bleiben.
    pub(crate) fn platz_bereit(b: usize, h: usize, rest: usize) -> Option<Platz> {
        Feld::platz(b, h).or_else(|| Platz::im_pool(Feld::bytes(b, h) / 2, rest))
    }

    /// Was das Fenster vorn bereitlegt, geht vor: Findet `holen` keinen Platz,
    /// weichen nacheinander die fertig gezeichnete Bildschirmtastatur,
    /// Übersicht und Startmenü, wie sonst erst unter dem Finger. Sie zeichnen
    /// sich in Ruhe wieder, wenn daneben noch Platz ist. Vorher zerteilten sie
    /// am Waveshare den Pool (3,1 MB frei, am Stück 1,3), und beim ersten Wisch
    /// durch die Einstellungen lud die Seite sichtbar nach (27.12.).
    pub(crate) fn mit_raeumen<T>(mut holen: impl FnMut() -> Option<T>) -> Option<T> {
        let mut da = holen();
        // (zwischen zwei Berührungen nur einmal, sonst ginge es hin und her;
        // ein Wisch zählt auch: Nach dem ersten lag das Startmenü wieder da,
        // und der nächste blätterte nicht am Finger)
        let jetzt = fenster::BERUEHRT.load(Relaxed).wrapping_add(FINGER.load(Relaxed));
        if da.is_none() && GERAEUMT.swap(jetzt, Relaxed) != jetzt {
            while da.is_none() && (crate::ablegen::bereite_weg() || crate::glas::merkbild_weg()) {
                da = holen();
            }
        }
        da
    }

    /// Platz nur, solange es rollt: im System, im Programm (dem dann noch
    /// `rest` Byte bleiben) oder im Pool. Was bloss bereitliegt, weicht dafür.
    pub(crate) fn platz_kurz(b: usize, h: usize, rest: Option<usize>) -> Option<Platz> {
        let n = Feld::bytes(b, h) / 2;
        let mut bleibt = IM_POOL_REST;
        loop {
            let px = Feld::platz(b, h).or_else(|| Platz::im_programm(n, rest?)).or_else(|| Platz::im_pool(n, bleibt));
            if px.is_some() {
                return px;
            }
            if bereite_weg() || crate::ablegen::bereite_weg() {
                continue;
            }
            if rest.is_none() {
                return None;
            }
            if bleibt > IM_POOL_NOT {
                bleibt = IM_POOL_NOT;
            } else if !crate::glas::merkbild_weg() {
                crate::sys::debug_text(&format!("Rollen ohne Puffer: {} KB fehlen", 2 * n / 1024));
                return None;
            }
        }
    }

    pub(crate) fn neu(px: Platz, b: usize, h: usize, gerade: usize) -> Feld {
        let ab = (ZUG - (px.anfang() as usize / 2 + gerade) % ZUG) % ZUG;
        Feld { px, ab, b, h, schritt: b.next_multiple_of(ZUG) }
    }

    /// Beginnt Spalte `x` an einer Grenze der Speicherzugriffe?
    fn gerade(&self, x: i32) -> bool {
        (self.reihe(0) as usize as i32 / 2 + x).rem_euclid(ZUG as i32) == 0
    }

    /// Breite und Höhe.
    pub(crate) fn masse(&self) -> (usize, usize) {
        (self.b, self.h)
    }

    /// Punkte von Reihe zu Reihe.
    pub(crate) fn schritt(&self) -> usize {
        self.schritt
    }

    /// Anfang der Reihe `y`.
    pub(crate) fn reihe(&self, y: usize) -> *mut u16 {
        assert!(y < self.h);
        // SAFETY: Die Reihe liegt im reservierten Platz.
        unsafe { self.px.anfang().add(self.ab + y * self.schritt) }
    }

    /// `n` Punkte ab (`x`, `y`); None: Sie liegen nicht ganz darin.
    ///
    /// # Safety
    /// Alle Punkte sind geschrieben, und niemand schreibt mehr.
    pub(crate) unsafe fn punkte(&self, x: i32, y: i32, n: usize) -> Option<&[u16]> {
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        // SAFETY: innerhalb der Reihe; Vertrag des Aufrufers.
        (x + n <= self.b && y < self.h).then(|| unsafe { core::slice::from_raw_parts(self.reihe(y).add(x), n) })
    }

    /// Reicht es bis vor Spalte `x` und Reihe `y`?
    pub(crate) fn hat(&self, x: i32, y: i32) -> bool {
        x <= self.b as i32 && y <= self.h as i32
    }

    /// `masse` Punkte ab (`x`, `y`), im Rechteck bei `nach`.
    pub(crate) fn stueck(&self, (x, y): (usize, usize), nach: (usize, usize), masse: (usize, usize)) -> Stueck {
        assert!(x + masse.0 <= self.b && y + masse.1 <= self.h);
        Stueck { px: self.reihe(0), b: self.schritt, h: self.h, x, y, nach, masse, mager: None }
    }
}

impl Grund {
    /// Ist nichts mehr zu rechnen, und liegt es so, wie es die DMA schnell
    /// holt?
    fn fertig(&self, gerade: i32) -> bool {
        match self {
            Grund::Farbe(_) => true,
            Grund::Feld { f, x, .. } => f.gerade(gerade - x),
            Grund::Glas { .. } | Grund::Bild { .. } => false,
        }
    }

    /// Als fertiges Bild: `w` × `h` Punkte ab (`x`, `y`), Spalte `gerade` des
    /// Fensters ausgerichtet. Ohne Platz bleibt er, wie er ist.
    ///
    /// Das fertige Glas des ganzen Schirms ([`crate::glasbild`]) liegt meist
    /// anders ausgerichtet: Die Stücke beginnen an den Spalten des Fensters,
    /// und versetzt holt es die DMA langsamer (am Waveshare 1 bis 2 ms je
    /// Bild). Es wird darum abgeschrieben, das dauert ein Bild lang.
    fn ausrechnen(self, (x, y, w, h): Kasten, gerade: i32, bereit: bool) -> Grund {
        if self.fertig(gerade) {
            return self;
        }
        let (b, hoch) = (w as usize, h as usize);
        let n = Feld::bytes(b, hoch) / 2;
        let px = if bereit {
            Feld::mit_raeumen(|| Feld::platz_bereit(b, hoch, IM_POOL_NOT))
        } else {
            Feld::platz_kurz(b, hoch, None).or_else(|| Platz::im_programm(n, IM_PROGRAMM_REST)).or_else(|| Platz::im_pool(n, IM_POOL_GRUND))
        };
        let Some(px) = px else {
            GRUND_FEHLT.store(2 * n, Relaxed);
            crate::sys::debug_text(&format!("Rollen ohne Grund: {} KB fehlen", 2 * n / 1024));
            return self;
        };
        let f = Feld::neu(px, w as usize, h as usize, (gerade - x) as usize);
        let mut leser = self.leser(x, w as usize);
        for v in 0..h {
            // SAFETY: eine ganze Reihe des neuen Felds; niemand sonst kennt es.
            // Vor dem Lesen ist jeder Punkt geschrieben.
            let ziel = unsafe {
                let p = f.reihe(v as usize);
                p.write_bytes(0, w as usize);
                core::slice::from_raw_parts_mut(p, w as usize)
            };
            leser.legen(y + v, 0, ziel);
        }
        drop(leser);
        Grund::Feld { f: Arc::new(f), x, y }
    }

    /// Für Reihen zu `n` Punkten ab Spalte `x`, am besten von oben nach unten.
    pub(crate) fn leser(&self, x: i32, n: usize) -> Leser<'_> {
        let glas = if let Grund::Glas { g, x: fx, .. } = self { Some(g.reihen(x + fx, n)) } else { None };
        Leser { grund: self, x, n, glas, reihe: Vec::new() }
    }
}

pub(crate) struct Leser<'a> {
    grund: &'a Grund,
    x: i32,
    n: usize,
    glas: Option<Fensterreihen<'a>>,
    reihe: Vec<u16>,
}

impl Leser<'_> {
    /// Reihe `y`; None: einfarbig (oder nicht da).
    fn reihe(&mut self, y: i32) -> Option<&[u16]> {
        match self.grund {
            Grund::Farbe(_) => None,
            Grund::Glas { y: fy, .. } => {
                self.reihe.resize(self.n, 0);
                self.glas.as_mut()?.zeile(y + fy, 0, &mut self.reihe);
                Some(&self.reihe)
            }
            Grund::Bild { p, x: bx, y: by } => {
                let (x, y) = (usize::try_from(self.x - bx).ok()?, usize::try_from(y - by).ok()?);
                (x + self.n <= p.gw()).then(|| p.px.get(y * p.gw() + x..y * p.gw() + x + self.n)).flatten()
            }
            Grund::Feld { f, x: fx, y: fy } => {
                // SAFETY: `ausrechnen` und `glasbild` geben es erst fertig her.
                unsafe { f.punkte(self.x - fx, y - fy, self.n) }
            }
        }
    }

    fn farbe(&self) -> u16 {
        if let Grund::Farbe(c) = self.grund { *c } else { 0 }
    }

    /// Reihe `y` ab ihrem Punkt `von` nach `ziel` legen.
    pub(crate) fn legen(&mut self, y: i32, von: usize, ziel: &mut [u16]) {
        if let (Grund::Glas { y: fy, .. }, Some(g)) = (self.grund, &mut self.glas) {
            // (gleich an Ort und Stelle gerechnet)
            return g.zeile(y + fy, von, ziel);
        }
        let farbe = self.farbe();
        match self.reihe(y).and_then(|q| q.get(von..von + ziel.len())) {
            Some(q) => ziel.copy_from_slice(q),
            None => ziel.fill(farbe),
        }
    }

    /// `a`/32 der Punkte `teil` der Reihe `y` über das legen, was in `z`
    /// (Gerätepunkte) ab (zx, zy) steht.
    fn mischen(&mut self, z: &mut Zeichner<'_>, (zx, zy): (i32, i32), y: i32, teil: core::ops::Range<usize>, a: u32) {
        let farbe = [self.farbe(); 64];
        if let Some(q) = self.reihe(y) {
            return z.zeile_mischen(zx, zy, &q[teil], a);
        }
        for ab in (0..teil.len()).step_by(64) {
            z.zeile_mischen(zx + ab as i32, zy, &farbe[..64.min(teil.len() - ab)], a);
        }
    }
}

/// Farbe, die im Ring „hier ist nur Grund“ heisst; Inhalt mit genau dieser
/// Farbe wird um eine Stufe geändert.
const FREI: u16 = 0xF81F;
/// So viele Punkte einer Reihe sind zusammen leer, voll oder gemischt:
/// Leeres muss der Compositor nicht einmal lesen.
const BLOCK: usize = 32;
const LEER: u8 = 0;
const VOLL: u8 = 1;
const GEMISCHT: u8 = 2;
/// Noch nie beschrieben
const NIE: u8 = 3;
/// Bleibt, wie es ist ([`Ring::vergleichen`]).
const GLEICH: u8 = 4;

fn leer(art: u8) -> bool {
    matches!(art, LEER | NIE)
}

/// Die Blöcke, in denen die Spalten `a..b` liegen, als Bits.
fn felder(a: i32, b: i32) -> u64 {
    if a < b { (u64::MAX << (a / BLOCK as i32)) & (u64::MAX >> (63 - (b - 1) / BLOCK as i32)) } else { 0 }
}

/// Die Läufe von Blöcken, die nicht leer sind, als Punkte ab der Spalte `u`,
/// mit der `art` beginnt; `n` = so viele Punkte sind es im Ganzen.
fn laeufe(art: &[u8], u: usize, n: usize) -> impl Iterator<Item = core::ops::Range<usize>> {
    let mut i = 0;
    core::iter::from_fn(move || {
        let punkt = |block: usize| (block * BLOCK).saturating_sub(u % BLOCK).min(n);
        let ab = i + art[i..].iter().position(|&a| !leer(a))?;
        i = ab + art[ab..].iter().position(|&a| leer(a)).unwrap_or(art.len() - ab);
        Some(punkt(ab)..punkt(i))
    })
}

/// Was von einem Rechteck des Rings der Inhalt deckt ([`Ring::belegt`]).
enum Belegt {
    Nichts,
    Voll,
    /// Ausserhalb dieser Reihen und Spalten ist nur Grund.
    Teil((i32, i32), (usize, usize)),
}

/// Der Inhalt in Gerätepunkten: `k` Reihen zu `b` Punkten, die Reihe `r` des
/// Inhalts steht an der Stelle `r mod k`. Die ersten `doppelt` stehen hinter
/// der letzten noch einmal: So liegt jede Kachel am Stück.
pub(crate) struct Ring {
    b: usize,
    k: i32,
    doppelt: usize,
    /// Leere Blöcke sind mit [`FREI`] gefüllt.
    px: Feld,
    /// Je Reihe und [`BLOCK`]: leer, voll oder gemischt.
    art: UnsafeCell<Vec<u8>>,
    /// Dasselbe je Reihe auf einen Blick: ein Bit je Block, der nicht leer ist
    maske: UnsafeCell<Vec<u64>>,
    /// Einfarbiger Grund: Der Inhalt steht samt ihm da, nichts ist [`FREI`].
    /// Leer heisst dann nur, dass der Block diese Farbe hat.
    farbig: Option<u16>,
    grund: Grund,
    /// Grund neben der Sicht (Bildlaufleiste), wenn er ein anderer ist
    daneben: Option<Grund>,
    /// Die Anzeige setzt ihn selbst ins Fensterbild oder hat es schon getan.
    /// Ein Streifen, den das Programm noch in der Hand hat, kommt dafür zu
    /// spät: Er hat keine weichen Kanten. (Gestellt und gelesen wird es mit
    /// gesperrtem Fensterbild)
    vergeben: AtomicBool,
}

// SAFETY: Geschrieben wird nur in `setzen`; wer es ruft, hält die Sperre der
// Welt oder schreibt eine Reihe, die noch nicht gilt (siehe oben).
unsafe impl Sync for Ring {}

impl Ring {
    /// Platz für einen Ring mit `k` Reihen. Ein grosses Programm hat fast allen
    /// Speicher selbst; der Ring steht nur, solange es rollt. Sonst im Pool: Der
    /// Heap des Systems behält 700 KB und seine Reserve, und dann rollte ein
    /// mittleres Programm (Nachrichten) ohne Ring, 17 von 18 Berührungen kamen
    /// am Board zu spät an.
    fn platz(b: usize, k: i32) -> Option<Platz> {
        Feld::platz_kurz(b, k as usize + Ring::doppelt(k), Some(IM_PROGRAMM_REST))
    }

    /// … für einen, der bereitliegt: Reihen und Platz. Daneben soll noch das
    /// Glas darunter passen (Breite und Höhe, wenn es fehlt): lieber weniger
    /// Reihen und dafür das Glas. (App-Store über drei Programmen: Der Ring
    /// nahm 3,7 MB, 2,3 genügen, und für das Glas blieb nichts am Stück.)
    fn platz_bereit(m: &Masse, glas: Option<(usize, usize)>) -> Option<(i32, Platz)> {
        let holen = |k: i32, rest, glas: Option<(usize, usize)>| {
            let px = Feld::platz_bereit(m.b, (k * m.e) as usize + Ring::doppelt(k * m.e), rest)?;
            glas.is_none_or(|(b, h)| Feld::platz_bereit(b, h, IM_POOL_NOT).is_some()).then_some((k * m.e, px))
        };
        let ganz = m.ringhoehen_bereit().next()?;
        let suchen = |glas| {
            // (reicht es auch dann nicht für den ganzen Inhalt: für weniger)
            let da = Feld::mit_raeumen(|| holen(ganz, BEREIT_REST, glas)).or_else(|| m.ringhoehen_bereit().find_map(|k| holen(k, BEREIT_REST, glas)));
            da.or_else(|| holen(m.ringhoehen_bereit().last()?, IM_POOL_NOT, glas))
        };
        let da = glas.and_then(|g| suchen(Some(g))).or_else(|| suchen(None));
        // (der kleinste: So viel fehlt)
        let n = m.ringhoehen_bereit().last().filter(|_| da.is_none()).map_or(0, |k| Feld::bytes(m.b, (k * m.e) as usize + Ring::doppelt(k * m.e)));
        RING_FEHLT.store(n, Relaxed);
        da
    }

    fn neu(b: usize, k: i32, grund: Grund, px: Platz) -> Option<Ring> {
        let doppelt = Ring::doppelt(k);
        let px = Feld::neu(px, b, k as usize + doppelt, 0);
        let mut art = Vec::new();
        let m = b.div_ceil(BLOCK) * k as usize;
        art.try_reserve_exact(m).ok()?;
        art.resize(m, NIE);
        // (ein Bit je Block: Breiter als 64 Blöcke ist kein Display)
        if b > 64 * BLOCK {
            return None;
        }
        let mut maske = Vec::new();
        maske.try_reserve_exact(k as usize).ok()?;
        maske.resize(k as usize, 0);
        let farbig = if let Grund::Farbe(c) = grund { Some(c) } else { None };
        Some(Ring { b, k, doppelt, px, art: UnsafeCell::new(art), maske: UnsafeCell::new(maske), farbig, grund, daneben: None, vergeben: AtomicBool::new(false) })
    }

    /// Eine Kachel ist höchstens so hoch.
    fn doppelt(k: i32) -> usize {
        mass::display().kante(crate::kacheln::kachel().1).min(k) as usize
    }

    fn stelle(&self, r: i32) -> usize {
        r.rem_euclid(self.k) as usize
    }

    /// Anfang der Reihe `r`.
    fn ab(&self, r: i32) -> *mut u16 {
        self.px.reihe(self.stelle(r))
    }

    /// Dieselbe Reihe noch einmal hinter der letzten, wenn sie dort steht.
    fn doppel(&self, r: i32) -> Option<*mut u16> {
        let s = self.stelle(r);
        (s < self.doppelt).then(|| self.px.reihe(s + self.k as usize))
    }

    fn art_ab(&self, r: i32) -> *mut u8 {
        // SAFETY: wie `ab`
        unsafe { (*self.art.get()).as_ptr().cast_mut().add(self.stelle(r) * self.b.div_ceil(BLOCK)) }
    }

    /// Was in den Blöcken der Reihe `r` ab Spalte `u` steht, `n` Punkte weit.
    ///
    /// # Safety
    /// Wie bei [`Ring::legen`].
    unsafe fn art(&self, r: i32, u: usize, n: usize) -> &[u8] {
        let (ab, bis) = (u / BLOCK, (u + n).div_ceil(BLOCK));
        assert!(ab <= bis && bis <= self.b.div_ceil(BLOCK));
        // SAFETY: Blöcke dieser Reihe; Vertrag des Aufrufers.
        unsafe { core::slice::from_raw_parts(self.art_ab(r).add(ab), bis - ab) }
    }

    /// Block `c` einer Reihe, gezeichnet über `g` (None: einfarbig), wie er in
    /// den Ring gehört: seine Art, und ob er dafür in `neu` umgerechnet ist.
    fn block(&self, c: &[u16], g: Option<&[u16]>, neu: &mut [u16; BLOCK]) -> (u8, bool) {
        let Some(g) = g.filter(|_| self.farbig.is_none()) else {
            let leer = self.farbig.is_some_and(|f| c.iter().all(|&c| c == f));
            return (if leer { LEER } else { VOLL }, false);
        };
        if c == g {
            *neu = [FREI; BLOCK];
            return (LEER, true);
        }
        let mut frei = 0;
        for (n, (&c, &g)) in neu.iter_mut().zip(c.iter().zip(g)) {
            *n = if c == g {
                frei += 1;
                FREI
            } else if c == FREI {
                FREI ^ 1
            } else {
                c
            };
        }
        (if frei == 0 { VOLL } else { GEMISCHT }, true)
    }

    /// Block `i` der Reihe `r` schreiben, auch in ihr Doppel.
    ///
    /// # Safety
    /// Niemand liest oder schreibt diese Reihe zugleich.
    unsafe fn block_setzen(&self, r: i32, i: usize, art: u8, px: &[u16]) {
        assert!(i * BLOCK + px.len() <= self.b);
        for z in [Some(self.ab(r)), self.doppel(r)].into_iter().flatten() {
            // SAFETY: innerhalb der Reihe (eben geprüft); Vertrag des Aufrufers.
            unsafe { z.add(i * BLOCK).copy_from_nonoverlapping(px.as_ptr(), px.len()) };
        }
        // SAFETY: Art dieses Blocks und Maske dieser Reihe; Vertrag des
        // Aufrufers.
        unsafe {
            *self.art_ab(r).add(i) = art;
            let m = (*self.maske.get()).as_ptr().cast_mut().add(self.stelle(r));
            *m = *m & !(1 << i) | u64::from(!leer(art)) << i;
        }
    }

    /// In welchen Blöcken der Reihen `von..bis` (höchstens `k`) etwas steht.
    ///
    /// # Safety
    /// Wie bei [`Ring::legen`].
    unsafe fn irgendwo(&self, von: i32, bis: i32) -> u64 {
        // SAFETY: `stelle` liegt im Ring; Vertrag des Aufrufers.
        (von..bis).fold(0, |m, r| m | unsafe { *(*self.maske.get()).as_ptr().add(self.stelle(r)) })
    }

    /// Reihe `r` = `inhalt`, gezeichnet über `grund` (None: einfarbig).
    ///
    /// # Safety
    /// Niemand liest oder schreibt diese Reihe zugleich.
    unsafe fn setzen(&self, r: i32, inhalt: &[u16], grund: Option<&[u16]>) {
        assert_eq!(inhalt.len(), self.b);
        let mut neu = [0; BLOCK];
        for (i, c) in inhalt.chunks(BLOCK).enumerate() {
            let (art, um) = self.block(c, grund.map(|g| &g[i * BLOCK..][..c.len()]), &mut neu);
            // SAFETY: Block `i` der Reihe; Vertrag des Aufrufers.
            unsafe {
                // (Leeres über Leerem steht schon da)
                if art != LEER || *self.art_ab(r).add(i) != LEER {
                    self.block_setzen(r, i, art, if um { &neu[..c.len()] } else { c });
                }
            }
        }
    }

    /// Dasselbe, aber die Reihe gilt schon: Erst einmal nur nachsehen, welche
    /// Blöcke sich ändern. Nach `art` kommt deren Art oder [`GLEICH`], und in
    /// `inhalt` steht danach, was in den Ring gehört ([`Ring::uebernehmen`]).
    ///
    /// # Safety
    /// Niemand schreibt diese Reihe zugleich.
    unsafe fn vergleichen(&self, r: i32, inhalt: &mut [u16], grund: Option<&[u16]>, art: &mut [u8]) {
        assert_eq!(inhalt.len(), self.b);
        let mut neu = [0; BLOCK];
        for (i, (c, a)) in inhalt.chunks_mut(BLOCK).zip(art).enumerate() {
            let (jetzt, um) = self.block(c, grund.map(|g| &g[i * BLOCK..][..c.len()]), &mut neu);
            // SAFETY: Block `i` der Reihe; Vertrag des Aufrufers.
            let (vorher, steht) = unsafe { (*self.art_ab(r).add(i), core::slice::from_raw_parts(self.ab(r).add(i * BLOCK), c.len())) };
            let gleich = jetzt == vorher && (jetzt == LEER || steht == if um { &neu[..c.len()] } else { &*c });
            *a = if gleich { GLEICH } else { jetzt };
            if um && !gleich {
                c.copy_from_slice(&neu[..c.len()]);
            }
        }
    }

    /// Was sich laut `art` in der Reihe `r` ändert, aus `inhalt` übernehmen.
    /// Liefert, wie viele Punkte es waren.
    ///
    /// # Safety
    /// Niemand liest oder schreibt diese Reihe zugleich.
    unsafe fn uebernehmen(&self, r: i32, inhalt: &[u16], art: &[u8]) -> usize {
        let mut n = 0;
        for (i, (c, &a)) in inhalt.chunks(BLOCK).zip(art).enumerate().filter(|(_, (_, a))| **a != GLEICH) {
            // SAFETY: Vertrag des Aufrufers.
            unsafe { self.block_setzen(r, i, a, c) };
            n += c.len();
        }
        n
    }

    /// Bedeckt der Inhalt der Reihe `r` alle Punkte ab `u`, sodass vom Grund
    /// nichts zu sehen ist?
    ///
    /// # Safety
    /// Wie bei [`Ring::legen`].
    unsafe fn voll(&self, r: i32, u: usize, n: usize) -> bool {
        // SAFETY: Vertrag des Aufrufers.
        self.farbig.is_some() || unsafe { self.art(r, u, n) }.iter().all(|&a| a == VOLL)
    }

    /// Wo in den Reihen `von..bis`, Spalten `x0..x1`, Inhalt steht.
    ///
    /// # Safety
    /// Wie bei [`Ring::legen`].
    unsafe fn belegt(&self, (von, bis): (i32, i32), (x0, x1): (usize, usize)) -> Belegt {
        if self.farbig.is_some() {
            return if von < bis { Belegt::Voll } else { Belegt::Nichts };
        }
        // SAFETY: Vertrag des Aufrufers.
        let art = |r: i32| unsafe { self.art(r, x0, x1 - x0) };
        let etwas = |r: &i32| !art(*r).iter().all(|&a| leer(a));
        let Some(oben) = (von..bis).find(etwas) else { return Belegt::Nichts };
        let unten = (oben..bis).rev().find(etwas).map_or(bis, |r| r + 1);
        if (oben, unten) == (von, bis) && (von..bis).all(|r| art(r).iter().all(|&a| a == VOLL)) {
            return Belegt::Voll;
        }
        let spalte = |i: &usize| (oben..unten).any(|r| !leer(art(r)[*i]));
        let n = x1.div_ceil(BLOCK) - x0 / BLOCK;
        let (links, rechts) = ((0..n).find(spalte).unwrap_or(0), (0..n).rev().find(spalte).map_or(n, |i| i + 1));
        let kante = |i: usize| ((x0 / BLOCK + i) * BLOCK).clamp(x0, x1);
        Belegt::Teil((oben, unten), (kante(links), kante(rechts)))
    }

    /// Inhalt der Reihe `r` ab Spalte `u` über das legen, was in `ziel` steht.
    ///
    /// # Safety
    /// Die Reihe ist gesetzt, und niemand schreibt sie zugleich.
    unsafe fn legen(&self, r: i32, u: usize, ziel: &mut [u16]) {
        let u = u.min(self.b);
        let n = ziel.len().min(self.b - u);
        let q = self.ab(r).cast_const();
        // SAFETY: innerhalb der Reihe; gelesen werden nur Blöcke, die `setzen`
        // geschrieben hat.
        unsafe {
            if self.voll(r, u, n) {
                return ziel[..n].copy_from_slice(core::slice::from_raw_parts(q.add(u), n));
            }
            for l in laeufe(self.art(r, u, n), u, n) {
                let q = core::slice::from_raw_parts(q.add(u + l.start), l.len());
                ueberlegen(&mut ziel[l], q, 0, 1);
            }
        }
    }

    /// Die Reihen (von, bis) in `reihen`, Spalten `x0..x1`, in denen etwas
    /// frei ist; None, wenn das in mehr als der Hälfte so ist.
    ///
    /// # Safety
    /// Wie bei [`Ring::legen`].
    unsafe fn luecken(&self, (von, bis): (i32, i32), (x0, x1): (usize, usize)) -> Option<(i32, i32)> {
        let (mut n, mut ab, mut ende) = (0, bis, von);
        for r in von..bis {
            // SAFETY: Vertrag des Aufrufers.
            if unsafe { self.art(r, x0, x1 - x0) }.iter().any(|&a| a != VOLL) {
                (n, ab, ende) = (n + 1, ab.min(r), r + 1);
            }
        }
        (n > 0 && 2 * n <= bis - von).then_some((ab, ende))
    }

    /// In `ziel` steht der Inhalt ab Reihe `r`, Spalte `u`, wie er im Ring
    /// liegt: Den Grund dorthin legen, wo er frei lässt. `da`: Der Grund liegt
    /// im selben Raster bereit; sonst schreibt `grund` ab einer Spalte einer
    /// Reihe (beides ab der Ecke) so viele Punkte, wie gebraucht werden.
    ///
    /// # Safety
    /// Wie bei [`Ring::legen`], für alle Reihen.
    unsafe fn unterlegen(&self, (r, u): (i32, usize), ziel: &mut [u16], da: Option<&[u16]>, breit: usize, (b, zeilen): (usize, usize), grund: &mut dyn FnMut(usize, usize, &mut [u16])) {
        let mut merk = [0; BLOCK];
        for i in 0..zeilen {
            // SAFETY: Vertrag des Aufrufers.
            let art = unsafe { self.art(r + i as i32, u, b) };
            for (k, &a) in art.iter().enumerate().filter(|a| *a.1 != VOLL) {
                let punkt = |block: usize| (block * BLOCK).saturating_sub(u % BLOCK).min(b);
                let (x0, x1) = (punkt(k), punkt(k + 1));
                let hier = &mut ziel[i * breit + x0..i * breit + x1];
                let unten = match da {
                    Some(da) => &da[i * breit + x0..i * breit + x1],
                    None if leer(a) => {
                        grund(i, x0, hier);
                        continue;
                    }
                    None => {
                        grund(i, x0, &mut merk[..x1 - x0]);
                        &merk[..x1 - x0]
                    }
                };
                if leer(a) {
                    hier.copy_from_slice(unten);
                } else {
                    hier.iter_mut().zip(unten).filter(|z| *z.0 == FREI).for_each(|(z, &g)| *z = g);
                }
            }
        }
    }

    /// Den Inhalt ab Reihe `r`, Spalte `u`, über den Grund in `ziel` legen:
    /// `zeilen` Reihen zu `b` Punkten, jede `breit` Punkte nach der vorigen.
    /// `da`: Er liegt dort im selben Raster schon bereit. Wo nichts steht,
    /// bleiben beide Bilder ungelesen (über die Hälfte einer Liste).
    ///
    /// # Safety
    /// Wie bei [`Ring::legen`], für alle Reihen.
    unsafe fn feld_legen(&self, (r, u): (i32, usize), ziel: &mut [u16], da: Option<&[u16]>, breit: usize, (b, zeilen): (usize, usize)) {
        // SAFETY: Vertrag des Aufrufers.
        let art = |i: usize| unsafe { self.art(r + i as i32, u, b) };
        let mut i = 0;
        while i < zeilen {
            // Reihen, in denen dieselben Blöcke leer sind, in einem Zug
            let hier = art(i);
            let gleich = |i: &usize| art(*i).iter().zip(hier).all(|(&a, &b)| leer(a) == leer(b));
            let n = (i + 1..zeilen).take_while(gleich).count() + 1;
            for l in laeufe(hier, u, b) {
                let (ab, bis) = (i * breit + l.start, (i + n - 1) * breit + l.end);
                if let Some(da) = da {
                    ueberlegen(&mut ziel[ab..bis], &da[ab..bis], breit, n);
                    continue;
                }
                for (j, ziel) in (i..i + n).zip(ziel[ab..bis].chunks_mut(breit)) {
                    // SAFETY: innerhalb der Reihe; Vertrag des Aufrufers.
                    let q = unsafe { core::slice::from_raw_parts(self.ab(r + j as i32).add(u + l.start), l.len()) };
                    ueberlegen(&mut ziel[..l.len()], q, 0, 1);
                }
            }
            i += n;
        }
    }
}

// --------------------------------------------------------------------- Masse

/// Alles über die Lage einer Sicht, in Gerätepunkten des Fensters.
#[derive(Clone, Copy, Debug)]
struct Masse {
    m: Mass,
    /// Gerätepunkte je Einheit: 4 logische Punkte gehen in jedem Massstab auf
    e: i32,
    /// Ursprung der Zeichenkoordinaten im Fenster, logisch
    ursprung: (i32, i32),
    /// Sicht im Fenster, logisch
    l: Kasten,
    /// Ecke, Breite, Höhe der Sicht in Gerätepunkten
    x: i32,
    y: i32,
    b: usize,
    h: i32,
    /// Inhalt in Einheiten
    n: i32,
    /// Zeilen ([`Sicht::zeilen`]; Höhe 0 = beliebig teilbar) und die Höhe
    /// eines Streifens in Einheiten
    zeilen: (i32, i32),
    grenzen: Grenzen,
    streifen: i32,
    /// grösster Versatz und Raster der Ruhelage in Gerätepunkten
    max: i32,
    raster: i32,
}

/// Höhe eines Streifens in Einheiten (4 logische Punkte): eine gute
/// Listenzeile. Kleinere zerschneiden jede Zeile, grössere halten auf.
const STREIFEN: i32 = 12;
/// Höchstens so hoch, wenn eine Zeile es verlangt.
const STREIFEN_MAX: i32 = 22;
/// Reserve oben und unten zusammen, in Einheiten; mindestens so viel muss
/// der Speicher hergeben.
const RESERVE: i32 = 48;
const RESERVE_MIN: i32 = 28;
/// Höchstens so viele Punkte im Ring (knapp 2 MB).
const RING_PUNKTE: usize = 1_000_000;
/// … und in einem, der bereitliegt (knapp 5 MB: am Waveshare eine Seite der
/// Einstellungen von gut 900 Punkten Höhe, meist also die ganze).
const BEREIT_PUNKTE: usize = 2_500_000;

impl Masse {
    /// Die Sicht im Fenster, Gerätepunkte.
    fn im_fenster(&self) -> Clip {
        Clip { x0: self.x, y0: self.y, x1: self.x + self.b as i32, y1: self.y + self.h }
    }

    fn neu(ursprung: (i32, i32), s: &Sicht) -> Masse {
        let m = mass::display();
        let (x, y, w, h) = (s.l.0 + ursprung.0, s.l.1 + ursprung.1, s.l.2, s.l.3);
        let k = |v: i32| m.kante(v);
        let raster = raster();
        let zeilen = if (1..=4 * STREIFEN_MAX - 4).contains(&s.zeilen.1) { s.zeilen } else { (0, 0) };
        // (eine Kante, die nicht auf einer Einheit liegt, braucht eine mehr)
        let streifen = if zeilen.1 == 0 { STREIFEN } else { (4 * STREIFEN / zeilen.1).max(1) * zeilen.1 / 4 + 1 };
        // hohe Zeilen, die noch am Stück gehen
        let hoechste = s.grenzen.alle().windows(2).map(|w| i32::from(w[1].saturating_sub(w[0])) / 4 + 1).filter(|&h| h <= STREIFEN_MAX).max();
        let streifen = streifen.max(hoechste.unwrap_or(0));
        Masse {
            m,
            e: m.viertel(),
            ursprung,
            l: (x, y, w, h),
            x: k(x),
            y: k(y),
            b: (k(x + w) - k(x)).max(0) as usize,
            h: k(y + h) - k(y),
            n: aufgerundet(s.inhalt, 4) / 4,
            zeilen,
            grenzen: s.grenzen,
            streifen: streifen.max(STREIFEN),
            max: k(hoechstens(s.inhalt, h)),
            raster: k(raster),
        }
    }

    /// Bewegung des Inhalts, der jetzt beim Versatz `d` steht.
    fn achse(&self, d: i32) -> Achse {
        Achse::neu(d, self.max, self.raster, self.h, self.m.faktor())
    }

    /// Einheiten, die beim Versatz `d` ganz oder halb zu sehen sind.
    fn sichtbar(&self, d: i32) -> (i32, i32) {
        (d.div_euclid(self.e).clamp(0, self.n), aufgerundet(d + self.h, self.e).div_euclid(self.e).clamp(0, self.n))
    }

    /// Streifen, in dem die Einheit `u` liegt: ganze Zeilen, ab der von `u`
    /// oder (`rueck`) bis zu ihr.
    fn stueck(&self, u: i32, rueck: bool) -> (i32, i32) {
        let (ab, h) = self.zeilen;
        if self.grenzen.n > 0 {
            return self.stueck_ungleich(u, rueck);
        }
        if h == 0 {
            return if rueck { (u + 1 - STREIFEN, u + 1) } else { (u, u + STREIFEN) };
        }
        let kante = |i: i32| if i < 0 { 0 } else { aufgerundet(ab + i * h, 4) / 4 };
        // Zeile von `u` (-1: davor steht etwas anderes)
        let i = (4 * u + 3 - ab).div_euclid(h).max(-1);
        let i = if kante(i) > u { i - 1 } else { i };
        let n = (4 * STREIFEN / h).max(1);
        if i < 0 {
            // darüber: wie ohne Zeilen, bis zur ersten
            let ab = u - u % STREIFEN;
            return (ab, (ab + STREIFEN).min(kante(0).max(u + 1)));
        }
        if rueck { (kante((i + 1 - n).max(0)), kante(i + 1)) } else { (kante(i), kante(i + n)) }
    }

    /// Dasselbe für Zeilen verschiedener Höhe; eine zu hohe wird geteilt.
    fn stueck_ungleich(&self, u: i32, rueck: bool) -> (i32, i32) {
        let g = self.grenzen.alle();
        let kante = |i: usize| match i {
            0 => 0,
            _ => g.get(i - 1).map_or(self.n, |&y| aufgerundet(y.into(), 4) / 4),
        };
        let i = g.partition_point(|&y| aufgerundet(y.into(), 4) / 4 <= u);
        let (mut ab, mut bis) = (kante(i), kante(i + 1).max(u + 1));
        if bis - ab > self.streifen {
            return if rueck { ((u + 1 - STREIFEN).max(ab), u + 1) } else { (u, (u + STREIFEN).min(bis)) };
        }
        // mehrere niedrige zusammen
        if rueck {
            ab = (0..i).rev().map(kante).take_while(|&k| bis - k <= STREIFEN).last().unwrap_or(ab);
        } else {
            bis = (i + 2..=g.len() + 1).map(kante).take_while(|&k| k - ab <= STREIFEN).last().unwrap_or(bis);
        }
        (ab, bis)
    }

    /// Einheiten im Ring; None, wenn es dafür zu wenig Platz gibt.
    fn ringhoehe(&self) -> Option<i32> {
        let sicht = self.h / self.e + 2;
        let hoechstens = (RING_PUNKTE / self.b.max(1)) as i32 / self.e;
        let k = (sicht + RESERVE).min(hoechstens);
        (k >= sicht + RESERVE_MIN).then_some(k)
    }

    /// Dasselbe für einen, der bereitliegt: der ganze Inhalt, wenn es geht,
    /// sonst weniger; der Reihe nach zu versuchen.
    fn ringhoehen_bereit(&self) -> impl Iterator<Item = i32> {
        let klein = self.ringhoehe();
        let hoechstens = (BEREIT_PUNKTE / self.b.max(1)) as i32 / self.e;
        let gross = self.n.min(hoechstens);
        [gross, gross * 2 / 3, gross / 2].into_iter().filter(move |&k| klein.is_some_and(|klein| k > klein)).chain(klein)
    }

    /// Logische Lage zum Versatz `d`.
    fn logisch(&self, d: i32) -> i32 {
        self.m.logisch(d)
    }
}

/// Ganz unten und oben in der Sicht: wo sie über eine runde Ecke des
/// Fensters ragte. Dort bleibt das Fensterbild stehen.
#[derive(Clone, Debug, Default)]
pub(crate) struct Rundung {
    /// je Reihe, was links und rechts fehlt: die ersten, und die ab `bis`
    oben: Vec<(u16, u16)>,
    unten: Vec<(u16, u16)>,
    bis: i32,
}

impl Rundung {
    /// Wie viel die runden Ecken des Fensters von der Sicht abschneiden, um
    /// `rand` Punkte nach innen gerückt (der erste davon, weil der Rand der
    /// Rundung weich ist); None: ganze Reihen.
    /// Die Sicht liegt in Gerätepunkten im Fenster, dessen Grösse (w, h) ist
    /// logisch.
    pub(crate) fn neu(m: Mass, (sx, sy, sb, sh): Kasten, (w, h): (i32, i32), u: Umriss, rand: i32) -> Option<Rundung> {
        let mass = m.viertel() as f32 / 4.0;
        let (r, e) = (u.ecken.max(), (u.luft + u.ecken.max()) as f32 * mass);
        if r == 0 {
            return Some(Rundung::default());
        }
        // Wo der Umriss gerade ist, fehlt nur ein Punkt (soweit reicht `gerade`)
        let (r, gerade) = ((r - rand) as f32 * mass, (r - 1) as f32 * mass);
        let (w, h) = (m.kante(w) as f32, m.kante(h) as f32);
        let reihe = |v: i32| {
            let y = (sy + v) as f32 + 0.5;
            let dy = (e - y).max(y - h + e).max(0.0);
            let halb = match dy {
                0.0 => gerade,
                dy if dy > gerade => return None,
                dy => (r * r - dy * dy).max(0.0).sqrt(),
            };
            let ein = |frei: f32| (frei.max(0.0) + 0.99) as i32;
            let (l, r) = (ein(e - halb - sx as f32), ein((sx + sb) as f32 - (w - e + halb)));
            (l + r < sb).then_some((l as u16, r as u16))
        };
        let von = (0..sh).find(|&v| reihe(v) == Some((0, 0)))?;
        let bis = (von..sh).rev().find(|&v| reihe(v) == Some((0, 0)))? + 1;
        let oben = (0..von).map(reihe).collect::<Option<Vec<_>>>()?;
        let unten = (bis..sh).map(reihe).collect::<Option<Vec<_>>>()?;
        Some(Rundung { oben, unten, bis })
    }

    /// Von wo bis wo fehlt in einer Sicht der Höhe `h` nichts?
    pub(crate) fn ganze(&self, h: i32) -> (i32, i32) {
        (self.oben.len() as i32, if self.unten.is_empty() { h } else { self.bis })
    }
    fn reihe(&self, v: i32) -> (i32, i32) {
        let r = usize::try_from(v).ok().and_then(|i| self.oben.get(i)).or_else(|| self.unten.get(usize::try_from(v - self.bis).ok()?));
        r.map_or((0, 0), |r| (r.0.into(), r.1.into()))
    }
    /// Was von `a..b` in der Reihe `v` (Breite `w`) zu zeichnen ist.
    pub(crate) fn teil(&self, v: i32, w: i32, (a, b): (i32, i32)) -> Option<(i32, i32)> {
        let (l, r) = self.reihe(v);
        let (a, b) = (a.max(l), b.min(w - r));
        (a < b).then_some((a, b))
    }
    /// Fehlt in `c` (Punkte der Sicht) nichts?
    pub(crate) fn frei(&self, c: Clip, w: i32) -> bool {
        let ab = if self.unten.is_empty() { i32::MAX } else { self.bis };
        (c.y0..c.y1.min(self.oben.len() as i32)).chain(c.y0.max(ab)..c.y1).all(|v| {
            let (l, r) = self.reihe(v);
            c.x0 >= l && c.x1 <= w - r
        })
    }
}

// --------------------------------------------------------- Arbeit des Programms

/// Womit der Pinsel gerade statt ins Fenster zeichnet.
pub(crate) enum Arbeit {
    Grund(Box<Grundarbeit>),
    Streifen(Box<Streifenarbeit>),
}

pub(crate) struct Grundarbeit {
    plan: Plan,
    /// Ecke des Puffers im Fenster, Gerätepunkte
    x: i32,
    y: i32,
}

/// Alles, um einen Ring ohne die Sperre der Welt anzulegen.
pub(crate) struct Plan {
    id: u32,
    masse: Masse,
    sicht: Sicht,
    bild: Bild,
    /// Lage des Fensters auf dem Bildschirm, logisch
    fenster: (i32, i32),
    /// Grund des Fensters im Stil „KolibriOS“ und Farbwelt
    farben: (Option<u32>, Farbwelt),
    oben: i32,
    /// Es liegt kein Finger auf.
    bereit: bool,
}

enum Ziel {
    /// in den Ring, Einheiten `a..b`; was bei der Vergabe galt (Reihen)
    Ring { a: i32, b: i32, gilt: (i32, i32) },
    /// ins Fensterbild; der letzte schliesst ab (mit der Sicht und ihrem
    /// Versatz in Gerätepunkten)
    Fenster { bild: Bild, letzter: Option<(Sicht, i32)> },
}

/// So viele Punkte kommen höchstens in den Ring, solange die Anzeige warten
/// muss (am Waveshare rund 1 ms).
const AUF_EINMAL: usize = 32 * 1024;

pub(crate) struct Streifenarbeit {
    id: u32,
    masse: Masse,
    ring: Arc<Ring>,
    ziel: Ziel,
    fenster: (i32, i32),
    farben: (Option<u32>, Farbwelt),
    oben: i32,
    von: i32,
    bis: i32,
}

enum Schritt {
    Anlegen(Plan),
    Streifen(Box<Streifenarbeit>, Option<Puffer>),
    Stand(i32),
    Neu(i32),
}

impl Plan {
    /// Grund ohne Hilfe des Programms; None: Es muss ihn zeichnen.
    fn grund(&self) -> Option<Grund> {
        if self.sicht.eigener_grund {
            return None;
        }
        Some(self.sicht.deckend.map_or_else(|| self.fenstergrund(), |d| Grund::Farbe(zu565(d.farbe))))
    }

    fn fenstergrund(&self) -> Grund {
        fenstergrund(self.masse.m, self.fenster, self.farben.0, self.masse.m.clip(self.flaeche()))
    }

    /// Die Sicht und ihre Leiste im Fenster.
    fn flaeche(&self) -> Clip {
        let ((ox, oy), sicht) = (self.masse.ursprung, kasten_clip(self.masse.l));
        if self.sicht.leiste.2 > 0 { sicht.vereinigung(kasten_clip(self.sicht.leiste).verschoben(ox, oy)) } else { sicht }
    }

    /// Pinsel, mit dem das Programm den Grund der Sicht und ihrer Leiste
    /// zeichnet; None ohne Platz.
    fn grund_malen_lassen(self: &Plan) -> Option<Pinsel> {
        let ((ox, oy), c) = (self.masse.ursprung, self.flaeche());
        let (bx, by) = (c.x0 & !3, c.y0 & !3);
        let (w, h) = (((c.x1 + 3) & !3) - bx, ((c.y1 + 3) & !3) - by);
        let puffer = puffer(w, h)?;
        let plan = Plan { bild: self.bild.clone(), ..*self };
        let m = self.masse.m;
        let g = Grundarbeit { plan, x: m.kante(bx), y: m.kante(by) };
        let clip = c.verschoben(-bx, -by);
        Some(Pinsel::fuer(puffer, (self.fenster.0 + bx, self.fenster.1 + by), (ox - bx, oy - by), clip, self.farben, Arbeit::Grund(Box::new(g))))
    }

    /// Ring anlegen und mit dem füllen, was das Fenster zeigt.
    fn bauen(&self, grund: Grund) -> Option<Ring> {
        let m = &self.masse;
        let t0 = us();
        if AUS.load(Relaxed) {
            return None;
        }
        let f = m.m.clip(self.flaeche());
        let (k, px) = if self.bereit {
            Ring::platz_bereit(m, (!grund.fertig(m.x)).then_some(((f.x1 - f.x0) as usize, (f.y1 - f.y0) as usize)))?
        } else {
            let k = m.ringhoehe()? * m.e;
            crate::vorrat::weg();
            (k, Ring::platz(m.b, k)?)
        };
        let mut ring = Ring::neu(m.b, k, grund, px)?;
        let t1 = us();
        ring.grund = ring.grund.ausrechnen((f.x0, f.y0, f.x1 - f.x0, f.y1 - f.y0), m.x, self.bereit);
        ring.daneben = self.sicht.deckend.map(|_| self.fenstergrund());
        let t2 = us();
        let d = m.m.kante(self.oben);
        // Die Sperre gibt es nur für die Lage: Die Anzeige braucht das Bild
        // inzwischen selbst ([`Rolle::mitwandern`]).
        let (px, gw) = {
            let p = self.bild.lock().unwrap_or_else(|e| e.into_inner());
            // SAFETY: Der Plan hält das Bild; solange das jemand tut, bleibt
            // sein Speicher, wo er ist (`ablegen::ruecken`). Hinein zeichnet
            // nur dieser Faden, und der ist hier.
            (unsafe { core::slice::from_raw_parts(p.px.as_ptr(), p.px.len()) }, p.gw())
        };
        // Der Griff der Leiste rollt nicht mit: Darunter erst einmal Grund
        let (ox, oy) = m.ursprung;
        let l = m.m.clip(kasten_clip(self.sicht.griff_im_bild(self.oben).unwrap_or_default()).verschoben(ox, oy));
        let l = l.schnitt(m.im_fenster()).verschoben(-m.x, -m.y);
        let mut zeile = Vec::new();
        let mut grund = ring.grund.leser(m.x, m.b);
        for v in 0..m.h {
            if v % 8 == 0 {
                ruhen(self.id);
            }
            let mut q = px.get((m.y + v) as usize * gw + m.x as usize..)?.get(..m.b)?;
            if !l.leer() && (l.y0..l.y1).contains(&v) {
                zeile.clear();
                zeile.extend_from_slice(q);
                grund.legen(m.y + v, l.x0 as usize, &mut zeile[l.x0 as usize..l.x1 as usize]);
                q = &zeile;
            }
            // SAFETY: Den Ring kennt noch niemand.
            unsafe { ring.setzen(d + v, q, grund.reihe(m.y + v)) };
        }
        drop(grund);
        let ab = ANGELEGT[0].load(Relaxed);
        for (a, d) in ANGELEGT[1..].iter().zip([t0.wrapping_sub(ab), t1 - t0, t2 - t1, us().wrapping_sub(t2)]) {
            a.store(d, Relaxed);
        }
        Some(ring)
    }
}

/// Was ein Fenster bei `lage` (logisch) unter seinem Inhalt zeigt, soweit er im
/// Rechteck `wo` liegt (Gerätepunkte im Fenster); `alt`: sein Grund im Stil
/// „KolibriOS“.
pub(crate) fn fenstergrund(m: Mass, lage: (i32, i32), alt: Option<u32>, wo: Clip) -> Grund {
    let (x, y) = (m.kante(lage.0), m.kante(lage.1));
    match Fensterglas::jetzt() {
        Some(g) => {
            // (ragt es über den Schirm hinaus, fehlt dort das fertige Bild)
            let s = wo.verschoben(x, y);
            let drin = |f: &Arc<Feld>| s.x0 >= 0 && s.y0 >= 0 && s.x1 <= f.b as i32 && s.y1 <= f.h as i32;
            match crate::glasbild::fuer(&g).filter(drin) {
                Some(f) => Grund::Feld { f, x: -x, y: -y },
                None => Grund::Glas { g, x, y },
            }
        }
        None => Grund::Farbe(zu565(alt.filter(|_| crate::thema::oldschool()).unwrap_or(crate::thema::farben().grund))),
    }
}

fn kasten_clip((x, y, w, h): Kasten) -> Clip {
    Clip { x0: x, y0: y, x1: x + w, y1: y + h }
}

/// Gehört der Knopf zur Liste bei `l` (liegt er ganz darin)?
fn in_liste(k: &Knopf, l: Kasten) -> bool {
    let c = kasten_clip((k.x, k.y, k.w, k.h));
    !k.system && kasten_clip(l).schnitt(c) == c
}

/// Knopf bei (x, y), wenn die Liste bei `l` mit ihren Knöpfen um `weg`
/// Punkte nach oben gewandert ist ([`Welt::rolle_wandert_bei`]).
pub(crate) fn knopf_gewandert(knoepfe: &[Knopf], l: Kasten, weg: i32, x: i32, y: i32) -> Option<Knopf> {
    // (daneben steht noch nichts: Dort läge ein Knopf über oder unter ihr)
    let yy = Some(y + weg).filter(|yy| (l.1..l.1 + l.3).contains(yy))?;
    let k = knoepfe.iter().rev().find(|k| in_liste(k, l) && k.enthaelt(x, yy))?;
    Some(Knopf { y: k.y - weg, ..k.clone() })
}

impl Masse {
    /// Puffer für einen Streifen ([`Streifenarbeit::beginnen`]), am Waveshare
    /// 300 KB. Er muss da sein, bevor es einen Ring gibt: Früher holte ihn der
    /// erste Streifen ungefragt, und neben drei Programmen stürzte der
    /// App-Store beim Öffnen ab (28.12.).
    fn puffer(&self) -> Option<Puffer> {
        let (x, _, w, _) = self.l;
        puffer((x + w - (x & !3) + 3) & !3, 4 * self.streifen + 4)
    }
}

/// Puffer für ein Stück Fenster; None ohne Platz.
fn puffer(w: i32, h: i32) -> Option<Puffer> {
    let mass = mass::display();
    let n = mass.anzahl(w as usize, h as usize)?;
    if !crate::sys::system_platz_fuer(2 * n, 2 * n + 256 * 1024) {
        return None;
    }
    let mut px = Vec::new();
    px.try_reserve_exact(n).ok()?;
    px.resize(n, 0);
    Some(Puffer { w: w as usize, h: h as usize, px, mass })
}

impl Streifenarbeit {
    /// Ecke des Streifenpuffers im Fenster (logisch, auf Einheiten).
    fn ecke(&self) -> (i32, i32) {
        let (x, y, ..) = self.masse.l;
        (x & !3, (y + self.von - self.oben) & !3)
    }

    /// Reihen des Streifens im Fenster, Gerätepunkte.
    fn reihen(&self) -> (i32, i32) {
        let (m, y) = (self.masse.m, self.masse.l.1);
        (m.kante(y + self.von - self.oben), m.kante(y + self.bis - self.oben))
    }

    /// Index der ersten Spalte und Breite einer Zeile im Puffer; Zeile
    /// `r` des Fensters.
    fn im_puffer(&self, p: &Puffer, r: i32) -> usize {
        let (m, (bx, by)) = (self.masse.m, self.ecke());
        (r - m.kante(by)) as usize * p.gw() + (self.masse.x - m.kante(bx)) as usize
    }

    /// Grund legen; mit dem Pinsel zeichnet das Programm den Streifen.
    /// None: Es gibt keinen Puffer mehr und auch keinen Platz für einen.
    fn beginnen(self: Box<Self>, alt: Option<Puffer>) -> Option<Pinsel> {
        let (x, y, w, _) = self.masse.l;
        let (bx, by) = self.ecke();
        let mut p = alt.or_else(|| self.masse.puffer())?;
        let (r0, r1) = self.reihen();
        let mut grund = self.ring.grund.leser(self.masse.x, self.masse.b);
        for r in r0..r1 {
            if r % 8 == 0 {
                ruhen(self.id);
            }
            let ab = self.im_puffer(&p, r);
            grund.legen(r, 0, &mut p.px[ab..ab + self.masse.b]);
        }
        drop(grund);
        let clip = Clip { x0: x - bx, y0: y + self.von - self.oben - by, x1: x + w - bx, y1: y + self.bis - self.oben - by };
        let (ox, oy) = self.masse.ursprung;
        let (schirm, farben) = ((self.fenster.0 + bx, self.fenster.1 + by), self.farben);
        Some(Pinsel::fuer(p, schirm, (ox - bx, oy - by), clip, farben, Arbeit::Streifen(self)))
    }

    /// Gezeichneten Streifen übernehmen; `knoepfe` in Koordinaten des Puffers.
    fn ablegen(self: Box<Self>, p: Puffer, mut knoepfe: Vec<Knopf>, tid: u32) {
        let (bx, by) = self.ecke();
        knoepfe.iter_mut().for_each(|k| (k.x, k.y) = (k.x + bx, k.y + by));
        match &self.ziel {
            Ziel::Ring { a, gilt, .. } => self.in_den_ring(p, knoepfe, tid, *a, *gilt),
            Ziel::Fenster { bild, letzter } => self.ins_fenster(p, knoepfe, tid, bild, *letzter),
        }
    }

    /// … in den Ring, ab Einheit `a`; `gilt` = was darin zu sehen sein kann.
    /// Während die Sperre der Welt gehalten ist, steht die Anzeige: Gerechnet
    /// wird vorher, und unter ihr kommt nur dazu, was sich geändert hat (meist
    /// nichts, das Programm hat dasselbe noch einmal gezeichnet).
    fn in_den_ring(&self, mut p: Puffer, knoepfe: Vec<Knopf>, tid: u32, a: i32, gilt: (i32, i32)) {
        let (m, (r0, r1)) = (&self.masse, self.reihen());
        // Reihe des Inhalts zur Reihe `r` im Fenster
        let inhalt = |r: i32| a * m.e + r - r0;
        let bloecke = m.b.div_ceil(BLOCK);
        let mut art = vec![GLEICH; bloecke * (r1 - r0) as usize];
        // Reihen des Inhalts, die danach anders aussehen
        let mut anders: Option<(i32, i32)> = None;
        let mut grund = self.ring.grund.leser(m.x, m.b);
        for (r, art) in (r0..r1).zip(art.chunks_mut(bloecke)) {
            if r % 8 == 0 {
                ruhen(self.id);
            }
            let ab = self.im_puffer(&p, r);
            let (zeile, grund, r) = (&mut p.px[ab..ab + m.b], grund.reihe(r), inhalt(r));
            let drin = (gilt.0..gilt.1).contains(&r);
            // SAFETY: Nur dieser Faden schreibt in den Ring; eine Reihe, die
            // noch nicht gilt, liest auch niemand.
            unsafe {
                if drin {
                    self.ring.vergleichen(r, zeile, grund, art);
                } else {
                    self.ring.setzen(r, zeile, grund);
                }
            }
            if !drin || art.iter().any(|&a| a != GLEICH) {
                anders = Some((anders.map_or(r, |a| a.0), r + 1));
            }
        }
        drop(grund);
        let (mut p, mut knoepfe, mut ab) = (Some(p), knoepfe, r0);
        let mut weiter = true;
        while weiter {
            weiter = fenster::mit_welt(|w| {
                if !w.rolle_ist(self.id, tid) {
                    return false;
                }
                let mut n = 0;
                while let Some(p) = p.as_ref().filter(|_| ab < r1 && n < AUF_EINMAL) {
                    let art = &art[(ab - r0) as usize * bloecke..][..bloecke];
                    // SAFETY: Gelesen wird nur unter der Sperre der Welt, und
                    // die ist hier gehalten.
                    n += unsafe { self.ring.uebernehmen(inhalt(ab), &p.px[self.im_puffer(p, ab)..][..m.b], art) };
                    ab += 1;
                }
                if ab < r1 {
                    return true;
                }
                w.rolle_streifen_da(self, core::mem::take(&mut knoepfe), anders, p.take());
                false
            });
        }
    }

    /// … an seine endgültige Stelle im Fensterbild.
    fn ins_fenster(&self, p: Puffer, knoepfe: Vec<Knopf>, tid: u32, bild: &Bild, letzter: Option<(Sicht, i32)>) {
        let m = &self.masse;
        let mut b = bild.lock().unwrap_or_else(|e| e.into_inner());
        let zu_spaet = self.ring.vergeben.load(Relaxed);
        if !zu_spaet {
            let gw = b.gw();
            for r in self.reihen().0..self.reihen().1 {
                let ab = r as usize * gw + m.x as usize;
                b.px[ab..ab + m.b].copy_from_slice(&p.px[self.im_puffer(&p, r)..][..m.b]);
            }
            // (noch liegt der Ring darüber: Rollt es gleich weiter, kommt
            // alles noch einmal)
            if let Some((sicht, d)) = &letzter {
                Rand { ring: &self.ring, sicht, masse: m, d: *d }.zeichnen(&mut Zeichner::neu(&mut b));
            }
        }
        drop(b);
        // Der Ring wird erst danach frei, ohne die Sperre
        let zu_ende = fenster::mit_welt(|w| {
            let zu_ende = if !zu_spaet && w.rolle_ist(self.id, tid) { w.rolle_eingesetzt(self, knoepfe, letzter.is_some(), p) } else { None };
            // (beim Einsetzen war das Bild gesperrt)
            if let Some(s) = w.slot_von(tid) {
                w.rahmen_nachholen(s);
            }
            zu_ende
        });
        drop(zu_ende);
    }
}

// ------------------------------------------------------------------- Zustand

/// Länger wartet die Ruhelage nicht auf ihr Programm.
const GEDULD_NS: u64 = 3_000_000_000;

/// So lange muss ein Programm nichts gezeichnet haben, bis es für den nächsten
/// Wisch vorarbeitet: Dann steht seine Seite, und nichts blendet mehr ein.
const STILL_NS: u64 = 250_000_000;
/// So oft darf das umsonst gewesen sein, bis wieder ein Finger kommt.
const BEREIT_UMSONST: u8 = 3;

/// Lohnt sich für diese Sicht ein Ring auf Vorrat? (Eine Webseite rollt über
/// ihr eigenes Bild und ändert sich, solange sie lädt.)
fn bereit_geht(s: &Sicht) -> bool {
    s.deckend.is_none() && !BEREIT_AUS.load(Relaxed)
}

static NUMMER: AtomicU32 = AtomicU32::new(1);
/// So viele Streifen haben Programme gezeichnet (Tests, Messung).
pub static STREIFEN_ZAHL: AtomicU32 = AtomicU32::new(0);
/// Für Tests: So viele Reihen kamen höchstens auf einmal zurück ins Fenster.
#[cfg(not(target_os = "espidf"))]
pub static AM_STUECK: AtomicU32 = AtomicU32::new(0);
/// So oft setzte schon ein Finger auf.
static FINGER: AtomicU32 = AtomicU32::new(0);

/// K362: Solange irgendwo ein Finger liegt, zeichnet niemand auf Vorrat.
/// Zieht er das Fenster am Titel, fehlte die Zeit dem Bild: am Waveshare 22
/// Aussetzer in 24 Zügen von Programmen, die zeichneten, 0 in 18 von anderen.
fn finger_liegt() -> bool {
    crate::sys::eingabe::beruehrung().is_some()
}

/// … und wer schon angefangen hat, hält inne, solange jemand ein Fenster
/// zieht: Neben ihm kam er kaum zum Rechnen, und ein Streifen von 30 ms zog
/// sich über den ganzen Zug (Waveshare, News: jedes Bild 1 ms später).
fn ruhen(id: u32) {
    while finger_liegt() && fenster::mit_welt(|w| w.zieht_eines() && w.rolle.as_ref().is_some_and(|r| r.id == id && r.bereit)) {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Der Inhalt, der gerade rollt (höchstens einer auf dem ganzen Schirm).
pub(crate) struct Rolle {
    id: u32,
    pub(crate) slot: usize,
    tid: u32,
    sicht: Sicht,
    masse: Masse,
    /// Woran der Ring hängt: Lage und Bild des Fensters, Stil und Hintergrund
    fenster: (i32, i32, i32, i32),
    /// Wo es jetzt steht: Am Finger zieht es seinen Ring mit. Gezeichnet
    /// wird bis zum Loslassen über dem Glas der alten Stelle, wie das Fenster
    /// selbst ([`Welt::rolle_mitziehen`]).
    wo: (i32, i32),
    rund: Rundung,
    /// … und was davon frei liegt, ohne den Rahmen darüber
    rund_frei: Rundung,
    bild: Bild,
    stand: (u32, u8, bool),
    ring: Option<Arc<Ring>>,
    /// Bis der Ring da ist, wandert das Fensterbild mit dem Finger
    /// ([`Rolle::mitwandern`]): am Waveshare rund 100 ms.
    wandert: bool,
    /// … dieses, solange die Anzeige es für ein Bild gesperrt hält: Adresse,
    /// Breite und Höhe
    quelle: Option<(usize, usize, usize)>,
    /// Was dabei in der Lücke steht
    luecke: Grund,
    /// So weit (Gerätepunkte) darf der Versatz über das hinaus, was schon
    /// gezeichnet ist; dort steht vorerst nur Grund.
    nachsicht: i32,
    /// Kein Ring möglich: Das Programm rollt wie früher.
    klassisch: bool,
    /// Gültige Reihen des Inhalts im Ring, und welche Einheiten davon noch
    /// so aussehen, wie das Programm sie jetzt zeichnen würde
    gilt: (i32, i32),
    frisch: Vec<bool>,
    /// Versatz, mit dem Fensterbild und Knöpfe gezeichnet sind (logisch)
    oben: i32,
    /// Versatz und seine Bewegung
    a: Achse,
    /// Hat sich je bewegt: Der Ring zeigt anderes als das Fensterbild.
    bewegt: bool,
    /// Es liegt kein Finger auf, und bewegt hat sich nichts: Der Ring füllt
    /// sich nur schon einmal ([`Welt::rolle_vorbereiten`]).
    bereit: bool,
    /// Er entstand erst unter dem Finger, also klein.
    klein: bool,
    /// Versätze (kleinster, grösster) seit dem letzten Bild der Anzeige;
    /// None: Darin war der Ring noch nicht.
    seit: Option<(i32, i32)>,
    /// Er rollte seither: [`Welt::rolle_gerollt`]
    gerollt: bool,
    /// Das Programm hat das Fensterbild eben an der Lage `oben` gezeichnet
    bild_neu: bool,
    t: u64,
    ruht_seit: u64,
    /// Das Programm kennt die Lage noch nicht.
    stand_offen: bool,
    /// Nächste Reihe der Sicht, die ins Fensterbild kommt (logisch)
    einsetzen: i32,
    /// Dasselbe, wenn der Compositor sie einsetzt ([`Welt::rolle_festsetzen`])
    festsetzen: Option<i32>,
    neue_knoepfe: Vec<Knopf>,
    /// Knöpfe der gezeichneten Streifen; y im Inhalt
    knoepfe: Vec<Knopf>,
    puffer: Option<Puffer>,
    /// Wo der Finger lag, als sie entstand (Bildschirm)
    bei: (i32, i32),
}

/// Was sonst noch bestimmt, wie ein Fenster aussieht.
pub(crate) fn aussehen() -> (u32, u8, bool) {
    (crate::glas::DESKTOP_STAND.load(Relaxed), crate::thema::STIL.load(Relaxed), crate::dunkel::AN.load(Relaxed))
}

impl Rolle {
    fn neu(w: &Welt, slot: usize, g: &Gemeldet, bei: (i32, i32), t: u64) -> Option<Rolle> {
        let fz = w.slots[slot].as_ref()?;
        // (ein abgelegtes Bild packt das Programm aus, wenn es selbst rollt)
        let f = fz.fenster.as_ref().filter(|f| !f.abgelegt())?;
        let masse = Masse::neu(f.ursprung(&w.skin), &g.sicht);
        let (x, y, b, h) = masse.l;
        let passt = b > 0 && h >= 4 * masse.streifen + 8 && masse.max > 0 && x >= 0 && y >= 0 && x + b <= f.w && y + h <= f.h;
        if !passt {
            return None;
        }
        let (ort, gross, u) = ((masse.x, masse.y, masse.b as i32, masse.h), (f.w, f.h), f.umriss(w.w));
        let rund = Rundung::neu(masse.m, ort, gross, u, 1)?;
        // Über einer Seite liegt innen am Umriss noch der Rahmen
        let rund_frei = Rundung::neu(masse.m, ort, gross, u, if g.sicht.deckend.is_some() { 1 + RAHMEN - u.luft } else { 1 })?;
        let d = masse.m.kante(g.oben).clamp(0, masse.max);
        // (der Grund der Lücke muss sofort da sein)
        let wandert = g.sicht.deckend.is_none() && !g.sicht.eigener_grund && !AUS.load(Relaxed);
        Some(Rolle {
            id: NUMMER.fetch_add(1, Relaxed),
            slot,
            tid: fz.tid,
            sicht: g.sicht,
            masse,
            fenster: (f.x, f.y, f.w, f.h),
            wo: (f.x, f.y),
            rund,
            rund_frei,
            bild: f.buf.clone(),
            stand: aussehen(),
            ring: None,
            wandert,
            quelle: None,
            luecke: fenstergrund(masse.m, (f.x, f.y), matches!(f.stil, 3 | 4).then_some(f.arbeit & 0xFF_FFFF), masse.im_fenster()),
            nachsicht: if wandert { masse.h / 2 } else { 0 },
            klassisch: false,
            gilt: (d, d),
            frisch: Vec::new(),
            oben: g.oben,
            a: masse.achse(d),
            bewegt: false,
            bereit: false,
            klein: true,
            seit: None,
            gerollt: false,
            bild_neu: false,
            t,
            ruht_seit: 0,
            stand_offen: false,
            einsetzen: 0,
            neue_knoepfe: Vec::new(),
            knoepfe: Vec::new(),
            puffer: None,
            festsetzen: None,
            bei,
        })
    }

    /// Gehört das noch zu dem Fenster, wie es jetzt ist?
    fn passt(&self, w: &Welt) -> bool {
        self.stand == aussehen() && self.passt_fenster(w).is_some()
    }

    fn passt_fenster<'a>(&self, w: &'a Welt) -> Option<&'a Fenster> {
        self.fenster_mit_bild(w).filter(|f| !f.minimiert && (f.x, f.y) == self.wo)
    }

    /// Das Fenster steht nicht mehr da, wo der Ring entstand: Unter ihm liegt
    /// jetzt ein anderes Glas.
    fn versetzt(&self) -> bool {
        self.wo != (self.fenster.0, self.fenster.1)
    }

    /// Das Fenster, solange es noch dasselbe Bild hat (verschoben oder nicht).
    fn fenster_mit_bild<'a>(&self, w: &'a Welt) -> Option<&'a Fenster> {
        let fz = w.slots.get(self.slot)?.as_ref().filter(|f| f.tid == self.tid)?;
        fz.fenster.as_ref().filter(|f| (f.w, f.h) == (self.fenster.2, self.fenster.3) && Arc::ptr_eq(&f.buf, &self.bild))
    }

    /// Von nun an liegt der Ring nur bereit; das Fensterbild zeigt den Inhalt
    /// ab `oben` (logisch), wie er.
    fn bereitlegen(&mut self, oben: i32) {
        let d = self.masse.m.kante(oben).clamp(0, self.masse.max);
        self.a = self.masse.achse(d);
        self.a.anhalten();
        self.a.setzen(d);
        (self.oben, self.bewegt, self.bereit, self.stand_offen, self.bild_neu, self.gerollt) = (oben, false, true, false, false, false);
        (self.seit, self.festsetzen, self.einsetzen, self.ruht_seit) = (None, None, 0, 0);
        self.neue_knoepfe.clear();
    }

    /// Ein Finger setzt bei `bei` auf, was bereitliegt.
    fn aufnehmen(&mut self, bei: (i32, i32), t: u64) {
        self.a = self.masse.achse(self.a.d);
        (self.bereit, self.bei, self.t) = (false, bei, t);
    }

    /// Steht der Inhalt anders auf dem Schirm als im Fensterbild?
    fn zeigt(&self) -> bool {
        self.bewegt && (self.ring.is_some() || self.wandert)
    }

    /// Es gibt noch keinen Ring, und das Fensterbild wandert.
    fn wandert(&self) -> bool {
        self.ring.is_none() && self.zeigt()
    }

    /// So weit ist es gewandert (Gerätepunkte).
    fn weg(&self) -> i32 {
        self.a.d - self.masse.m.kante(self.oben)
    }

    /// Steht irgendwo in der Sicht nur Grund, weil dort noch nichts
    /// gezeichnet ist?
    fn mit_luecke(&self) -> bool {
        let (m, oben) = (&self.masse, self.masse.m.kante(self.oben));
        let da = if self.ring.is_some() { self.gilt } else { (oben, oben + m.h) };
        let (von, bis) = (self.a.d.max(0), (self.a.d + m.h).min(m.n * m.e));
        von < bis && (von < da.0 || bis > da.1)
    }

    pub(crate) fn unterwegs(&self) -> bool {
        self.bewegt && !self.ruht()
    }

    fn ruht(&self) -> bool {
        self.a.ruht()
    }

    /// Die Reihen (von, bis) der Sicht (logisch) ins Fensterbild `p` zeichnen,
    /// wie sie jetzt stehen, auf beiden Kernen.
    fn ins_fenster(&self, p: &mut Puffer, (von, bis): (i32, i32)) {
        let (x, y, b, _) = self.masse.l;
        // (4 logische Punkte gehen in jedem Massstab auf)
        let mitte = (y + (von + bis) / 2) & !3;
        let (w, h, mass, breit) = (p.w, p.h, p.mass, p.gw());
        let (oben, unten) = p.px.split_at_mut(mass.kante(mitte) as usize * breit);
        let teile = [(0, mitte as usize, oben), (mitte, h - mitte as usize, unten)].map(|(ab, h, px)| {
            // SAFETY: Ein Vec über genau diese Zeilen; freigegeben oder
            // vergrössert wird er nie.
            let px = unsafe { Vec::from_raw_parts(px.as_mut_ptr(), px.len(), px.len()) };
            crate::schloss::Mutex::new((ab, core::mem::ManuallyDrop::new(Puffer { w, h, px, mass })))
        });
        crate::zuzweit::verteilen(2, &|i| {
            let mut teil = teile[i].lock().unwrap_or_else(|e| e.into_inner());
            let (ab, p) = &mut *teil;
            let mut z = Zeichner::neu(p);
            z.oy = -*ab;
            z.nur((x, y + von, b, bis - von), |z| self.zeichnen(z, (0, 0), Geholt { ins_fenster: true, ..Geholt::default() }));
        });
    }

    /// Lage, die das Programm zeichnen kann: die nächste auf dem Raster.
    fn lage(&self) -> i32 {
        let r = self.masse.raster;
        self.masse.logisch(((self.a.d + r / 2).div_euclid(r) * r).clamp(0, self.masse.max))
    }

    /// Der Inhalt ist jetzt `inhalt` logische Punkte hoch.
    fn hoehe(&mut self, inhalt: i32) {
        self.sicht.inhalt = inhalt;
        let m = Masse::neu(self.masse.ursprung, &self.sicht);
        (self.masse.n, self.masse.max, self.a.max) = (m.n, m.max, m.max);
        self.gilt.1 = self.gilt.1.min(m.n * m.e).max(self.gilt.0);
    }

    /// Punkte `von..bis` des Inhalts (logisch) neu holen.
    fn veraltet(&mut self, von: i32, bis: i32) {
        if self.frisch.is_empty() {
            return;
        }
        // (was noch nicht im Ring steht, kommt ohnehin neu)
        let (k, (a, b)) = (self.frisch.len() as i32, self.ganze());
        for u in von.div_euclid(4).max(a)..aufgerundet(bis, 4).div_euclid(4).min(b) {
            self.frisch[u.rem_euclid(k) as usize] = false;
        }
    }

    /// Einheiten, die ganz im Ring stehen.
    fn ganze(&self) -> (i32, i32) {
        let e = self.masse.e;
        (aufgerundet(self.gilt.0, e).div_euclid(e), self.gilt.1.div_euclid(e))
    }

    /// Nächster Streifen in Einheiten: zuerst, was bald fehlt, dann was zu
    /// sehen und nicht mehr richtig ist, dann die Reserve.
    fn naechster(&self) -> Option<(i32, i32)> {
        let k = self.frisch.len() as i32;
        if k == 0 {
            return None;
        }
        let m = &self.masse;
        let (lo, hi) = m.sichtbar(self.a.d);
        let (von, bis) = self.ganze();
        let reserve = k - m.h / m.e - 2;
        let (hinten, vorn) = match self.a.richtung {
            // (weiter geht es meistens nach unten)
            _ if self.bereit => {
                let hinten = (reserve / 3).min(lo);
                (hinten, reserve - hinten)
            }
            _ if self.ruht() => (0, 0),
            0 => (reserve / 2, reserve / 2),
            _ => (reserve / 4, reserve - reserve / 4),
        };
        let (oben, unten) = if self.a.richtung < 0 { (vorn, hinten) } else { (hinten, vorn) };
        let (oben, unten) = ((lo - oben).max(0), (hi + unten).min(m.n));
        // Nie so weit, dass auf der anderen Seite Sichtbares wegfällt, und
        // nie höher als der Puffer
        let stueck = |u: i32, rueck: bool| {
            let (a, b) = m.stueck(u, rueck);
            let (a, b) = (a.max(hi - k).max(0), b.min(lo + k).min(m.n));
            let s = if rueck { (a.max(b - m.streifen), b) } else { (a, b.min(a + m.streifen)) };
            (s.0..s.1).contains(&u).then_some(s)
        };
        let tiefer = (bis < unten).then(|| stueck(bis, false)).flatten();
        let hoeher = (von > oben).then(|| stueck(von - 1, true)).flatten();
        // Was dafür nichts verdrängt, das der Ring noch halten soll. Sonst
        // jagten sich die beiden Enden, solange ein Finger aufliegt.
        let (tiefer_frei, hoeher_frei) = (tiefer.filter(|s| s.1 - k <= von.max(oben)), hoeher.filter(|s| s.0 + k >= bis.min(unten)));
        let eilig = reserve / 4;
        let (t, h) = (bis - hi < eilig, lo - von < eilig);
        // vorn darf ein eiliger Streifen Reserve kosten, hinten nie
        let dringend = if self.a.richtung < 0 { hoeher.filter(|_| h).or(tiefer_frei.filter(|_| t)) } else { tiefer.filter(|_| t).or(hoeher_frei.filter(|_| h)) };
        if dringend.is_some() {
            return dringend;
        }
        let alt = |u: i32| !self.frisch[u.rem_euclid(k) as usize];
        let suche = |a: i32, b: i32| (a..b).find(|&u| alt(u)).and_then(|u| stueck(u, false));
        let sichtbar = suche(lo.max(von), hi.min(bis));
        let rest = if self.a.richtung < 0 { hoeher_frei.or(tiefer_frei) } else { tiefer_frei.or(hoeher_frei) };
        sichtbar.or(rest).or_else(|| suche(oben.max(von), unten.min(bis)))
    }

    /// Platz im Ring für die Einheiten `a..b`: Was am anderen Ende dafür
    /// weicht, gilt nicht mehr.
    fn platz_fuer(&mut self, a: i32, b: i32) {
        let (e, k) = (self.masse.e, self.frisch.len() as i32);
        self.gilt.0 = self.gilt.0.max((b - k) * e).min(self.gilt.1);
        self.gilt.1 = self.gilt.1.min((a + k) * e).max(self.gilt.0);
    }

    /// Die Einheiten `a..b` stehen frisch im Ring.
    fn gilt_nun(&mut self, a: i32, b: i32) {
        let (e, k) = (self.masse.e, self.frisch.len() as i32);
        let neu = (a * e, b * e);
        self.gilt = if self.gilt.0 == self.gilt.1 { neu } else { (self.gilt.0.min(neu.0), self.gilt.1.max(neu.1)) };
        (a..b).for_each(|u| self.frisch[u.rem_euclid(k) as usize] = true);
    }

    /// Bis hierhin (Gerätepunkte) lässt sich der Versatz jetzt schieben.
    fn grenzen(&self) -> (f32, f32) {
        let m = &self.masse;
        let (a, b) = match self.ring {
            Some(_) => self.gilt,
            None if self.wandert => (m.m.kante(self.oben), m.m.kante(self.oben) + m.h),
            None => return (self.a.ist, self.a.ist),
        };
        let unten = if b >= m.n * m.e { f32::MAX } else { (b - m.h + self.nachsicht) as f32 };
        let oben = if a <= 0 { f32::MIN } else { (a - self.nachsicht) as f32 };
        // (was schon so stand, geht nicht zurück)
        (oben.min(self.a.ist), unten.max(self.a.ist))
    }

    /// Ist in beiden Richtungen genug gezeichnet, muss er nicht mehr über das
    /// Gezeichnete hinaus.
    fn nachsicht_vorbei(&mut self) {
        let (m, s) = (&self.masse, self.masse.streifen * self.masse.e);
        let genug = (self.gilt.0 <= 0 || self.gilt.0 + s <= self.a.d) && (self.gilt.1 >= m.n * m.e || self.gilt.1 - s >= self.a.d + m.h);
        if genug {
            self.nachsicht = 0;
        }
    }

    /// Ein Finger greift den Inhalt ([`Achse::greifen`]).
    fn greifen(&mut self, weg: f32) {
        self.a.greifen(weg);
        self.ruht_seit = 0;
        self.einsetzen = 0;
        self.neue_knoepfe.clear();
    }

    // --------------------------------------------------------- Ausgabe

    /// Die Sicht auf dem Bildschirm in Gerätepunkten.
    pub(crate) fn auf_schirm(&self) -> Clip {
        let m = &self.masse;
        let (x, y) = (m.m.kante(self.wo.0) + m.x, m.m.kante(self.wo.1) + m.y);
        Clip { x0: x, y0: y, x1: x + m.b as i32, y1: y + m.h }
    }

    /// Liegt das Rechteck `r` des Bildschirms (logisch) ganz in der Sicht?
    pub(crate) fn deckt(&self, r: Clip) -> bool {
        let g = self.masse.m.clip(r);
        let s = self.auf_schirm();
        self.zeigt() && !r.leer() && s.schnitt(g) == g && self.rund_frei.frei(g.verschoben(-s.x0, -s.y0), self.masse.b as i32)
    }

    /// Alles, was sich beim Rollen ändert, auf dem Bildschirm (logisch): jeder
    /// Punkt, von dem etwas in der Sicht oder ihrer Leiste liegt.
    fn bereich(&self) -> Clip {
        let ((ox, oy), m) = (self.masse.ursprung, self.masse.m);
        let mut c = self.auf_schirm();
        if self.sicht.leiste.2 > 0 {
            let leiste = m.clip(kasten_clip(self.sicht.leiste).verschoben(ox, oy));
            c = c.vereinigung(leiste.verschoben(m.kante(self.wo.0), m.kante(self.wo.1)));
        }
        m.clip_logisch(c)
    }

    /// Wo der Griff der Leiste bei den Versätzen `von..=bis` steht, auf dem
    /// Bildschirm (logisch).
    fn griff_auf_schirm(&self, (von, bis): (i32, i32)) -> Option<Clip> {
        let ((ox, oy), m) = (self.masse.ursprung, self.masse.m);
        let griff = |d: i32| self.sicht.griff(self.masse.logisch(d)).map(kasten_clip);
        let c = [griff(von), griff(bis)].into_iter().flatten().reduce(Clip::vereinigung)?;
        Some(m.clip_logisch(m.clip(c.verschoben(ox, oy)).verschoben(m.kante(self.wo.0), m.kante(self.wo.1))))
    }

    /// Was davon im Rechteck `r` des Bildschirms (logisch) fertig bereit
    /// liegt; None, wenn es kaum in der Sicht liegt.
    pub(crate) fn teil(&self, r: Clip) -> Option<Teil> {
        if !self.zeigt() {
            return None;
        }
        let (m, g, s) = (&self.masse, self.masse.m.clip(r), self.auf_schirm());
        let t = s.schnitt(g);
        let v = t.verschoben(-s.x0, -s.y0);
        if t.leer() || 2 * t.flaeche() < g.flaeche() || !self.rund_frei.frei(v, m.b as i32) {
            return None;
        }
        let (nach, masse) = (((t.x0 - g.x0) as usize, (t.y0 - g.y0) as usize), ((t.x1 - t.x0) as usize, (t.y1 - t.y0) as usize));
        let Some(ring) = self.ring.as_deref() else {
            let ab = v.y0 + self.weg();
            // Noch nichts gezeichnet: nur Grund
            if ab >= m.h || ab + v.y1 - v.y0 <= 0 {
                let Grund::Feld { f, x, y } = &self.luecke else { return None };
                let q = f.stueck(((m.x + v.x0 - x) as usize, (m.y + v.y0 - y) as usize), nach, masse);
                return Some(Teil { unten: Some((q, Unten::Grund)), oben: None, leer: true });
            }
            // (sonst nur, was ganz im Fensterbild steht)
            let (px, b, h) = self.quelle?;
            let q = Stueck { px: px as *const u16, b, h, x: (m.x + v.x0) as usize, y: usize::try_from(m.y + ab).ok()?, nach, masse, mager: None };
            return (ab >= 0 && ab + v.y1 - v.y0 <= m.h).then_some(Teil { unten: Some((q, Unten::Inhalt)), oben: None, leer: false });
        };
        let (von, bis) = (self.a.d + v.y0, self.a.d + v.y1);
        // (wo noch keine Reihe gilt, ist auch nur Grund)
        let gilt = (von.max(self.gilt.0), bis.min(self.gilt.1));
        // SAFETY: Diese Reihen gelten, und die Welt ist gesperrt.
        let was = unsafe { ring.belegt(gilt, (v.x0 as usize, v.x1 as usize)) };
        let stueck = |(r0, r1): (i32, i32), (x0, x1): (usize, usize)| {
            let n = (r1 - r0) as usize;
            let nach = (nach.0 + x0 - v.x0 as usize, nach.1 + (r0 - von) as usize);
            (n <= ring.doppelt.max(1)).then(|| ring.px.stueck((x0, ring.stelle(r0)), nach, (x1 - x0, n)))
        };
        let grund = match &ring.grund {
            Grund::Feld { f, x, y } => Some(f.stueck(((m.x + v.x0 - x) as usize, (m.y + v.y0 - y) as usize), nach, masse)),
            _ => None,
        };
        let alles = (v.x0 as usize, v.x1 as usize);
        // Deckt der Inhalt das meiste, kommt er zuerst, und der Grund nur in
        // die Reihen, in denen etwas frei ist: Beide ganz zu holen und Punkt
        // für Punkt übereinanderzulegen, dauerte bei Listen aus Karten am
        // Waveshare länger als ein Bild
        if let (Belegt::Teil(..), true, Grund::Feld { f, x, y }) = (&was, gilt == (von, bis), &ring.grund)
            && let (ab, ende) = self.glatt(&self.rand(ring))
            && ab <= v.y0 && v.y1 <= ende
            // SAFETY: Diese Reihen gelten, und die Welt ist gesperrt.
            && let Some((r0, r1)) = unsafe { ring.luecken(gilt, alles) }
            && let Some(inhalt) = stueck(gilt, alles)
        {
            let tiefer = (r0 - von) as usize;
            let grund = f.stueck(((m.x + v.x0 - x) as usize, (m.y + v.y0 - y) as usize + tiefer), (nach.0, nach.1 + tiefer), (masse.0, (r1 - r0) as usize));
            return Some(Teil { unten: Some((inhalt, Unten::Roh)), oben: Some(grund), leer: false });
        }
        let grund = grund.map(|q| (q, Unten::Grund));
        let (unten, oben) = match was {
            Belegt::Voll if gilt == (von, bis) => (stueck(gilt, alles).map(|q| (q, Unten::Inhalt)), None),
            Belegt::Voll => (grund, stueck(gilt, alles)),
            Belegt::Nichts => (grund, None),
            Belegt::Teil(reihen, spalten) => (grund, stueck(reihen, spalten)),
        };
        Some(Teil { unten, oben, leer: matches!(was, Belegt::Nichts) })
    }

    /// Alles, was es für das Rechteck `r` braucht, wenn der Inhalt dort allein
    /// ist ([`Welt::rollt_allein`]); None: Es liegt nicht ganz in der Sicht.
    pub(crate) fn bilder(&self, r: Clip) -> Option<Bilder> {
        let t = self.deckt(r).then(|| self.teil(r))??;
        let (grund, unten) = t.unten?;
        Some(Bilder { grund: Some(grund), schleier: t.oben.map(|q| (Schleier::Rolle, q)), rolle: Some((unten, t.leer)), allein: true, karte: None, deckel: None })
    }

    /// Ein solches Rechteck `r` zeichnen; `da`: was davon schon in `z` steht.
    pub(crate) fn allein_zeichnen(&self, z: &mut Zeichner<'_>, r: Clip, da: Vorgeholt<'_>) {
        z.clip = z.clip.schnitt(r.verschoben(z.ox, z.oy));
        let (unten, leer) = da.rolle.unwrap_or_default();
        let da = Geholt { unten: if da.grund { unten } else { Unten::Nichts }, inhalt: da.bild(Schleier::Rolle), leer, ins_fenster: false };
        gemessen(Anteil::Rollen, || self.zeichnen(z, self.wo, da));
    }

    fn rand<'a>(&'a self, ring: &'a Ring) -> Rand<'a> {
        Rand { ring, sicht: &self.sicht, masse: &self.masse, d: self.a.d }
    }

    /// Reihen der Sicht, in denen nichts Besonderes ist (von, bis).
    fn glatt(&self, rand: &Rand<'_>) -> (i32, i32) {
        let kanten = rand.kanten();
        let unten = if self.rund.unten.is_empty() { self.masse.h } else { self.rund.bis };
        (kanten.oben.max(self.rund.oben.len() as i32).max(self.gilt.0 - self.a.d), kanten.unten.min(unten).min(self.gilt.1 - self.a.d))
    }

    /// Sicht auf dem Bildschirm (logisch).
    pub(crate) fn sicht_logisch(&self) -> Clip {
        kasten_clip(self.masse.l).verschoben(self.fenster.0, self.fenster.1)
    }

    /// Den Inhalt an seiner Lage zeichnen, mit seinem Grund; das Fenster liegt
    /// in `z` bei (fx, fy). `da`: was davon schon dort steht.
    pub(crate) fn zeichnen(&self, z: &mut Zeichner<'_>, (fx, fy): (i32, i32), da: Geholt<'_>) {
        let Some(ring) = self.ring.as_deref().filter(|_| self.bewegt) else {
            return self.mitwandern(z, (fx, fy), da.unten == Unten::Inhalt || da.unten == Unten::Grund && da.leer);
        };
        let m = &self.masse;
        let rand = self.rand(ring);
        z.geraet(|g, l| {
            let (wx, wy) = (l.x(fx), l.y(fy));
            let s = g.sichtbar(wx + m.x, wy + m.y, m.b as i32, m.h);
            if s.leer() {
                return;
            }
            g.beruehrt = g.beruehrt.vereinigung(s);
            let u = s.x0 - g.ox - wx - m.x;
            let gw = g.p.w;
            let kanten = rand.kanten();
            let kante_bis = m.m.kante(m.l.2);
            let glatt = self.glatt(&rand);
            let mut leser = None;
            // (160 Punkte; sie beginnen im Speicher so versetzt wie das Ziel,
            // damit die Vektorbefehle beide in Achtergruppen lesen können)
            const MERK: usize = 160;
            let mut merk = [crate::glas::Acht([0; 8]); MERK / 8 + 1];
            let mut zy = s.y0;
            while zy < s.y1 {
                let v = zy - g.oy - wy - m.y;
                let ab = zy as usize * gw;
                // Mitten in der Kachel, und der Grund ist da: am Stück
                if (glatt.0..glatt.1).contains(&v) && da.unten != Unten::Nichts {
                    let bis = s.y1.min(zy + glatt.1 - v);
                    let ab = ab + s.x0 as usize;
                    let masse = ((s.x1 - s.x0) as usize, (bis - zy) as usize);
                    if da.unten == Unten::Roh {
                        let mut leser = ring.grund.leser(m.x + u, masse.0);
                        // SAFETY: wie eben.
                        unsafe { ring.unterlegen((self.a.d + v, u as usize), &mut g.p.px[ab..], da.inhalt.and_then(|px| px.get(ab..)), gw, masse, &mut |i, von, ziel| leser.legen(m.y + v + i as i32, von, ziel)) };
                    } else if da.unten == Unten::Grund && !da.leer {
                        // SAFETY: Diese Reihen gelten, und die Welt ist gesperrt.
                        unsafe { ring.feld_legen((self.a.d + v, u as usize), &mut g.p.px[ab..], da.inhalt.and_then(|px| px.get(ab..)), gw, masse) };
                    }
                    zy = bis;
                    continue;
                }
                zy += 1;
                let Some((x0, x1)) = self.rund.teil(v, m.b as i32, (u, u + s.x1 - s.x0)) else { continue };
                let teil = ab + (s.x0 + x0 - u) as usize..ab + (s.x0 + x1 - u) as usize;
                let ziel = &mut g.p.px[teil.clone()];
                let n = ziel.len();
                let r = self.a.d + v;
                let gilt = (self.gilt.0..self.gilt.1).contains(&r);
                // SAFETY: Die Reihe gilt, und die Welt ist gesperrt.
                let voll = gilt && unsafe { ring.voll(r, x0 as usize, n) };
                let mut grund = |von: i32, ziel: &mut [u16]| leser.get_or_insert_with(|| ring.grund.leser(m.x + u, (s.x1 - s.x0) as usize)).legen(m.y + v, (von - u) as usize, ziel);
                // (nur Inhalt, in den der Grund noch gehört, hilft hier nicht:
                // `teil` holt ihn so nur für Reihen, die oben am Stück gehen)
                let unten = if da.unten == Unten::Roh { Unten::Nichts } else { da.unten };
                // (geholt ist nur bis zur letzten Reihe, in der etwas steht)
                let da_px = da.inhalt.filter(|_| da.unten != Unten::Roh).and_then(|px| px.get(teil));
                // Im Ziel steht danach der Inhalt oder erst der Grund
                let fertig = unten == Unten::Inhalt || unten == Unten::Nichts && voll;
                match unten {
                    Unten::Nichts if !voll => grund(x0, ziel),
                    Unten::Nichts => match da_px {
                        Some(px) => ziel.copy_from_slice(px),
                        // SAFETY: wie eben.
                        None => unsafe { ring.legen(r, x0 as usize, ziel) },
                    },
                    _ => {}
                }
                if !gilt || da.leer {
                    continue;
                }
                let weich = kanten.anteile(v);
                if weich == [0, 0] {
                    if !fertig {
                        // SAFETY: wie eben.
                        unsafe { ring.feld_legen((r, x0 as usize), ziel, da_px, n, (n, 1)) };
                    }
                    continue;
                }
                // (so breit, wie `ui::Kanten` sie zeichnet)
                let breit = n.min((kante_bis - x0).max(0) as usize);
                // Wo kein Inhalt steht, läuft auch keiner aus
                // SAFETY: wie eben.
                for l in laeufe(unsafe { ring.art(r, x0 as usize, n) }, x0 as usize, n) {
                    for ab in l.clone().step_by(MERK) {
                        let bis = l.end.min(ab + MERK);
                        let ziel = &mut ziel[ab..bis];
                        let versatz = ziel.as_ptr() as usize % 16 / 2;
                        let merk = &mut crate::glas::Acht::punkte_mut(&mut merk)[versatz..versatz + bis - ab];
                        // Der Grund, bevor Inhalt darüber kommt
                        if fertig {
                            grund(x0 + ab as i32, merk);
                        } else {
                            merk.copy_from_slice(ziel);
                            match da_px {
                                Some(px) => ueberlegen(ziel, &px[ab..bis], 0, 1),
                                // SAFETY: wie eben.
                                None => unsafe { ring.legen(r, x0 as usize + ab, ziel) },
                            }
                        }
                        let m = breit.clamp(ab, bis) - ab;
                        for a in weich.into_iter().filter(|&a| a > 0) {
                            crate::grafik::mischen_zeile_genau(&mut ziel[..m], &merk[..m], a);
                        }
                    }
                }
            }
        });
        if !(da.ins_fenster && self.sicht.deckend.is_some()) {
            rand.leiste_zeichnen(z, (fx, fy));
        }
    }

    /// Es gibt noch keinen Ring: das Fensterbild zeichnen, verschoben um den
    /// Weg des Fingers. Wo noch nichts gezeichnet ist, steht der Grund des
    /// Fensters, und die Bildlaufleiste bleibt, wo sie war. `da`: Was hier
    /// hingehört, steht schon im Ziel.
    fn mitwandern(&self, z: &mut Zeichner<'_>, (fx, fy): (i32, i32), da: bool) {
        if !self.wandert() {
            return;
        }
        let gesperrt;
        let (px, gw, gh) = match self.quelle {
            Some(q) => q,
            None => {
                gesperrt = self.bild.lock().unwrap_or_else(|e| e.into_inner());
                (gesperrt.px.as_ptr() as usize, gesperrt.gw(), gesperrt.gh())
            }
        };
        // SAFETY: Das Bild ist gesperrt, eben oder für das ganze Bild der
        // Anzeige ([`Welt::rolle_quelle`]).
        let px = unsafe { core::slice::from_raw_parts(px as *const u16, gw * gh) };
        let (m, weg) = (&self.masse, self.weg());
        let ab = |v: i32, u: i32| (m.y + v) as usize * gw + (m.x + u) as usize;
        let (ox, oy) = m.ursprung;
        let leiste = m.m.clip(kasten_clip(self.sicht.leiste).verschoben(ox, oy)).verschoben(-m.x, -m.y);
        z.geraet(|g, l| {
            let (wx, wy) = (l.x(fx), l.y(fy));
            let s = g.sichtbar(wx + m.x, wy + m.y, m.b as i32, m.h);
            if s.leer() {
                return;
            }
            g.beruehrt = g.beruehrt.vereinigung(s);
            // Sicht → Ziel
            let (dx, dy) = (g.ox + wx + m.x, g.oy + wy + m.y);
            let hier = s.verschoben(-dx, -dy);
            let mut leser = None;
            for v in (hier.y0..hier.y1).filter(|_| !da) {
                let Some((x0, x1)) = self.rund.teil(v, m.b as i32, (hier.x0, hier.x1)) else { continue };
                let ziel = &mut g.p.px[(v + dy) as usize * g.p.w + (x0 + dx) as usize..][..(x1 - x0) as usize];
                if (0..m.h).contains(&(v + weg)) {
                    ziel.copy_from_slice(&px[ab(v + weg, x0)..][..ziel.len()]);
                } else {
                    leser.get_or_insert_with(|| self.luecke.leser(m.x + hier.x0, (hier.x1 - hier.x0) as usize)).legen(m.y + v, (x0 - hier.x0) as usize, ziel);
                }
            }
            let c = leiste.schnitt(hier);
            for v in c.y0..if c.leer() { c.y0 } else { c.y1 } {
                let n = (c.x1 - c.x0) as usize;
                g.p.px[(v + dy) as usize * g.p.w + (c.x0 + dx) as usize..][..n].copy_from_slice(&px[ab(v, c.x0)..][..n]);
            }
        });
    }

    /// Die Reihen `von..bis` des Inhalts auf dem Bildschirm (logisch), soweit
    /// sie zu sehen sind oder es im letzten Bild waren.
    fn reihen_auf_schirm(&self, (von, bis): (i32, i32)) -> Clip {
        let s = self.auf_schirm();
        let (min, max) = self.seit.unwrap_or((self.a.d, self.a.d));
        let c = Clip { y0: s.y0 + von - max, y1: s.y0 + bis - min, ..s }.schnitt(s);
        if c.leer() { c } else { self.masse.m.clip_logisch(c) }
    }

    /// In welchen Reihen der Sicht steht bei einem der Versätze `von..=bis`
    /// etwas (und nicht nur Grund)? Je Einheit des Inhalts ihre Reihen, von
    /// oben nach unten, und in welchen Spalten ([`felder`]). Überall sonst
    /// ändert sich nichts, wenn es dazwischen rollt. Im Zweifel alle Spalten.
    fn belegte_reihen(&self, (von, bis): (i32, i32)) -> Vec<(i32, i32, u64)> {
        let m = &self.masse;
        let sicht = |ab: i32, ende: i32| ((ab - bis).max(0), (ende - von).min(m.h));
        let Some(ring) = self.ring.as_deref() else {
            // Es wandert das Fensterbild: Über und unter ihm ist nur Grund
            let ab = m.m.kante(self.oben);
            let (a, b) = sicht(ab, ab + m.h);
            return vec![(a, b, u64::MAX)];
        };
        // (über und unter dem Inhalt ist nur Grund)
        let (erste, letzte) = ((von.div_euclid(m.e)).max(0), (bis + m.h + m.e - 1).div_euclid(m.e).min(m.n));
        let mut reihen = Vec::with_capacity((letzte - erste).max(0) as usize);
        for n in erste..letzte {
            let (ab, ende) = (n * m.e, (n + 1) * m.e);
            // SAFETY: Diese Reihen gelten, und die Welt ist gesperrt.
            let wo = if self.gilt.0 <= ab && ende <= self.gilt.1 { unsafe { ring.irgendwo(ab, ende) } } else { u64::MAX };
            let (a, b) = sicht(ab, ende);
            if wo != 0 && a < b {
                reihen.push((a, b, wo));
            }
        }
        reihen
    }
}

/// Was sich beim Rollen am Rand einer Sicht ändert: weiche Kanten und
/// Bildlaufleiste beim Versatz `d` (Gerätepunkte).
struct Rand<'a> {
    ring: &'a Ring,
    sicht: &'a Sicht,
    masse: &'a Masse,
    d: i32,
}

impl Rand<'_> {
    /// Wo und wie stark der Inhalt jetzt ausläuft.
    fn kanten(&self) -> Kanten {
        let m = self.masse;
        let oben = m.logisch(self.d);
        let n = m.m.kante(KANTE);
        let da = self.sicht.weich();
        let (vor, nach) = (if da { oben.max(0) } else { 0 }, if da { (self.sicht.inhalt - oben - m.l.3).max(0) } else { 0 });
        let unten = m.m.kante(m.l.1 + m.l.3 - KANTE) - m.y;
        Kanten { n, vor, nach, ab: unten, oben: if vor > 0 { n } else { 0 }, unten: if nach > 0 { unten } else { m.h } }
    }

    /// Beides ins Fensterbild (das hat keine runden Ecken: Die ganze Reihe
    /// läuft aus).
    fn zeichnen(&self, z: &mut Zeichner<'_>) {
        let (ring, m) = (self.ring, self.masse);
        z.geraet(|g, l| {
            let (wx, wy) = (l.x(0), l.y(0));
            let s = g.sichtbar(wx + m.x, wy + m.y, m.b as i32, m.h);
            if !s.leer() {
                let u = s.x0 - g.ox - wx - m.x;
                let kanten = self.kanten();
                // so breit, wie `ui::Kanten` sie zeichnet
                let b = (s.x1 - s.x0).min(m.m.kante(m.l.2) - u).max(0);
                let mut grund = None;
                for zy in s.y0..s.y1 {
                    let r = zy - g.oy - wy;
                    for a in kanten.anteile(r - m.y).into_iter().filter(|&a| a > 0) {
                        let grund = grund.get_or_insert_with(|| ring.grund.leser(m.x + u, b as usize));
                        grund.mischen(g, (s.x0 - g.ox, zy - g.oy), r, 0..b as usize, a);
                    }
                }
            }
        });
        if self.sicht.deckend.is_none() {
            self.leiste_zeichnen(z, (0, 0));
        }
    }

    /// Bildlaufleiste, das Fenster liegt in `z` bei (fx, fy).
    fn leiste_zeichnen(&self, z: &mut Zeichner<'_>, (fx, fy): (i32, i32)) {
        let (ring, m) = (self.ring, self.masse);
        let oben = m.logisch(self.d);
        if self.sicht.deckend.is_some() {
            return crate::aufsatz::griffe_zeichnen(z, self.sicht, (fx + m.ursprung.0, fy + m.ursprung.1), oben);
        }
        z.geraet(|g, l| {
            let (wx, wy) = (l.x(fx), l.y(fy));
            let (x, y, w, h) = self.sicht.leiste;
            if w <= 0 {
                return;
            }
            let (x, y) = (x + m.ursprung.0, y + m.ursprung.1);
            let geraet = |(x, y, w, h): Kasten| (m.m.kante(x), m.m.kante(y), m.m.kante(x + w) - m.m.kante(x), m.m.kante(y + h) - m.m.kante(y));
            // neben der Sicht steht noch der alte Griff
            let (kx, ky, kb, kh) = geraet((x, y, w, h));
            let s = g.sichtbar(wx + kx, wy + ky, kb, kh);
            let mut grund = None;
            for zy in s.y0..s.y1.max(s.y0) {
                let r = zy - g.oy - wy;
                let (sx0, sx1) = if (m.y..m.y + m.h).contains(&r) { (g.ox + wx + m.x, g.ox + wx + m.x + m.b as i32) } else { (s.x1, s.x1) };
                for (a, b) in [(s.x0, s.x1.min(sx0)), (s.x0.max(sx1), s.x1)] {
                    if a < b {
                        let ab = zy as usize * g.p.w;
                        let grund = grund.get_or_insert_with(|| ring.daneben.as_ref().unwrap_or(&ring.grund).leser(s.x0 - g.ox - wx, (s.x1 - s.x0) as usize));
                        grund.legen(r, (a - s.x0) as usize, &mut g.p.px[ab + a as usize..ab + b as usize]);
                    }
                }
            }
            if let Some(k) = self.sicht.griff(oben) {
                let k = (k.0 + m.ursprung.0, k.1 + m.ursprung.1, k.2, k.3);
                let r = if crate::thema::oldschool() { 0 } else { m.m.laenge((w / 2).min(k.3 / 2)) };
                let (c, a) = self.sicht.leiste_alt.map_or((crate::thema::farben().text, GRIFF_DECKUNG), |c| (c, 256));
                let c = zu565(c);
                let (kx, ky, kb, kh) = geraet(k);
                g.rund_mit(wx + kx, wy + ky, kb, kh, Ecken::rund(r), ((a + 4) / 8) as u32, &|_| c);
            }
        });
    }
}

/// Was unter einem Stück der Sicht schon im Ziel steht.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Unten {
    #[default]
    Nichts,
    Grund,
    /// gleich der Inhalt: Er deckt alles
    Inhalt,
    /// der Inhalt, wie er im Ring steht; wo er frei lässt, fehlt der Grund
    /// noch ([`Ring::unterlegen`])
    Roh,
}

/// Fertige Bilder für ein Stück der Sicht ([`Rolle::teil`]).
pub(crate) struct Teil {
    pub unten: Option<(Stueck, Unten)>,
    /// Inhalt, der über den Grund gehört ([`ueberlegen`]); bei [`Unten::Roh`]
    /// umgekehrt der Grund, der unter den Inhalt gehört
    pub oben: Option<Stueck>,
    /// Hier ist nur Grund.
    pub leer: bool,
}

/// Was davon schon da ist ([`Rolle::zeichnen`]).
#[derive(Clone, Copy, Default)]
pub(crate) struct Geholt<'a> {
    pub unten: Unten,
    /// der Inhalt (bei [`Unten::Roh`] der Grund), Zeilen so lang wie die des
    /// Ziels
    pub inhalt: Option<&'a [u16]>,
    pub leer: bool,
    /// Gezeichnet wird ins Fensterbild, nicht auf den Schirm.
    pub ins_fenster: bool,
}

/// Weiche Kanten einer Sicht, in Gerätepunkten ab ihrem oberen Rand.
struct Kanten {
    n: i32,
    /// So viel Inhalt kommt darüber und darunter noch (logisch); 0: keine.
    vor: i32,
    nach: i32,
    /// Hier beginnt die untere,
    ab: i32,
    /// und zwischen diesen Reihen ist nichts weich.
    oben: i32,
    unten: i32,
}

impl Kanten {
    /// Anteile des Grunds in der Reihe `v`, von der oberen und der unteren.
    fn anteile(&self, v: i32) -> [u32; 2] {
        let a = |d: i32, rest: i32| if rest > 0 && (0..self.n).contains(&d) { kante_anteil(d, self.n, rest) } else { 0 };
        [a(v, self.vor), a(self.n - 1 - (v - self.ab), self.nach)]
    }
}

/// [`ueberlegen`] ohne Vektorbefehle, eine Zeile.
#[inline]
fn einzeln_ueberlegen(ziel: &mut [u16], inhalt: &[u16]) {
    for (z, &c) in ziel.iter_mut().zip(inhalt) {
        if c != FREI {
            *z = c;
        }
    }
}

/// Punkte eines Rings über den Grund in `ziel`: [`FREI`] lässt ihn stehen.
/// `zeilen` Zeilen, jede `breit` Punkte nach der vorigen; beide Bilder enden
/// mit der letzten.
fn ueberlegen(ziel: &mut [u16], inhalt: &[u16], breit: usize, zeilen: usize) {
    use crate::glas::Acht;
    let bis = ziel.len().min(inhalt.len());
    if bis == 0 || zeilen == 0 {
        return;
    }
    let b = bis - (zeilen - 1) * breit;
    let breit = if zeilen == 1 { b } else { breit };
    let teilen = crate::grafik::gruppen_teilen_ab(ziel.as_ptr(), inhalt.as_ptr(), b, 1).filter(|_| zeilen == 1 || breit.is_multiple_of(8));
    let (kopf, rest) = teilen.unwrap_or((b, 0));
    if kopf + rest > 0 {
        // (nur die Punkte neben den Gruppen ansehen, nicht jede Zeile ganz:
        // Das kostete beim Rollen mehr als alles andere)
        for (z, i) in ziel.chunks_mut(breit).zip(inhalt.chunks(breit)) {
            einzeln_ueberlegen(&mut z[..kopf], &i[..kopf]);
            einzeln_ueberlegen(&mut z[b - rest..b], &i[b - rest..b]);
        }
    }
    if teilen.is_some() {
        let (r, gruppen) = (kopf..bis - rest, (b - kopf - rest) / 8);
        let breit = if zeilen == 1 { gruppen } else { breit / 8 };
        (crate::glas::vektor().ueberlegen)(Acht::gruppen_mut(&mut ziel[r.clone()]), Acht::gruppen(&inhalt[r]), (breit, gruppen, zeilen), FREI);
    }
}

// ------------------------------------------------------- in der Fensterwelt

/// Was ein aufgesetzter Finger vorfindet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Griff {
    /// Hier rollt nichts.
    Nichts,
    /// Hier lässt sich rollen.
    Da,
    /// Er hält an, was gerade rollt: kein Tippen.
    Angehalten,
}

impl Welt {
    /// Das Programm in Slot `s` hat die Sicht gezeichnet.
    fn rolle_gemeldet(&mut self, s: usize, sicht: Sicht, oben: i32) {
        let Some(fz) = self.slots[s].as_mut() else { return };
        let neu = Gemeldet { sicht, oben, bekannt: oben, frisch: true };
        // (12.3: neu ist nur, was davon gemalt wurde, [`Welt::rolle_beruehrt`])
        let mut teil = false;
        match fz.sichten.iter_mut().find(|g| g.sicht.nr == sicht.nr) {
            Some(g) => teil = core::mem::replace(g, neu).frisch,
            None => fz.sichten.push(neu),
        }
        fz.lage_offen = fz.lage_offen.filter(|l| l.0 != sicht.nr);
        let Some(r) = self.rolle.as_mut().filter(|r| r.slot == s && r.sicht.nr == sicht.nr) else { return };
        if (Sicht { inhalt: 0, ..r.sicht }) != (Sicht { inhalt: 0, ..sicht }) || r.klassisch {
            self.rolle_weg();
            return;
        }
        if !r.bewegt && teil && r.ring.is_some() && r.oben == oben {
            return r.hoehe(sicht.inhalt);
        }
        if r.bereit {
            return self.rolle_weg();
        }
        // Gezeichnet ist nun das Fenster, nicht der Ring: Was darin steht,
        // holt sich der Ring neu, solange er noch rollt
        (r.oben, r.bild_neu) = (oben, true);
        r.hoehe(sicht.inhalt);
        r.frisch.iter_mut().for_each(|f| *f = false);
        r.knoepfe.clear();
        if !r.bewegt {
            // der Finger liegt erst: von vorn, mit dem neuen Bild
            r.a.d = r.masse.m.kante(oben).clamp(0, r.masse.max);
            r.a.ist = r.a.d as f32;
            r.ring = None;
        }
    }

    fn rolle_lage(&mut self, s: usize, nr: u32, seite: u32, oben: i32) -> i32 {
        let Some(fz) = self.slots[s].as_mut() else { return oben };
        let Some(g) = fz.sichten.iter_mut().find(|g| g.sicht.nr == nr) else { return oben };
        let rolle = self.rolle.as_mut().filter(|r| r.slot == s && r.sicht.nr == nr);
        if g.sicht.seite != seite || g.bekannt != oben {
            // selbst versetzt, oder etwas anderes: Damit ist der Lauf zu Ende
            fz.lage_offen = fz.lage_offen.filter(|l| l.0 != nr);
            if rolle.is_some() {
                self.rolle_weg();
            }
            return oben;
        }
        if let Some((_, o)) = fz.lage_offen.take_if(|l| l.0 == nr) {
            g.bekannt = o;
        } else if let Some(r) = rolle.filter(|r| r.bewegt && !r.klassisch) {
            g.bekannt = r.lage();
            r.stand_offen &= !r.ruht();
        }
        g.bekannt
    }

    /// 12.1: Sichten, die bis 12.2 nicht wiederkommen, gibt es nicht mehr.
    pub(crate) fn rolle_zeichnen_beginnt(&mut self, s: usize) {
        self.schau_zeichnen_beginnt(s);
        if let Some(fz) = self.slots[s].as_mut() {
            fz.sichten.iter_mut().for_each(|g| g.frisch = false);
            // (wer immer wieder alles neu zeichnet, braucht nichts Bereites)
            if self.rolle.take_if(|r| r.slot == s && r.bereit).is_some() {
                fz.bereit_umsonst = fz.bereit_umsonst.saturating_add(1);
            }
        }
    }

    /// 12.2: Zeigt das Fensterbild jetzt, was der Ring zeigt, ist er übrig.
    pub(crate) fn rolle_zeichnen_fertig(&mut self, s: usize, ganz: bool) {
        self.schau_zeichnen_fertig(s, ganz);
        let Some(fz) = self.slots[s].as_mut() else { return };
        fz.still_ab = crate::zeit::nanos();
        if ganz && fz.sichten.iter().any(|g| !g.frisch) {
            fz.sichten.retain(|g| g.frisch);
            self.ecken_neu(s);
        }
        let (Some(fz), Some(r)) = (self.slots[s].as_ref(), self.rolle.as_mut().filter(|r| r.slot == s)) else { return };
        let da = fz.sichten.iter().any(|g| g.sicht.nr == r.sicht.nr);
        let fertig = core::mem::take(&mut r.bild_neu) && r.ruht() && !r.stand_offen && r.oben == r.lage();
        if !da || fertig {
            self.rolle_weg();
        } else {
            self.rolle_wecken();
        }
    }

    /// Das Programm in Slot `s` hat selbst in sein Fenster gezeichnet.
    pub(crate) fn rolle_beruehrt(&mut self, s: usize, b: &[Clip]) {
        if let Some(fz) = self.slots[s].as_mut().filter(|_| b.iter().any(|b| !b.leer())) {
            fz.still_ab = crate::zeit::nanos();
        }
        let Some(r) = self.rolle.as_mut().filter(|r| r.slot == s && (r.zeigt() || r.ring.is_some())) else { return };
        let sicht = kasten_clip(r.masse.l);
        let oben = r.oben - sicht.y0;
        for b in b.iter().map(|b| b.schnitt(sicht)).filter(|b| !b.leer()) {
            r.veraltet(b.y0 + oben, b.y1 + oben);
            // (es malte, wo vielleicht schon etwas eingesetzt war)
            r.festsetzen = r.festsetzen.map(|_| 0);
        }
    }

    /// Ring freigeben; zu sehen ist wieder das Fensterbild.
    fn rolle_weg(&mut self) {
        if let Some(r) = self.rolle.take()
            && r.zeigt()
        {
            self.stuecke_weg(r.slot, r.masse.l);
            self.markiere(r.bereich());
        }
    }

    /// Was in `l` gerollt ist, steht nicht mehr da, wo sein Programm es
    /// gezeichnet hat (`sys::wie_vorher`).
    pub(crate) fn stuecke_weg(&mut self, s: usize, l: Kasten) {
        if let Some(fz) = self.slots.get_mut(s).and_then(Option::as_mut) {
            fz.stuecke.beruehrt(kasten_clip(l));
        }
    }

    /// Das Fenster in Slot `s` geht zu, sein Bild wird kopiert oder blendet
    /// über: Der Ring setzt sich hinein, wie er steht. Das Programm erfährt
    /// die Lage und zeichnet neu.
    pub(crate) fn rolle_abbrechen(&mut self, s: usize) {
        self.schau_abbrechen(s);
        if self.rolle.as_ref().is_none_or(|r| r.slot != s) {
            return;
        }
        let Some(mut r) = self.rolle.take() else { return };
        if !r.zeigt() {
            // (ein Finger liegt noch, oder das Programm rollt selbst)
            return;
        }
        self.stuecke_weg(s, r.masse.l);
        let oben = r.lage();
        r.a.d = r.masse.m.kante(oben);
        // (ohne Ring zeichnet es das Programm gleich an der neuen Lage)
        if let Some(ring) = r.ring.as_ref().filter(|_| r.fenster_mit_bild(self).is_some()) {
            ring.vergeben.store(true, Relaxed);
            let mut p = match r.bild.try_lock() {
                Ok(p) => Some(p),
                Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => None,
            };
            if let Some(p) = &mut p {
                let rest = (r.festsetzen.unwrap_or(0), r.masse.l.3);
                #[cfg(not(target_os = "espidf"))]
                AM_STUECK.fetch_max((rest.1 - rest.0) as u32, Relaxed);
                r.ins_fenster(p, rest);
            }
        }
        self.markiere(r.bereich());
        if let Some(fz) = self.slots.get_mut(r.slot).and_then(Option::as_mut).filter(|f| f.tid == r.tid) {
            fz.lage_offen = Some((r.sicht.nr, oben));
            if let Some(g) = fz.sichten.iter_mut().find(|g| g.sicht.nr == r.sicht.nr) {
                g.oben = oben;
            }
            fz.maus_ev = true;
        }
        fenster::wecken();
    }

    fn rolle_ist(&self, id: u32, tid: u32) -> bool {
        self.rolle.as_ref().is_some_and(|r| r.id == id && r.tid == tid && r.ring.is_some())
    }

    /// Programm wecken, wenn es etwas zu zeichnen gibt.
    fn rolle_wecken(&mut self) {
        // (was nur bereitliegt, wartet, bis das Programm nichts zu tun hat)
        let Some(r) = self.rolle.as_ref().filter(|r| !r.bereit) else { return };
        let anlegen = r.ring.is_none() && !r.klassisch;
        let etwas = anlegen || r.stand_offen && r.ruht() || r.ruht() && r.bewegt || r.naechster().is_some();
        if let Some(fz) = self.slots.get_mut(r.slot).and_then(Option::as_mut).filter(|_| etwas) {
            fz.maus_ev = true;
            fenster::wecken();
        }
    }

    /// Wartet das Programm in Slot `s` noch auf die neue Lage seines Inhalts?
    /// (Die kommt vor einem Knopfdruck: Der könnte die Seite wechseln.)
    pub(crate) fn rolle_stand_offen(&self, s: usize) -> bool {
        let rolle = self.rolle.as_ref().is_some_and(|r| r.slot == s && r.stand_offen && r.ruht());
        rolle || self.slots[s].as_ref().is_some_and(|f| f.lage_offen.is_some()) || self.schau_stand_offen(s)
    }

    fn rolle_schritt(&mut self, tid: u32, nr: u32) -> Option<Schritt> {
        let s = self.slot_von(tid)?;
        let fz = self.slots[s].as_mut()?;
        if let Some((_, o)) = fz.lage_offen.take_if(|l| l.0 == nr) {
            if let Some(g) = fz.sichten.iter_mut().find(|g| g.sicht.nr == nr) {
                g.bekannt = o;
            }
            return Some(Schritt::Neu(o));
        }
        let farben = fz.fenster.as_ref().map(|f| (matches!(f.stil, 3 | 4).then_some(f.arbeit & 0xFF_FFFF), fenster::farbwelt(f.ebene, fz.hell)))?;
        let r = self.rolle.as_mut().filter(|r| r.slot == s && r.tid == tid && r.sicht.nr == nr)?;
        if r.stand_offen && r.ruht() {
            r.stand_offen = false;
            let oben = r.lage();
            if let Some(g) = fz.sichten.iter_mut().find(|g| g.sicht.nr == nr) {
                g.bekannt = oben;
            }
            return Some(Schritt::Stand(oben));
        }
        // ein Tipp geht vor
        if !fz.gedrueckte_knoepfe.is_empty() {
            fz.maus_ev = true;
            return None;
        }
        if r.bereit && (finger_liegt() || fz.redraw || !fz.tasten.is_empty() || fz.maus_ev || crate::zeit::nanos().saturating_sub(fz.still_ab) < STILL_NS) {
            return None;
        }
        let (fx, fy) = (r.fenster.0, r.fenster.1);
        let Some(ring) = r.ring.clone() else {
            if r.klassisch {
                return None;
            }
            return Some(Schritt::Anlegen(Plan { id: r.id, masse: r.masse, sicht: r.sicht, bild: r.bild.clone(), fenster: (fx, fy), farben, oben: r.oben, bereit: r.bereit }));
        };
        let puffer = r.puffer.take();
        let (id, masse) = (r.id, r.masse);
        let arbeit = |ziel, oben, von, bis| Box::new(Streifenarbeit { id, masse, ring, ziel, fenster: (fx, fy), farben, oben, von, bis });
        if r.ruht() && !r.bereit {
            if !r.bewegt || r.festsetzen.is_some() {
                r.puffer = puffer;
                return None;
            }
            let (oben, ab) = (r.lage(), r.einsetzen);
            let bis = (ab + 4 * r.masse.streifen).min(r.masse.l.3);
            r.einsetzen = bis;
            let ziel = Ziel::Fenster { bild: r.bild.clone(), letzter: (bis == r.masse.l.3).then_some((r.sicht, r.a.d)) };
            return Some(Schritt::Streifen(arbeit(ziel, oben, oben + ab, oben + bis), puffer));
        }
        let Some((a, b)) = r.naechster() else {
            r.puffer = puffer;
            return None;
        };
        r.platz_fuer(a, b);
        // Dort zeichnen, wo der Streifen ins Bild kommt: Halb Durchsichtiges
        // trifft so das Glas, über dem es gleich liegt. Nur nicht ganz am
        // Rand der Sicht: Dort läuft oft der feine Strich einer Karte, und
        // seine Farbe rollte mit.
        let ra = raster();
        let hier = r.masse.logisch(r.a.d.clamp(0, r.masse.max));
        let (min, max) = ((4 * b - r.masse.l.3).max(0), 4 * a);
        let (min, max) = if min + 4 < max { (if min > 0 { min + 4 } else { 0 }, max - 4) } else { (min, max) };
        let oben = (hier.clamp(aufgerundet(min, ra).min(max), max) / ra) * ra;
        STREIFEN_ZAHL.fetch_add(1, Relaxed);
        let ziel = Ziel::Ring { a, b, gilt: r.gilt };
        Some(Schritt::Streifen(arbeit(ziel, oben, 4 * a, 4 * b), puffer))
    }

    /// Für den nächsten Streifen des Programms `tid` ist kein Platz: Das
    /// Fenster behält, was der Ring schon zeigt, und den Rest zeichnet es
    /// selbst. Bereitlegen will es etwas später wieder.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn rolle_ohne_puffer(&mut self, tid: u32) {
        let Some(s) = self.rolle.as_ref().filter(|r| r.tid == tid).map(|r| r.slot) else { return };
        self.rolle_abbrechen(s);
        if let Some(fz) = self.slots[s].as_mut() {
            fz.bereit_ab = crate::zeit::nanos() + 8 * STILL_NS;
        }
    }

    /// Der Ring nach `p` ist da (oder es gibt keinen), samt dem Puffer für
    /// seine Streifen.
    fn rolle_angelegt(&mut self, p: &Plan, ring: Option<(Ring, Puffer)>) {
        let jetzt = self.rolle.as_ref().is_some_and(|r| r.passt(self));
        let Some(r) = self.rolle.as_mut().filter(|r| r.id == p.id && r.oben == p.oben && r.ring.is_none() && jetzt) else { return };
        let Some((ring, puffer)) = ring else {
            if !p.bereit {
                return self.rolle_klassisch();
            }
            if r.bereit {
                let s = r.slot;
                self.rolle = None;
                if let Some(fz) = self.slots[s].as_mut() {
                    fz.bereit_ab = crate::zeit::nanos() + 8 * STILL_NS;
                }
            }
            // (inzwischen liegt ein Finger auf: noch einmal, mit allen Mitteln)
            return self.rolle_wecken();
        };
        (r.klein, r.puffer) = (!p.bereit, Some(puffer));
        let m = r.masse;
        let k = ring.k / m.e;
        let d = m.m.kante(p.oben);
        r.gilt = (d.max(0), (d + m.h).min(m.n * m.e));
        r.frisch.clear();
        r.frisch.resize(k as usize, false);
        // Alles, was nicht in den weichen Kanten steht, gilt schon (bei
        // krummem Massstab nur, wenn das Bild auf dem Raster lag)
        if m.m.kante(p.oben) % m.raster == 0 {
            let kanten = r.sicht.weich();
            let o = if kanten && p.oben > 0 { KANTE } else { 0 };
            let u = if kanten && r.sicht.inhalt - p.oben > m.l.3 { KANTE } else { 0 };
            let (a, b) = (aufgerundet(p.oben + o, 4) / 4, ((p.oben + m.l.3 - u) / 4).min(m.n));
            let b = if p.oben + m.l.3 - u >= r.sicht.inhalt { m.n } else { b };
            (a..b).for_each(|u| r.frisch[u.rem_euclid(k) as usize] = true);
            // was unter dem Griff der Leiste steht, zeigt das Fenster nicht
            let s = r.sicht;
            if let Some(g) = s.griff_im_bild(p.oben).filter(|g| g.0 < s.l.0 + s.l.2 && g.0 + g.2 > s.l.0) {
                let ab = p.oben + g.1 - s.l.1;
                ((ab.div_euclid(4)).max(a)..((ab + g.3 + 3).div_euclid(4)).min(b)).for_each(|u| r.frisch[u.rem_euclid(k) as usize] = false);
            }
        }
        // Knöpfe der Liste: im Inhalt statt im Fenster
        let oben = p.oben - m.l.1;
        r.knoepfe = self.slots[r.slot].as_ref().and_then(|f| f.fenster.as_ref()).map_or_else(Vec::new, |f| {
            f.knoepfe.iter().filter(|k| in_liste(k, m.l)).map(|k| Knopf { y: k.y + oben, ..k.clone() }).collect()
        });
        r.ring = Some(Arc::new(ring));
        r.nachsicht_vorbei();
        if r.bewegt {
            // Was gewandert ist, lag über dem Grund von anderswo
            r.seit = None;
            let c = r.bereich();
            self.markiere(c);
        }
        self.rolle_weiter(None);
    }

    /// Ohne Ring (kein Platz, oder das Programm will es so) rollt es selbst:
    /// Was der Finger schon gewischt hat, bekommt es am Stück.
    fn rolle_klassisch(&mut self) {
        let Some(r) = self.rolle.as_mut() else { return };
        let (gewandert, c) = (r.wandert(), r.bereich());
        (r.klassisch, r.wandert) = (true, false);
        let (soll, liegt) = (r.a.gezogen().or(gewandert.then_some(r.a.ist)), r.a.liegt());
        let Some(soll) = soll else { return };
        if let Some(fz) = self.slots.get_mut(r.slot).and_then(Option::as_mut) {
            // (hat es die neue Lage schon geholt, rollte es sonst zweimal so
            // weit; dort zeichnen muss es noch)
            let nr = r.sicht.nr;
            let kennt = fz.sichten.iter().find(|g| g.sicht.nr == nr).map_or(r.oben, |g| g.bekannt);
            if kennt != r.oben {
                fz.lage_offen = Some((nr, kennt));
            }
            let weg = r.masse.logisch(soll as i32) - kennt;
            fz.px_rollen = true;
            fz.scroll_px.1 += weg;
            fz.maus_ev = true;
        }
        if gewandert {
            self.markiere(c);
        }
        if !liegt {
            self.rolle = None;
        }
    }

    /// Streifen im Ring: Er gilt ab jetzt. `anders`: Reihen des Inhalts, die
    /// vorher nicht so dastanden; `puffer` ist für den nächsten.
    fn rolle_streifen_da(&mut self, a: &Streifenarbeit, knoepfe: Vec<Knopf>, anders: Option<(i32, i32)>, puffer: Option<Puffer>) {
        let Some(r) = self.rolle.as_mut() else { return };
        r.puffer = puffer;
        let Ziel::Ring { a: von, b: bis, .. } = a.ziel else { return };
        r.gilt_nun(von, bis);
        r.nachsicht_vorbei();
        // Knöpfe dazu; Stücke desselben Knopfs aus zwei Streifen zusammen
        let oben = a.oben - r.masse.l.1;
        for k in knoepfe {
            let (y0, y1) = (k.y + oben, k.y + oben + k.h);
            match r.knoepfe.iter_mut().find(|q| (q.id, q.x, q.w) == (k.id, k.x, k.w) && q.y <= y1 && q.y + q.h >= y0) {
                Some(q) => (q.y, q.h) = (q.y.min(y0), (q.y + q.h).max(y1) - q.y.min(y0)),
                None => r.knoepfe.push(Knopf { y: y0, ..k }),
            }
        }
        if r.knoepfe.len() > 256 {
            let (oben, unten) = (r.masse.logisch(r.gilt.0), r.masse.logisch(r.gilt.1));
            r.knoepfe.retain(|q| q.y < unten && q.y + q.h > oben);
        }
        self.rolle_weiter(None);
        // (die Reserve entsteht ausserhalb der Sicht: Dafür kein neues Bild)
        if let Some(c) = self.rolle.as_ref().filter(|r| r.zeigt()).zip(anders).map(|(r, anders)| r.reihen_auf_schirm(anders)) {
            self.markiere(c);
        }
    }

    /// Ein Streifen steht an seiner endgültigen Stelle im Fensterbild. War es
    /// der letzte, kommt zurück, was nun zu Ende ist.
    fn rolle_eingesetzt(&mut self, a: &Streifenarbeit, knoepfe: Vec<Knopf>, letzter: bool, puffer: Puffer) -> Option<Box<Rolle>> {
        let r = self.rolle.as_mut()?;
        r.puffer = Some(puffer);
        if !r.ruht() || r.lage() != a.oben || r.einsetzen != a.bis - a.oben {
            return None;
        }
        for k in knoepfe {
            let gleich = |q: &Knopf| (q.id, q.x, q.y, q.w, q.h) == (k.id, k.x, k.y, k.w, k.h);
            if !r.neue_knoepfe.iter().any(gleich) {
                r.neue_knoepfe.push(k);
            }
        }
        if !letzter {
            return None;
        }
        let mut r = self.rolle.take()?;
        self.markiere(r.bereich());
        self.stuecke_weg(r.slot, r.masse.l);
        let slot = r.slot;
        let l = kasten_clip(r.masse.l);
        let Some(fz) = self.slots.get_mut(r.slot).and_then(Option::as_mut) else { return Some(r) };
        if let Some(g) = fz.sichten.iter_mut().find(|g| g.sicht.nr == r.sicht.nr) {
            (g.oben, g.bekannt) = (a.oben, a.oben);
        }
        if let Some(f) = &mut fz.fenster {
            f.knoepfe.retain(|k| k.system || !(l.x0..l.x1).contains(&(k.x + k.w / 2)) || !(l.y0..l.y1).contains(&(k.y + k.h / 2)));
            r.neue_knoepfe.drain(..).for_each(|k| f.knopf_eintragen(k));
        }
        // Der Ring bleibt für das nächste Mal liegen
        if bereit_geht(&r.sicht) && r.passt(self) && !r.versetzt() {
            r.bereitlegen(a.oben);
            self.rolle = Some(r);
            if let Some(fz) = self.slots[slot].as_mut() {
                fz.still_ab = crate::zeit::nanos();
            }
            return None;
        }
        Some(r)
    }

    // --------------------------------------------------------- Finger

    /// Sicht im Fenster von Slot `s`, die ein Finger bei (x, y) rollt: die
    /// unter ihm, sonst eine in seiner Spalte, sonst die Hauptsicht.
    fn sicht_bei(&self, s: usize, x: i32, y: i32) -> Option<Gemeldet> {
        let fz = self.slots.get(s)?.as_ref()?;
        let f = fz.fenster.as_ref().filter(|f| !f.minimiert)?;
        let (ox, oy) = f.ursprung(&self.skin);
        let (px, py) = (x - f.x - ox, y - f.y - oy);
        let spalte = |g: &&Gemeldet| (g.sicht.l.0..g.sicht.l.0 + g.sicht.l.2).contains(&px);
        let zeile = |g: &&Gemeldet| (g.sicht.l.1..g.sicht.l.1 + g.sicht.l.3).contains(&py);
        let v = &fz.sichten;
        v.iter().find(|g| spalte(g) && zeile(g)).or_else(|| v.iter().find(|g| spalte(g) && g.sicht.nr != 0)).or_else(|| v.iter().find(|g| g.sicht.nr == 0)).copied()
    }

    /// Das Programm in Slot `s` wartet gerade und hat nichts zu tun: Kann es
    /// schon zeichnen, was ein Finger gleich braucht? true: Ja, es bekommt dafür
    /// ein Ereignis 6.
    pub(crate) fn rolle_vorbereiten(&mut self, s: usize) -> bool {
        let jetzt = crate::zeit::nanos();
        let Some(fz) = self.slots[s].as_ref() else { return false };
        let still = !fz.sichten.is_empty() && fz.maske & 32 != 0 && fz.neuzeichnen_seit.is_none() && jetzt.saturating_sub(fz.still_ab) >= STILL_NS && jetzt >= fz.bereit_ab;
        // (entsteht gerade das Bild des Startmenüs, ist sein Platz gleich frei)
        let menue = self.slots.iter().flatten().any(|f| f.name == "@menubild");
        if !still || finger_liegt() || menue || fz.bereit_umsonst >= BEREIT_UMSONST || self.schau.is_some() || self.aktiv() != Some(s) || AUS.load(Relaxed) || BEREIT_AUS.load(Relaxed) {
            return false;
        }
        let da = match self.rolle.as_ref() {
            Some(r) if !r.bereit => return false,
            Some(r) => (r.slot == s && r.passt(self) && !r.versetzt() && !r.klein).then(|| r.ring.is_none() || r.naechster().is_some()),
            None => None,
        };
        match da {
            Some(false) => return false,
            Some(true) => {}
            None => {
                // die Hauptsicht, sonst die erste, in der es etwas zu rollen gibt
                let rollt = |g: &&Gemeldet| g.sicht.inhalt > g.sicht.l.3 && bereit_geht(&g.sicht);
                let Some(g) = fz.sichten.iter().filter(rollt).min_by_key(|g| g.sicht.nr).copied() else { return false };
                let neu = Rolle::neu(self, s, &g, (0, 0), 0).map(|mut r| {
                    r.bereitlegen(g.oben);
                    Box::new(r)
                });
                if neu.is_none() {
                    return false;
                }
                self.rolle = neu;
            }
        }
        if let Some(fz) = self.slots[s].as_mut() {
            // (holt das Programm den Auftrag nicht, nicht gleich wieder)
            fz.bereit_ab = jetzt + STILL_NS;
            fz.maus_ev = true;
        }
        true
    }

    /// Steht das, was im aktiven Fenster bei (x, y) liegt, auch still, wenn
    /// sein Inhalt rollt? (Waveshare 28.12.: Rollte im Browser die Seite noch
    /// aus, hielt ein Tipp auf das Kreuz sie nur an.)
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub(crate) fn fest_bei(&self, x: i32, y: i32) -> bool {
        self.aktiv().and_then(|s| self.slots[s].as_ref()).is_some_and(|fz| {
            let Some(f) = &fz.fenster else { return false };
            let (px, py) = (x - f.x, y - f.y);
            let (ox, oy) = f.ursprung(&self.skin);
            let drin = |g: &Gemeldet| (0..g.sicht.l.2).contains(&(px - ox - g.sicht.l.0)) && (0..g.sicht.l.3).contains(&(py - oy - g.sicht.l.1));
            f.knoepfe.iter().any(|k| k.system && k.enthaelt(px, py)) || !fz.sichten.is_empty() && !fz.sichten.iter().any(drin)
        })
    }

    /// Rollt der Inhalt des aktiven Fensters bei (x, y) nach einem Wisch aus?
    pub(crate) fn rollt_bei(&self, x: i32, y: i32) -> bool {
        self.aktiv().is_some_and(|s| self.slots[s].as_ref().is_some_and(|f| f.schwung || f.rollt.0 && (f.sichten.is_empty() || self.sicht_bei(s, x, y).is_some_and(|g| g.sicht.inhalt > g.sicht.l.3))))
    }

    /// Rollt das aktive Fenster nur noch der Form nach? So viele Wischschritte
    /// (einer je Bild, zusammen gut 0,2 s) blieben ohne ein neues Bild.
    pub(crate) fn rollt_ins_leere(&self) -> bool {
        const UMSONST: u8 = 16;
        self.aktiv().and_then(|s| self.slots[s].as_ref()).is_some_and(|f| f.rad_umsonst >= UMSONST)
    }

    /// Ein Finger setzt bei (x, y) auf. `vorab`: Er hat noch nicht gewischt;
    /// dann zählt nur das Fenster unter ihm.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub fn rolle_fassen(&mut self, x: i32, y: i32, t: u64, vorab: bool) -> Griff {
        FINGER.fetch_add(vorab.into(), Relaxed);
        let titel = self.titel_bei(x, y);
        let kopf = titel.filter(|t| !t.1).map(|t| t.0);
        if let Some(s) = kopf {
            self.rolle_festsetzen(s);
        }
        if let Some((s, true)) = titel {
            // K362: Auf dem Kreuz (oder „Minimieren“): Gleich ist zu sehen, was
            // dahinter liegt. Liegt es gepackt, fehlte dafür die Zeit (am
            // Waveshare beim Schliessen der Nachrichten 17 statt 9 ms je
            // Bild): Der Vorrat zum Rollen gibt ihm den Platz. Nicht beim
            // Verschieben: Dort nähme das Auspacken jedem Bild 2 bis 4 ms.
            // Gleich nach dem Verschieben liegt noch keiner da, und nach dem
            // Rollen kommt die Liste erst in Stücken ins Fenster: Auch dann
            // soll er auspacken (sonst fehlte in jedem achten Lauf ein Bild).
            if crate::gepackt::gibt_es() {
                if self.rolle.take_if(|r| r.slot == s && r.bereit).is_none() {
                    self.rolle_festsetzen(s);
                }
                crate::ablegen::GLEICH_ZU_SEHEN.store(12, Relaxed);
            }
        }
        let kopf = kopf.is_some();
        if let Some(r) = &self.rolle {
            // (daneben, etwa auf einem Reiter, gilt der Tipp)
            let hier = self.fenster_bei(x, y) == Some(r.slot) && !kopf && r.bereich().hat(x, y);
            let laeuft = r.a.laeuft();
            if laeuft && hier && r.passt(self) && !r.versetzt() {
                if let Some(r) = self.rolle.as_mut() {
                    r.greifen(0.0);
                }
                return Griff::Angehalten;
            }
            if laeuft {
                self.rolle_anhalten();
            }
        }
        if self.schau_anhalten(self.fenster_bei(x, y).filter(|_| !kopf), (x, y), t) {
            return Griff::Angehalten;
        }
        let Some(s) = self.scroll_ziel_bei(x, y).filter(|_| !kopf) else { return Griff::Nichts };
        if vorab && (self.fenster_bei(x, y) != Some(s) || self.zeichenflaeche_bei(x, y)) {
            return Griff::Nichts;
        }
        let Some(g) = self.sicht_bei(s, x, y) else {
            // Neben der Liste, etwa auf einem Reiter: Sie kommt in Stücken ins
            // Fenster, bevor das Programm nach dem Loslassen zeichnet. (Am
            // Stück stand die Anzeige am Waveshare 25 ms, und der Druck war
            // erst nach 3 Bildwechseln zu sehen, K363)
            self.rolle_festsetzen(s);
            if self.rolle.as_ref().is_some_and(|r| r.slot == s && r.festsetzen.is_some()) {
                return Griff::Nichts;
            }
            if let Some(r) = &self.rolle {
                self.rolle_abbrechen(r.slot);
                self.rolle = None;
            }
            return self.schau_fassen(s, t);
        };
        if let Some(r) = &self.schau {
            self.schau_abbrechen(r.slot);
        }
        if let Some(fz) = self.slots[s].as_mut() {
            fz.bereit_umsonst = 0;
        }
        if let Some(r) = self.rolle.as_ref() {
            let gleich = (r.slot, r.sicht) == (s, g.sicht);
            if gleich && !r.klassisch && r.passt(self) && !r.versetzt() {
                if let Some(r) = self.rolle.as_mut().filter(|r| r.bereit) {
                    r.aufnehmen((x, y), t);
                    self.rolle_wecken();
                }
                return Griff::Da;
            }
            // (auch die Reiter der Einstellungen sind eine Liste; bis aus dem
            // Tippen ein Wischen wird, ist das Fenster so weit)
            if vorab && r.slot == s && r.sicht != g.sicht {
                self.rolle_festsetzen(s);
                if self.rolle.as_ref().is_some_and(|r| r.festsetzen.is_some()) {
                    return Griff::Nichts;
                }
            }
            if let Some(r) = &self.rolle {
                self.rolle_abbrechen(r.slot);
            }
        }
        ANGELEGT[0].store(us(), Relaxed);
        self.rolle = Rolle::neu(self, s, &g, (x, y), t).map(Box::new);
        self.rolle_wecken();
        if self.rolle.is_some() { Griff::Da } else { Griff::Nichts }
    }

    /// Der Finger bei (x, y) hat seit dem Aufsetzen `weg` logische Punkte
    /// gewischt (positiv = Inhalt weiter), quer und hoch. `weich`: am Rand
    /// nachgeben. Liefert, was der Kern davon übernimmt.
    pub fn rolle_ziehen(&mut self, (x, y): (i32, i32), weg: (i32, i32), neu: bool, weich: bool, t: u64) -> Zug {
        let gegriffen = self.rolle.as_ref().is_some_and(|r| r.a.gegriffen()) || self.schau.as_ref().is_some_and(|r| r.gegriffen());
        if !gegriffen && self.rolle_fassen(x, y, t, false) == Griff::Nichts {
            return Zug::Nichts;
        }
        if self.schau.is_some() {
            return self.schau_ziehen(weg, neu, weich, t);
        }
        let Some(r) = self.rolle.as_mut().filter(|r| !r.klassisch) else { return Zug::Nichts };
        r.a.weich = weich;
        let weg = weg.1 as f32 * r.masse.m.faktor();
        if !r.a.gegriffen() {
            // mitten im Wischen (die Liste ist eine andere): ab hier
            r.greifen(if neu { 0.0 } else { weg });
        }
        let anders = weg != 0.0;
        r.a.ziehen(weg);
        r.bewegt |= anders;
        self.rolle_weiter(Some(t));
        Zug::Hoch
    }

    /// Losgelassen mit dem Tempo `v` (logische Punkte je ms, quer und hoch).
    pub fn rolle_los(&mut self, v: (f32, f32), t: u64) {
        self.schau_los(v, t);
        let Some(r) = self.rolle.as_mut() else { return };
        if r.klassisch || !r.bewegt {
            // (der Ring steht nun einmal da: Vielleicht wischt er gleich)
            if !r.klassisch && r.ring.is_some() && bereit_geht(&r.sicht) {
                let oben = r.oben;
                r.bereitlegen(oben);
            } else {
                self.rolle = None;
            }
            return;
        }
        r.a.los(v.1 * r.masse.m.faktor());
        r.t = t;
        self.rolle_weiter(Some(t));
    }

    /// Ein Finger liegt auf dem Kopf des Fensters in Slot `s` und zieht es
    /// vielleicht gleich. Liegt der Inhalt noch im Ring, kommt er jetzt ins
    /// Fensterbild, solange sich noch nichts bewegt: Am Finger wartet auch das
    /// Programm, und jedes Bild setzte beides neu zusammen (App Store am
    /// Waveshare: 27 statt 17 ms je Bild, solange gezogen wurde). In Stücken,
    /// eins je Bild: Am Stück stand die Anzeige dort 30 ms.
    fn rolle_festsetzen(&mut self, s: usize) {
        if self.rolle.as_ref().is_none_or(|r| r.slot != s || !r.zeigt() || r.ring.is_none()) {
            return;
        }
        self.rolle_anhalten();
        // (wischt er daneben weiter, geht es weiter, wo es war)
        if let Some(r) = self.rolle.as_mut().filter(|r| r.ruht() && r.festsetzen.is_none()) {
            r.festsetzen = Some(0);
        }
    }

    /// Das nächste Stück davon.
    fn rolle_festsetzen_weiter(&mut self) {
        const REIHEN: i32 = 96;
        let Some(r) = self.rolle.as_ref() else { return };
        let Some(ab) = r.festsetzen else { return };
        let (s, h) = (r.slot, r.masse.l.3);
        if !r.ruht() || !r.zeigt() || r.ring.is_none() || r.a.d != r.masse.m.kante(r.lage()) || r.fenster_mit_bild(self).is_none() {
            // (nun doch wieder das Programm, von vorn)
            if let Some(r) = &mut self.rolle {
                r.ring.iter().for_each(|r| r.vergeben.store(false, Relaxed));
                (r.festsetzen, r.einsetzen) = (None, 0);
                r.neue_knoepfe.clear();
            }
            return self.rolle_wecken();
        }
        // (zeichnet dort gerade jemand, wandert der Ring so lange mit)
        let mut p = match r.bild.try_lock() {
            Ok(p) => p,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return,
        };
        let bis = (ab + REIHEN).min(h);
        r.ring.iter().for_each(|r| r.vergeben.store(true, Relaxed));
        r.ins_fenster(&mut p, (ab, bis));
        drop(p);
        self.rolle.iter_mut().for_each(|r| r.festsetzen = Some(bis));
        if bis == h {
            self.rolle_abbrechen(s);
        }
    }

    /// Das Fenster in Slot `s` hängt am Finger: Was darin noch nicht an seiner
    /// Stelle im Fensterbild steht, wandert mit.
    pub(crate) fn rolle_mitziehen(&mut self, s: usize) {
        let Some(wo) = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).map(|f| (f.x, f.y)) else { return };
        if let Some(r) = self.rolle.as_mut().filter(|r| r.slot == s) {
            r.wo = wo;
        }
    }

    /// Anhalten, wo er ist (der Finger tippt anderswo).
    fn rolle_anhalten(&mut self) {
        if let Some(r) = self.rolle.as_mut().filter(|r| r.a.laeuft()) {
            r.a.anhalten();
            let c = r.bereich();
            self.markiere(c);
            self.rolle_weiter(None);
        }
    }

    /// Vor jedem Bild: die Bewegung weiterführen (`t` in ms). `wischt`: Ein
    /// Finger liegt noch auf und wischt oder kann es noch.
    pub fn rolle_takt(&mut self, t: u64, wischt: bool) {
        self.schau_takt(t, wischt);
        let Some(r) = &self.rolle else { return };
        let s = r.slot;
        if r.bereit {
            if !r.passt(self) || self.aktiv() != Some(s) {
                self.rolle = None;
            }
            return;
        }
        if !wischt && r.a.liegt() {
            // aus dem Finger ist etwas anderes geworden (Tippen, Halten, Zoom)
            return self.rolle_los((0.0, 0.0), t);
        }
        // (ohne Ring spränge sie dabei zurück, und Speicher hält sie keinen)
        let zu_lange = r.bewegt && !r.wandert() && r.ruht() && r.ruht_seit != 0 && crate::zeit::nanos().saturating_sub(r.ruht_seit) > GEDULD_NS;
        // (am Finger wartet auch das Programm)
        if !r.passt(self) || zu_lange && !self.wird_gezogen(s) {
            return self.rolle_abbrechen(s);
        }
        self.rolle_weiter(Some(t));
        self.rolle_festsetzen_weiter();
    }

    fn rolle_weiter(&mut self, t: Option<u64>) {
        let Some(r) = self.rolle.as_mut() else { return };
        let dt = t.map_or(0, |t| t.saturating_sub(core::mem::replace(&mut r.t, t)).min(50));
        let (vorher, ruhte) = (r.a.d, r.ruht());
        let grenzen = r.grenzen();
        if r.a.weiter(dt as f32, grenzen) != 0 && dt > 0 {
            crate::bewegung::GEBREMST.fetch_add(1, Relaxed);
        }
        if r.ruht() && !ruhte || r.ruht() && r.ruht_seit == 0 {
            r.ruht_seit = crate::zeit::nanos();
            r.stand_offen = r.bewegt;
            r.einsetzen = 0;
            r.neue_knoepfe.clear();
        }
        if r.zeigt() && r.a.d != vorher {
            GEROLLT[0].fetch_add(1, Relaxed);
            GEROLLT[1].fetch_add(r.mit_luecke() as u32, Relaxed);
            if let Some((min, max)) = &mut r.seit {
                (*min, *max) = ((*min).min(r.a.d), (*max).max(r.a.d));
                r.gerollt = true;
                self.geaendert();
            } else {
                let c = r.bereich();
                self.markiere(c);
            }
        }
        self.rolle_wecken();
    }

    // -------------------------------------------------------- Ausgabe

    /// Wandert in Slot `s` das Fensterbild mit dem Finger? Dann hängt die
    /// Sicht daran, was das Programm gerade zeichnet.
    pub(crate) fn rolle_wandert(&self, s: usize) -> bool {
        self.rolle.as_deref().is_some_and(|r| r.slot == s && r.wandert())
    }

    /// Die Bilder in [`Welt::fest`] sind jetzt für ein Bild der Anzeige
    /// gesperrt, oder (leer) nicht mehr.
    pub(crate) fn rolle_quelle(&mut self) {
        let Some(r) = self.rolle.as_deref_mut() else { return };
        // SAFETY: Der Halter hat das Bild gesperrt und die Welt mit ihm.
        r.quelle = self.fest.iter().find(|e| e.0 == r.slot).map(|e| unsafe { &*(e.1 as *const Puffer) }).map(|p| (p.px.as_ptr() as usize, p.gw(), p.gh()));
    }

    /// Der Ring, wenn er statt des Fensterbilds auf dem Schirm steht.
    pub(crate) fn rolle_zeigt(&self) -> Option<&Rolle> {
        self.rolle.as_deref().filter(|r| r.zeigt() && r.passt(self))
    }

    /// Für ein neues Bild: Was hat das Rollen seit dem letzten geändert?
    /// Ruft `dazu` mit jedem Rechteck (logisch, höchstens eine Kachel `kw` ×
    /// `kh` und nur so hoch wie nötig), in dem etwas stand oder steht.
    /// Liefert, ob es rollte.
    pub(crate) fn rolle_gerollt(&mut self, (kw, kh): (i32, i32), dazu: &mut dyn FnMut(Clip)) -> bool {
        let da = self.rolle.as_deref().is_some_and(|r| r.zeigt() && r.passt(self));
        let ganz = Clip { x0: 0, y0: 0, x1: self.w, y1: self.h };
        let Some(r) = self.rolle.as_deref_mut() else { return false };
        let lagen = r.seit.replace((r.a.d, r.a.d));
        if !da {
            r.seit = None;
        }
        if !core::mem::take(&mut r.gerollt) {
            return false;
        }
        let Some(lagen) = lagen.filter(|_| da) else {
            dazu(schmutz_rand(r.bereich()));
            return true;
        };
        let (m, s) = (r.masse.m, r.auf_schirm());
        let c = schmutz_rand(m.clip_logisch(s)).schnitt(ganz);
        let reihen = r.belegte_reihen(lagen);
        for ky in c.y0.div_euclid(kh)..=(c.y1 - 1).div_euclid(kh) {
            // Was davon diese Zeile von Kacheln trifft (Gerätepunkte der Sicht)
            let zeile = m.clip(schmutz_rand(Clip { y0: ky * kh, y1: (ky + 1) * kh, ..c }));
            let hier = |(a, b, _): &&(i32, i32, u64)| a + s.y0 < zeile.y1 && b + s.y0 > zeile.y0;
            for kx in c.x0.div_euclid(kw)..=(c.x1 - 1).div_euclid(kw) {
                let k = Clip { x0: kx * kw, y0: ky * kh, x1: (kx + 1) * kw, y1: (ky + 1) * kh }.schnitt(c);
                let v = m.clip(schmutz_rand(k)).schnitt(s);
                let spalten = felder(v.x0 - s.x0, v.x1 - s.x0);
                let mut lauf: Option<(i32, i32)> = None;
                let mut fertig = |l: Option<(i32, i32)>| {
                    if let Some((a, b)) = l {
                        let t = schmutz_rand(m.clip_logisch(Clip { y0: a + s.y0, y1: b + s.y0, ..v })).schnitt(k);
                        dazu(Clip { x0: k.x0, x1: k.x1, ..t });
                    }
                };
                for &(a, b, _) in reihen.iter().skip_while(|r| !hier(r)).take_while(hier).filter(|r| r.2 & spalten != 0) {
                    match &mut lauf {
                        Some(l) if a <= l.1 => l.1 = b.max(l.1),
                        _ => fertig(lauf.replace((a, b))),
                    }
                }
                fertig(lauf);
            }
        }
        if let Some(c) = r.griff_auf_schirm(lagen) {
            dazu(schmutz_rand(c));
        }
        true
    }

    /// Dasselbe für alle, die nicht in Kacheln ausgeben.
    pub(crate) fn rolle_gerollt_ganz(&mut self) -> Option<Clip> {
        let r = self.rolle.as_deref_mut()?;
        r.seit = None;
        core::mem::take(&mut r.gerollt).then(|| schmutz_rand(r.bereich()))
    }

    /// Hat sich durchs Rollen etwas geändert, das noch niemand gezeigt hat?
    pub(crate) fn rolle_offen(&self) -> bool {
        self.rolle.as_deref().is_some_and(|r| r.gerollt)
    }

    /// Was über dem Fenster in Slot `s` rollt, wenn etwas rollt, und ob es
    /// alles bedeckt, was `z` zeichnet.
    pub(crate) fn rolle_auf(&self, s: usize, z: &Zeichner<'_>) -> Option<(Laeufer<'_>, bool)> {
        let r = self.laeufer().filter(|r| r.slot() == s)?;
        let c = z.clip.verschoben(-z.ox, -z.oy);
        Some((r, r.deckt(c)))
    }

    /// Slot, über dem gerade etwas rollt.
    pub(crate) fn rolle_slot(&self) -> Option<usize> {
        self.rolle.as_deref().filter(|r| r.zeigt()).map(|r| r.slot).or_else(|| self.schau_slot())
    }

    /// Der Inhalt, der gerade rollt, wenn nichts darüber liegt: kein Fenster
    /// samt Schatten, kein Übergang, kein Zeiger. Ein Stück mitten darin
    /// braucht dann nur ihn; an die 100 Stücke je Bild müssen nicht erst die
    /// anderen Fenster durchgehen.
    pub(crate) fn rollt_allein(&self) -> Option<Laeufer<'_>> {
        let r = self.laeufer()?;
        let k = self.stapel.iter().position(|&s| s == r.slot())?;
        let sicht = r.sicht_logisch();
        (self.nur_fenster() && self.stapel[k + 1..].iter().all(|&s| self.fenster_huelle(s).schnitt(sicht).leer())).then_some(r)
    }

    /// Fertige Bilder dessen, was über dem Fenster in Slot `s` rollt, für das
    /// Rechteck `r` (siehe [`Rolle::teil`]).
    pub(crate) fn rolle_teil(&self, s: usize, r: Clip) -> Option<Teil> {
        self.laeufer().filter(|q| q.slot() == s)?.teil(r)
    }

    /// Bedeckt es das Rechteck `r` ganz? Dann hängt es nicht davon ab, was das
    /// Programm gerade zeichnet.
    pub(crate) fn rolle_deckt(&self, s: usize, r: Clip) -> bool {
        self.laeufer().is_some_and(|q| q.slot() == s && q.deckt(r))
    }

    /// Liegt (x, y) in einer Liste, von der nur das Fensterbild gewandert ist?
    /// Dann ihre Lage und um so viel (die Knöpfe sind mitgewandert).
    pub(crate) fn rolle_wandert_bei(&self, s: usize, x: i32, y: i32) -> Option<(Kasten, i32)> {
        let r = self.rolle.as_deref().filter(|r| r.slot == s && r.wandert())?;
        let l = r.masse.l;
        ((l.0..l.0 + l.2).contains(&x) && (l.1..l.1 + l.3).contains(&y)).then(|| (l, r.masse.logisch(r.a.d) - r.oben))
    }

    /// Knopf bei (x, y) im Fenster `s`, wenn dort der Ring liegt.
    pub(crate) fn rolle_knopf(&self, s: usize, x: i32, y: i32) -> Option<Option<Knopf>> {
        if let Some((l, weg)) = self.rolle_wandert_bei(s, x, y) {
            let f = self.slots[s].as_ref()?.fenster.as_ref()?;
            return Some(knopf_gewandert(&f.knoepfe, l, weg, x, y));
        }
        let r = self.rolle.as_deref().filter(|r| r.slot == s && r.zeigt())?;
        let l = r.masse.l;
        if !(l.0..l.0 + l.2).contains(&x) || !(l.1..l.1 + l.3).contains(&y) {
            return None;
        }
        let oben = r.masse.logisch(r.a.d) - l.1;
        let k = r.knoepfe.iter().rev().find(|k| (k.x..k.x + k.w).contains(&x) && (k.y..k.y + k.h).contains(&(y + oben)));
        Some(k.map(|k| Knopf { y: k.y - oben, ..k.clone() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Eine Webseite reicht bis an den Rahmen: Auch die letzten Reihen liegen
    /// zwischen den Ecken frei, sonst bekäme sie keinen Ring.
    #[test]
    fn grund_liegt_an_den_spalten_des_fensters() {
        let mut p = Puffer::neu(200, 6, 0);
        for (i, v) in p.px.iter_mut().enumerate() {
            *v = i as u16;
        }
        let bild = Grund::Bild { p, x: 0, y: 0 };
        let schirm = bild.ausrechnen((0, 0, 200, 6), 0, false);
        // Spalte 37 des Fensters: abschreiben, Spalte 64: er bleibt, wo er ist
        for (gerade, bleibt) in [(64, true), (37, false)] {
            let Grund::Feld { f, .. } = &schirm else { panic!("kein Feld") };
            let g = Grund::Feld { f: f.clone(), x: 0, y: 0 }.ausrechnen((20, 1, 150, 4), gerade, false);
            let Grund::Feld { f: n, x, y } = &g else { panic!("kein Feld") };
            assert_eq!(Arc::ptr_eq(f, n), bleibt, "Spalte {gerade}");
            assert!(n.gerade(gerade - x), "Spalte {gerade} liegt schief");
            // SAFETY: `ausrechnen` hat alles geschrieben.
            let reihe = |f: &Feld, x: i32, y: i32| unsafe { f.punkte(x, y, 150) }.unwrap().to_vec();
            for v in 1..5 {
                assert_eq!(reihe(n, 20 - x, v - y), reihe(f, 20, v), "Reihe {v}");
            }
        }
    }

    #[test]
    fn seite_bis_an_den_rahmen_hat_eine_rundung() {
        let u = Umriss { luft: 3, ecken: Ecken::rund(20) };
        for m in [4, 5, 8].map(Mass::aus_vierteln) {
            let (w, h) = (640, 312);
            let ort = (m.kante(RAHMEN), m.kante(88), m.kante(w - RAHMEN) - m.kante(RAHMEN), m.kante(h - RAHMEN) - m.kante(88));
            let r = Rundung::neu(m, ort, (w, h), u, 1 + RAHMEN - u.luft).expect("Rundung");
            let (l, rechts) = r.reihe(ort.3 - 1);
            assert!(l > m.kante(10) && l <= m.kante(19) && rechts > m.kante(10), "letzte Reihe: {l} {rechts}");
            assert_eq!(r.reihe(ort.3 - m.kante(30)), (0, 0), "darüber fehlt nichts");
        }
    }

    /// Eine Liste aus 40 Zeilen zu 56 Punkten, in der Mitte aufgeschlagen,
    /// mit leerem Ring.
    fn liste(zeilen: (i32, i32)) -> Rolle {
        let l = (0, 0, 300, 250);
        let sicht = Sicht { nr: 0, seite: 0, l, inhalt: 40 * 56, zeilen, grenzen: Grenzen::KEINE, leiste: (0, 0, 0, 0), leiste_rand: 0, leiste_alt: None, eigener_grund: false, kanten: true, deckend: None };
        let masse = Masse::neu((0, 0), &sicht);
        let k = masse.ringhoehe().unwrap();
        let d = masse.max / 2 / masse.raster * masse.raster;
        Rolle {
            id: 1,
            slot: 0,
            tid: 1,
            sicht,
            masse,
            fenster: (0, 0, 300, 250),
            wo: (0, 0),
            rund: Rundung::default(),
            rund_frei: Rundung::default(),
            bild: Arc::new(Mutex::new(Puffer::neu(4, 4, 0))),
            stand: (0, 0, false),
            ring: None,
            bereit: false,
            klein: false,
            wandert: false,
            quelle: None,
            luecke: Grund::Farbe(0),
            nachsicht: 0,
            klassisch: false,
            gilt: (d, d + masse.h),
            frisch: vec![false; k as usize],
            oben: masse.logisch(d),
            a: masse.achse(d),
            bewegt: true,
            bild_neu: false,
            seit: None,
            gerollt: false,
            t: 0,
            ruht_seit: 0,
            stand_offen: false,
            einsetzen: 0,
            neue_knoepfe: Vec::new(),
            knoepfe: Vec::new(),
            puffer: None,
            festsetzen: None,
            bei: (0, 0),
        }
    }

    /// Zeichnen, bis nichts mehr ansteht; so viele Streifen waren es.
    fn fuellen(r: &mut Rolle) -> usize {
        for i in 0..200 {
            let Some((a, b)) = r.naechster() else { return i };
            let (lo, hi) = r.masse.sichtbar(r.a.d);
            let vorher = r.ganze();
            r.platz_fuer(a, b);
            let da = r.ganze();
            assert!(da.0 <= lo.max(vorher.0) && da.1 >= hi.min(vorher.1), "{a}..{b} verdrängt Sichtbares {lo}..{hi}: {vorher:?} → {da:?}");
            r.gilt_nun(a, b);
        }
        panic!("hört nicht auf: gilt {:?}, Richtung {}", r.ganze(), r.a.richtung);
    }

    #[test]
    fn ein_ruhender_finger_laesst_den_ring_in_ruhe() {
        for zeilen in [(0, 56), (0, 0), (10, 34)] {
            for richtung in [0, 1, -1] {
                let mut r = liste(zeilen);
                r.a.richtung = richtung;
                let n = fuellen(&mut r);
                assert!((1..=14).contains(&n), "{zeilen:?} {richtung}: {n} Streifen");
                assert_eq!(fuellen(&mut r), 0);
            }
        }
    }

    #[test]
    fn beim_rollen_kommt_jede_zeile_etwa_einmal() {
        let mut r = liste((0, 56));
        fuellen(&mut r);
        let mut n = 0;
        // 200 Bilder hinunter, dann 200 hinauf, je 5 Punkte
        for (weg, richtung) in [(5, 1), (-5, -1)] {
            for _ in 0..200 {
                r.a.d = (r.a.d + weg).clamp(0, r.masse.max);
                r.a.richtung = richtung;
                n += fuellen(&mut r);
                let ((lo, hi), da) = (r.masse.sichtbar(r.a.d), r.ganze());
                assert!(da.0 <= lo && da.1 >= hi, "Lücke bei {}", r.a.d);
            }
        }
        // je Weg höchstens 1000 Punkte: 18 Zeilen, dazu der Wechsel der Reserve
        assert!(n <= 60, "{n} Streifen");
    }
}
