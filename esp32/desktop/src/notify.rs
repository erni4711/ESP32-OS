//! Benachrichtigung „@notify“ wie in KolibriOS (`programs/system/notify3`):
//! kleines Fenster oben rechts mit Symbol und Text; schliesst sich nach
//! 4 s oder beim Antippen. KolibriOS-Programme rufen es so auf:
//! `_ksys_exec("/sys/@notify", "'Text' -I")`.
//!
//! Aufruf (readme von notify3): `Text`, `"Text" -Schalter` oder
//! `'Text' -Schalter`; im Text `\"`, `\'` und `\n` (neue Zeile).
//! Schalter: d = schliesst sich nicht selbst, c = nicht durch Antippen,
//! t = erste Zeile ist der Titel, p = Fortschrittsbalken (fehlt: der
//! Steuerkanal dafür ist nicht nachgebaut, Abweichung Z3), Symbole
//! A E W O N I F C M D S.
//!
//! ESP32-OS (Z107): dahinter ` >Ziel` – ein Tipp öffnet es dann (Datei,
//! Ordner oder Programm, siehe [`ziel_oeffnen`]). Schalter q = Quittung für
//! eine eigene Handlung, zählt nicht als ungelesen.

use crate::shell::{LEISTE_H, bildschirm};
use crate::ui::{self, Schrift, Zeichen};
use core::sync::atomic::Ordering::Relaxed;
use kern::glas::{Form, Formglas};
use kern::grafik::Zeichner;
use kern::sys;
use std::sync::Mutex;

/// Belegte Plätze (Prozess, erster Platz, wie viele): mehrere Meldungen stehen
/// untereinander.
/// Z18: mit der pid – Plätze von Meldungen, die es nicht mehr gibt (von
/// aussen beendet), werden beim nächsten Start frei. Vorher ein Bitfeld, das
/// nur zurückgesetzt wurde, wenn kein Meldungsfenster offen war: zwei
/// Meldungen kurz nacheinander lagen dann auf demselben Platz.
static PLAETZE: Mutex<Vec<(u32, u32, u32)>> = Mutex::new(Vec::new());

/// `n` Plätze für die Meldung `pid` belegen (die obersten freien; was sie
/// schon hat, behält sie). Eine lange braucht mehrere, sonst läge die nächste
/// auf ihrem Text.
///
/// Z71: Die Prozessliste erst unter der Sperre holen – sonst fehlt darin
/// eine Meldung, die ihren Platz gerade eben belegt hat, und verliert ihn
/// wieder. Beendete Meldungen stehen noch in der Liste, bis der Kern sie
/// aufräumt (`endet`): Ihr Platz ist frei, sonst rutschen neue Meldungen
/// immer tiefer und liegen am unteren Rand aufeinander.
fn platz_belegen(pid: u32, n: u32) -> u32 {
    kern::kern_abschnitt(|| {
        let mut v = PLAETZE.lock().unwrap_or_else(|e| e.into_inner());
        let laufend: Vec<u32> = kern::liste().iter().filter(|p| p.name == "@notify" && !p.endet).map(|p| p.pid).collect();
        v.retain(|&(p, _, m)| laufend.contains(&p) && (p != pid || m == n));
        if let Some(e) = v.iter().find(|e| e.0 == pid) {
            return e.1;
        }
        let frei = (0..).find(|&a| v.iter().all(|&(_, k, m)| a + n <= k || k + m <= a)).unwrap_or(0);
        v.push((pid, frei, n));
        frei
    })
}

