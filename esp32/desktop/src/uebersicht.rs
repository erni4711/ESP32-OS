//! App-Übersicht (`@uebersicht`, Z86): Von der Taskleiste nach oben wischen
//! (oder „+N“) zeigt alle offenen Fenster als Karten nebeneinander. Antippen
//! holt ein Fenster nach vorn, nach oben wegwischen oder das Kreuz schliesst
//! es. Die Fenster fahren aus ihrer Lage auf dem Bildschirm in die Karten und
//! zurück. Nicht im Stil „KolibriOS“.

use crate::shell::{LEISTE_H, bildschirm};
use crate::ui::{self, Lage, Schrift, Zeichen, Zug, Zugbild};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use kern::grafik::{Puffer, Zeichner};
use kern::sprache::t;
use kern::sys;
use kern::vorschau::{self, Bild};
use kolibri::dekoder::Rgba;

/// So viele Fenster zeigt die Übersicht (mehr offene: die ersten).
pub const HOECHSTENS: usize = 15;
/// Streifen für den Titel unter jeder Karte.
const TITEL_H: i32 = 26;
/// Karten von … bis (y), darunter die Taste „Alle schliessen“.
const OBEN: i32 = 12;
const UNTEN: i32 = 262;
const ALLE: Lage = (320 - 92, 269, 184, 36);
/// Trefferfläche des Kreuzes an der Ecke rechts oben.
const KREUZ: i32 = 40;
const RUND: i32 = 12;
/// Ab diesem Weg nach oben schliesst das Loslassen.
const WEG: i32 = 48;

/// Karten zuletzt (für Tests und den Autopiloten): x << 16 | y der Mitte.
static MITTEN: [AtomicU32; HOECHSTENS] = [const { AtomicU32::new(0) }; HOECHSTENS];

/// Mitte der Karte `i` auf dem Bildschirm; None, wenn es sie nicht gibt.
pub fn karte_mitte(i: usize) -> Option<(i32, i32)> {
    let v = MITTEN.get(i)?.load(Relaxed);
    (v != 0).then_some(((v >> 16) as i32, (v & 0xFFFF) as i32))
}

struct Karte {
    slot: usize,
    titel: String,
    symbol: Rgba,
    aktiv: bool,
    /// Lage auf dem Bildschirm; minimiert: am Eintrag der Taskleiste
    fenster: Lage,
    minimiert: bool,
    /// Lage in der Übersicht, dorthin unterwegs
    ziel: Lage,
    /// gerade gezeichnet
    jetzt: Lage,
}

/// Verteilt `n` Fenster (Breite, Höhe) auf Reihen: Lage der Karten ohne
/// Titel, jede im Seitenverhältnis ihres Fensters.
fn verteilen(gross: &[(i32, i32)]) -> Vec<Lage> {
    let n = gross.len() as i32;
    let spalten = match n {
        0..=3 => n.max(1),
        4 => 2,
        5 | 6 => 3,
        7..=12 => 4,
        _ => 5,
    };
    let reihen = (n + spalten - 1) / spalten;
    // in zwei Reihen sind die Karten niedrig: Spalten näher zusammen
    let zb = if reihen > 1 { (624 / spalten).min(236) } else { 624 / spalten };
    let zh = (UNTEN - OBEN) / reihen.max(1);
    gross
        .iter()
        .enumerate()
        .map(|(i, &(w, h))| {
            let (s, r) = (i as i32 % spalten, i as i32 / spalten);
            // letzte Reihe mittig
            let in_reihe = if r == reihen - 1 { n - r * spalten } else { spalten };
            let x0 = 320 - in_reihe * zb / 2 + s * zb;
            let (pb, ph) = (zb - 20, zh - TITEL_H - 8);
            // höchstens 60 % der wahren Grösse
            let (w, h) = (w.max(1), h.max(1));
            let f = (pb * 1000 / w).min(ph * 1000 / h).min(600);
            let (kw, kh) = ((w * f / 1000).max(24), (h * f / 1000).max(16));
            (x0 + (zb - kw) / 2, OBEN + r * zh + (ph - kh) / 2 + 4, kw, kh)
        })
        .collect()
}

