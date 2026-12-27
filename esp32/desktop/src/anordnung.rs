//! Z55: Desktop frei anordnen (wie bei Android).
//!
//! Der Desktop ist ein Raster aus [`SPALTEN`] × [`ZEILEN`] Zellen. Ein
//! Programm-Symbol belegt eine Zelle, ein Widget zwei nebeneinander (das Monatsblatt
//! vier). Im
//! Modus „Anordnen“ zieht man Symbole und Widgets mit dem Finger in eine
//! andere Zelle; Symbole, die dort lagen, rücken in die nächsten freien
//! Zellen nach. Die Lage wird in der Konfiguration gespeichert
//! (Schlüssel `layout`, z. B. `info@0,0;w:clock@4,0;o:1@2,3` – Programm,
//! Widget, Ordner).
//!
//! Ohne gespeicherte Anordnung und ohne Widgets bleibt der Desktop wie
//! früher (5 × 3 Zellen à 108 × 84, siehe `shell::raster`).

use crate::widgets::Kachel;
use kern::ordnen::Ordnen;

pub const SPALTEN: i32 = 6;
pub const ZEILEN: i32 = 4;
/// Zellgrösse und Rand (640 × 360 logisch, Taskleiste ab 312: 4 + 4 · 76 = 308).
pub const ZW: i32 = 104;
pub const ZH: i32 = 76;
pub const X0: i32 = 8;
pub const Y0: i32 = 4;

/// Oberkante des Rasters im jetzigen Stil (KolibriOS: 8, wie früher).
fn oben() -> i32 {
    if kern::thema::oldschool() { 8 } else { Y0 }
}

/// Ein Teil des Desktops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Teil {
    App(&'static str),
    Widget(Kachel),
    /// Z125: Ordner mit seiner Nummer (siehe `ordner`)
    Ordner(u8),
}

impl Teil {
    /// Breite in Zellen (Widgets 2, Symbole 1).
    pub fn breite(self) -> i32 {
        match self {
            Teil::App(_) | Teil::Ordner(_) => 1,
            Teil::Widget(_) => 2,
        }
    }

    /// Höhe in Zellen (Monatsblatt 2).
    pub fn hoehe(self) -> i32 {
        match self {
            Teil::App(_) | Teil::Ordner(_) => 1,
            Teil::Widget(k) => k.zeilen(),
        }
    }

    fn zellen(self, c: i32, r: i32) -> impl Iterator<Item = (i32, i32)> {
        (r..r + self.hoehe()).flat_map(move |y| (c..c + self.breite()).map(move |x| (x, y)))
    }

    fn im_raster(self, c: i32, r: i32) -> bool {
        c >= 0 && r >= 0 && c + self.breite() <= SPALTEN && r + self.hoehe() <= ZEILEN
    }

    pub fn schluessel(self) -> String {
        match self {
            Teil::App(p) => p.to_string(),
            Teil::Widget(k) => format!("w:{}", widget_name(k)),
            Teil::Ordner(nr) => format!("o:{nr}"),
        }
    }
}

fn widget_name(k: Kachel) -> &'static str {
    match k {
        Kachel::Uhr => "clock",
        Kachel::Wetter => "weather",
        Kachel::Akku => "battery",
        Kachel::Wecker => "alarm",
        Kachel::Termin => "appointment",
        Kachel::Monat => "month",
        Kachel::Notiz => "note",
        Kachel::Foto => "photo",
        Kachel::Musik => "music",
    }
}

/// Platz eines Teils (Spalte, Zeile der linken Zelle).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anordnung {
    pub teile: Vec<(Teil, i32, i32)>,
}

/// Gespeicherte Lage lesen: `schluessel@spalte,zeile;…`.
pub fn lesen(s: &str) -> Vec<(String, i32, i32)> {
    s.split(';')
        .filter_map(|e| {
            // Programmnamen dürfen selbst „@“ enthalten (@spiel_doom)
            let (k, p) = e.trim().rsplit_once('@')?;
            let (c, r) = p.split_once(',')?;
            Some((k.to_string(), c.trim().parse().ok()?, r.trim().parse().ok()?))
        })
        .collect()
}