/// Z90: gezeigte Meldungen, die neuste zuerst – für die Liste in den
/// Schnelleinstellungen. Inhalt nur im Kern-Abschnitt anlegen (System-Heap).
static VERLAUF: Mutex<Vec<Eintrag>> = Mutex::new(Vec::new());
/// So viele bleiben.
const VERLAUF_MAX: usize = 20;
/// Nummer der letzten Meldung; jede bekommt ihre eigene ([`Eintrag::nr`]).
pub static NUMMER: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// Noch nicht in der Liste angesehen (Punkt bei der Uhr der Taskleiste).
pub static UNGELESEN: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// So viele davon kamen, während niemand hinsah (gesperrt oder dunkel); das
/// Sperrbild zeigt sie.
pub static UNGESEHEN: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Gesperrt oder dunkel: Eine Mitteilung sieht jetzt niemand.
fn niemand_da() -> bool {
    crate::sperre::GESPERRT.load(Relaxed) || crate::sperre::SCHONER.load(Relaxed)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Eintrag {
    /// eindeutig, solange die Liste besteht (Knopf in der Liste)
    pub nr: u32,
    /// Sekunden seit 1970 (UTC)
    pub zeit: i64,
    pub symbol: Option<char>,
    pub titel: String,
    pub text: String,
    /// was ein Tipp öffnet (leer: nichts)
    pub ziel: String,
    /// Quittung für etwas, das man gerade selbst tat
    pub eigen: bool,
}

/// Merkt sich die Mitteilung in der Liste; Rückgabe: ihre Nummer.
fn merken(n: &Notiz) -> u32 {
    let nr = NUMMER.load(Relaxed).wrapping_add(1) & 0xF_FFFF;
    let e = Eintrag { nr, zeit: kern::zeit::unix(), symbol: n.symbol, titel: n.ganz.0.clone(), text: n.ganz.1.clone(), ziel: n.ziel.clone(), eigen: n.eigen };
    kern::kern_abschnitt(|| {
        let mut v = VERLAUF.lock().unwrap_or_else(|e| e.into_inner());
        v.insert(0, e.clone());
        v.truncate(VERLAUF_MAX);
    });
    NUMMER.store(nr, Relaxed);
    if !n.eigen {
        UNGELESEN.fetch_add(1, Relaxed);
        if niemand_da() {
            UNGESEHEN.fetch_add(1, Relaxed);
        }
    }
    nr
}

/// Eine Meldung, für deren Fenster der Speicher nicht mehr reicht: Es klingt,
/// und sie steht in der Liste (Punkt bei der Uhr der Taskleiste).
pub(crate) fn nachtragen(titel: &str, text: &str) {
    merken(&Notiz { ganz: (titel.to_string(), text.replace('\n', " ")), symbol: Some('W'), ..Notiz::default() });
    crate::toene::hinweis();
}

/// Kopie der Liste im Heap des Aufrufers.
pub fn verlauf() -> Vec<Eintrag> {
    crate::shell::sperre_vorbereiten(&VERLAUF);
    kern::geschuetzt(|| VERLAUF.lock().unwrap_or_else(|e| e.into_inner()).clone())
}

pub fn verlauf_leeren() {
    kern::kern_abschnitt(|| *VERLAUF.lock().unwrap_or_else(|e| e.into_inner()) = Vec::new());
    UNGELESEN.store(0, core::sync::atomic::Ordering::Relaxed);
}

/// Die neuste Quittung ([`Notiz::eigen`]).
static QUITTUNG: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

fn hat_platz(pid: u32) -> bool {
    kern::kern_abschnitt(|| PLAETZE.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|e| e.0 == pid))
}

fn platz_freigeben(pid: u32) {
    kern::kern_abschnitt(|| PLAETZE.lock().unwrap_or_else(|e| e.into_inner()).retain(|e| e.0 != pid));
}
const BREITE: i32 = 300;
/// Höhe eines Platzes (Abstand zur nächsten Meldung).
const PLATZ_H: i32 = 84;
/// Zeichen je Zeile (Text ab x = 56, 8 Bildpunkte je Zeichen).
const ZEICHEN: usize = 29;
/// Selbst schliessen nach (Hundertstel).
const ZU_NACH: u32 = 400;

#[derive(Debug, Default, PartialEq)]
pub struct Notiz {
    /// umbrochen wie früher (Stil „KolibriOS“, Pixelschrift)
    pub zeilen: Vec<String>,
    /// Absätze, noch nicht umbrochen
    pub absaetze: Vec<String>,
    /// Titel und Text ohne Umbruch (für die Liste der Mitteilungen)
    pub ganz: (String, String),
    /// erste Zeile als Titel (fett)
    pub titel: bool,
    /// schliesst sich nicht selbst (d)
    pub bleibt: bool,
    /// schliesst sich nicht beim Antippen (c)
    pub klick_fest: bool,
    pub symbol: Option<char>,
    /// Quittung für etwas, das man gerade selbst tat (q): zählt nicht als
    /// ungelesen
    pub eigen: bool,
    /// was ein Tipp öffnet (leer: er schliesst nur)
    pub ziel: String,
}