fn zwischen(a: Lage, b: Lage, s: i32) -> Lage {
    let m = |a: i32, b: i32| a + (b - a) * s / 256;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2).max(1), m(a.3, b.3).max(1))
}

struct Uebersicht {
    b: i32,
    h: i32,
    /// fertiger Hintergrund (Glas über dem Bild)
    grund: Option<Puffer>,
    /// Farben dazu: über einem dunklen Bild auch im hellen Design die dunklen
    farben: &'static kern::thema::Farben,
    karten: Vec<Karte>,
}

impl Uebersicht {
    fn fenster(&self) {
        sys::fenster((self.b - 1) as u32, (self.h - 1) as u32, 0x01_000000, 0, Some("@uebersicht"));
    }

    /// Fensterliste neu lesen; Karten, die es schon gab, behalten ihre Lage.
    fn lesen(&mut self, eigen: u32) {
        let liste = crate::leiste::programmfenster(eigen);
        let mut neu: Vec<Karte> = liste
            .iter()
            .take(HOECHSTENS)
            .enumerate()
            .filter_map(|(i, f)| {
                let l = vorschau::lage(f.slot)?;
                let (cx, cy) = crate::leiste::fenster_eintrag_mitte(i);
                let alt = self.karten.iter_mut().find(|k| k.slot == f.slot && k.titel == f.titel);
                let klein = (cx - 16, cy - 9, 32, 18);
                let jetzt = alt.as_ref().map_or(if f.minimiert { klein } else { l }, |k| k.jetzt);
                let symbol = match alt {
                    Some(k) => core::mem::replace(&mut k.symbol, Rgba { w: 0, h: 0, px: Vec::new(), delay: 0 }),
                    None => crate::symbole::ohne_platte(self.farben, crate::leiste::symbol_von(f.pid), 20),
                };
                Some(Karte { slot: f.slot, titel: f.titel.clone(), symbol, aktiv: f.aktiv, fenster: if f.minimiert { klein } else { l }, minimiert: f.minimiert, ziel: l, jetzt })
            })
            .collect();
        // Seitenverhältnis des Fensters, auch wenn es minimiert ist
        let gross: Vec<(i32, i32)> = neu.iter().map(|k| (k.ziel.2, k.ziel.3)).collect();
        for (k, l) in neu.iter_mut().zip(verteilen(&gross)) {
            k.ziel = l;
        }
        self.karten = neu;
        for (i, m) in MITTEN.iter().enumerate() {
            m.store(self.karten.get(i).map_or(0, |k| ((k.ziel.0 + k.ziel.2 / 2) as u32) << 16 | (k.ziel.1 + k.ziel.3 / 2) as u32), Relaxed);
        }
    }

    fn grund_malen(&self, z: &mut Zeichner<'_>) {
        match &self.grund {
            Some(g) => {
                z.p.px.copy_from_slice(&g.px);
                z.alles_beruehrt();
            }
            None => z.fuellen565(0, 0, self.b, self.h, kern::grafik::zu565(self.farben.grund)),
        }
    }

    /// Ein Bild unterwegs: nur die Fenster. `oben` liegt zuletzt darauf.
    fn bild_schnell(&self, lagen: &[(Lage, u32)], oben: usize) {
        sys::neuzeichnen(3);
        vorschau::malen(|z, fm| {
            self.grund_malen(z);
            let mut eins = |i: usize| {
                let (k, (ziel, deckung)) = (&self.karten[i], lagen[i]);
                fm.bild(z, Bild { slot: k.slot, ziel, r: RUND, deckung, glatt: false });
            };
            (0..lagen.len()).filter(|&i| i != oben).for_each(&mut eins);
            if oben < lagen.len() {
                eins(oben);
            }
        });
        sys::neuzeichnen(2);
    }

