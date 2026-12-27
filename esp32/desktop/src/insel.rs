//! Glas-Insel (Z85): Was im Hintergrund läuft – Musik, Radio, Timer,
//! Übertragung – steht als kleine Pille in der freien Mitte der Taskleiste.
//! Ein Tipp lässt sie zu einer Karte mit den Tasten wachsen.
//!
//! Zwei Programme: `@insel` ist die Pille (startet die Taskleiste, sobald
//! etwas läuft; endet von selbst), `@inselkarte` die Karte. Was ein Programm
//! gerade im Vordergrund zeigt, steht nicht noch einmal in der Pille. Nicht
//! im Stil „KolibriOS“.

use kern::ordnen::Ordnen;
use crate::shell::{LEISTE_H, bildschirm, starten};
use crate::klangbild::Klangbild;
use crate::ui::{self, Lage, Schrift, Zeichen};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use kern::glas::{Form, Formglas, Material, Unterlage};
use kern::glatt;
use kern::grafik::Zeichner;
use kern::sprache::t;
use kern::sys;
use kern::thema::Farben;

/// Eingeschaltet (Einstellungen, Personalisieren).
pub static AN: AtomicBool = AtomicBool::new(true);
/// Freie Mitte der Taskleiste (x0 << 16 | x1), schreibt die Taskleiste.
pub static FREI: AtomicU32 = AtomicU32::new(236 << 16 | 456);
/// Die Karte ist offen: die Pille macht ihr Platz.
static KARTE: AtomicBool = AtomicBool::new(false);
/// Lage der Pille (x << 16 | Breite): dort beginnt und endet die Karte.
static PILLE: AtomicU32 = AtomicU32::new(0);

const PILLE_H: i32 = 40;
/// So viel Platz hält die Taskleiste mindestens frei (samt Abstand).
pub const RESERVE: i32 = PILLE_H + 6;
const PILLE_BREIT: i32 = 176;
/// schmaler: nur das Symbol
const PILLE_TEXT: i32 = 96;
/// Oberkante der Pille im Fenster (wie die Kapseln der Taskleiste); links und
/// rechts bleibt gleich viel für den Schatten.
const OBEN: i32 = 4;

pub const K_OEFFNEN: u32 = 2;
/// Karte: K_ZEILE + Zeile × 10 + Taste (0 = Programm öffnen).
pub const K_ZEILE: u32 = 100;

/// Karte: Breite, Höhe einer Zeile, Luft oben und unten.
const KB: i32 = 344;
const ZEILE_H: i32 = 66;
const LUFT: i32 = 6;
/// Platz für den Schatten um die Karte.
const RAND: i32 = 10;
const KX: i32 = 320 - KB / 2;
/// Abstand der Karte zur Taskleiste.
const UNTEN: i32 = 4;
const TASTE: i32 = 42;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Art {
    Uebertragung,
    Timer,
    Musik,
    Radio,
}

impl Art {
    pub(crate) fn programm(self) -> &'static str {
        match self {
            Art::Uebertragung => "dateiserver",
            Art::Timer => "uhr",
            Art::Musik => "musik",
            Art::Radio => "radio",
        }
    }
}

/// Etwas, das gerade läuft.
#[derive(Clone, Debug, PartialEq)]
pub struct Taetigkeit {
    pub art: Art,
    pub titel: String,
    pub zeile: String,
    /// kurzer Text der Pille
    pub kurz: String,
    /// Fortschritt in Promille
    pub anteil: Option<i32>,
    pub laeuft: bool,
    /// Z137: Nummer des Covers (`musik::cover_klein`), 0 = keines
    pub cover: u32,
}