/// Aufruf zerlegen (Format von notify3).
pub fn zerlegen(a: &str) -> Notiz {
    let a = a.trim();
    let mut n = Notiz::default();
    let (text, rest) = match a.chars().next() {
        Some(q @ ('"' | '\'')) => {
            let mut t = String::new();
            let mut ende = a.len();
            let mut it = a[1..].char_indices();
            while let Some((i, c)) = it.next() {
                match c {
                    '\\' => match it.next() {
                        Some((_, 'n')) => t.push('\n'),
                        Some((_, c)) => t.push(c),
                        None => {}
                    },
                    c if c == q => {
                        ende = 1 + i + 1;
                        break;
                    }
                    c => t.push(c),
                }
            }
            (t, &a[ende..])
        }
        _ => (a.replace("\\n", "\n"), ""),
    };
    let (schalter, ziel) = rest.split_once('>').unwrap_or((rest, ""));
    n.ziel = ziel.trim().to_string();
    for w in schalter.split_whitespace() {
        let Some(s) = w.strip_prefix('-') else { continue };
        for c in s.chars() {
            match c {
                'd' => n.bleibt = true,
                'c' => n.klick_fest = true,
                't' => n.titel = true,
                'q' => n.eigen = true,
                'A' | 'E' | 'W' | 'O' | 'N' | 'I' | 'F' | 'C' | 'M' | 'D' | 'S' => n.symbol = Some(c),
                _ => {}
            }
        }
    }
    // „-dc“ schliesst im Original nur der Steuerkanal, den es hier nicht
    // gibt (Abweichung Z3) – Antippen schliesst dann trotzdem
    if n.bleibt && n.klick_fest {
        n.klick_fest = false;
    }
    let (titel, rest) = match text.split_once('\n') {
        Some((t, r)) if n.titel => (t, r),
        _ => (text.as_str(), ""),
    };
    n.ganz = (titel.replace('\n', " "), rest.replace('\n', " "));
    // Zeilen umbrechen (an Wortgrenzen, sonst hart)
    n.absaetze = text.split('\n').map(str::to_string).collect();
    for absatz in text.split('\n') {
        let mut z = String::new();
        for wort in absatz.split(' ') {
            if !z.is_empty() && z.chars().count() + 1 + wort.chars().count() > ZEICHEN {
                n.zeilen.push(std::mem::take(&mut z));
            }
            if !z.is_empty() {
                z.push(' ');
            }
            z.push_str(wort);
            while z.chars().count() > ZEICHEN {
                let rest: String = z.chars().skip(ZEICHEN).collect();
                n.zeilen.push(z.chars().take(ZEICHEN).collect());
                z = rest;
            }
        }
        n.zeilen.push(z);
    }
    n
}

/// Farbe und Zeichen des Symbols.
pub(crate) fn symbol(s: char) -> (u32, Zeichen) {
    let f = ui::farben();
    match s {
        'I' => (kern::thema::akzent(), Zeichen::Info),
        'A' => (kern::thema::akzent(), Zeichen::Glocke),
        'E' => (f.rot, Zeichen::Warnung),
        'W' => (0xD9822B, Zeichen::Warnung),
        'O' => (f.gruen, Zeichen::Haken),
        'N' => (kern::thema::akzent(), Zeichen::Funk),
        'F' => (0xC79A2E, Zeichen::Ordner),
        'M' => (0x6A5AC8, Zeichen::Teilen),
        'D' => (f.gruen, Zeichen::Laden),
        'S' => (0x9A4AB0, Zeichen::Lautsprecher),
        'C' => (0x6A7080, Zeichen::Zahnrad),
        _ => (0x6A7080, Zeichen::Glocke),
    }
}

/// Öffnet das Ziel einer Mitteilung: eine Datei mit ihrem Programm (sonst
/// ihren Ordner), `einstellungen Seite` oder ein Programm.
pub fn ziel_oeffnen(ziel: &str) {
    crate::uebersicht::ZU.store(true, Relaxed);
    if let Some(seite) = ziel.strip_prefix("einstellungen ") {
        let _ = crate::einstellungen::oeffnen(seite);
    } else if let Some((ordner, name)) = ziel.rsplit_once('/') {
        match crate::dateimanager::programm_fuer(name) {
            Some(p) => crate::shell::starten_mit(p, ziel),
            None => crate::shell::starten_mit("dateimanager", ordner),
        };
    } else if !crate::leiste::nach_vorn(ziel) {
        crate::shell::starten(ziel);
    }
}

/// „… gespeichert“ mit dem Ordner; ein Tipp öffnet die Datei. Im Stil
/// „KolibriOS“ das Fenster von früher (`von`: sein Titel).
pub fn gespeichert(von: &str, was: &str, pfad: &str) {
    if kern::thema::oldschool() {
        return crate::shell::melden(von, &format!("{was}:\n{pfad}"));
    }
    let _ = kern::datei::starten("/sys/@notify", &format!("\"{was}\\n{}\" -tqO >{pfad}", kolibri::orte::weg_dorthin(pfad)));
}