/// Umkehrung von [`lesen`].
pub fn schreiben(lagen: &[(String, i32, i32)]) -> String {
    lagen.iter().map(|(k, c, r)| format!("{k}@{c},{r}")).collect::<Vec<_>>().join(";")
}

impl Anordnung {
    /// Text für die Konfiguration.
    pub fn text(&self) -> String {
        schreiben(&self.teile.iter().map(|(t, c, r)| (t.schluessel(), *c, *r)).collect::<Vec<_>>())
    }

    /// Wie [`Self::text`]; Widgets, die gerade nichts zeigen (kein Wecker, kein
    /// Termin), behalten ihre Stelle aus `alt`, solange sie frei ist.
    pub fn text_mit(&self, alt: &str) -> String {
        let mut text = self.text();
        for (k, c, r) in lesen(alt) {
            let w = crate::widgets::ALLE.iter().map(|&w| Teil::Widget(w)).find(|w| w.schluessel() == k);
            if w.is_some_and(|w| self.passt(w, c, r, None) && !self.teile.iter().any(|t| t.0.schluessel() == k)) {
                text = format!("{text};{k}@{c},{r}");
            }
        }
        text
    }

    /// Zellen ohne Symbol und Widget.
    pub fn freie(&self) -> i32 {
        SPALTEN * ZEILEN - self.teile.iter().map(|t| t.0.breite() * t.0.hoehe()).sum::<i32>()
    }

    fn belegt(&self, c: i32, r: i32, ohne: Option<usize>) -> Option<usize> {
        self.teile.iter().enumerate().find(|(i, (t, tc, tr))| Some(*i) != ohne && (*tr..tr + t.hoehe()).contains(&r) && (*tc..tc + t.breite()).contains(&c)).map(|(i, _)| i)
    }

    fn passt(&self, t: Teil, c: i32, r: i32, ohne: Option<usize>) -> bool {
        t.im_raster(c, r) && t.zellen(c, r).all(|(x, y)| self.belegt(x, y, ohne).is_none())
    }

    /// Erste freie Lage für `t`, spaltenweise: Symbole von links oben (wie
    /// früher), Widgets von rechts – so bleiben die Symbole, wo sie waren.
    fn frei(&self, t: Teil) -> Option<(i32, i32)> {
        let spalte = |i: i32| if matches!(t, Teil::Widget(_)) { SPALTEN - 1 - i } else { i };
        (0..SPALTEN).flat_map(|i| (0..ZEILEN).map(move |r| (spalte(i), r))).find(|&(c, r)| self.passt(t, c, r, None))
    }

    /// Anordnung aus den Symbolen (Programme, Ordner) und sichtbaren Widgets: gespeicherte
    /// Lagen zuerst (wenn gültig und frei), Widgets sonst rechts
    /// untereinander, Symbole in die freien Zellen. Symbole haben immer
    /// Platz; ein Widget, das keinen mehr findet, fehlt in der Anordnung
    /// (Z110: es liegt hinter einem anderen, siehe `shell`).
    pub fn berechnen(symbole: &[Teil], widgets: &[Kachel], gespeichert: &[(String, i32, i32)]) -> Anordnung {
        // Findet ein eben eingeschaltetes Widget zwischen den gespeicherten
        // Symbolen keinen Platz, rücken die, die im Weg sind (Review 22.12.:
        // sonst war es „an“ und nirgends zu sehen)
        let ganz = |w: &[Kachel]| [false, true].into_iter().map(|zuerst| Self::versuch(symbole, w, gespeichert, zuerst)).find(|a| a.teile.len() == symbole.len() + w.len());
        if let Some(a) = ganz(widgets) {
            return a;
        }
        // der Reihe nach, was passt: Ein kleines füllt die Lücke, die für
        // ein grosses nicht reicht
        let mut beste = None;
        let mut passend = Vec::with_capacity(widgets.len());
        for &k in widgets {
            passend.push(k);
            match ganz(&passend) {
                Some(a) => beste = Some(a),
                None => _ = passend.pop(),
            }
        }
        beste.unwrap_or_else(|| Self::versuch(symbole, &[], gespeichert, true))
    }

