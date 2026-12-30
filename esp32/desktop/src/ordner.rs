//! Z125: Der Desktop nach Wunsch – welche Programme dort liegen, und Ordner.
//!
//! Ein Programm kommt aus dem Startmenü auf den Desktop (langer Druck, „Auf
//! den Desktop“) und auf demselben Weg wieder weg. Gespeichert ist nur, was
//! vom Üblichen abweicht (Schlüssel `desktop_apps`, `+umrechner;-info`),
//! damit neue Programme nach einem Update trotzdem erscheinen.
//!
//! Ein Ordner entsteht beim Anordnen, indem man ein Symbol mitten auf ein
//! anderes zieht (Schlüssel `folders`, `1=Name:uhr,rechner;…`; ohne Namen
//! heisst er nach dem Inhalt). Seine Stelle steht wie bei den Symbolen in der
//! Anordnung (`o:1@2,0`). Ein Tipp öffnet ihn als Glasfeld (`@ordner`,
//! Parameter: Nummer). Im Stil „KolibriOS“ gibt es keine Ordner: Dort liegen
//! die Programme wie früher einzeln auf dem Desktop.

use crate::anordnung::Teil;
use crate::shell::{Anwendung, anwendungen, starten};
use crate::ui::{self, Lage, Schrift, Zeichen};
use kern::glas::Kulisse;
use kern::sprache::t;
use kern::sys;

/// So viele Programme fasst ein Ordner (drei Reihen).
pub const MAX: usize = 12;
/// Höchste Nummer eines Ordners.
pub const NR_MAX: u8 = 19;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ordner {
    pub nr: u8,
    /// leer: nach dem Inhalt benannt (siehe [`Ordner::titel`])
    pub name: String,
    pub apps: Vec<String>,
}

impl Ordner {
    pub fn titel(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        let alle = |f: &dyn Fn(&str) -> bool| self.apps.iter().all(|a| f(a));
        let medien = |a: &str| matches!(a, "musik" | "radio" | "bildbetrachter" | "malen");
        let buero = |a: &str| matches!(a, "notizen" | "kalender" | "rechner" | "umrechner" | "uhr" | "pdfbetrachter");
        if alle(&crate::startmenue::ist_spiel) {
            t("Games", "Spiele")
        } else if alle(&crate::startmenue::ist_netz) {
            t("Network", "Netzwerk")
        } else if alle(&medien) {
            t("Media", "Medien")
        } else if alle(&buero) {
            t("Tools", "Werkzeuge")
        } else {
            t("Folder", "Ordner")
        }
        .to_string()
    }

    /// Die Programme darin, die es auf dem Gerät gibt.
    pub fn programme(&self) -> Vec<Anwendung> {
        let alle = anwendungen();
        self.apps.iter().filter_map(|n| alle.iter().find(|a| a.programm == n).copied()).collect()
    }
}

/// Gespeicherte Ordner; jedes Programm liegt höchstens in einem.
pub fn lesen(s: &str) -> Vec<Ordner> {
    let mut v: Vec<Ordner> = Vec::new();
    for e in s.split(';') {
        let Some((nr, (name, apps))) = e.split_once('=').and_then(|(n, r)| Some((n.trim().parse::<u8>().ok()?, r.split_once(':')?))) else { continue };
        if !(1..=NR_MAX).contains(&nr) || v.iter().any(|o| o.nr == nr) {
            continue;
        }
        let mut drin: Vec<String> = Vec::new();
        for a in apps.split(',').map(str::trim).filter(|a| !a.is_empty()) {
            if drin.len() < MAX && !drin.iter().any(|d| d == a) && !v.iter().any(|o| o.apps.iter().any(|d| d == a)) {
                drin.push(a.to_string());
            }
        }
        v.push(Ordner { nr, name: name.trim().to_string(), apps: drin });
    }
    v
}

pub fn text(v: &[Ordner]) -> String {
    v.iter().map(|o| format!("{}={}:{}", o.nr, o.name, o.apps.join(","))).collect::<Vec<_>>().join(";")
}