fn zeit(s: u32) -> String {
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// Dateiname ohne Endung – nur die der Musikdateien: ein sehr langer Name
/// kommt gekürzt an und endet irgendwo.
fn ohne_endung(n: &str) -> &str {
    match n.rsplit_once('.') {
        Some((a, _)) if !a.is_empty() && crate::musik::spielbar(n) => a,
        _ => n,
    }
}

/// Was läuft, das Wichtigste zuerst. `nur_hinten`: ohne das Programm im
/// Vordergrund (dort sieht man es schon).
pub fn taetigkeiten(nur_hinten: bool) -> Vec<Taetigkeit> {
    let mut aus = Vec::new();
    let programme = kern::liste();
    let vorn = if nur_hinten { sys::fenster_liste().into_iter().find(|f| f.aktiv && !f.minimiert && f.ebene == 0).map(|f| f.pid) } else { None };
    let da = |art: Art| programme.iter().any(|p| p.name == art.programm() && !p.endet && Some(p.pid) != vorn);
    if da(Art::Uebertragung)
        && let Some(u) = crate::dateiserver::uebertragung()
    {
        aus.push(Taetigkeit {
            art: Art::Uebertragung,
            kurz: format!("{} %", u.prozent),
            zeile: format!("{} {} %, {}", if u.hoch { t("Receiving", "Empfängt") } else { t("Sending", "Sendet") }, u.prozent, u.tempo),
            titel: u.name,
            anteil: Some(u.prozent as i32 * 10),
            laeuft: true,
            cover: 0,
        });
    }
    if da(Art::Timer)
        && let Some((rest, soll, laeuft)) = crate::uhr::timer_stand()
    {
        aus.push(Taetigkeit {
            art: Art::Timer,
            kurz: zeit(rest),
            titel: zeit(rest),
            zeile: if laeuft { format!("{} {}", t("Timer for", "Timer über"), zeit(soll)) } else { t("Timer paused", "Timer angehalten").into() },
            anteil: Some((rest * 1000 / soll.max(1)) as i32),
            laeuft,
            cover: 0,
        });
    }
    if da(Art::Musik) {
        let (titel, laeuft, sek) = crate::musik::zustand();
        if !titel.is_empty() {
            let gesamt = crate::musik::gesamt();
            // Titel und Interpret aus der Datei, sonst ihr Name
            let (name, interpret) = crate::musik::angezeigt();
            let titel = if name.is_empty() { crate::rss::darstellbar(ohne_endung(&titel)) } else { name };
            let dauer = if gesamt > 0 { format!("{} / {}", zeit(sek.min(gesamt)), zeit(gesamt)) } else { zeit(sek) };
            aus.push(Taetigkeit {
                art: Art::Musik,
                kurz: titel.clone(),
                titel,
                // (wie weit er ist, zeigt der Balken darunter)
                zeile: if interpret.is_empty() { dauer } else { interpret },
                anteil: (gesamt > 0).then(|| (sek.min(gesamt) * 1000 / gesamt) as i32),
                laeuft,
                cover: crate::musik::cover_nr(),
            });
        }
    }
    if da(Art::Radio) {
        let stand = crate::radio::stand();
        if let Some((name, wort)) = stand.split_once('|').filter(|(n, _)| !n.is_empty()) {
            let laeuft = wort != "aus" && !wort.starts_with("Fehler");
            let strom = crate::rss::darstellbar(&crate::radio::titel());
            let name = crate::rss::darstellbar(name);
            aus.push(Taetigkeit {
                art: Art::Radio,
                kurz: name.clone(),
                zeile: match wort {
                    "aus" => t("Paused", "Angehalten").into(),
                    "spielt" if strom.is_empty() => t("Internet radio", "Internetradio").into(),
                    "spielt" => strom,
                    w if w.starts_with("Fehler") => t("No connection", "Keine Verbindung").into(),
                    _ => t("Connecting...", "Verbinde...").into(),
                },
                titel: name,
                anteil: None,
                laeuft,
                cover: 0,
            });
        }
    }
    // Laufendes vor Angehaltenem, sonst in der Reihenfolge oben
    aus.ordnen_je(|a| !a.laeuft);
    aus
}

/// Musik oder Radio für den Sperrbildschirm: ohne laufende Zeit (er zeichnet
/// nur neu, wenn sich etwas ändert).
pub(crate) fn medien() -> Option<Taetigkeit> {
    let mut m = taetigkeiten(false).into_iter().find(|a| matches!(a.art, Art::Musik | Art::Radio))?;
    if m.art == Art::Musik {
        let (_, interpret) = crate::musik::angezeigt();
        m.zeile = match (m.laeuft, interpret.is_empty()) {
            (true, false) => interpret,
            (true, true) => t("Music", "Musik").into(),
            _ => t("Paused", "Angehalten").into(),
        };
    }
    m.anteil = None;
    Some(m)
}

/// Von der Taskleiste zweimal je Sekunde: startet die Pille, wenn etwas
/// läuft. Liefert, ob die Taskleiste Platz für sie frei halten soll.
pub(crate) fn pflegen() -> bool {
    if kern::thema::oldschool() || !AN.load(Relaxed) {
        return false;
    }
    if kern::liste().iter().any(|p| p.name == "@insel" && !p.endet) {
        return true;
    }
    let etwas = !taetigkeiten(false).is_empty();
    if etwas {
        KARTE.store(false, Relaxed);
        starten("@insel");
    }
    etwas
}

/// Lage der Pille im freien Bereich `a..b`: x und Breite. Möglichst mittig
/// um `mitte`; reicht es nicht für Text, nur ein Kreis.
fn pille_lage(a: i32, b: i32, text: i32, mitte: i32) -> (i32, i32) {
    let platz = b - a;
    // Schritte von 8 Punkten: sonst wackelt sie mit jeder Ziffer
    let will = ((44 + text + 16 + 7) / 8 * 8).clamp(PILLE_TEXT, PILLE_BREIT);
    let w = if platz >= PILLE_TEXT { will.min(platz) } else { PILLE_H };
    ((mitte - w / 2).min(b - w).max(a), w)
}

fn zeichen(a: &Taetigkeit) -> Zeichen {
    match a.art {
        Art::Uebertragung => Zeichen::Laden,
        Art::Timer => Zeichen::Uhr,
        _ if !a.laeuft => Zeichen::Pause,
        Art::Musik => Zeichen::Note,
        Art::Radio => Zeichen::Funk,
    }
}

/// Kommt aus dieser Tätigkeit gerade Ton?
fn klingt(a: &Taetigkeit) -> bool {
    a.laeuft && matches!(a.art, Art::Musik | Art::Radio)
}

/// Runde Marke mit dem Zeichen der Tätigkeit, mittig um (cx, cy); läuft Ton,
/// bewegt sich dort das Klangbild (Z96).
fn marke(z: &mut Zeichner<'_>, f: &Farben, cx: i32, cy: i32, d: i32, a: &Taetigkeit, klang: &Klangbild) {
    if a.laeuft {
        z.scheibe(cx, cy, d, kern::thema::akzent());
    } else {
        ui::z_schleier(z, (cx - d / 2, cy - d / 2, d, d), d / 2, f.fuellung);
    }
    if klingt(a) && klang.sichtbar() {
        klang.balken(z, cx, cy, d);
    } else {
        ui::z_zeichen(z, cx, cy, d * 5 / 8, zeichen(a), if a.laeuft { 0xFFFFFF } else { f.text });
    }
}

fn pille_malen(z: &mut Zeichner<'_>, f: &Farben, x: i32, y: i32, w: i32, alle: &[Taetigkeit], klang: &Klangbild) {
    let Some(a) = alle.first() else { return };
    let cy = y + PILLE_H / 2;
    // Fortschritt füllt die Pille von links
    if let Some(p) = a.anteil.filter(|_| w > PILLE_H) {
        let alt = z.clip;
        let bis = x + 38 + (w - 38) * p.clamp(0, 1000) / 1000;
        z.clip = alt.schnitt(kern::grafik::Clip { x0: z.ox + x, y0: alt.y0, x1: z.ox + bis, y1: alt.y1 });
        ui::z_schleier(z, (x + 1, y + 1, w - 2, PILLE_H - 2), PILLE_H / 2 - 1, (kern::thema::akzent(), if f.dunkel { 90 } else { 56 }));
        z.clip = alt;
    }
    marke(z, f, x + PILLE_H / 2, cy, 30, a, klang);
    if w > PILLE_H {
        // läuft noch etwas: kleine Marke am rechten Ende
        let ende = match alle.get(1).filter(|_| w >= PILLE_TEXT + 24) {
            Some(b) => {
                marke(z, f, x + w - 18, cy, 22, b, klang);
                w - 32
            }
            None => w - 12,
        };
        // (mittig: ein kurzer Text liesse sonst nur rechts Platz)
        ui::z_mitte(z, x + 42, cy, ende - 42, Schrift::KleinFett, &a.kurz, f.text);
    }
}

/// Die Pille in der Taskleiste.
pub fn dienst() {
    let eigen = kern::eigene_pid().unwrap_or(0);
    if kern::liste().iter().any(|p| p.name == "@insel" && p.pid != eigen && !p.endet) {
        return;
    }
    // Neuzeichnen (Bit 0) erst, wenn die Pille steht: das Ereignis erledigt nur
    // `sys::fenster` – ohne sichtbares Fenster käme es sonst endlos wieder.
    // Rollen (Bit 5, nur über der Pille): nach oben wischen zeigt die
    // App-Übersicht, wie überall auf der Leiste; ohne Fenster die Karte
    const STEHT: u32 = 0x4000_0025;
    const VERSTECKT: u32 = 0x4000_0024;
    sys::maske(VERSTECKT);
    let (_, h) = bildschirm();
    let y0 = h - LEISTE_H;
    // gezeichnet: Lage, Inhalt, Aussehen
    let mut gezeigt: Option<((i32, i32), Vec<Taetigkeit>, u32)> = None;
    let mut versteckt = false;
    let mut karte_seit = 0;
    let mut wisch = (0, 0u32);
    let mut klang = Klangbild::default();
    let mut nachgesehen = 0u32;
    loop {
        // Ton in der vorderen Marke: sie bewegt sich mit jedem Bild, nach dem
        // Rest sieht der Dienst fünfmal in der Sekunde
        let ton = !versteckt && gezeigt.as_ref().is_some_and(|(_, a, _)| klingt(&a[0]));
        let e = match KARTE.load(Relaxed) {
            true => sys::warte_ereignis_max(3),
            false if ton && Klangbild::an() => sys::warte_bild(),
            false => sys::warte_ereignis_max(20),
        };
        // (beim ersten Mal steht dort noch die Note)
        let da = klang.sichtbar();
        let vorher = klang.balken_hoehen(30);
        if e == 0 && ton && klang.schritt(true) {
            let (cx, cy) = (4 + PILLE_H / 2, OBEN + PILLE_H / 2);
            if !da {
                let f = crate::leiste::farben_hier(kern::glas::desktop().as_deref(), bildschirm().0, y0);
                sys::malen(|z| gezeigt.iter().for_each(|(_, a, _)| marke(z, f, cx, cy, 30, &a[0], &klang)));
            } else if klang.balken_hoehen(30) != vorher {
                sys::malen(|z| klang.balken_weiter(z, cx, cy, 30));
            }
            if sys::zeitzaehler().wrapping_sub(nachgesehen) < 20 {
                continue;
            }
        }
        nachgesehen = sys::zeitzaehler();
        let auf = match e {
            3 => sys::knopf_id() >> 8 == K_OEFFNEN,
            6 if crate::leiste::nach_oben_gewischt(&mut wisch) => {
                let fenster = !versteckt && !crate::leiste::programmfenster(eigen).is_empty();
                if fenster {
                    starten("@uebersicht");
                }
                !fenster
            }
            _ => false,
        };
        if auf && !versteckt && !KARTE.load(Relaxed) {
            // zuerst weg, dann die Karte: ihr Untergrund zeigt die Leiste
            KARTE.store(true, Relaxed);
            karte_seit = sys::zeitzaehler();
            sys::maske(VERSTECKT);
            sys::minimieren(1, eigen);
            versteckt = true;
            starten("@inselkarte");
        }
        // Karte weg, ohne sich abzumelden (beendet, kein Speicher)?
        if KARTE.load(Relaxed) && sys::zeitzaehler().wrapping_sub(karte_seit) > 30 && !kern::liste().iter().any(|p| p.name == "@inselkarte" && !p.endet) {
            KARTE.store(false, Relaxed);
        }
        let karte = KARTE.load(Relaxed);
        if kern::thema::oldschool() || !AN.load(Relaxed) || !karte && taetigkeiten(false).is_empty() {
            return;
        }
        let alle = if karte { Vec::new() } else { taetigkeiten(true) };
        let Some(erste) = alle.first() else {
            if gezeigt.is_some() && !versteckt {
                sys::maske(VERSTECKT);
                sys::minimieren(1, eigen);
                versteckt = true;
            }
            continue;
        };
        let v = FREI.load(Relaxed);
        let text = glatt::breite(Schrift::KleinFett, &erste.kurz) + if alle.len() > 1 { 20 } else { 0 };
        let lage = pille_lage((v >> 16) as i32, (v & 0xFFFF) as i32, text, 320);
        let aussehen = crate::leiste::aussehen_stand();
        let gleich = gezeigt.as_ref().is_some_and(|(l, a, s)| *l == lage && *s == aussehen && (a == &alle || lage.1 == PILLE_H && a[0].art == erste.art && a[0].laeuft == erste.laeuft));
        if e != 1 && gleich && !versteckt {
            continue;
        }
        let (x, w) = lage;
        PILLE.store((x as u32) << 16 | w as u32, Relaxed);
        let fw = w + 8;
        sys::neuzeichnen(1);
        if gezeigt.as_ref().is_some_and(|(alt, ..)| *alt != lage) {
            sys::fenster_bewegen(x - 4, y0, fw - 1, LEISTE_H - 1);
        }
        if gezeigt.is_none() {
            sys::fensterebene(2, u32::MAX, 1);
        }
        // (jedes Mal: erst das erledigt das Neuzeichnen-Ereignis)
        sys::fenster((x as u32 - 4) << 16 | (fw - 1) as u32, (y0 as u32) << 16 | (LEISTE_H - 1) as u32, 0x01_000000, 0, Some("@insel"));
        sys::maske(STEHT);
        let k = kern::glas::desktop();
        // (nicht in `malen`: `bildschirm` fragt die Fensterwelt)
        let f = crate::leiste::farben_hier(k.as_deref(), bildschirm().0, y0);
        sys::malen(|z| {
            let k = k.as_deref();
            match k {
                Some(k) => k.einsetzen(z, (0, 0, fw, LEISTE_H), (x - 4, y0)),
                None => z.fuellen565(0, 0, fw, LEISTE_H, kern::grafik::zu565(f.grund)),
            }
            ui::z_glas(z, (4, OBEN, w, PILLE_H), PILLE_H / 2, &f.leiste, k, (x - 4, y0), true);
            pille_malen(z, f, 4, OBEN, w, &alle, &klang);
        });
        drop(k);
        ui::ziel(K_OEFFNEN, (4, OBEN, w, PILLE_H));
        sys::neuzeichnen(2);
        if versteckt {
            sys::minimieren(3, eigen);
            versteckt = false;
        }
        gezeigt = Some((lage, alle, aussehen));
    }
}

// ------------------------------------------------------------------ Karte

/// Tasten einer Zeile, von links: Zeichen und Knopf des Programms.
pub(crate) fn tasten(a: &Taetigkeit) -> Vec<(Zeichen, u32)> {
    let halt = if a.laeuft { Zeichen::Pause } else { Zeichen::Start };
    match a.art {
        Art::Uebertragung => Vec::new(),
        Art::Timer => vec![(halt, crate::uhr::K_T_START), (Zeichen::Stopp, crate::uhr::K_T_ZURUECK)],
        Art::Musik => vec![(Zeichen::Voriger, crate::musik::K_ZURUECK), (halt, crate::musik::K_SPIELEN), (Zeichen::Naechster, crate::musik::K_NAECHSTER)],
        Art::Radio => vec![(Zeichen::Voriger, crate::radio::K_VORIGER), (halt, crate::radio::K_SPIELEN), (Zeichen::Naechster, crate::radio::K_NAECHSTER)],
    }
}

/// Lage der Taste `i` von `n` in der Zeile bei `y` (Karte ab x = 0).
fn taste_lage(y: i32, i: usize, n: usize) -> Lage {
    (KB - 12 - (n - i) as i32 * TASTE, y + (ZEILE_H - TASTE) / 2, TASTE, TASTE)
}

fn karte_hoehe(n: usize) -> i32 {
    n as i32 * ZEILE_H + 2 * LUFT
}

/// Ecken der Karte, Breite ihres Schattens
const ECKE: i32 = 26;
const SCHATTEN: i32 = 9;

/// Zwischen Pille und Karte: `s` 0 (Pille) bis 1 (Karte).
fn form(von: Lage, bis: Lage, s: f32) -> Lage {
    let m = |a: i32, b: i32| a + ((b - a) as f32 * s).round() as i32;
    (m(von.0, bis.0), m(von.1, bis.1), m(von.2, bis.2), m(von.3, bis.3))
}

/// Kleines Cover, mittig um (cx, cy).
pub(crate) fn cover_malen(z: &mut Zeichner<'_>, cx: i32, cy: i32) {
    const S: i32 = crate::musikinfo::SEITE_KLEIN;
    z.bild_rund(cx - S / 2, cy - S / 2, S, &crate::musik::cover_klein(), 9);
}

struct Karte {
    /// Fenster auf dem Bildschirm
    f: Lage,
    /// Höhe des Bildschirms
    sh: i32,
    /// dieselben Farben wie die Pille, aus der sie wächst
    farben: &'static kern::thema::Farben,
    k: Option<Unterlage>,
    /// ihr Glas, wenn es welches gibt (sonst eine feste Fläche) und Platz ist
    glas: Option<Formglas>,
    /// Lage der Pille im Fenster
    pille: Lage,
}

impl Karte {
    /// Platte der Karte mit `n` Zeilen im Fenster.
    fn platte(&self, n: usize) -> Lage {
        let h = karte_hoehe(n);
        (KX - self.f.0, self.sh - LEISTE_H - UNTEN - h - self.f.1, KB, h)
    }

    fn fenster(&self) {
        let (x, y, w, h) = self.f;
        sys::fenster((x as u32) << 16 | (w - 1) as u32, (y as u32) << 16 | (h - 1) as u32, 0x01_000000, 0, Some("@inselkarte"));
    }

    /// Die Fläche zwischen Pille und Karte (siehe [`form`]). `davor`: was im
    /// Bild davor zu sehen war, danach was es jetzt ist; `None` = noch nichts.
    fn platte_malen(&mut self, z: &mut Zeichner<'_>, (von, bis, s): (Lage, Lage, f32), davor: &mut Option<Form>) {
        let (fx, fy, fw, fh) = self.f;
        let k = self.k.as_deref();
        if davor.is_none() {
            match k {
                Some(k) => k.einsetzen(z, (0, 0, fw, fh), (fx, fy)),
                None => z.fuellen565(0, 0, fw, fh, kern::grafik::zu565(self.farben.grund)),
            }
        }
        let (Some(k), Some(glas)) = (k, &mut self.glas) else {
            let l = form(von, bis, s);
            return ui::z_platte(z, l, (l.3 / 2).min(ECKE), &Material { scharf: 0, ..self.farben.leiste }, self.k.as_deref(), (fx, fy));
        };
        // in Gerätepunkten: So gleitet jede Kante gleichmässig
        let neu = z.geraet(|_, u| {
            let [von, bis, (_, _, fw, fh)] = [von, bis, (0, 0, fw, fh)].map(|(x, y, w, h)| u.kasten(x, y, w, h));
            let l = form(von, bis, s);
            // Schatten wie bei [`ui::z_platte`]: Er läuft im Fenster ganz aus
            let unten = fh - l.1 - l.3;
            let versatz = (unten / 4).clamp(0, u.l(3));
            let n = (unten - versatz).min(l.1 + versatz).min(l.0).min(fw - l.0 - l.2).min(u.l(SCHATTEN));
            Form { l, r: (l.3 / 2).min(u.l(ECKE)), schatten: (n.max(0), versatz, ui::farben().schatten) }
        });
        glas.malen(z, &neu, davor.as_ref(), k, (fx, fy));
        *davor = Some(neu);
    }

    /// Bewegung zwischen Pille und Karte mit `n` Zeilen; `auf` = wächst.
    fn wachsen(&mut self, n: usize, auf: bool) {
        if !kern::fenster::BEWEGUNG.load(Relaxed) {
            return;
        }
        const DAUER_MS: u64 = 190;
        let ziel = self.platte(n.max(1));
        let (pille, mut davor) = (self.pille, None);
        let t0 = sys::zeit_ns();
        loop {
            let t = sys::bild_zeit().saturating_sub(t0) as f32 / (DAUER_MS * 1_000_000) as f32;
            if t >= 1.0 {
                break;
            }
            // schnell los, weich an
            let s = 1.0 - (1.0 - t) * (1.0 - t);
            sys::neuzeichnen(3);
            sys::malen(|z| self.platte_malen(z, (pille, ziel, if auf { s } else { 1.0 - s }), &mut davor));
            sys::neuzeichnen(2);
            sys::warten_bild();
        }
    }

    /// Marke der Zeile `i`; Musik mit Cover zeigt dieses.
    fn marke(&self, z: &mut Zeichner<'_>, n: usize, i: usize, a: &Taetigkeit, klang: &Klangbild) {
        let (px, py, _, _) = self.platte(n);
        let (cx, cy) = (px + 34, py + LUFT + i as i32 * ZEILE_H + ZEILE_H / 2);
        if a.cover == 0 {
            marke(z, self.farben, cx, cy, 40, a, klang);
        } else {
            cover_malen(z, cx, cy);
        }
    }

    fn zeichnen(&mut self, alle: &[Taetigkeit], klang: &Klangbild) {
        // (vorher: beim Malen ist die Fensterwelt gesperrt)
        let platte = self.platte(alle.len());
        let (px, py, _, _) = platte;
        sys::neuzeichnen(1);
        self.fenster();
        sys::malen(|z| self.platte_malen(z, (platte, platte, 1.0), &mut None));
        for (i, a) in alle.iter().enumerate() {
            let y = py + LUFT + i as i32 * ZEILE_H;
            let ta = tasten(a);
            let breit = ta.len() as i32 * TASTE;
            sys::malen(|z| {
                let f = self.farben;
                if i > 0 {
                    ui::z_linie(z, f, px + 20, y, KB - 40);
                }
                self.marke(z, alle.len(), i, a, klang);
                let (tx, platz) = (px + 64, KB - 64 - 20 - breit);
                let oben = if a.anteil.is_some() { 20 } else { 24 };
                ui::z_text(z, tx, y + oben, platz, Schrift::TextFett, &a.titel, f.text);
                ui::z_text(z, tx, y + oben + 18, platz, Schrift::Klein, &a.zeile, f.text2);
                if let Some(p) = a.anteil {
                    ui::z_balken(z, f, (tx, y + 52, platz, 4), p);
                }
                for (j, (was, _)) in ta.iter().enumerate() {
                    let (x, y, w, h) = taste_lage(y, j, ta.len());
                    ui::z_zeichen(z, px + x + w / 2, y + h / 2, 24, *was, f.text);
                }
            });
            for j in 0..ta.len() {
                let (x, y, w, h) = taste_lage(y, j, ta.len());
                ui::ziel(K_ZEILE + i as u32 * 10 + 1 + j as u32, (px + x, y, w, h));
            }
            ui::ziel(K_ZEILE + i as u32 * 10, (px + 8, y, KB - 24 - breit, ZEILE_H));
        }
        sys::neuzeichnen(2);
    }
}

/// Die aufgeklappte Karte.
pub fn karte() {
    let ende = || KARTE.store(false, Relaxed);
    let mut alle = taetigkeiten(true);
    if alle.is_empty() || kern::thema::oldschool() {
        return ende();
    }
    let platz = alle.len();
    let (w, h) = bildschirm();
    let v = PILLE.load(Relaxed);
    let (px, pw) = ((v >> 16) as i32, (v & 0xFFFF) as i32);
    let x0 = KX.min(px) - RAND;
    let x1 = (KX + KB).max(px + pw) + RAND;
    let y0 = h - LEISTE_H - UNTEN - karte_hoehe(platz) - RAND;
    let f = (x0, y0, x1 - x0, h - y0);
    sys::maske(0x25);
    sys::klappe();
    let farben = crate::leiste::farben_hier(kern::glas::desktop().as_deref(), w, h - LEISTE_H);
    let mut k = Karte { f, sh: h, farben, k: sys::unterlage(f.0, f.1, f.2, f.3, 12), glas: None, pille: (px - x0, h - LEISTE_H + OBEN - y0, pw, PILLE_H) };
    // Rand weich wie beim Startmenü: gespiegelte Namen der Symbole darunter
    // sähen wie ein Fehler aus
    let (kx, ky, kw, kh) = k.platte(platz);
    k.glas = kern::thema::klarheit(&farben.leiste).filter(|_| k.k.is_some()).and_then(|m| Formglas::neu(&m, (kx + f.0, ky + f.1, kw, kh), (ECKE, SCHATTEN), kern::mass::display()));
    sys::neuzeichnen(1);
    sys::fensterebene(2, u32::MAX, 1);
    k.fenster();
    let pille = k.pille;
    sys::malen(|z| k.platte_malen(z, (pille, pille, 0.0), &mut None));
    sys::neuzeichnen(2);
    k.wachsen(alle.len(), true);
    let mut klang = Klangbild::default();
    let mut nachgesehen = 0u32;
    k.zeichnen(&alle, &klang);
    let still = crate::uhr::KLINGELN.load(Relaxed) == 0;
    let zu = |k: &mut Karte, n: usize| {
        k.wachsen(n, false);
        // die Pille zeigt sich an derselben Stelle, dann geht die Karte
        ende();
        sys::warte_ereignis_max(6);
    };
    loop {
        let mut neu = false;
        let ton = alle.iter().position(|a| klingt(a) && a.cover == 0);
        let (da, vorher) = (klang.sichtbar(), klang.balken_hoehen(40));
        if let Some(i) = ton
            && klang.schritt(true)
            && !(da && klang.balken_hoehen(40) == vorher)
        {
            sys::neuzeichnen(3);
            let (px, py, _, _) = k.platte(alle.len());
            let (cx, cy) = (px + 34, py + LUFT + i as i32 * ZEILE_H + ZEILE_H / 2);
            sys::malen(|z| if da { klang.balken_weiter(z, cx, cy, 40) } else { k.marke(z, alle.len(), i, &alle[i], &klang) });
            sys::neuzeichnen(2);
        }
        let e = if ton.is_some() && Klangbild::an() { sys::warte_bild() } else { sys::warte_ereignis_max(10) };
        match e {
            0 if sys::zeitzaehler().wrapping_sub(nachgesehen) < 10 => continue,
            1 => neu = true,
            3 => {
                let id = sys::knopf_id() >> 8;
                if id >= K_ZEILE
                    && let Some(a) = alle.get(((id - K_ZEILE) / 10) as usize)
                {
                    match (id - K_ZEILE) % 10 {
                        // Zeile: das Programm nach vorn (es blendet ein, die
                        // Karte geht sofort – ihr Untergrund stimmt nicht mehr)
                        0 => {
                            crate::leiste::nach_vorn(a.art.programm());
                            return ende();
                        }
                        n => {
                            if let Some((_, knopf)) = tasten(a).get(n as usize - 1) {
                                kern::fenster::knopf_druecken(a.art.programm(), *knopf);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        nachgesehen = sys::zeitzaehler();
        // Druck neben die Karte (auch ein langer): zu
        if sys::maus(3) & 3 << 8 != 0 {
            let p = sys::maus(0);
            let (x, y) = ((p >> 16) as i32 - f.0, (p & 0xFFFF) as i32 - f.1);
            let (kx, ky, kw, kh) = k.platte(alle.len());
            if !(kx..kx + kw).contains(&x) || !(ky..ky + kh).contains(&y) {
                return zu(&mut k, alle.len());
            }
        }
        let mut jetzt = taetigkeiten(false);
        // (auch wenn es klingelt: Der erste Tipp auf „Stopp“ gälte sonst ihr)
        if still && crate::uhr::KLINGELN.load(Relaxed) != 0 || jetzt.is_empty() || kern::thema::oldschool() {
            return zu(&mut k, alle.len());
        }
        // Zeilen bleiben, wo sie sind (Pause ordnet nicht um); was neu dazu
        // kommt, hat hier keinen Platz
        jetzt.ordnen_je(|a| alle.iter().position(|b| b.art == a.art).unwrap_or(9));
        jetzt.truncate(platz);
        if neu || jetzt != alle {
            alle = jetzt;
            k.zeichnen(&alle, &klang);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pille_passt_in_die_luecke() {
        // viel Platz: mitten auf dem Bildschirm
        assert_eq!(pille_lage(150, 460, 60, 320), (260, 120));
        // langer Text: höchstens die volle Breite
        assert_eq!(pille_lage(150, 460, 400, 320).1, PILLE_BREIT);
        // rechts der Programme, links der Anzeige
        for a in (100..420).step_by(11) {
            let (x, w) = pille_lage(a, 462, 90, 320);
            assert!(x >= a && x + w <= 462, "{a}: {x} {w}");
        }
        // eng: nur der Kreis
        assert_eq!(pille_lage(412, 461, 90, 320).1, PILLE_H);
    }

    #[test]
    fn karte_liegt_ueber_der_leiste() {
        const { assert!(3 * ZEILE_H + 2 * LUFT + RAND + UNTEN + LEISTE_H < 360) };
        let (p, k) = ((100, 250, 120, 40), (10, 10, KB, 144));
        assert_eq!((form(p, k, 0.0), form(p, k, 1.0)), (p, k));
        // drei Tasten und der Text überlappen nicht
        assert!(taste_lage(0, 0, 3).0 >= 64 + (KB - 64 - 20 - 3 * TASTE));
    }

    #[test]
    fn zeiten_und_namen() {
        assert_eq!((zeit(65).as_str(), zeit(3725).as_str()), ("1:05", "1:02:05"));
        assert_eq!((ohne_endung("Lied.MP3"), ohne_endung(".mp3"), ohne_endung("01. Lied feat. X")), ("Lied", ".mp3", "01. Lied feat. X"));
    }
}