/// Kurzer Hinweis, dass etwas geschehen ist; ein Tipp öffnet `ziel` (leer:
/// schliesst ihn nur).
pub fn erledigt(was: &str, ziel: &str) {
    let ziel = if ziel.is_empty() { String::new() } else { format!(" >{ziel}") };
    let _ = kern::datei::starten("/sys/@notify", &format!("\"{}\" -qO{ziel}", was.replace('"', "'")));
}

/// Etwas ging nicht: wie [`erledigt`], mit Warnzeichen; `dazu` sagt, was hilft
/// (darf leer sein).
pub fn warnung(was: &str, dazu: &str) {
    let text = format!("{was}\n{dazu}").replace('"', "'");
    let _ = kern::datei::starten("/sys/@notify", &format!("\"{}\" {}", text.trim_end(), if dazu.is_empty() { "-qW" } else { "-tqW" }));
}

/// Zeilenabstand des Textes.
const ZEILE: i32 = 18;
/// Abstand des Textes vom rechten Rand.
const LUFT: i32 = 16;
const K_OEFFNEN: u32 = 2;

/// Lage und Zeilen einer Meldung.
struct Platte {
    /// auf dem Bildschirm
    l: (i32, i32, i32, i32),
    zeilen: Vec<(String, Schrift)>,
    /// Breite von „Öffnen“ samt Abstand (0: ohne Ziel)
    taste: i32,
    k: Option<kern::glas::Unterlage>,
    /// für das linke Ende, solange sie wächst
    glas: Option<Formglas>,
    /// die ganze Platte ohne Zeichen und Text
    fertig: ui::Hinten,
    /// linke Kante, wie zuletzt gezeichnet (Gerätepunkte)
    links: i32,
    /// welche Fenster durch das Glas scheinen ([`darunter`])
    unter: u32,
}

fn oeffnen_text() -> &'static str {
    kern::sprache::t("Open", "Öffnen")
}

impl Platte {
    fn neu(n: &Notiz, pid: u32) -> Platte {
        let alt = kern::thema::oldschool();
        let tx = text_x(n);
        let taste = if n.ziel.is_empty() || alt { 0 } else { kern::glatt::breite(Schrift::KleinFett, oeffnen_text()) + LUFT };
        let (zeilen, b) = if alt {
            (n.zeilen.iter().map(|s| (s.clone(), Schrift::Klein)).collect::<Vec<_>>(), BREITE)
        } else {
            // so breit wie der Text; läuft er um, gleich ganz breit (mehrere
            // untereinander hatten sonst um ein paar Punkte ungleiche Kanten)
            let mut v = Vec::new();
            let mut umlauf = false;
            for (i, a) in n.absaetze.iter().filter(|a| !a.trim().is_empty()).enumerate() {
                let s = if i == 0 && n.titel { Schrift::KleinFett } else { Schrift::Klein };
                let zeilen = kern::glatt::umbrechen(s, a, BREITE - tx - LUFT - taste);
                umlauf |= zeilen.len() > 1;
                v.extend(zeilen.into_iter().map(|z| (z, s)));
            }
            let b = v.iter().map(|(z, s)| kern::glatt::breite(*s, z)).max().unwrap_or(0);
            (v, if umlauf { BREITE } else { (tx + b + LUFT + taste).clamp(2 * KREIS, BREITE) })
        };
        let h = (26 + zeilen.len() as i32 * ZEILE).clamp(KREIS, 4 * PLATZ_H);
        let (sw, sh) = bildschirm();
        // (ein paar Punkte Abstand zur nächsten)
        let platz = platz_belegen(pid, ((h + 3) / PLATZ_H + 1) as u32);
        let mut l = (sw - b - 8, (8 + platz as i32 * PLATZ_H).min(sh - LEISTE_H - h).max(0), b, h);
        if !alt {
            l.0 = neben_die_knoepfe(l);
        }
        let mut p = Platte { l, zeilen, taste, k: None, glas: None, fertig: ui::Hinten::default(), links: 0, unter: 0 };
        p.grund_neu();
        p
    }

    /// Neu gerechnet, und das Fenster geht mit: Unter der Sperre lag sie
    /// vielleicht da, wo jetzt Knöpfe sind. `self` geht zuerst weg: Für zwei
    /// Platten reicht der Speicher am Waveshare nicht.
    fn neu_hier(self, n: &Notiz, pid: u32) -> Platte {
        drop(self);
        let p = Platte::neu(n, pid);
        sys::fenster_bewegen(p.l.0, p.l.1, p.l.2 - 1, p.l.3 - 1);
        p
    }