/// Die Wahl des Nutzers für ein Programm (`+name;-name`).
fn wahl(s: &str, programm: &str) -> Option<bool> {
    s.split(';').find_map(|e| match e.trim().split_at_checked(1)? {
        ("+", p) if p == programm => Some(true),
        ("-", p) if p == programm => Some(false),
        _ => None,
    })
}

/// Liegt das Programm auf dem Desktop (auch in einem Ordner)?
pub fn auf_desktop(a: &Anwendung) -> bool {
    wahl(&crate::konfig::desktop_apps(), a.programm).unwrap_or(a.auf_desktop)
}

/// Alle Programme auf dem Desktop, in der Reihenfolge der Liste.
pub fn desktop_programme() -> Vec<Anwendung> {
    let w = crate::konfig::desktop_apps();
    anwendungen().into_iter().filter(|a| wahl(&w, a.programm).unwrap_or(a.auf_desktop)).collect()
}

/// Ordner, die der Desktop zeigt. Auch einer, in dem nur noch ein Programm zu
/// sehen ist (das andere wurde im App-Store entfernt): So behält er seine
/// Stelle, und kommt das Programm zurück, liegt es wieder darin.
pub fn sichtbar(programme: &[Anwendung]) -> Vec<Ordner> {
    if kern::thema::oldschool() {
        return Vec::new();
    }
    let mut v = lesen(&crate::konfig::ordner());
    for o in &mut v {
        o.apps.retain(|n| programme.iter().any(|a| a.programm == n));
    }
    v.retain(|o| !o.apps.is_empty());
    v
}

/// Was auf dem Desktop eine Zelle braucht: Programme und an der Stelle ihres
/// ersten Programms die Ordner.
pub fn teile(programme: &[Anwendung]) -> Vec<Teil> {
    let ordner = sichtbar(programme);
    let mut v = Vec::with_capacity(programme.len());
    for a in programme {
        let t = ordner.iter().find(|o| o.apps.iter().any(|n| n == a.programm)).map_or(Teil::App(a.programm), |o| Teil::Ordner(o.nr));
        if !v.contains(&t) {
            v.push(t);
        }
    }
    v
}

/// Vom Desktop nehmen und sagen, wo es noch ist.
pub fn vom_desktop(a: &Anwendung) {
    legen(a, false);
    crate::notify::erledigt(&format!("{} {}", a.name(), t("is off the desktop, but still in the start menu", "ist vom Desktop weg, bleibt aber im Startmenü")), "");
}

/// Ein Programm auf den Desktop legen oder wegnehmen.
pub fn legen(a: &Anwendung, ja: bool) {
    let s = crate::konfig::desktop_apps();
    let mut v: Vec<&str> = s.split(';').filter(|e| e.len() > 1 && e.get(1..) != Some(a.programm)).collect();
    let neu = format!("{}{}", if ja { '+' } else { '-' }, a.programm);
    if ja != a.auf_desktop {
        v.push(&neu);
    }
    let _ = crate::konfig::desktop_apps_setzen(&v.join(";"));
    if !ja {
        herausnehmen(a.programm);
    }
    crate::shell::schreibtisch_neu();
}

/// Passen so viele Symbole dazu, ohne dass ein Widget weichen muss? Sonst
/// sagt es ein Hinweis.
pub fn platz_fuer(mehr: usize) -> bool {
    let ja = crate::shell::freie_zellen() >= mehr as i32;
    if !ja {
        crate::notify::warnung(t("Not enough space on the desktop", "Zu wenig Platz auf dem Desktop"), "");
    }
    ja
}

/// Darf noch ein Programm auf den Desktop? Höchstens so viele, wie auch ohne
/// Ordner Platz haben (im Stil „KolibriOS“ liegen alle einzeln da).
pub fn platz_fuer_neues() -> bool {
    let zellen = (crate::anordnung::SPALTEN * crate::anordnung::ZEILEN) as usize;
    if desktop_programme().len() >= zellen {
        crate::notify::warnung(t("The desktop holds 24 programs at most", "Auf den Desktop passen höchstens 24 Programme"), "");
        return false;
    }
    platz_fuer(1)
}