    /// Alle Karten von `jetzt` nach `nach` bewegen.
    fn bewegen(&mut self, nach: &[Lage], ms: u64, oben: usize, ausgang: bool) {
        if kern::fenster::BEWEGUNG.load(Relaxed) && self.karten.iter().zip(nach).any(|(k, n)| k.jetzt != *n) {
            let von: Vec<Lage> = self.karten.iter().map(|k| k.jetzt).collect();
            let t0 = sys::zeit_ns();
            loop {
                let t = (sys::zeit_ns() - t0) / 1_000_000;
                if t >= ms {
                    break;
                }
                let rest = 256 - (t * 256 / ms) as i32;
                let s = 256 - rest * rest / 256;
                let lagen: Vec<(Lage, u32)> = von
                    .iter()
                    .zip(nach)
                    .zip(&self.karten)
                    .map(|((a, b), k)| {
                        // Minimierte erscheinen erst und verschwinden wieder
                        let d = if !k.minimiert { 32 } else if ausgang { (32 - s / 8).max(0) } else { (s / 6).min(32) };
                        (zwischen(*a, *b, s), d as u32)
                    })
                    .collect();
                self.bild_schnell(&lagen, oben);
                sys::warte_ereignis_max(1);
            }
        }
        for (k, n) in self.karten.iter_mut().zip(nach) {
            k.jetzt = *n;
        }
    }

    /// Das ruhende Bild; `zug` = Karte, die der Finger hält, und ihr Weg nach
    /// oben; `druck` = Karte oder Taste unter dem Finger.
    fn zeichnen(&self, zug: Option<(usize, i32)>) {
        let k = kern::glas::desktop();
        let f = self.farben;
        sys::neuzeichnen(1);
        self.fenster();
        vorschau::malen(|z, fm| {
            self.grund_malen(z);
            for (i, k) in self.karten.iter().enumerate() {
                let weg = zug.filter(|z| z.0 == i).map_or(0, |z| z.1);
                let (x, y, w, h) = k.ziel;
                let y = y - weg;
                let deckung = (32 - weg / 5).clamp(6, 32) as u32;
                if weg == 0 {
                    if k.aktiv {
                        ui::z_schleier(z, (x - 3, y - 3, w + 6, h + 6), RUND + 3, (kern::thema::akzent(), 256));
                    }
                    z.schatten(x, y, w, h, RUND, 9, 3, f.schatten);
                }
                fm.bild(z, Bild { slot: k.slot, ziel: (x, y, w, h), r: RUND, deckung, glatt: weg == 0 });
            }
        });
        for (i, k) in self.karten.iter().enumerate() {
            let weg = zug.is_some_and(|z| z.0 == i && z.1 > 0);
            let (x, y, w, h) = k.ziel;
            sys::malen(|z| {
                // Titel mit Symbol, zusammen mittig unter der Karte
                let platz = (w + 16).max(90) - 26;
                let b = kern::glatt::breite(Schrift::KleinFett, &k.titel).min(platz);
                let (tx, ty) = (x + w / 2 - (b + 26) / 2, y + h + 5 + TITEL_H / 2);
                ui::z_symbol(z, &k.symbol, tx, ty - k.symbol.h as i32 / 2);
                ui::z_text(z, tx + 26, ty, platz, Schrift::KleinFett, &k.titel, f.text);
                if !weg {
                    let (cx, cy) = (x + w - 6, y + 6);
                    z.scheibe(cx, cy, 26, 0x30343C);
                    ui::z_zeichen(z, cx, cy, 14, Zeichen::Zu, 0xFFFFFF);
                }
            });
        }
        sys::malen(|z| {
            let (x, y, w, h) = ALLE;
            ui::z_glas(z, ALLE, h / 2, &f.leiste, k.as_deref(), (0, 0), true);
            ui::z_mitte(z, x, y + h / 2, w, Schrift::KleinFett, t("Close all", "Alle schliessen"), f.text);
        });
        sys::neuzeichnen(2);
    }

    /// Karte und ob es das Kreuz ist, für den Finger bei (x, y).
    fn treffer(&self, x: i32, y: i32) -> Option<(usize, bool)> {
        self.karten.iter().enumerate().find_map(|(i, k)| {
            let (kx, ky, w, h) = k.ziel;
            let kreuz = (x - (kx + w - 6)).abs() <= KREUZ / 2 && (y - (ky + 6)).abs() <= KREUZ / 2;
            let karte = (kx - 6..kx + w + 6).contains(&x) && (ky - 6..ky + h + TITEL_H).contains(&y);
            (kreuz || karte).then_some((i, kreuz))
        })
    }
}