    fn versuch(symbole: &[Teil], widgets: &[Kachel], gespeichert: &[(String, i32, i32)], widgets_zuerst: bool) -> Anordnung {
        let mut a = Anordnung { teile: Vec::new() };
        let alle: Vec<Teil> = widgets.iter().map(|&k| Teil::Widget(k)).chain(symbole.iter().copied()).collect();
        let mut offen = Vec::new();
        let ist_widget = |t: &&Teil| matches!(t, Teil::Widget(_));
        let mut legen = |a: &mut Anordnung, t: &Teil| match gespeichert.iter().find(|g| g.0 == t.schluessel()) {
            Some(&(_, c, r)) if a.passt(*t, c, r, None) => a.teile.push((*t, c, r)),
            _ => offen.push(*t),
        };
        alle.iter().filter(ist_widget).for_each(|t| legen(&mut a, t));
        if !widgets_zuerst {
            alle.iter().filter(|t| !ist_widget(t)).for_each(|t| legen(&mut a, t));
        }
        // Widgets ohne gespeicherte Lage: rechts untereinander (wie früher)
        for t in core::mem::take(&mut offen) {
            if !ist_widget(&&t) {
                offen.push(t);
                continue;
            }
            let lage = (0..ZEILEN).map(|r| (SPALTEN - 2, r)).find(|&(c, r)| a.passt(t, c, r, None)).or_else(|| a.frei(t));
            if let Some((c, r)) = lage {
                a.teile.push((t, c, r));
            }
        }
        if widgets_zuerst {
            for t in alle.iter().filter(|t| !ist_widget(t)) {
                match gespeichert.iter().find(|g| g.0 == t.schluessel()) {
                    Some(&(_, c, r)) if a.passt(*t, c, r, None) => a.teile.push((*t, c, r)),
                    _ => offen.push(*t),
                }
            }
        }
        for t in &offen {
            if let Some((c, r)) = a.frei(*t) {
                a.teile.push((*t, c, r));
            }
        }
        a
    }

    /// Teil `i` nach (`c`, `r`) ziehen. Symbole dort rücken in die nächsten
    /// freien Zellen; auf ein anderes Widget oder über den Rand: `false`.
    pub fn verschieben(&mut self, i: usize, c: i32, r: i32) -> bool {
        let Some(&(t, ac, ar)) = self.teile.get(i) else { return false };
        if (ac, ar) == (c, r) {
            return true;
        }
        if !t.im_raster(c, r) {
            return false;
        }
        // was liegt im Ziel?
        let mut weg: Vec<usize> = t.zellen(c, r).filter_map(|(x, y)| self.belegt(x, y, Some(i))).collect();
        weg.ordnen();
        weg.dedup();
        if weg.iter().any(|&j| matches!(self.teile[j].0, Teil::Widget(_))) {
            return false;
        }
        let verdraengt: Vec<Teil> = weg.iter().map(|&j| self.teile[j].0).collect();
        // verdrängte Symbole heraus, dann das gezogene Teil ans Ziel
        let gezogen = self.teile[i].0;
        self.teile = self.teile.iter().enumerate().filter(|(j, _)| !weg.contains(j) && *j != i).map(|(_, t)| *t).collect();
        self.teile.push((gezogen, c, r));
        // Einzelnes Symbol auf ein Symbol: die beiden tauschen (die alte
        // Zelle ist frei); sonst in die nächsten freien Zellen
        if verdraengt.len() == 1 && t.breite() == 1 && self.passt(verdraengt[0], ac, ar, None) {
            self.teile.push((verdraengt[0], ac, ar));
        } else {
            for v in verdraengt {
                if let Some((fc, fr)) = self.frei(v) {
                    self.teile.push((v, fc, fr));
                }
            }
        }
        true
    }