/// Das Programm `was` zu `ziel` legen: in dessen Ordner oder in einen neuen.
/// Liefert die Nummer des Ordners.
pub fn hinein(was: &str, ziel: Teil) -> Option<u8> {
    let mut v = lesen(&crate::konfig::ordner());
    let nr = match ziel {
        Teil::Ordner(nr) => nr,
        Teil::App(p) => {
            for o in &mut v {
                o.apps.retain(|a| a != p);
            }
            v.retain(|o| !o.apps.is_empty());
            let nr = (1..=NR_MAX).find(|n| v.iter().all(|o| o.nr != *n))?;
            v.push(Ordner { nr, name: String::new(), apps: vec![p.to_string()] });
            nr
        }
        Teil::Widget(_) => return None,
    };
    let o = v.iter_mut().find(|o| o.nr == nr)?;
    if o.apps.len() >= MAX {
        // Platz macht eines, das der Desktop nicht (mehr) zeigt
        let da = desktop_programme();
        let i = o.apps.iter().position(|n| da.iter().all(|a| a.programm != n))?;
        o.apps.remove(i);
    }
    for o in &mut v {
        o.apps.retain(|a| a != was);
    }
    v.iter_mut().find(|o| o.nr == nr)?.apps.push(was.to_string());
    v.retain(|o| !o.apps.is_empty());
    crate::konfig::ordner_setzen(&text(&v)).then_some(nr)
}

/// Ein Programm aus seinem Ordner nehmen. Bleibt nur eines übrig, löst sich
/// der Ordner auf und es bekommt seine Stelle.
pub fn herausnehmen(programm: &str) {
    let mut v = lesen(&crate::konfig::ordner());
    let Some(o) = v.iter_mut().find(|o| o.apps.iter().any(|a| a == programm)) else { return };
    o.apps.retain(|a| a != programm);
    let (nr, rest) = (o.nr, o.apps.clone());
    if rest.len() < 2 {
        v.retain(|o| o.nr != nr);
        stelle_erben(nr, rest.first());
    }
    let _ = crate::konfig::ordner_setzen(&text(&v));
}

/// Den Ordner auflösen: Alle Programme liegen wieder einzeln da.
pub fn aufloesen(nr: u8) {
    let mut v = lesen(&crate::konfig::ordner());
    let Some(i) = v.iter().position(|o| o.nr == nr) else { return };
    if !platz_fuer(v[i].programme().iter().filter(|a| auf_desktop(a)).count().saturating_sub(1)) {
        return;
    }
    let o = v.remove(i);
    stelle_erben(nr, o.apps.first());
    let _ = crate::konfig::ordner_setzen(&text(&v));
    crate::shell::schreibtisch_neu();
}

/// Die gespeicherte Stelle des Ordners geht an `erbe`.
fn stelle_erben(nr: u8, erbe: Option<&String>) {
    let weg = Teil::Ordner(nr).schluessel();
    let mut l = crate::anordnung::lesen(&crate::konfig::anordnung());
    if let Some(e) = erbe {
        l.retain(|t| t.0 != *e);
        l.iter_mut().filter(|t| t.0 == weg).for_each(|t| t.0 = e.clone());
    }
    l.retain(|t| t.0 != weg);
    let _ = crate::konfig::anordnung_setzen(&crate::anordnung::schreiben(&l));
}

fn umbenennen(nr: u8, name: &str) {
    let mut v = lesen(&crate::konfig::ordner());
    if let Some(o) = v.iter_mut().find(|o| o.nr == nr) {
        let neu: String = name.replace([';', '=', ':', ',', '\n'], " ").trim().chars().take(24).collect();
        // unverändert bestätigt: Der Name richtet sich weiter nach dem Inhalt
        if neu == o.titel() {
            return;
        }
        o.name = neu;
        let _ = crate::konfig::ordner_setzen(&text(&v));
        crate::shell::schreibtisch_neu();
    }
}

// ---------------------------------------------------------------- Zeichnen

/// Symbole auf der Kachel eines Ordners.
const KLEIN: i32 = 17;