/// Programm `@uebersicht`.
pub fn programm() {
    let eigen = kern::eigene_pid().unwrap_or(0);
    if kern::thema::oldschool() || kern::liste().iter().any(|p| p.name == "@uebersicht" && p.pid != eigen && !p.endet) {
        return;
    }
    let (b, sh) = bildschirm();
    let h = sh - LEISTE_H;
    let farben = kern::thema::farben_ueber(kern::glas::desktop().as_deref(), (0, 0, b, h));
    let mut u = Uebersicht { b, h, grund: None, farben, karten: Vec::new() };
    u.lesen(eigen);
    if u.karten.is_empty() {
        return;
    }
    sys::maske(0x25);
    // Hintergrund einmal rechnen, dann nur noch kopieren
    let mut g = Puffer { w: b as usize, h: h as usize, px: Vec::new() };
    if g.px.try_reserve_exact(g.w * g.h).is_ok() {
        g.px.resize(g.w * g.h, kern::grafik::zu565(u.farben.grund));
        let k = kern::glas::desktop();
        let f = u.farben;
        // etwas grösser als der Bildschirm: ohne Kanten
        let mut z = Zeichner::neu(&mut g);
        ui::z_glas(&mut z, (-24, -24, b + 48, h + 48), 0, &f.leiste, k.as_deref(), (0, 0), false);
        if kern::thema::STIL.load(Relaxed) != kern::thema::GLAS {
            // „Schlicht“: deckend – etwas dunkler, damit sich die Fenster abheben
            ui::z_schleier(&mut z, (0, 0, b, h), 0, (ui::farben().text, 30));
        }
        u.grund = Some(g);
    }
    sys::neuzeichnen(1);
    u.fenster();
    sys::fensterebene(2, u32::MAX, 1);
    sys::zeichenflaeche_setzen(Some((0, 0, b, h)));
    // das aktive Fenster liegt beim Auseinanderfahren oben
    let oben = u.karten.iter().position(|k| k.aktiv).unwrap_or(0);
    let start: Vec<(Lage, u32)> = u.karten.iter().map(|k| (k.jetzt, if k.minimiert { 0 } else { 32 })).collect();
    u.bild_schnell(&start, oben);
    let ziele: Vec<Lage> = u.karten.iter().map(|k| k.ziel).collect();
    u.bewegen(&ziele, 240, oben, false);
    u.zeichnen(None);

    let mut zug = Zug::neu((0, 0, b, h));
    // Finger: Beginn, Karte darunter, Weg nach oben; `weit` = grösster Abstand
    // vom Beginn (ein Tipp bleibt darunter)
    let mut griff: Option<((i32, i32), Option<(usize, bool)>, i32)> = None;
    let mut weit = 0;
    // geschlossen, aber noch in der Liste: (Slot, seit)
    let mut geht: Vec<(usize, u32)> = Vec::new();
    loop {
        match sys::warte_ereignis_max(if griff.is_some() { 1 } else { 5 }) {
            1 => u.zeichnen(griff.and_then(|g| g.1.map(|k| (k.0, g.2)))),
            _ => {}
        }
        // gesperrt (Leerlauf): nach dem Entsperren soll der Desktop da sein
        if crate::sperre::GESPERRT.load(Relaxed) {
            return;
        }
        let tasten = sys::maus(3);
        // Druck auf die Taskleiste: Platz machen
        if tasten & 1 << 8 != 0 && (sys::maus(0) & 0xFFFF) as i32 >= h {
            return;
        }
        let mut schliessen: Vec<usize> = Vec::new();
        match zug.schritt(tasten) {
            Zugbild::Zieht(x, y) => match &mut griff {
                None => {
                    griff = Some(((x, y), u.treffer(x, y), 0));
                    weit = 0;
                }
                Some((von, Some((i, _)), weg)) => {
                    weit = weit.max((von.0 - x).abs()).max((von.1 - y).abs());
                    let neu = (von.1 - y).max(0);
                    if neu != *weg && (neu > 8 || *weg > 0) {
                        *weg = neu;
                        u.zeichnen(Some((*i, neu)));
                    }
                }
                Some((von, None, _)) => weit = weit.max((von.0 - x).abs()).max((von.1 - y).abs()),
            },
            Zugbild::Los => {
                let Some((von, karte, weg)) = griff.take() else { continue };
                match karte {
                    Some((i, _)) if weg >= WEG => schliessen.push(i),
                    // nicht weit genug: zurück
                    Some(_) if weit > 8 => u.zeichnen(None),
                    Some((i, true)) => schliessen.push(i),
                    Some((i, false)) => {
                        // nach vorn holen: unter der Übersicht, dann fahren
                        // alle an ihren Platz
                        crate::leiste::fenster_nach_vorn(u.karten[i].slot);
                        if u.karten[i].minimiert
                            && let Some(l) = vorschau::lage(u.karten[i].slot)
                        {
                            (u.karten[i].minimiert, u.karten[i].fenster) = (false, l);
                        }
                        return zurueck(&mut u, i);
                    }
                    None if weit <= 8 && von.0 >= ALLE.0 && von.0 < ALLE.0 + ALLE.2 && von.1 >= ALLE.1 - 4 && von.1 < ALLE.1 + ALLE.3 + 4 => schliessen.extend(0..u.karten.len()),
                    None if weit <= 8 => return zurueck(&mut u, oben),
                    None => {}
                }
            }
            Zugbild::Nichts => {}
        }
        for i in schliessen {
            // wie der Tipp auf das Kreuz: das Programm schliesst selbst
            let slot = u.karten[i].slot;
            crate::leiste::schliessen(slot);
            geht.push((slot, sys::zeitzaehler()));
        }
        // Fenster dazu oder weg?
        let slots: Vec<usize> = crate::leiste::programmfenster(eigen).iter().take(HOECHSTENS).map(|f| f.slot).collect();
        if slots != u.karten.iter().map(|k| k.slot).collect::<Vec<_>>() {
            geht.retain(|g| slots.contains(&g.0));
            griff = None;
            u.lesen(eigen);
            if u.karten.is_empty() {
                return;
            }
            let ziele: Vec<Lage> = u.karten.iter().map(|k| k.ziel).collect();
            u.bewegen(&ziele, 180, usize::MAX, false);
            u.zeichnen(None);
        } else if geht.iter().any(|g| sys::zeitzaehler().wrapping_sub(g.1) > 80) {
            // schliesst nicht (fragt vielleicht nach): Karte wieder zeigen
            geht.clear();
            u.zeichnen(None);
        }
        if kern::thema::oldschool() {
            return;
        }
    }
}