    /// Glas aus dem, was jetzt darunter liegt.
    fn grund_neu(&mut self) {
        if kern::thema::oldschool() {
            return;
        }
        let (x, y, b, h) = self.l;
        self.unter = darunter(self.l);
        // (erst die alte Platte weg, siehe [`Platte::neu_hier`])
        (self.k, self.glas, self.fertig) = (None, None, ui::Hinten::default());
        self.k = sys::unterlage(x, y, b, h, 14);
        self.glas = kern::thema::klarheit(&ui::farben().feld).filter(|_| self.k.is_some()).and_then(|m| Formglas::neu(&m, self.l, (ECKE, 0), kern::mass::display()));
    }

    /// Fenster anlegen: nur der Bereich, gezeichnet wird alles selbst.
    fn fenster(&self, n: &Notiz) {
        let (x, y, b, h) = self.l;
        sys::fenster((x as u32) << 16 | (b - 1) as u32, (y as u32) << 16 | (h - 1) as u32, 0x01 << 24, 0, None);
        // Titel mit dem Text (für Tests und den Task-Manager); „@“ hält die
        // Meldung aus der Taskleiste
        sys::titel(&format!("@notify: {}", n.zeilen.join(" ")));
    }

    /// Glasplatte, vom rechten Rand her: `s` = 0 so breit wie das Zeichen, 1 =
    /// ganz. Zeichen und Text fahren an der linken Kante mit.
    fn malen(&mut self, n: &Notiz, s: f32) {
        let (x, y, b, h) = self.l;
        let (f, m) = (ui::farben(), kern::mass::display());
        let (k, zeilen, taste, davor) = (self.k.as_deref(), &self.zeilen, self.taste, self.links);
        let ganz = |z: &mut Zeichner<'_>, links: i32| {
            match k {
                Some(k) => k.einsetzen(z, (0, 0, b, h), (x, y)),
                None => z.fuellen565(0, 0, b, h, kern::grafik::zu565(f.grund)),
            }
            ui::z_glas(z, (links, 0, b - links, h), ECKE, &f.feld, k, (x, y), false);
        };
        self.fertig.platz((0, 0, b, h), m);
        let (fertig, glas) = (&mut self.fertig, &mut self.glas);
        let links = sys::malen(|z| {
            // in Gerätepunkten: So gleitet die Kante gleichmässig
            let l = z.geraet(|_, u| {
                let (_, _, ganz, hoch) = u.kasten(0, 0, b, h);
                let links = ((ganz - u.l(KREIS)) as f32 * (1.0 - s)).round() as i32;
                (links, 0, ganz - links, hoch)
            });
            if !fertig.da() || l.0 == 0 {
                fertig.setzen(z, |z| ganz(z, 0));
            }
            if l.0 > 0 {
                let links = m.logisch(l.0);
                match (k, glas) {
                    // Die ganze Platte liegt fertig da: Neu ist nur ihr linkes
                    // Ende (unterwegs ohne die Lichtbrechung des Rands, die
                    // je Bild länger dauerte als die Bewegung)
                    (Some(k), Some(glas)) if fertig.da() => {
                        let von = m.logisch(davor.min(l.0)).max(0);
                        k.einsetzen(z, (von, 0, links + 2 - von, h), (x, y));
                        z.nur((links, 0, ECKE + 3, h), |z| glas.malen(z, &Form { l, r: m.laenge(ECKE), schatten: (0, 0, 0) }, None, k, (x, y)));
                        z.nur((links + ECKE + 1, 0, b, h), |z| fertig.setzen(z, |_| ()));
                    }
                    _ => ganz(z, links),
                }
            }
            z.nur((0, 0, b - 10, h), |z| z.versetzt((l.0, 0), |z| Self::inhalt_malen(z, n, zeilen, taste, (b, h))));
            l.0
        });
        self.links = links.unwrap_or(0);
    }

    /// Zeichen, Text und „Öffnen“ auf der ganzen Platte.
    fn inhalt_malen(z: &mut Zeichner<'_>, n: &Notiz, zeilen: &[(String, Schrift)], taste: i32, (b, h): (i32, i32)) {
        let f = ui::farben();
        if let Some(s) = n.symbol {
            let (farbe, zeichen) = symbol(s);
            // mittig neben ein, zwei Zeilen, sonst oben beim Titel
            let oben = if zeilen.len() <= 2 { (h - 32) / 2 } else { 12 };
            ui::z_schleier(z, (12, oben, 32, 32), 16, (farbe, 256));
            ui::z_zeichen(z, 28, oben + 16, 20, zeichen, 0xFFFFFF);
        }
        // eine Zeile steht mittig neben dem Symbol
        let oben = (h - zeilen.len() as i32 * ZEILE) / 2 + ZEILE / 2;
        for (i, (s, stil)) in zeilen.iter().enumerate() {
            // (auch ein Titel über zwei Zeilen bleibt ein Titel)
            let farbe = if n.titel && !matches!(stil, Schrift::KleinFett) { f.text2 } else { f.text };
            ui::z_text(z, text_x(n), oben + i as i32 * ZEILE, BREITE, *stil, s, farbe);
        }
        if taste > 0 {
            ui::z_text(z, b - taste, h / 2, BREITE, Schrift::KleinFett, oeffnen_text(), kern::thema::akzent_text());
        }
    }

    fn zeichnen(&mut self, n: &Notiz) {
        let (_, _, b, h) = self.l;
        sys::neuzeichnen(1);
        self.fenster(n);
        if kern::thema::oldschool() {
            crate::alt::notiz_zeichnen(&n.zeilen, n.titel, n.symbol, b, h);
        } else {
            self.malen(n, 1.0);
        }
        if !n.ziel.is_empty() {
            ui::ziel(K_OEFFNEN, (0, 0, b, h));
        }
        sys::neuzeichnen(2);
    }

    /// Wächst aus dem Kreis um das Zeichen nach links auf bzw. zurück.
    fn wachsen(&mut self, n: &Notiz, auf: bool) {
        if !kern::fenster::BEWEGUNG.load(Relaxed) || kern::thema::oldschool() {
            return;
        }
        const DAUER_MS: u64 = 200;
        if !auf {
            // (links von ihr kommt zum Vorschein, was jetzt dort ist)
            self.grund_neu();
        }
        let t0 = sys::zeit_ns();
        loop {
            let t = sys::bild_zeit().saturating_sub(t0) as f32 / (DAUER_MS * 1_000_000) as f32;
            if t >= 1.0 {
                break;
            }
            // schnell los, weich an
            let s = 1.0 - (1.0 - t) * (1.0 - t);
            sys::neuzeichnen(3);
            self.malen(n, if auf { s } else { 1.0 - s });
            sys::neuzeichnen(2);
            sys::warten_bild();
        }
    }
}