    /// Z125: Teil `i` ist im Ordner `nr` verschwunden, der an der Stelle des
    /// Teils `ziel` steht (war es ein Programm, wird es zum Ordner).
    pub fn einordnen(&mut self, i: usize, ziel: usize, nr: u8) {
        if let Some(t) = self.teile.get_mut(ziel) {
            t.0 = Teil::Ordner(nr);
            if i < self.teile.len() {
                self.teile.remove(i);
            }
        }
    }

    /// Teil unter der Zelle (`c`, `r`).
    pub fn bei(&self, c: i32, r: i32) -> Option<usize> {
        self.belegt(c, r, None)
    }
}

/// Zelle unter dem Bildschirmpunkt (`x`, `y`), auch ausserhalb geklemmt.
pub fn zelle(x: i32, y: i32) -> (i32, i32) {
    (((x - X0).div_euclid(ZW)).clamp(0, SPALTEN - 1), ((y - oben()).div_euclid(ZH)).clamp(0, ZEILEN - 1))
}

/// Zelle für das Teil `t` ins Raster geschoben (Ziehen über den Rand).
pub fn im_rahmen(t: Teil, c: i32, r: i32) -> (i32, i32) {
    (c.clamp(0, SPALTEN - t.breite()), r.clamp(0, ZEILEN - t.hoehe()))
}