/// Kachel eines Ordners: Glas mit den ersten vier Symbolen. Die Bilder holt
/// man vorher (in `sys::malen` ist die Fensterwelt gesperrt).
pub fn kachelbilder(apps: &[Anwendung]) -> Vec<crate::symbole::Merkbild> {
    apps.iter().take(4).map(|a| crate::symbole::bereit_ohne_platte(a.symbol, KLEIN)).collect()
}

/// `mitte` der Kachel, `g` ihre Kantenlänge.
pub fn z_kachel(z: &mut kern::grafik::Zeichner<'_>, bilder: &[crate::symbole::Merkbild], (cx, cy): (i32, i32), g: i32, k: Option<&Kulisse>) {
    let f = ui::farben();
    ui::z_glas(z, (cx - g / 2, cy - g / 2, g, g), 14, &f.feld, k, (0, 0), true);
    for (i, b) in bilder.iter().enumerate() {
        let i = i as i32;
        b.mit(|b| ui::z_symbol(z, b, cx - 18 + i % 2 * 19, cy - 18 + i / 2 * 19));
    }
}

// --------------------------------------------------------------- @ordner

/// Rand für den Schatten, Zellen, Kopf.
const RAND: i32 = 8;
const RADIUS: i32 = 26;
const ZB: i32 = 88;
const ZH: i32 = 80;
const KOPF: i32 = 46;
const SYMBOL: i32 = 48;

pub const K_NAME: u32 = 2;
/// Programm im Ordner (+ Stelle)
pub const K_APP: u32 = 10;

/// Spalten und Zeilen für `n` Programme.
fn raster(n: usize) -> (i32, i32) {
    let s = match n {
        0..=2 => 2,
        3 | 5 | 6 => 3,
        _ => 4,
    };
    (s, (n as i32 + s - 1) / s)
}

/// Platte auf dem Bildschirm: um die Kachel auf dem Desktop, ganz zu sehen.
/// Auch ihr Schatten muss passen: Ein Fenster kann nicht links oder oben über
/// den Bildschirm hinausragen, es würde verschoben.
fn platte((mx, my): (i32, i32), n: usize) -> Lage {
    let (s, r) = raster(n);
    let (w, h) = (s.max(3) * ZB + 20, KOPF + r * ZH + 10);
    ((mx - w / 2).clamp(RAND, 640 - RAND - w), (my - h / 2).clamp(RAND, 308 - h), w, h)
}

/// Mitte (waagrecht) und Oberkante der Zelle `i` von `n`, relativ zur Platte.
fn zelle(i: usize, n: usize, pw: i32) -> (i32, i32) {
    let (s, _) = raster(n);
    let i = i as i32;
    ((pw - s * ZB) / 2 + i % s * ZB + ZB / 2, KOPF + i / s * ZH)
}

fn zeichnen(o: &Ordner, apps: &[Anwendung], l: Lage, k: Option<&Kulisse>) {
    let f = ui::farben();
    let (fw, fh) = (l.2 + 2 * RAND, l.3 + 2 * RAND);
    let (fx, fy) = (l.0 - RAND, l.1 - RAND);
    sys::neuzeichnen(1);
    sys::fenster((fx as u32) << 16 | (fw - 1) as u32, (fy as u32) << 16 | (fh - 1) as u32, 0x01_000000, 0, Some("@ordner"));
    let titel = o.titel();
    sys::malen(|z| {
        match k {
            Some(k) => k.einsetzen(z, (0, 0, fw, fh), (fx, fy)),
            None => z.fuellen565(0, 0, fw, fh, kern::grafik::zu565(f.grund)),
        }
        ui::z_platte(z, (RAND, RAND, l.2, l.3), RADIUS, &kern::glas::Material { scharf: 0, ..f.feld }, k, (fx, fy));
        let b = kern::glatt::breite(Schrift::Titel, &titel).min(l.2 - 90);
        let x = RAND + (l.2 - b) / 2;
        ui::z_text(z, x, RAND + KOPF / 2, b, Schrift::Titel, &titel, f.text);
        ui::z_zeichen(z, x + b + 16, RAND + KOPF / 2, 16, Zeichen::Stift, f.text3);
    });
    for (i, a) in apps.iter().enumerate() {
        let (cx, y) = zelle(i, apps.len(), l.2);
        let (cx, y) = (RAND + cx, RAND + y);
        let b = crate::symbole::bereit(a.symbol, SYMBOL);
        sys::malen(|z| {
            b.mit(|b| crate::symbole::zeichnen(z, b, cx, y + 6 + SYMBOL / 2, SYMBOL, k, (fx, fy), true));
            ui::z_mitte(z, cx - ZB / 2 + 2, y + 65, ZB - 4, Schrift::Klein, a.name(), f.text);
        });
        ui::ziel(K_APP + i as u32, (cx - ZB / 2, y, ZB, ZH));
    }
    ui::ziel(K_NAME, (RAND + 40, RAND, l.2 - 80, KOPF - 2));
    sys::neuzeichnen(2);
}