/// So weit links (x) liegt eine Mitteilung bei `l`, damit Minimieren und
/// Schliessen der Fenster darunter frei bleiben: Neben ihnen verdeckt sie nur
/// deren Titel, unter ihnen läge sie auf den Knöpfen des Programms.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn neben_die_knoepfe((x, y, b, h): (i32, i32, i32, i32)) -> i32 {
    let mut neu = x;
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let fenster = || w.stapel.iter().rev().filter_map(|&s| w.slots[s].as_ref()).filter(|s| s.name != "@notify").filter_map(|s| s.fenster.as_ref());
            // nur, was zu sehen ist (nicht unter der Übersicht oder einem Spiel)
            let frei = |f, k: &(i32, i32, i32, i32)| fenster().find(|o| o.enthaelt(k.0 + k.2 / 2, k.1 + k.3 / 2)).is_some_and(|o| core::ptr::eq(o, f));
            // (neben dem einen kann schon das nächste liegen)
            for _ in 0..4 {
                let knoepfe = fenster().flat_map(|f| f.knoepfe.iter().filter(|k| k.system).map(move |k| (f.x + k.x, f.y + k.y, k.w, k.h)).filter(move |k| frei(f, k)));
                let links = knoepfe.filter(|k| k.0 < neu + b && k.0 + k.2 > neu && k.1 < y + h && k.1 + k.3 > y).map(|k| k.0).min();
                let Some(l) = links else { return };
                neu = l - 8 - b;
            }
        })
    });
    // (kein Platz: dann doch am Rand)
    if neu < 8 { x } else { neu }
}