/// Rechteck (x, y, w, h) eines Teils in Zelle (`c`, `r`).
pub fn rechteck(t: Teil, c: i32, r: i32) -> (i32, i32, i32, i32) {
    (X0 + c * ZW, oben() + r * ZH, t.breite() * ZW, t.hoehe() * ZH)
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPS: [&str; 7] = ["info", "dateimanager", "einstellungen", "notizen", "rechner", "uhr", "@spiel_doom"];

    fn symbole(namen: &[&'static str]) -> Vec<Teil> {
        namen.iter().map(|&n| Teil::App(n)).collect()
    }

    #[test]
    fn standard_wie_frueher_widgets_rechts() {
        let a = Anordnung::berechnen(&symbole(&APPS), &[Kachel::Uhr, Kachel::Wetter], &[]);
        assert!(a.teile.contains(&(Teil::Widget(Kachel::Uhr), 4, 0)));
        assert!(a.teile.contains(&(Teil::Widget(Kachel::Wetter), 4, 1)));
        // Symbole spaltenweise
        assert!(a.teile.contains(&(Teil::App("info"), 0, 0)));
        assert!(a.teile.contains(&(Teil::App("rechner"), 1, 0)));
        assert!(a.teile.contains(&(Teil::App("@spiel_doom"), 1, 2)));
        assert_eq!(lesen("@spiel_doom@3,1;w:clock@0,2"), vec![("@spiel_doom".to_string(), 3, 1), ("w:clock".to_string(), 0, 2)]);
        // Text hin und zurück
        let b = Anordnung::berechnen(&symbole(&APPS), &[Kachel::Uhr, Kachel::Wetter], &lesen(&a.text()));
        assert_eq!(a.teile.len(), b.teile.len());
        for t in &a.teile {
            assert!(b.teile.contains(t), "{t:?}");
        }
    }

    /// Kein Wecker gestellt: Sein Widget fehlt gerade, seine Stelle bleibt
    /// gemerkt, bis dort etwas anderes liegt.
    #[test]
    fn unsichtbare_widgets_behalten_ihren_platz() {
        let alt = "w:clock@4,0;w:alarm@4,3;rechner@0,0;altesprogramm@3,3";
        let wecker = Teil::Widget(Kachel::Wecker).schluessel();
        let alt = alt.replace("w:alarm", &wecker);
        let mut a = Anordnung::berechnen(&symbole(&["rechner"]), &[Kachel::Uhr], &lesen(&alt));
        assert!(a.text_mit(&alt).contains(&format!("{wecker}@4,3")) && !a.text_mit(&alt).contains("altesprogramm"));
        a.teile.push((Teil::App("uhr"), 5, 3));
        assert_eq!(a.text_mit(&alt), a.text(), "belegt");
    }

    #[test]
    fn verschieben_symbole_ruecken_nach() {
        let mut a = Anordnung::berechnen(&symbole(&APPS), &[Kachel::Uhr], &[]);
        let i = a.teile.iter().position(|t| t.0 == Teil::App("uhr")).unwrap();
        // auf „info“ (0,0): die beiden tauschen
        let alt = (a.teile[i].1, a.teile[i].2);
        assert!(a.verschieben(i, 0, 0));
        assert!(a.teile.contains(&(Teil::App("uhr"), 0, 0)));
        assert!(a.teile.contains(&(Teil::App("info"), alt.0, alt.1)));
        // Widget auf zwei Symbole: beide rücken in freie Zellen
        let w = a.teile.iter().position(|t| t.0 == Teil::Widget(Kachel::Uhr)).unwrap();
        assert!(a.verschieben(w, 0, 1));
        assert!(a.teile.contains(&(Teil::Widget(Kachel::Uhr), 0, 1)));
        assert_eq!(a.teile.len(), APPS.len() + 1, "nichts verloren");
        for c in 0..SPALTEN {
            for r in 0..ZEILEN {
                let n = a.teile.iter().filter(|(t, tc, tr)| *tr == r && c >= *tc && c < tc + t.breite()).count();
                assert!(n <= 1, "Zelle {c},{r} doppelt");
            }
        }
        // über den Rand oder auf ein Widget: nein
        let s = a.teile.iter().position(|t| t.0 == Teil::App("notizen")).unwrap();
        assert!(!a.verschieben(s, 1, 1), "auf das Widget");
        let w = a.teile.iter().position(|t| t.0 == Teil::Widget(Kachel::Uhr)).unwrap();
        assert!(!a.verschieben(w, 5, 0), "Widget ragt über den Rand");
    }

    /// Z125: Ein Ordner hat wie ein Symbol eine Zelle; aus zwei Symbolen wird
    /// einer an der Stelle des angetippten.
    #[test]
    fn ordner_statt_symbolen() {
        let mut a = Anordnung::berechnen(&symbole(&APPS), &[Kachel::Uhr], &[]);
        let frei = a.freie();
        assert_eq!(frei, 24 - 7 - 2);
        let von = a.teile.iter().position(|t| t.0 == Teil::App("info")).unwrap();
        let ziel = a.teile.iter().position(|t| t.0 == Teil::App("rechner")).unwrap();
        let (_, c, r) = a.teile[ziel];
        a.einordnen(von, ziel, 3);
        assert!(a.teile.contains(&(Teil::Ordner(3), c, r)) && a.freie() == frei + 1);
        assert_eq!(a.teile.len(), 7);
        // gespeichert, gelesen und an derselben Stelle
        let mut mit_ordner = symbole(&["dateimanager", "einstellungen", "notizen", "uhr", "@spiel_doom"]);
        mit_ordner.insert(0, Teil::Ordner(3));
        let b = Anordnung::berechnen(&mit_ordner, &[Kachel::Uhr], &lesen(&a.text()));
        assert!(b.teile.contains(&(Teil::Ordner(3), c, r)), "{}", a.text());
        assert_eq!(schreiben(&lesen(&a.text())), a.text());
    }

    /// Z92: Das Monatsblatt belegt zwei Zeilen – beim Setzen, Ziehen und
    /// unter dem Finger.
    #[test]
    fn monatsblatt_zwei_zeilen() {
        let mut a = Anordnung::berechnen(&symbole(&APPS), &[Kachel::Uhr, Kachel::Monat, Kachel::Wetter], &[]);
        for (k, r) in [(Kachel::Uhr, 0), (Kachel::Monat, 1), (Kachel::Wetter, 3)] {
            assert!(a.teile.contains(&(Teil::Widget(k), 4, r)), "{k:?}: {:?}", a.teile);
        }
        let i = a.bei(5, 2).unwrap();
        assert_eq!(a.teile[i].0, Teil::Widget(Kachel::Monat), "auch die untere Zeile");
        assert_eq!(rechteck(a.teile[i].0, 4, 1).3, 2 * ZH);
        assert!(!a.verschieben(i, 4, 3), "ragt unten heraus");
        assert!(!a.verschieben(i, 4, 2), "auf das Wetter");
        // auf die Symbole links: alle vier Zellen werden frei
        assert!(a.verschieben(i, 0, 1));
        let n = a.teile.iter().filter(|t| matches!(t.0, Teil::App(_))).count();
        assert_eq!(n, APPS.len(), "kein Symbol verloren");
        for (c, r) in [(0, 1), (1, 1), (0, 2), (1, 2)] {
            assert_eq!(a.bei(c, r).map(|i| a.teile[i].0), Some(Teil::Widget(Kachel::Monat)), "{c},{r}");
        }
        for c in 0..SPALTEN {
            for r in 0..ZEILEN {
                let n = a.teile.iter().filter(|t| t.0.zellen(t.1, t.2).any(|z| z == (c, r))).count();
                assert!(n <= 1, "Zelle {c},{r} doppelt");
            }
        }
        // Review 22.12.: eingeschaltet, obwohl jede Zelle mit Symbolen belegt
        // und die Lage gespeichert ist: sie rücken, das Blatt erscheint
        let apps = symbole(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o"]);
        let vorher = Anordnung::berechnen(&apps, &[Kachel::Uhr, Kachel::Wetter, Kachel::Akku], &[]);
        assert_eq!(vorher.teile.len(), 18);
        let neu = Anordnung::berechnen(&apps, &[Kachel::Uhr, Kachel::Monat, Kachel::Wetter, Kachel::Akku], &lesen(&vorher.text()));
        let hat = |k| neu.teile.iter().any(|t| t.0 == Teil::Widget(k));
        assert!(hat(Kachel::Uhr) && hat(Kachel::Monat) && hat(Kachel::Wetter), "{:?}", neu.teile);
        assert!(!hat(Kachel::Akku), "das hinterste weicht");
        assert_eq!(neu.teile.iter().filter(|t| matches!(t.0, Teil::App(_))).count(), 15);
        let geblieben = vorher.teile.iter().filter(|t| matches!(t.0, Teil::App(_)) && neu.teile.contains(t)).count();
        assert!(geblieben >= 11, "die meisten Symbole bleiben, wo sie waren: {geblieben}");
        assert_eq!(im_rahmen(Teil::Widget(Kachel::Monat), 5, 3), (4, 2));
        assert_eq!(im_rahmen(Teil::App("a"), -1, 9), (0, 3));
        // gespeichert und wieder gelesen
        let b = Anordnung::berechnen(&symbole(&APPS), &[Kachel::Uhr, Kachel::Monat, Kachel::Wetter], &lesen(&a.text()));
        assert!(b.teile.contains(&(Teil::Widget(Kachel::Monat), 0, 1)));
    }

    /// Z110: Passt ein grosses nicht mehr, füllt ein späteres kleines den
    /// Rest – sonst bliebe unten eine Lücke, und das Wetter läge verdeckt.
    #[test]
    fn kleines_widget_fuellt_die_luecke() {
        let apps = symbole(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p"]);
        let a = Anordnung::berechnen(&apps, &[Kachel::Uhr, Kachel::Monat, Kachel::Notiz, Kachel::Wetter, Kachel::Akku], &[]);
        let w: Vec<Kachel> = a.teile.iter().filter_map(|t| if let Teil::Widget(k) = t.0 { Some(k) } else { None }).collect();
        assert_eq!(w, [Kachel::Uhr, Kachel::Monat, Kachel::Wetter]);
    }

    #[test]
    fn zu_viele_widgets_fallen_weg_symbole_nie() {
        let apps = symbole(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s", "t"]);
        let a = Anordnung::berechnen(&apps, &crate::widgets::ALLE, &[]);
        assert_eq!(a.teile.iter().filter(|t| matches!(t.0, Teil::App(_))).count(), 20);
        assert_eq!(a.teile.iter().filter(|t| matches!(t.0, Teil::Widget(_))).count(), 2);
        assert_eq!(zelle(8 + 104 * 2 + 5, 8 + 76 + 3), (2, 1));
        assert_eq!(zelle(-50, 900), (0, 3));
    }
}