/// Ordner des Desktops öffnen; mit „name“ hinter der Nummer gleich umbenennen.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    let a = kern::argumente();
    let mut teil = a.split_whitespace();
    let Some(nr) = teil.next().and_then(|n| n.parse::<u8>().ok()) else { return };
    // Doppeltipp: Der erste Ordner geht schon auf
    let pid = kern::eigene_pid().unwrap_or(0);
    if kern::liste().iter().any(|p| p.name == "@ordner" && p.pid < pid && !p.endet) {
        return;
    }
    let eigen = kern::eigene_tid();
    let mut benennen = teil.next() == Some("name");
    let holen = || sichtbar(&desktop_programme()).into_iter().find(|o| o.nr == nr);
    let Some(mut o) = holen() else { return };
    let apps = o.programme();
    sys::maske(0x27);
    sys::klappe();
    let l = platte(crate::shell::ordner_mitte(nr).unwrap_or((320, 156)), apps.len());
    let unterlage = || sys::unterlage(l.0 - RAND, l.1 - RAND, l.2 + 2 * RAND, l.3 + 2 * RAND, 18);
    let mut dahinter = crate::shell::dahinter();
    let mut k = unterlage();
    let beginn = crate::leiste::aussehen_stand();
    let mut gezeigt = false;
    loop {
        // Aussehen gewechselt: Das Bild unter dem Glas stimmt nicht mehr
        if crate::leiste::aussehen_stand() != beginn {
            return;
        }
        let mut dialog = false;
        match sys::warte_ereignis_max(10) {
            1 => {
                zeichnen(&o, &apps, l, k.as_deref());
                gezeigt = true;
            }
            2 => {
                let c = sys::taste();
                if c & 0xFF == 0 && (c >> 8) & 0xFF == 27 {
                    return;
                }
            }
            3 => {
                let id = sys::knopf_id();
                match (id >> 8, id & 2 != 0) {
                    (1, _) => return,
                    (K_NAME, _) => benennen = true,
                    (i, rechts) => {
                        let Some(a) = i.checked_sub(K_APP).and_then(|i| apps.get(i as usize)) else { continue };
                        if !rechts {
                            starten(a.programm);
                            return;
                        }
                        let m = sys::maus(0);
                        let wahl = [t("Open", "Öffnen"), t("Take out of the folder", "Aus dem Ordner nehmen"), t("Remove from desktop", "Vom Desktop nehmen"), t("Cancel", "Abbrechen")];
                        match kolibri::dialog::kontextmenue((m >> 16) as i32, (m & 0xFFFF) as i32, &wahl) {
                            Some(0) => {
                                starten(a.programm);
                                return;
                            }
                            Some(1) => {
                                if !platz_fuer(1) {
                                    return;
                                }
                                herausnehmen(a.programm);
                                crate::shell::schreibtisch_neu();
                                return;
                            }
                            Some(2) => {
                                vom_desktop(a);
                                return;
                            }
                            _ => dialog = true,
                        }
                    }
                }
            }
            0 if gezeigt && crate::shell::dahinter_neu(&mut dahinter) => {
                // (ohne Platz für ein zweites bleibt das bisherige)
                if let Some(neu @ kern::glas::Unterlage::Eigen(_)) = unterlage() {
                    k = Some(neu);
                    zeichnen(&o, &apps, l, k.as_deref());
                }
            }
            _ => {}
        }
        if gezeigt && core::mem::take(&mut benennen) {
            if let Some(n) = crate::dateimanager::titel_dialog(t("Name of the folder", "Name des Ordners"), &o.titel()) {
                umbenennen(nr, &n);
                let Some(neu) = holen() else { return };
                o = neu;
            }
            zeichnen(&o, &apps, l, k.as_deref());
            dialog = true;
        }
        let tasten = sys::maus(3);
        // Ein anderes Fenster kam nach vorn (Taskleiste, Startmenü): zu
        if gezeigt && !dialog && eigen.is_some_and(|t| sys::system(21, t) != sys::system(7, 0)) && sys::fenster_liste().iter().any(|f| f.aktiv) {
            return;
        }
        // Tipps im Dialog oder Kontextmenü zählen nicht
        if gezeigt && !dialog && tasten & 3 << 8 != 0 {
            let p = sys::maus(0);
            let (x, y) = ((p >> 16) as i32, (p & 0xFFFF) as i32);
            if !(l.0..l.0 + l.2).contains(&x) || !(l.1..l.1 + l.3).contains(&y) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lesen_und_schreiben() {
        let s = "1=Spiele:@spiel_doom,@spiel_quake;4=:uhr,rechner,uhr";
        let v = lesen(s);
        assert_eq!((v.len(), v[0].name.as_str(), v[1].nr), (2, "Spiele", 4));
        assert_eq!(v[1].apps, ["uhr", "rechner"], "nichts doppelt");
        assert_eq!(lesen(&text(&v)), v);
        assert!(v[1].name.is_empty());
        // Unsinn und doppelte Nummern: weg; ein Programm liegt nur in einem
        assert_eq!(lesen("0=a:b,c;99=a:b;x=a:b;1=a;2=A:uhr,info;2=B:x,y;3=C:uhr,wetter").iter().map(|o| (o.nr, o.apps.len())).collect::<Vec<_>>(), [(2, 2), (3, 1)]);
        let viele = format!("1=:{}", (0..20).map(|i| format!("p{i}")).collect::<Vec<_>>().join(","));
        assert_eq!(lesen(&viele)[0].apps.len(), MAX);
        assert!(lesen("").is_empty());
    }

    #[test]
    fn wahl_des_nutzers() {
        assert_eq!(wahl("+umrechner;-info", "umrechner"), Some(true));
        assert_eq!(wahl("+umrechner;-info", "info"), Some(false));
        assert_eq!(wahl("+umrechner;-info", "uhr"), None);
        assert_eq!(wahl("", "uhr"), None);
        assert_eq!(wahl("ä;+", "uhr"), None);
    }

    #[test]
    fn titel_nach_dem_inhalt() {
        let o = |apps: &[&str]| Ordner { nr: 1, name: String::new(), apps: apps.iter().map(|a| a.to_string()).collect() }.titel();
        // in der Vorgabe Englisch: die Sprache gilt für alle Tests zugleich,
        // hier umgestellt störte sie die anderen
        assert_eq!(o(&["@spiel_doom", "sudoku"]), "Games");
        assert_eq!(o(&["musik", "radio"]), "Media");
        assert_eq!(o(&["uhr", "rechner"]), "Tools");
        assert_eq!(o(&["uhr", "sudoku"]), "Folder");
        assert_eq!(Ordner { nr: 1, name: "Meins".into(), apps: vec![] }.titel(), "Meins");
    }

    /// Jede Grösse passt ganz auf den Bildschirm über der Taskleiste, und jede
    /// Zelle liegt auf der Platte.
    #[test]
    fn platte_passt_immer() {
        for n in 2..=MAX {
            for m in [(0, 0), (639, 0), (60, 300), (320, 156), (639, 311)] {
                let (x, y, w, h) = platte(m, n);
                assert!(x >= RAND && y >= RAND && x + w + RAND <= 640 && y + h <= 308, "{n} {m:?}");
            }
            let (_, _, w, h) = platte((320, 156), n);
            for i in 0..n {
                let (cx, y) = zelle(i, n, w);
                assert!(cx - ZB / 2 >= 0 && cx + ZB / 2 <= w && y >= KOPF && y + ZH <= h, "{n} {i}");
            }
        }
    }
}