/// Fingerabdruck der Fenster unter der Mitteilung bei `l`: ändert sich, wenn
/// dort eines aufgeht, verschwindet, wandert oder etwas anderes zeigt (nach dem
/// Löschen eines Fotos stand sonst sein Rand noch in ihrem Glas).
#[cfg_attr(target_os = "espidf", optimize(size))]
fn darunter((x, y, b, h): (i32, i32, i32, i32)) -> u32 {
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let mut n = 0u32;
            let mut dazu = |v: i32| n = (n ^ v as u32).wrapping_mul(0x0100_0193).rotate_left(5);
            // Stichproben: 16 Punkte oben, in der Mitte und unten, je die
            // Farbe im obersten Fenster dort
            let mut farben = [0; 48];
            for s in w.stapel.iter().filter_map(|&s| w.slots[s].as_ref()).filter(|s| s.name != "@notify") {
                if let Some(f) = s.fenster.as_ref().filter(|f| !f.minimiert && f.x < x + b && x < f.x + f.w && f.y < y + h && y < f.y + f.h) {
                    [s.pid as i32, f.x, f.y, f.w, f.h].into_iter().for_each(&mut dazu);
                    // (zeichnet es gerade, gilt es beim nächsten Mal)
                    let Ok(p) = f.buf.try_lock() else { continue };
                    for (i, c) in farben.iter_mut().enumerate() {
                        let i = i as i32;
                        let (px, py) = (x + b * (2 * (i % 16) + 1) / 32 - f.x, y + (h - 1) * (i / 16) / 2 - f.y);
                        if (0..f.w).contains(&px) && (0..f.h).contains(&py) {
                            *c = p.px.get(p.mass.kante(py) as usize * p.gw() + p.mass.kante(px) as usize).map_or(0, |&c| c.into());
                        }
                    }
                }
            }
            farben.into_iter().for_each(&mut dazu);
            n
        })
    })
}

/// Höhe einer Zeile Text und Breite der Platte, wenn sie nur das Zeichen zeigt.
const KREIS: i32 = 56;
/// Radius der Ecken.
const ECKE: i32 = 20;

fn text_x(n: &Notiz) -> i32 {
    if n.symbol.is_some() { 54 } else { LUFT }
}