/// Alle Fenster an ihren Platz, `oben` zuvorderst.
fn zurueck(u: &mut Uebersicht, oben: usize) {
    let ziele: Vec<Lage> = u.karten.iter().map(|k| k.fenster).collect();
    u.bewegen(&ziele, 200, oben, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn karten_passen_und_ueberlappen_nicht() {
        for n in 1..=HOECHSTENS {
            let gross: Vec<(i32, i32)> = (0..n).map(|i| [(636, 304), (300, 200), (400, 306)][i % 3]).collect();
            let l = verteilen(&gross);
            assert_eq!(l.len(), n);
            for (i, a) in l.iter().enumerate() {
                assert!(a.0 >= 8 && a.0 + a.2 <= 632 && a.1 >= OBEN && a.1 + a.3 + TITEL_H <= UNTEN + 6, "{n}/{i}: {a:?}");
                // Seitenverhältnis bleibt (auf einen Punkt)
                let (w, h) = gross[i];
                assert!((a.2 * h - a.3 * w).abs() <= w.max(h) * 2, "{a:?} {w}x{h}");
                for b in &l[i + 1..] {
                    assert!(a.0 + a.2 <= b.0 || b.0 + b.2 <= a.0 || a.1 + a.3 + TITEL_H <= b.1 || b.1 + b.3 + TITEL_H <= a.1, "{n}: {a:?} {b:?}");
                }
            }
        }
    }
}
