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
use kern::sys;
use std::sync::Mutex;

/// Belegte Plätze (Prozess, Platz): mehrere Meldungen stehen untereinander.
/// Z18: mit der pid – Plätze von Meldungen, die es nicht mehr gibt (von
/// aussen beendet), werden beim nächsten Start frei. Vorher ein Bitfeld, das
/// nur zurückgesetzt wurde, wenn kein Meldungsfenster offen war: zwei
/// Meldungen kurz nacheinander lagen dann auf demselben Platz.
static PLAETZE: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());

/// Platz für die Meldung `pid` belegen (der kleinste freie).
///
/// Z71: Die Prozessliste erst unter der Sperre holen – sonst fehlt darin
/// eine Meldung, die ihren Platz gerade eben belegt hat, und verliert ihn
/// wieder. Beendete Meldungen stehen noch in der Liste, bis der Kern sie
/// aufräumt (`endet`): Ihr Platz ist frei, sonst rutschen neue Meldungen
/// immer tiefer und liegen am unteren Rand aufeinander.
fn platz_belegen(pid: u32) -> u32 {
    kern::kern_abschnitt(|| {
        let mut v = PLAETZE.lock().unwrap_or_else(|e| e.into_inner());
        let laufend: Vec<u32> = kern::liste().iter().filter(|p| p.name == "@notify" && !p.endet).map(|p| p.pid).collect();
        v.retain(|(p, _)| laufend.contains(p) && *p != pid);
        let frei = (0..).find(|n| !v.iter().any(|(_, k)| k == n)).unwrap_or(0);
        v.push((pid, frei));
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
}

fn merken(n: &Notiz) {
    let nr = NUMMER.load(Relaxed).wrapping_add(1) & 0xF_FFFF;
    let e = Eintrag { nr, zeit: kern::zeit::unix(), symbol: n.symbol, titel: n.ganz.0.clone(), text: n.ganz.1.clone(), ziel: n.ziel.clone() };
    kern::kern_abschnitt(|| {
        let mut v = VERLAUF.lock().unwrap_or_else(|e| e.into_inner());
        v.insert(0, e.clone());
        v.truncate(VERLAUF_MAX);
    });
    NUMMER.store(nr, Relaxed);
    if !n.eigen {
        UNGELESEN.fetch_add(1, Relaxed);
    }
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

fn platz_freigeben(pid: u32) {
    kern::kern_abschnitt(|| PLAETZE.lock().unwrap_or_else(|e| e.into_inner()).retain(|(p, _)| *p != pid));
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
    if let Some(seite) = ziel.strip_prefix("einstellungen ") {
        let _ = crate::einstellungen::oeffnen(seite);
    } else if let Some((ordner, name)) = ziel.rsplit_once('/') {
        let r = match crate::dateimanager::programm_fuer(name) {
            Some(p) => kern::datei::starten(&format!("/sys/{p}"), ziel),
            None => kern::datei::starten("/sys/dateimanager", ordner),
        };
        if r < 0 {
            sys::debug_text(&format!("Mitteilung: {ziel} nicht geöffnet ({r})"));
        }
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
    let _ = kern::datei::starten("/sys/@notify", &format!("\"{was}\\n{}\" -tqO >{pfad}", kolibri::dialog::weg_dorthin(pfad)));
}

/// Kurzer Hinweis, dass etwas geschehen ist; ein Tipp öffnet `ziel` (leer:
/// schliesst ihn nur).
pub fn erledigt(was: &str, ziel: &str) {
    let ziel = if ziel.is_empty() { String::new() } else { format!(" >{ziel}") };
    let _ = kern::datei::starten("/sys/@notify", &format!("\"{}\" -qO{ziel}", was.replace('"', "'")));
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
    k: Option<kern::glas::Kulisse>,
}

fn oeffnen_text() -> &'static str {
    kern::sprache::t("Open", "Öffnen")
}

impl Platte {
    fn neu(n: &Notiz, platz: u32) -> Platte {
        let alt = kern::thema::oldschool();
        let tx = text_x(n);
        let taste = if n.ziel.is_empty() || alt { 0 } else { kern::glatt::breite(Schrift::KleinFett, oeffnen_text()) + LUFT };
        let (zeilen, b) = if alt {
            (n.zeilen.iter().map(|s| (s.clone(), Schrift::Klein)).collect::<Vec<_>>(), BREITE)
        } else {
            // so breit wie der Text, höchstens BREITE
            let mut v = Vec::new();
            for (i, a) in n.absaetze.iter().filter(|a| !a.trim().is_empty()).enumerate() {
                let s = if i == 0 && n.titel { Schrift::KleinFett } else { Schrift::Klein };
                v.extend(kern::glatt::umbrechen(s, a, BREITE - tx - LUFT - taste).into_iter().map(|z| (z, s)));
            }
            let b = v.iter().map(|(z, s)| kern::glatt::breite(*s, z)).max().unwrap_or(0);
            (v, (tx + b + LUFT + taste).clamp(2 * KREIS, BREITE))
        };
        let h = (26 + zeilen.len() as i32 * ZEILE).clamp(KREIS, 4 * PLATZ_H);
        let (sw, sh) = bildschirm();
        let l = (sw - b - 8, (8 + platz as i32 * PLATZ_H).min(sh - LEISTE_H - h).max(0), b, h);
        Platte { l, zeilen, taste, k: if alt { None } else { sys::unterlage(l.0, l.1, b, h, 14) } }
    }

    /// Fenster anlegen: nur der Bereich, gezeichnet wird alles selbst.
    fn fenster(&self, n: &Notiz) {
        let (x, y, b, h) = self.l;
        sys::fenster((x as u32) << 16 | (b - 1) as u32, (y as u32) << 16 | (h - 1) as u32, 0x01 << 24, 0, None);
        // Titel mit dem Text (für Tests und den Task-Manager); „@“ hält die
        // Meldung aus der Taskleiste
        sys::titel(&format!("@notify: {}", n.zeilen.join(" ")));
    }

    /// Glasplatte, vom rechten Rand her `w` breit; das Zeichen fährt links mit.
    fn malen(&self, n: &Notiz, w: i32) {
        let (x, y, b, h) = self.l;
        let f = ui::farben();
        let k = self.k.as_ref();
        sys::malen(|z| {
            match k {
                Some(k) => k.einsetzen(z, (0, 0, b, h), (x, y)),
                None => z.fuellen565(0, 0, b, h, kern::grafik::zu565(f.grund)),
            }
            let links = b - w;
            ui::z_glas(z, (links, 0, w, h), 20.min(w / 2), &f.feld, k, (x, y), false);
            if let Some(s) = n.symbol {
                let (farbe, zeichen) = symbol(s);
                ui::z_schleier(z, (links + 12, 12, 32, 32), 16, (farbe, 256));
                ui::z_zeichen(z, links + 28, 28, 20, zeichen, 0xFFFFFF);
            }
            let alt = z.clip;
            z.clip = alt.schnitt(kern::grafik::Clip { x0: alt.x0, y0: alt.y0, x1: z.ox + b - 10, y1: alt.y1 });
            // eine Zeile steht mittig neben dem Symbol
            let oben = (h - self.zeilen.len() as i32 * ZEILE) / 2 + ZEILE / 2;
            for (i, (s, stil)) in self.zeilen.iter().enumerate() {
                // (auch ein Titel über zwei Zeilen bleibt ein Titel)
                let farbe = if n.titel && !matches!(stil, Schrift::KleinFett) { f.text2 } else { f.text };
                ui::z_text(z, links + text_x(n), oben + i as i32 * ZEILE, BREITE, *stil, s, farbe);
            }
            if self.taste > 0 {
                ui::z_text(z, links + b - self.taste, h / 2, BREITE, Schrift::KleinFett, oeffnen_text(), kern::thema::akzent_text());
            }
            z.clip = alt;
        });
    }

    fn zeichnen(&self, n: &Notiz) {
        let (_, _, b, h) = self.l;
        sys::neuzeichnen(1);
        self.fenster(n);
        if kern::thema::oldschool() {
            crate::alt::notiz_zeichnen(&n.zeilen, n.titel, n.symbol, b, h);
        } else {
            self.malen(n, b);
        }
        if !n.ziel.is_empty() {
            ui::ziel(K_OEFFNEN, (0, 0, b, h));
        }
        sys::neuzeichnen(2);
    }

    /// Wächst aus dem Kreis um das Zeichen nach links auf bzw. zurück.
    fn wachsen(&self, n: &Notiz, auf: bool) {
        if !kern::fenster::BEWEGUNG.load(Relaxed) || kern::thema::oldschool() {
            return;
        }
        const DAUER_MS: u64 = 200;
        let t0 = sys::zeit_ns();
        loop {
            let ms = (sys::zeit_ns() - t0) / 1_000_000;
            if ms >= DAUER_MS {
                break;
            }
            // schnell los, weich an
            let rest = 256 - (ms * 256 / DAUER_MS) as i32;
            let s = 256 - rest * rest / 256;
            sys::neuzeichnen(3);
            self.malen(n, KREIS + (self.l.2 - KREIS) * if auf { s } else { 256 - s } / 256);
            sys::neuzeichnen(2);
            sys::warten(1);
        }
    }
}

/// Höhe einer Zeile Text und Breite der Platte, wenn sie nur das Zeichen zeigt.
const KREIS: i32 = 56;

fn text_x(n: &Notiz) -> i32 {
    if n.symbol.is_some() { 54 } else { LUFT }
}

/// Programm „@notify“ (Parameter wie notify3).
pub fn programm() {
    let mut n = zerlegen(&kern::argumente());
    if n.zeilen.iter().all(|z| z.trim().is_empty()) {
        sys::ende();
    }
    merken(&n);
    if !n.eigen {
        crate::toene::hinweis();
    }
    // Im Stil „KolibriOS“ schliesst ein Tipp wie früher nur; allein der
    // Hinweis auf die anderen Stile führt in die Einstellungen
    if kern::thema::oldschool() && !n.ziel.starts_with("einstellungen ") {
        n.ziel.clear();
    }
    let pid = kern::eigene_pid().unwrap_or(0);
    let p = Platte::neu(&n, platz_belegen(pid));
    let start = sys::zeitzaehler();
    sys::maske(0x27);
    let mut erst = true;
    let mut seitlich = 0;
    loop {
        match sys::warte_ereignis_max(10) {
            1 => {
                // erst jetzt gibt es das Fenster (vorher tat das nichts, und
                // die Meldung lag unter der App-Übersicht oder verschwand
                // hinter dem nächsten Fenster). Im Stil „KolibriOS“ bleibt es
                // wie früher: auf Ebene 0 färbt der Kern sie dunkel um.
                if core::mem::take(&mut erst) && !kern::thema::oldschool() {
                    sys::neuzeichnen(1);
                    p.fenster(&n);
                    p.malen(&n, KREIS);
                    sys::neuzeichnen(2);
                    sys::fensterebene(2, u32::MAX, 1);
                    p.wachsen(&n, true);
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
        if !n.bleibt && sys::zeitzaehler().wrapping_sub(start) >= ZU_NACH {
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