/// Programm „@notify“ (Parameter wie notify3).
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    let mut n = zerlegen(&kern::argumente());
    if n.zeilen.iter().all(|z| z.trim().is_empty()) {
        sys::ende();
    }
    let nr = merken(&n);
    if !n.eigen {
        crate::toene::hinweis();
    }
    // Im Stil „KolibriOS“ schliesst ein Tipp wie früher nur; allein der
    // Hinweis auf die anderen Stile führt in die Einstellungen
    if kern::thema::oldschool() && !n.ziel.starts_with("einstellungen ") {
        n.ziel.clear();
    }
    let pid = kern::eigene_pid().unwrap_or(0);
    // Quittungen lösen sich ab: Untereinander lägen sie bald auf den Knöpfen der
    // nächsten Rückfrage (mehrere Bilder nacheinander löschen)
    let einzeln = n.eigen && !kern::thema::oldschool();
    if einzeln {
        let vorige = QUITTUNG.swap(pid, Relaxed);
        let t = sys::zeitzaehler();
        while hat_platz(vorige) && sys::zeitzaehler().wrapping_sub(t) < 60 {
            sys::warten(3);
        }
    }
    let mut p = Platte::neu(&n, pid);
    let mut start = sys::zeitzaehler();
    sys::maske(0x27);
    let mut erst = true;
    let mut seitlich = 0;
    // kam unter der Sperre: Das Glas zeigt noch das Sperrbild
    let mut verdeckt = niemand_da();
    let mut vorhin = 0;
    loop {
        match sys::warte_ereignis_max(10) {
            1 => {
                // erst jetzt gibt es das Fenster (vorher tat das nichts, und
                // die Meldung lag unter der App-Übersicht oder verschwand
                // hinter dem nächsten Fenster). Im Stil „KolibriOS“ bleibt es
                // wie früher: auf Ebene 0 färbt der Kern sie dunkel um.
                if core::mem::take(&mut erst) && !kern::thema::oldschool() {
                    sys::fensterebene(2, u32::MAX, 1);
                    sys::neuzeichnen(1);
                    p.fenster(&n);
                    p.malen(&n, 0.0);
                    sys::neuzeichnen(2);
                    p.wachsen(&n, true);
                } else {
                    p = p.neu_hier(&n, pid);
                }
                p.zeichnen(&n);
            }
            3 if sys::knopf_id() >> 8 == K_OEFFNEN => {
                platz_freigeben(pid);
                if !n.eigen {
                    UNGELESEN.store(UNGELESEN.load(Relaxed).saturating_sub(1), Relaxed);
                }
                ziel_oeffnen(&n.ziel);
                sys::ende();
            }
            // mit Ziel öffnet der Tipp; wegwischen nach links oder rechts
            6 if !n.ziel.is_empty() => {
                seitlich += sys::rollen().0;
                if seitlich.abs() > 30 {
                    break;
                }
            }
            6 if !n.klick_fest => {
                // Antippen im Fenster schliesst – auch ein kurzer Tipp, der
                // schon vorbei ist (Bit 8: gedrückt seit dem letzten Lesen)
                let tasten = sys::maus(3);
                let m = sys::maus(1);
                let (mx, my) = ((m >> 16) as i16 as i32, m as i16 as i32);
                if tasten & (1 | 1 << 8) != 0 && (0..p.l.2).contains(&mx) && (0..p.l.3).contains(&my) {
                    break;
                }
            }
            _ => {}
        }
        // Unter der Sperre oder bei dunklem Schirm sieht sie niemand: Die Zeit
        // läuft erst danach. Höchstens die zwei neusten warten so.
        if niemand_da() {
            if NUMMER.load(Relaxed).wrapping_sub(nr) & 0xF_FFFF >= 2 {
                platz_freigeben(pid);
                sys::ende();
            }
            start = sys::zeitzaehler();
            verdeckt = true;
        } else if verdeckt && !crate::sperre::laeuft() {
            // jetzt sieht sie jemand: mit dem Hintergrund von hier neu auf
            verdeckt = false;
            start = sys::zeitzaehler();
            p = p.neu_hier(&n, pid);
            p.wachsen(&n, true);
            p.zeichnen(&n);
        }
        // Ein Fenster ging unter ihr auf: von dessen Knöpfen weg
        if !kern::thema::oldschool() && !verdeckt && neben_die_knoepfe(p.l) < p.l.0 {
            p = p.neu_hier(&n, pid);
            p.zeichnen(&n);
        }
        // Unter ihr liegt jetzt (und schon eben) etwas anderes als das, was
        // durch ihr Glas scheint
        let jetzt = darunter(p.l);
        if core::mem::replace(&mut vorhin, jetzt) == jetzt && jetzt != p.unter && !verdeckt && !kern::thema::oldschool() {
            p.grund_neu();
            p.zeichnen(&n);
        }
        // Die Akkuwarnung bleibt, bis er geladen ist (siehe `shell::Akkuwacht`)
        let geladen = n.bleibt && n.ziel == "einstellungen battery" && (25..=100).contains(&crate::konfig::AKKU.load(Relaxed));
        if geladen || !n.bleibt && sys::zeitzaehler().wrapping_sub(start) >= ZU_NACH || einzeln && QUITTUNG.load(Relaxed) != pid {
            break;
        }
    }
    p.wachsen(&n, false);
    platz_freigeben(pid);
    sys::ende();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aufruf_wie_notify3() {
        let n = zerlegen("'Copied to clipboard!' -I");
        assert_eq!(n.zeilen, ["Copied to clipboard!"]);
        assert_eq!(n.symbol, Some('I'));
        assert!(!n.bleibt && !n.klick_fest && !n.titel);
        let n = zerlegen(r#""Titel\nZeile mit \"Zitat\" und \'x\'" -tcE"#);
        assert_eq!(n.zeilen, ["Titel", "Zeile mit \"Zitat\" und 'x'"]);
        assert!(n.titel && !n.bleibt && n.klick_fest);
        assert_eq!(n.symbol, Some('E'));
        // ohne Anführungszeichen: ganzer Text, keine Schalter
        assert_eq!(zerlegen("Hallo Welt").zeilen, ["Hallo Welt"]);
        // langer Text wird umbrochen, überlanges Wort hart
        let n = zerlegen("'eins zwei drei vier fünf sechs sieben acht neun zehn' -O");
        assert!(n.zeilen.len() == 2 && n.zeilen.iter().all(|z| z.chars().count() <= ZEICHEN), "{:?}", n.zeilen);
        let n = zerlegen(&format!("'{}'", "x".repeat(70)));
        assert_eq!(n.zeilen.iter().map(|z| z.chars().count()).collect::<Vec<_>>(), [29, 29, 12]);
        // in der Liste steht der Name an einem Stück
        let n = zerlegen("\"Datei empfangen\\nFamilienfoto_Weihnachten_2026_Bern.jpg\" -tD");
        assert_eq!(n.ganz, ("Datei empfangen".into(), "Familienfoto_Weihnachten_2026_Bern.jpg".into()));
        assert_eq!(zerlegen("eins\\nzwei").ganz, ("eins zwei".into(), String::new()));
        // -dc: ohne Steuerkanal bliebe die Meldung für immer → Antippen geht
        let n = zerlegen("'x' -dc");
        assert!(n.bleibt && !n.klick_fest);
        // Z107: Ziel hinter den Schaltern
        let n = zerlegen("\"Zeichnung > alles\" -tO >/rd/1/a b.png");
        assert_eq!((n.ziel.as_str(), n.titel, n.symbol), ("/rd/1/a b.png", true, Some('O')));
        assert_eq!(n.ganz.0, "Zeichnung > alles");
        assert!(zerlegen("a > b").ziel.is_empty(), "ohne Anführungszeichen keine Schalter");
    }
}
