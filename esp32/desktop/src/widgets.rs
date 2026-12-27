//! Z50: Widgets auf dem Desktop – Glaskacheln (Z81) im Raster der Symbole:
//! Uhr mit Datum, Wetter (letzter Abruf, alle 30 min neu), Akku, der
//! nächste Wecker, der nächste Termin (Z89), das Monatsblatt (Z92), eine Notiz
//! und ein Foto (Z103), Musik und Radio mit Tasten (Z144), diese fünf nicht
//! im Stil „KolibriOS“. `@icon` zeichnet eine Kachel neu, sobald sich ihr Inhalt
//! ändert (jede Minute die Uhr). Antippen öffnet das passende Programm.
//! Welche Kacheln sichtbar sind, steht in den Einstellungen (Personalisieren).

use core::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering::Relaxed};
use crate::ui::{self, Schrift, Zeichen};
use kern::glas::Kulisse;
use kern::grafik::Zeichner;
use kern::sprache::t;
use kern::thema::Farben;
use std::sync::Mutex;

/// Breite einer Kachel (zwei Zellen des Rasters).
pub const BREITE: i32 = 196;
/// Eckradius einer Kachel.
pub const RUND: i32 = 22;
/// So viel bleibt zwischen Temperatur und Wetterlage frei.
const LUFT: i32 = 4;
/// Abstand zum Rand und zwischen den Kacheln.
pub const RAND: i32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kachel {
    Uhr,
    Wetter,
    Akku,
    Wecker,
    Termin,
    /// Z92: Monatsblatt, zwei Zeilen hoch (nicht im Stil „KolibriOS“)
    Monat,
    /// Z103: zuletzt benutzte Notiz, zwei Zeilen hoch
    Notiz,
    /// Z103: Foto von der SD-Karte, zwei Zeilen hoch
    Foto,
    /// Z144: Musik oder Radio mit Cover und Tasten, zwei Zeilen hoch
    Musik,
}

pub const ALLE: [Kachel; 9] = [Kachel::Uhr, Kachel::Wetter, Kachel::Akku, Kachel::Wecker, Kachel::Termin, Kachel::Monat, Kachel::Notiz, Kachel::Foto, Kachel::Musik];
/// Reihenfolge auf dem Desktop: Was hinten steht, fällt zuerst weg, wenn
/// nicht alles passt – die grossen schaltet man selbst ein, also vorn.
const ORDNUNG: [Kachel; 9] = [Kachel::Uhr, Kachel::Monat, Kachel::Notiz, Kachel::Foto, Kachel::Musik, Kachel::Wetter, Kachel::Akku, Kachel::Wecker, Kachel::Termin];
/// So viele der ersten gibt es im Stil „KolibriOS“.
pub const ALLE_ALT: usize = 4;

/// Was die Einstellungen anbieten, mit der Stelle in [`ALLE`]: den Akku nur,
/// wenn das Gerät seinen Stand kennt, sonst schaltete man etwas ein, das nie
/// erscheint.
pub fn angeboten() -> impl Iterator<Item = (usize, Kachel)> {
    let n = if kern::thema::oldschool() { ALLE_ALT } else { ALLE.len() };
    let akku = crate::konfig::AKKU.load(Relaxed) <= 100;
    ALLE.into_iter().take(n).enumerate().filter(move |k| k.1 != Kachel::Akku || akku)
}

impl Kachel {
    pub fn bit(self) -> u16 {
        1 << ALLE.iter().position(|&k| k == self).unwrap_or(0)
    }

    pub fn name(self) -> &'static str {
        match self {
            Kachel::Uhr => t("Clock", "Uhr"),
            Kachel::Wetter => t("Weather", "Wetter"),
            Kachel::Akku => t("Battery", "Akku"),
            Kachel::Wecker => t("Alarm", "Wecker"),
            Kachel::Termin => t("Next appointment", "Nächster Termin"),
            Kachel::Monat => t("Month (large)", "Monat (gross)"),
            Kachel::Notiz => t("Note (large)", "Notiz (gross)"),
            Kachel::Foto => t("Photo (large)", "Foto (gross)"),
            Kachel::Musik => t("Music and radio (large)", "Musik und Radio (gross)"),
        }
    }

    /// Höhe in Zeilen des Rasters.
    pub fn zeilen(self) -> i32 {
        if matches!(self, Kachel::Monat | Kachel::Notiz | Kachel::Foto | Kachel::Musik) { 2 } else { 1 }
    }

    /// Programm (und Argument), das ein Tipp auf die Kachel öffnet.
    pub fn programm(self) -> (&'static str, &'static str) {
        match self {
            Kachel::Uhr | Kachel::Wecker => ("uhr", ""),
            Kachel::Wetter => ("wetter", ""),
            Kachel::Akku => ("einstellungen", "battery"),
            Kachel::Termin | Kachel::Monat => ("kalender", ""),
            Kachel::Notiz => ("notizen", ""),
            Kachel::Foto => ("bildbetrachter", ""),
            Kachel::Musik => ("musik", ""),
        }
    }

    /// Was die Kachel aus dem Stand zeigt – ändert es sich, muss sie neu.
    pub fn inhalt(self, s: &Stand) -> (Option<i64>, String) {
        match self {
            Kachel::Uhr => (s.minute, String::new()),
            // der Stand altert, und ohne Daten zählt, ob WLAN da ist
            Kachel::Wetter => {
                let w = s.wetter.as_ref().map(|w| w.alt(s.minute)).unwrap_or_else(|| (None, kern::wlan::verbunden_mit().is_some()));
                (None, format!("{:?}{:?}{w:?}", s.ort, s.wetter))
            }
            Kachel::Akku => (s.akku.map(i64::from), String::new()),
            // „heute“ oder „morgen“ hängt an der Uhrzeit
            Kachel::Wecker => (s.schlummert.or(s.wecker).map(i64::from), wecker_kopf(s)),
            Kachel::Termin => (None, format!("{:?}", s.termin)),
            Kachel::Monat => (s.monat.map(|m| m.0), s.monat.map_or(String::new(), |m| m.1.to_string())),
            Kachel::Notiz => (None, format!("{:?}", s.notiz)),
            Kachel::Foto => (Some(i64::from(s.foto.nummer)), s.foto.leer.to_string()),
            Kachel::Musik => (None, format!("{:?}", s.musik)),
        }
    }
}

/// Wann klingelt der Wecker: heute, morgen oder an welchem Tag?
fn wecker_tag(s: &Stand) -> String {
    let naechstes = s.minute.zip(s.wecker).and_then(|(l, w)| Some((l / 60, crate::uhr::naechstes(l / 60, w, s.wecker_tage)?)));
    naechstes.map_or(String::new(), |(jetzt, dann)| crate::uhr::tag_text(jetzt, dann))
}

/// Über der Zeit; schlummert der Wecker, gilt die, bis zu der er schlummert.
fn wecker_kopf(s: &Stand) -> String {
    match s.schlummert {
        Some(_) => t("Snoozing until", "Schlummert bis").into(),
        None => format!("{} {}", t("Alarm", "Wecker"), wecker_tag(s)),
    }
}

/// Höhe einer Kachel (eine Zeile des Rasters mit Luft).
pub const HOEHE: i32 = 72;

/// Eingeschaltete Kacheln (Bits nach [`Kachel::bit`]); Standard am Board:
/// alle. Auf dem PC (Tests) aus – sie zeigten die echte Uhrzeit in jedem
/// Desktop-Bild; der Widget-Test schaltet sie selbst ein.
pub static AN: AtomicU16 = AtomicU16::new(if cfg!(target_os = "espidf") { 0x1F } else { 0 });

/// Kurzform des letzten Wetterabrufs (für die Kachel und den Neustart).
#[derive(Clone, Debug, PartialEq)]
pub struct WetterKurz {
    pub temp: f64,
    pub code: u32,
    /// Uhrzeit der Messung („14:30“), falls bekannt.
    pub stand: String,
    /// Z128: am Ort ist es dunkel (Mond statt Sonne)
    pub nacht: bool,
    /// Wann abgerufen (Unix-Sekunden, 0 = unbekannt)
    pub um: u32,
}

impl WetterKurz {
    /// Alter in Minuten zur Ortszeit `jetzt` (Sekunden seit 1970).
    fn alter(&self, jetzt: Option<i64>) -> i64 {
        jetzt.map_or(0, |j| (j - kern::zeit::lokal(i64::from(self.um))).div_euclid(60))
    }

    /// Von wann er ist, wenn er nicht mehr als Wetter von jetzt gilt; grau?
    fn alt(&self, jetzt: Option<i64>) -> (Option<String>, bool) {
        (jetzt.filter(|_| !self.frisch(jetzt)).map(|j| von_wann(self.um, j)), self.alter(jetzt) >= 24 * 60)
    }

    /// Gilt der Stand noch als Wetter von jetzt?
    pub fn frisch(&self, jetzt: Option<i64>) -> bool {
        self.alter(jetzt) < 3 * 60
    }
}

/// Von wann ein alter Wert ist: „von 14:30“, „von gestern“, „vom 22.12.“.
fn von_wann(um: u32, jetzt: i64) -> String {
    let l = kern::zeit::lokal(i64::from(um));
    let tag = l.div_euclid(86_400);
    let (_, m, d) = kern::zeit::datum_aus_tagen(tag);
    match jetzt.div_euclid(86_400) - tag {
        _ if um == 0 => t("outdated", "veraltet").into(),
        0 => format!("{} {:02}:{:02}", t("from", "von"), l.rem_euclid(86_400) / 3600, l.rem_euclid(3600) / 60),
        1 => t("from yesterday", "von gestern").into(),
        _ => format!("{} {d:02}.{m:02}.", t("from", "vom")),
    }
}

static WETTER: Mutex<Option<WetterKurz>> = Mutex::new(None);
/// Name des Wetter-Orts (`None` = keiner gewählt); `ORT_GELESEN` = schon
/// aus der Konfiguration geholt (nicht jede Sekunde die Datei lesen).
static ORT: Mutex<Option<String>> = Mutex::new(None);
static ORT_GELESEN: AtomicBool = AtomicBool::new(false);
static WETTER_GELESEN: AtomicBool = AtomicBool::new(false);
/// Unix-Sekunden des nächsten Wetterabrufs der Kachel (0 = sofort, wenn
/// WLAN da ist). 32 Bit: RISC-V-32 hat keine 64-Bit-Atomics.
static NAECHSTER_ABRUF: AtomicU32 = AtomicU32::new(0);

const SCHLUESSEL_WETTER: &str = "widget_weather";

/// Text für die Konfiguration („temp;code;stand;n;um“, n nur nachts).
pub fn wetter_text(w: &WetterKurz) -> String {
    format!("{:.1};{};{};{};{}", w.temp, w.code, w.stand, if w.nacht { "n" } else { "" }, w.um)
}

pub fn wetter_aus_text(s: &str) -> Option<WetterKurz> {
    let mut t = s.trim().splitn(5, ';');
    let temp = kern::zahl::lesen(t.next()?)?;
    let code = t.next()?.parse().ok()?;
    let stand = t.next().unwrap_or("").chars().take(5).collect();
    let nacht = t.next() == Some("n");
    Some(WetterKurz { temp, code, stand, nacht, um: t.next().and_then(|u| u.parse().ok()).unwrap_or(0) })
}

/// Neuer Wetterstand (aus der Wetter-App oder dem Abruf der Kachel):
/// merken und für den nächsten Start speichern.
pub fn wetter_merken(w: &crate::wetter::Wetter) {
    let k = WetterKurz { temp: w.temp, code: w.code, stand: w.stand.clone().unwrap_or_default(), nacht: w.nacht, um: kern::zeit::unix().max(0) as u32 };
    crate::konfig::widget_speichern(SCHLUESSEL_WETTER, &wetter_text(&k));
    setzen(&WETTER, Some(k));
    WETTER_GELESEN.store(true, Relaxed);
}

/// Wetterstand ohne Abruf setzen (Tests).
pub fn wetter_setzen_test(temp: f64, code: u32) {
    setzen(&WETTER, Some(WetterKurz { temp, code, stand: "07:00".into(), nacht: false, um: kern::zeit::unix().max(0) as u32 }));
    WETTER_GELESEN.store(true, Relaxed);
}

/// Gemeinsamen Wert setzen: Kopie und Sperre im Kern-Abschnitt (System-
/// Heap). Ein `String` aus dem Heap eines Programms (Wetter-App) zeigte
/// nach dessen Ende in freigegebenen Speicher (Review Z51, wie `Textmerker`).
pub(crate) fn setzen<T: Clone>(m: &Mutex<Option<T>>, v: Option<T>) {
    kern::kern_abschnitt(|| *m.lock().unwrap_or_else(|e| e.into_inner()) = v.clone());
}

/// Kopie im Heap des Aufrufers (wie `konfig::hintergrund`).
pub(crate) fn holen<T: Clone>(m: &Mutex<Option<T>>) -> Option<T> {
    crate::shell::sperre_vorbereiten(m);
    kern::geschuetzt(|| m.lock().unwrap_or_else(|e| e.into_inner()).clone())
}

/// Der Wetter-Ort hat sich geändert (Wetter-App): Name neu lesen, alter
/// Wetterstand gilt nicht mehr, gleich neu abrufen.
pub fn ort_geaendert() {
    ORT_GELESEN.store(false, Relaxed);
    setzen(&WETTER, None);
    WETTER_GELESEN.store(true, Relaxed);
    NAECHSTER_ABRUF.store(0, Relaxed);
}

fn ort() -> Option<String> {
    if !ORT_GELESEN.swap(true, Relaxed) {
        setzen(&ORT, crate::konfig::wetter_ort().map(|o| o.name));
    }
    holen(&ORT)
}

/// Nur die Stadt: „Zürich, Kanton Zürich, Schweiz“ passt in keine Kachel.
fn stadt(ort: &str) -> &str {
    ort.split(',').next().unwrap_or(ort).trim()
}

fn wetter() -> Option<WetterKurz> {
    if !WETTER_GELESEN.swap(true, Relaxed) {
        let w = crate::konfig::widget_lesen(SCHLUESSEL_WETTER).and_then(|s| wetter_aus_text(&s));
        setzen(&WETTER, w);
    }
    holen(&WETTER)
}

/// Alles, was die Kacheln zeigen – ändert er sich, zeichnet `@icon` neu.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Stand {
    pub an: u16,
    /// Ortszeit auf die Minute (Sekunden seit 1970), `None` = Uhr nicht gestellt.
    pub minute: Option<i64>,
    pub ort: Option<String>,
    pub wetter: Option<WetterKurz>,
    pub akku: Option<u8>,
    /// Weckzeit (Minute des Tages), nur wenn der Wecker an ist.
    pub wecker: Option<u32>,
    /// Z133: an welchen Tagen (`konfig::WECKER_TAGE`)
    pub wecker_tage: u8,
    /// Bis zu dieser Minute des Tages schlummert er
    pub schlummert: Option<u32>,
    /// Nächster Termin heute oder morgen.
    pub termin: Option<TerminKurz>,
    /// Monatsblatt: heute (Tage seit 1970), Tage mit Terminen (Bit 0 = der 1.)
    pub monat: Option<(i64, u32)>,
    pub notiz: Option<crate::notizkachel::NotizKurz>,
    pub foto: crate::fotorahmen::KachelStand,
    /// Was spielt oder angehalten ist
    pub musik: Option<crate::insel::Taetigkeit>,
}

/// Termin für die Kachel.
#[derive(Clone, Debug, PartialEq)]
pub struct TerminKurz {
    pub morgen: bool,
    pub zeit: String,
    pub titel: String,
}

static TERMIN: Mutex<Option<TerminKurz>> = Mutex::new(None);
/// Für welche Minute und welchen Stand der Datei [`TERMIN`] gilt.
static TERMIN_FUER: (AtomicU32, AtomicU32) = (AtomicU32::new(0), AtomicU32::new(u32::MAX));

/// Nächster Termin für die lokale Minute `jetzt` (seit 1970); die Datei wird
/// nur einmal je Minute gelesen, und nach jeder Änderung.
fn termin(jetzt: i64) -> Option<TerminKurz> {
    let fuer = (jetzt as u32, crate::termine::GEAENDERT.load(Relaxed));
    if (TERMIN_FUER.0.load(Relaxed), TERMIN_FUER.1.load(Relaxed)) != fuer {
        TERMIN_FUER.0.store(fuer.0, Relaxed);
        TERMIN_FUER.1.store(fuer.1, Relaxed);
        let v = crate::termine::alle();
        setzen(&TERMIN, crate::termine::naechster(&v, jetzt).map(|t| TerminKurz { morgen: t.tag > jetzt.div_euclid(1440), zeit: t.zeit_text(), titel: t.titel.clone() }));
    }
    holen(&TERMIN)
}

/// Tage mit Terminen im Monat von `heute`; die Datei wird nur an einem neuen
/// Tag und nach jeder Änderung gelesen.
static MONAT: AtomicU32 = AtomicU32::new(0);
static MONAT_FUER: (AtomicU32, AtomicU32) = (AtomicU32::new(0), AtomicU32::new(u32::MAX));

fn monat(heute: i64) -> (i64, u32) {
    let fuer = (heute as u32, crate::termine::GEAENDERT.load(Relaxed));
    if (MONAT_FUER.0.load(Relaxed), MONAT_FUER.1.load(Relaxed)) != fuer {
        MONAT_FUER.0.store(fuer.0, Relaxed);
        MONAT_FUER.1.store(fuer.1, Relaxed);
        let (j, m, _) = kern::zeit::datum_aus_tagen(heute);
        let erster = kern::zeit::tage_aus_datum(j, m, 1);
        let bits = crate::termine::alle().iter().map(|t| t.tag - erster).filter(|d| (0..i64::from(crate::kalender::tage_im_monat(j, m))).contains(d)).fold(0, |b, d| b | 1u32 << d);
        MONAT.store(bits, Relaxed);
    }
    (heute, MONAT.load(Relaxed))
}

impl Stand {
    /// Weckzeit für den Sperrbildschirm: nur, wenn er in den nächsten 24
    /// Stunden klingelt (oder die Uhr nicht gestellt ist); schlummert er,
    /// wann er wieder klingelt.
    pub fn wecker_bald(&self) -> Option<u32> {
        if self.schlummert.is_some() {
            return self.schlummert;
        }
        let w = self.wecker?;
        let Some(jetzt) = self.minute.map(|l| l / 60) else { return Some(w) };
        crate::uhr::naechstes(jetzt, w, self.wecker_tage).filter(|n| n - jetzt <= 1440).map(|_| w)
    }

    /// Welche Kacheln zu sehen sind.
    pub fn sichtbar(&self) -> Vec<Kachel> {
        kacheln(self, 0, 1 << 20).into_iter().map(|k| k.0).collect()
    }
}

pub fn stand() -> Stand {
    let unix = kern::zeit::unix();
    let akku = crate::konfig::AKKU.load(Relaxed);
    let w = crate::konfig::WECKER.load(Relaxed);
    let an = AN.load(Relaxed);
    let minute = (unix >= crate::konfig::UHR_GUELTIG_AB).then(|| kern::zeit::lokal(unix).div_euclid(60) * 60);
    let neu = |k: Kachel| an & k.bit() != 0 && !kern::thema::oldschool();
    Stand {
        an,
        minute,
        ort: ort(),
        wetter: wetter(),
        akku: (akku <= 100).then_some(akku),
        wecker: (w & 1 << 16 != 0).then_some(w & 0xFFFF),
        wecker_tage: crate::konfig::WECKER_TAGE.load(Relaxed),
        schlummert: crate::uhr::schlummer_lokal().map(|m| m.rem_euclid(1440) as u32),
        termin: minute.filter(|_| neu(Kachel::Termin)).and_then(|m| termin(m / 60)),
        monat: minute.filter(|_| neu(Kachel::Monat)).map(|m| monat(m.div_euclid(86_400))),
        notiz: neu(Kachel::Notiz).then(|| crate::notizkachel::kurz(unix.div_euclid(60) as u32)).flatten(),
        foto: if neu(Kachel::Foto) { crate::fotorahmen::kachel_stand() } else { Default::default() },
        musik: neu(Kachel::Musik).then(crate::insel::medien).flatten(),
    }
}

/// Sichtbare Kacheln mit Lage (y, Höhe) ab `y0`: Akku nur, wenn die
/// Firmware misst; Wecker nur, wenn er an ist; Termin nur, wenn heute oder
/// morgen einer ansteht. Was unten nicht mehr in
/// `hoehe` passt, fällt weg.
pub fn kacheln(s: &Stand, y0: i32, hoehe: i32) -> Vec<(Kachel, i32, i32)> {
    let mut v = Vec::new();
    let mut y = y0;
    for k in ORDNUNG {
        let da = s.an & k.bit() != 0
            && match k {
                Kachel::Akku => s.akku.is_some(),
                Kachel::Wecker => s.schlummert.or(s.wecker).is_some(),
                Kachel::Termin => s.termin.is_some(),
                Kachel::Monat => s.monat.is_some(),
                Kachel::Notiz | Kachel::Foto | Kachel::Musik => !kern::thema::oldschool(),
                _ => true,
            };
        let h = k.zeilen() * (HOEHE + RAND) - RAND;
        if da && y + h <= y0 + hoehe {
            v.push((k, y, h));
            y += h + RAND;
        }
    }
    v
}

const WOCHENTAGE: [(&str, &str); 7] = [
    ("Sunday", "Sonntag"),
    ("Monday", "Montag"),
    ("Tuesday", "Dienstag"),
    ("Wednesday", "Mittwoch"),
    ("Thursday", "Donnerstag"),
    ("Friday", "Freitag"),
    ("Saturday", "Samstag"),
];

/// „Sonntag, 20.12.“ / „Sunday, Dec 20“ (passt in die Kachel).
pub fn datum_text(lokal: i64) -> String {
    let tage = lokal.div_euclid(86_400);
    let (_, m, d) = kern::zeit::datum_aus_tagen(tage);
    let (we, wd) = WOCHENTAGE[kern::zeit::wochentag(tage) as usize % 7];
    let (me, _) = crate::kalender::MONATE[(m as usize).clamp(1, 12) - 1];
    if kern::sprache::aktuell() == kern::sprache::Sprache::Deutsch {
        format!("{wd}, {d}.{m}.")
    } else {
        format!("{we}, {} {d}", me.chars().take(3).collect::<String>())
    }
}

/// Zählt jedes Zeichnen einer Kachel und des ganzen Schreibtischs: Danach
/// sieht auch, was unter Glas liegt, anders aus (Z122).
pub static GEZEICHNET: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Kachel `art` bei `l` ins eigene Fenster zeichnen (erst der Hintergrund,
/// dann das Glas darüber); `k` = Hintergrundbild.
pub fn malen(art: Kachel, l: ui::Lage, s: &Stand, k: Option<&Kulisse>) {
    GEZEICHNET.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    // vor dem Zeichnen: das belegt Speicher
    let foto = (art == Kachel::Foto).then(|| crate::fotorahmen::kachel_puffer(l.2, l.3)).flatten();
    let zeilen = notizzeilen(art, l, s);
    let musik = s.musik.as_ref().filter(|_| art == Kachel::Musik).map(|m| {
        (m, zwei_zeilen(Schrift::KleinFett, &m.titel, l.2 - MUSIK_TEXT - MUSIK_RAND_R), if m.cover != 0 { crate::musik::cover_gross() } else { None })
    });
    kern::sys::malen(|z| {
        if let Some(k) = k {
            k.einsetzen(z, l, (0, 0));
        }
        if let Some(p) = &foto {
            return crate::einstellungen::z_bild_rund(z, p, l.0, l.1, RUND);
        }
        zeichnen(z, art, l, s, k, (0, 0));
        let f = farben_bei(l, k, (0, 0));
        z_notiz(z, f, l, &zeilen);
        if let Some((m, titel, cover)) = &musik {
            z_musik(z, f, l, m, titel, cover.as_deref());
        }
    });
}

fn notizzeilen(art: Kachel, l: ui::Lage, s: &Stand) -> Vec<String> {
    match &s.notiz {
        Some(n) if art == Kachel::Notiz => kern::glatt::umbrechen(Schrift::Klein, &n.text, l.2 - 32),
        _ => Vec::new(),
    }
}

/// Nur die Schriftzeichen eines Widgets holen, ehe es gezeichnet wird: `z`
/// liegt daneben (`shell::start`).
pub fn vorwaermen(z: &mut Zeichner<'_>, art: Kachel, l: ui::Lage, s: &Stand) {
    zeichnen(z, art, l, s, None, (0, 0));
    z_notiz(z, farben_bei(l, None, (0, 0)), l, &notizzeilen(art, l, s));
}

/// [`ui::zwei_zeilen`] als Liste von einer oder zwei Zeilen.
fn zwei_zeilen(stil: Schrift, s: &str, platz: i32) -> Vec<String> {
    let (a, b) = ui::zwei_zeilen(stil, s, platz);
    if b.is_empty() { vec![a.to_string()] } else { vec![a.to_string(), b.to_string()] }
}

const MUSIK_RAND: i32 = 14;
/// Rand rechts vom Text
const MUSIK_RAND_R: i32 = 9;
const COVER: i32 = crate::musikinfo::SEITE;
/// Text neben dem Cover: Abstand vom linken Rand
const MUSIK_TEXT: i32 = MUSIK_RAND + COVER + 10;

/// Musik oder Radio: Cover, daneben Titel (höchstens zwei Zeilen) und
/// Interpret, darunter die drei Tasten.
fn z_musik(z: &mut Zeichner<'_>, f: &Farben, (x, y, w, _): ui::Lage, m: &crate::insel::Taetigkeit, titel: &[String], cover: Option<&[u16]>) {
    let (cx, cy) = (x + MUSIK_RAND, y + MUSIK_RAND);
    match cover {
        Some(px) => z.bild_rund(cx, cy, COVER, px, 14),
        None => {
            let was = if m.art == crate::insel::Art::Radio { Zeichen::Funk } else { Zeichen::Note };
            ui::z_schleier(z, (cx, cy, COVER, COVER), 14, (kern::thema::akzent(), if f.dunkel { 90 } else { 40 }));
            ui::z_zeichen(z, cx + COVER / 2, cy + COVER / 2, 30, was, kern::thema::akzent_text_auf(f));
        }
    }
    let (tx, platz) = (x + MUSIK_TEXT, w - MUSIK_TEXT - MUSIK_RAND_R);
    let mut ty = cy + COVER / 2 - 9 * titel.len() as i32;
    for s in titel {
        ui::z_text(z, tx, ty, platz, Schrift::KleinFett, s, f.text);
        ty += 17;
    }
    ui::z_text(z, tx, ty + 1, platz, Schrift::Klein, &m.zeile, f.text2);
    for (i, (was, _)) in crate::insel::tasten(m).iter().enumerate() {
        let (mx, my) = musik_taste((x, y), i as i32);
        if i == 1 {
            z.scheibe(mx, my, 44, kern::thema::akzent());
        }
        ui::z_zeichen(z, mx, my, 24, *was, if i == 1 { 0xFFFFFF } else { f.text });
    }
}

/// Mitte der Taste `i` in einem Musik-Widget bei (x, y).
pub fn musik_taste((x, y): (i32, i32), i: i32) -> (i32, i32) {
    (x + BREITE / 2 + (i - 1) * 58, y + 116)
}

/// Taste unter dem Finger (Punkt im Widget).
pub fn musik_taste_bei((x, y): (i32, i32)) -> Option<usize> {
    (0..3).find(|&i| {
        let (mx, my) = musik_taste((0, 0), i);
        (x - mx).abs() <= 28 && (y - my).abs() <= 28
    }).map(|i| i as usize)
}

/// Zeilenabstand im Notiz-Widget.
const NOTIZ_ZEILE: i32 = 17;

/// Text der Notiz unter die Überschrift; was nicht mehr passt, zeigt „…“.
fn z_notiz(z: &mut Zeichner<'_>, f: &Farben, (x, y, w, h): ui::Lage, zeilen: &[String]) {
    let platz = ((h - 40) / NOTIZ_ZEILE) as usize;
    let mehr = zeilen.len() > platz;
    // „…“ steht hinter der letzten Zeile mit Text, nicht allein
    let n = if mehr { zeilen[..platz].iter().rposition(|s| !s.trim().is_empty()).map_or(0, |i| i + 1) } else { zeilen.len() };
    for (i, s) in zeilen[..n].iter().enumerate() {
        let cy = y + 41 + i as i32 * NOTIZ_ZEILE;
        let b = ui::z_text(z, x + 16, cy, w - 32, Schrift::Klein, s, f.text);
        if i + 1 == n && mehr {
            ui::z_text(z, x + 17 + b.min(w - 46), cy, 14, Schrift::Klein, "…", f.text2);
        }
    }
}

/// Farben der Kachel `l`: je nach dem, was dort unter dem Glas liegt.
fn farben_bei((x, y, w, h): ui::Lage, k: Option<&Kulisse>, schirm: (i32, i32)) -> &'static Farben {
    kern::thema::farben_ueber(k, (x + schirm.0, y + schirm.1, w, h))
}

/// Kachel zeichnen; `schirm` = Bildschirmpunkt des Zeichner-Ursprungs.
pub fn zeichnen(z: &mut Zeichner<'_>, art: Kachel, l: ui::Lage, s: &Stand, k: Option<&Kulisse>, schirm: (i32, i32)) {
    if kern::thema::oldschool() {
        return crate::alt::widget_zeichnen(z, art, l, s);
    }
    let f = farben_bei(l, k, schirm);
    let (x, y, w, h) = l;
    ui::z_glas(z, l, RUND, &f.leiste, k, schirm, false);
    let (tx, oben, unten) = (x + 16, y + 17, y + h - 27);
    let platz = w - 32;
    // kleine Überschrift oben, Wert gross darunter
    let kopf = |z: &mut Zeichner<'_>, t: &str, platz: i32| {
        ui::z_text(z, tx, oben, platz, Schrift::KleinFett, t, f.text2);
    };
    match art {
        Kachel::Uhr => {
            let (hm, d) = match s.minute {
                Some(l) => (format!("{:02}:{:02}", l.rem_euclid(86_400) / 3600, l.rem_euclid(3600) / 60), datum_text(l)),
                None => ("--:--".to_string(), t("Clock not set", "Uhr nicht gestellt").to_string()),
            };
            // (die Ziffern sind höher als in den übrigen Kacheln)
            ui::z_text(z, tx, oben - 2, platz, Schrift::KleinFett, &d, f.text2);
            ui::z_text(z, tx - 2, unten + 2, platz + 4, Schrift::Mittel, &hm, f.text);
        }
        Kachel::Wetter => match (&s.ort, &s.wetter) {
            (Some(o), Some(w0)) => {
                kopf(z, stadt(o), platz - 44);
                let tt = crate::wetter::temp(w0.temp);
                // alte Werte nicht als Wetter von jetzt ausgeben
                let (alt, grau) = w0.alt(s.minute);
                let b = ui::z_text(z, tx - 1, unten, 90, Schrift::Riesig, &tt, if grau { f.text2 } else { f.text });
                // (unter dem Bild: daneben blieb für „Thunderstorm“ kein Platz;
                // das Gradzeichen steht höher und stört nicht)
                let b = b - kern::glatt::breite(Schrift::Riesig, "°");
                ui::z_rechts(z, tx + platz, y + h - 15, platz - b - LUFT, Schrift::Klein, alt.as_deref().unwrap_or(crate::wetter::art_text(w0.code)), f.text2);
                crate::wetterbild::malen_mit(z, (tx + platz - 38, y + 6, 40), w0.code, w0.nacht, None, crate::wetter::farbsatz(f));
            }
            (Some(o), None) => {
                kopf(z, stadt(o), platz);
                ui::z_text(z, tx, unten, platz, Schrift::Text, if kern::wlan::verbunden_mit().is_some() { t("No data yet", "Noch keine Daten") } else { t("Waiting for Wi-Fi", "Wartet auf WLAN") }, f.text);
            }
            (None, _) => {
                kopf(z, t("Weather", "Wetter"), platz);
                ui::z_text(z, tx, unten, platz, Schrift::Text, t("Choose a place", "Ort wählen"), f.text);
            }
        },
        Kachel::Akku => {
            let p = s.akku.unwrap_or(0);
            kopf(z, t("Battery", "Akku"), platz);
            ui::z_text(z, tx - 1, unten, 110, Schrift::Riesig, &format!("{p} %"), f.text);
            // liegende Batterie rechts, Füllung in Grün oder Rot
            let (bx, cy) = (x + w - 70, y + h / 2);
            ui::z_schleier(z, (bx, cy - 13, 48, 26), 8, f.bahn);
            ui::z_schleier(z, (bx + 50, cy - 5, 4, 10), 2, f.bahn);
            let b = (42 * i32::from(p.min(100)) / 100).max(6);
            ui::z_schleier(z, (bx + 3, cy - 10, b, 20), 5, (if p < 20 { f.rot } else { kern::thema::GRUEN_FLAECHE }, 256));
        }
        Kachel::Wecker => {
            let m = s.schlummert.or(s.wecker).unwrap_or(0);
            kopf(z, &wecker_kopf(s), platz);
            ui::z_text(z, tx - 1, unten, 120, Schrift::Riesig, &format!("{:02}:{:02}", m / 60, m % 60), f.text);
            ui::z_zeichen(z, x + w - 40, y + h / 2, 24, Zeichen::Glocke, kern::thema::akzent_text_auf(f));
        }
        Kachel::Termin => {
            let Some(e) = &s.termin else { return };
            kopf(z, &format!("{} {}", if e.morgen { t("Tomorrow", "Morgen") } else { t("Today", "Heute") }, e.zeit), platz - 34);
            // gross, wenn es in eine Zeile passt
            let stil = if kern::glatt::breite(Schrift::Titel, &e.titel) <= platz { Schrift::Titel } else { Schrift::TextFett };
            let (a, b) = ui::zwei_zeilen(stil, &e.titel, platz);
            let d = if b.is_empty() { 0 } else { 9 };
            ui::z_text(z, tx, unten - d, platz, stil, a, f.text);
            ui::z_text(z, tx, unten + d, platz, stil, b, f.text);
            ui::z_zeichen(z, x + w - 26, oben + 1, 20, Zeichen::Kalender, kern::thema::akzent_text_auf(f));
        }
        Kachel::Monat => {
            let Some((heute, termine)) = s.monat else { return };
            z_monat(z, f, (x + 12, y + 8, w - 24, h - 14), heute, termine);
        }
        // (der Text darunter: [`z_notiz`])
        Kachel::Notiz => {
            kopf(z, s.notiz.as_ref().map_or(t("Notes", "Notizen"), |n| n.titel.as_str()), platz - 24);
            ui::z_zeichen(z, x + w - 24, oben + 1, 18, Zeichen::Stift, kern::thema::akzent_text_auf(f));
            if s.notiz.as_ref().is_none_or(|n| n.text.is_empty()) {
                let hinweis = if s.notiz.is_some() { t("Empty note", "Leere Notiz") } else { t("Tap to write one", "Tippen zum Schreiben") };
                ui::z_text(z, tx, oben + 24, platz, Schrift::Klein, hinweis, f.text2);
            }
        }
        // solange kein Bild da ist
        Kachel::Foto => {
            ui::z_schleier(z, (x + w / 2 - 22, y + 28, 44, 44), 22, f.fuellung);
            ui::z_zeichen(z, x + w / 2, y + 50, 22, Zeichen::Bild, f.text2);
            let (a, b) = s.foto.text();
            ui::z_mitte(z, x + 8, y + 92, w - 16, Schrift::KleinFett, a, f.text);
            ui::z_mitte(z, x + 8, y + 110, w - 16, Schrift::Klein, b, f.text2);
        }
        // (was spielt: [`z_musik`])
        Kachel::Musik => {
            if s.musik.is_none() {
                ui::z_schleier(z, (x + w / 2 - 22, y + 28, 44, 44), 22, f.fuellung);
                ui::z_zeichen(z, x + w / 2, y + 50, 22, Zeichen::Note, f.text2);
                ui::z_mitte(z, x + 8, y + 92, w - 16, Schrift::KleinFett, t("Nothing playing", "Es spielt nichts"), f.text);
                ui::z_mitte(z, x + 8, y + 110, w - 16, Schrift::Klein, t("Tap for your music", "Tippen für Musik"), f.text2);
            }
        }
    }
}

/// Monatsblatt: Name, Wochentage, Tage; heute in der Akzentfarbe hinterlegt,
/// Tage mit Terminen (Bits in `termine`) farbig, vergangene blass.
fn z_monat(z: &mut Zeichner<'_>, f: &Farben, (x, y, w, h): ui::Lage, heute: i64, termine: u32) {
    let (j, m, tag) = kern::zeit::datum_aus_tagen(heute);
    let (en, de) = crate::kalender::MONATE[(m as usize).clamp(1, 12) - 1];
    ui::z_text(z, x + 4, y + 9, w - 8, Schrift::KleinFett, t(en, de), f.text);
    let n = crate::kalender::tage_im_monat(j, m) as i32;
    // Montag zuerst
    let ab = (kern::zeit::wochentag(kern::zeit::tage_aus_datum(j, m, 1)) as i32 + 6) % 7;
    let zeilen = (ab + n + 6) / 7;
    let mitte = |sp: i32| x + (2 * sp + 1) * w / 14;
    for i in 0..7usize {
        let (we, wd) = WOCHENTAGE[(i + 1) % 7];
        let kurz: String = t(we, wd).chars().take(1).collect();
        ui::z_mitte(z, mitte(i as i32) - 12, y + 27, 24, Schrift::Klein, &kurz, f.text2);
    }
    let (oben, reihe) = (y + 36, (h - 36) / zeilen);
    for d in 1..=n {
        let i = ab + d - 1;
        let (cx, cy) = (mitte(i % 7), oben + i / 7 * reihe + reihe / 2);
        let (stil, farbe) = if d == tag as i32 {
            z.scheibe(cx, cy, 20, kern::thema::akzent());
            (Schrift::KleinFett, 0xFFFFFF)
        } else if termine >> (d - 1) & 1 != 0 {
            (Schrift::KleinFett, kern::thema::akzent_text_auf(f))
        } else {
            (Schrift::Klein, if d < tag as i32 { f.text2 } else { f.text })
        };
        ui::z_mitte(z, cx - 12, cy, 24, stil, &d.to_string(), farbe);
    }
}

/// Wetter für die Kachel holen, wenn fällig (alle 30 min, nach einem
/// Fehler nach 5 min), ein Ort gewählt und WLAN verbunden ist; true = neuer
/// Stand. Läuft in `@icon` (blockiert dort kurz, wie die Wetter-App).
/// Läuft gerade ein Abruf (eigener Faden)?
static ABRUF_LAEUFT: AtomicBool = AtomicBool::new(false);

/// Wetterabruf der Kachel anstossen, wenn fällig (30 min, nach Fehler 5 min,
/// nur mit WLAN und Ort). Der Abruf läuft in einem eigenen Faden: ohne
/// Internet hielte er sonst `@icon` bis zum Zeitlimit an (Review Z51).
/// `true`, wenn ein Abruf gestartet wurde.
pub fn wetter_abruf_anstossen() -> bool {
    if AN.load(Relaxed) & Kachel::Wetter.bit() == 0 || ABRUF_LAEUFT.load(Relaxed) || kern::wlan::verbunden_mit().is_none() {
        return false;
    }
    let jetzt = kern::zeit::unix().max(0) as u32;
    if jetzt < NAECHSTER_ABRUF.load(Relaxed) {
        return false;
    }
    let Some(o) = crate::konfig::wetter_ort() else {
        NAECHSTER_ABRUF.store(jetzt + 1800, Relaxed);
        return false;
    };
    ABRUF_LAEUFT.store(true, Relaxed);
    // TLS braucht Stapel; die Wetter-App läuft mit 512 KB
    let r = kern::sys::faden(
        192,
        Box::new(move || {
            wetter_abrufen(&o, jetzt);
            ABRUF_LAEUFT.store(false, Relaxed);
            kern::fenster::wecken();
        }),
    );
    if r < 0 {
        ABRUF_LAEUFT.store(false, Relaxed);
        NAECHSTER_ABRUF.store(jetzt + 300, Relaxed);
        kern::sys::debug_text("Widget Wetter: kein Faden");
        return false;
    }
    true
}

fn wetter_abrufen(o: &crate::wetter::Ort, jetzt: u32) -> bool {
    let neu = match kern::abruf::text(&crate::wetter::wetter_url(o)) {
        Ok((200, s)) => crate::wetter::wetter_lesen(&s),
        _ => None,
    };
    kern::sys::debug_text(&format!("Widget Wetter: {:?}", neu.as_ref().map(|w| (w.temp, w.code))));
    // Inzwischen ein anderer Ort (Wetter-App)? Dann gilt es nicht, und der
    // neue ist gleich an der Reihe
    if crate::konfig::wetter_ort().as_ref() != Some(o) {
        return false;
    }
    match neu {
        Some(w) => {
            wetter_merken(&w);
            NAECHSTER_ABRUF.store(jetzt + 1800, Relaxed);
            true
        }
        None => {
            NAECHSTER_ABRUF.store(jetzt + 300, Relaxed);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titel_auf_zwei_zeilen() {
        let z = |s: &str| zwei_zeilen(Schrift::KleinFett, s, 95);
        assert_eq!(z("Kurz"), ["Kurz"]);
        assert_eq!(z("Lied aus dem Namen"), ["Lied aus dem", "Namen"]);
        // ein langes Wort bleibt ganz (das Zeichnen kürzt es)
        assert_eq!(z("Donaudampfschifffahrt"), ["Donaudampfschifffahrt"]);
        assert_eq!(z("Donaudampfschifffahrt im Winter"), ["Donaudampfschifffahrt", "im Winter"]);
        assert_eq!(z(""), [""]);
    }

    /// Neben der Temperatur steht die Wetterlage immer ganz da („Partly
    /// cloudy“ und „outdated“ waren abgeschnitten).
    #[test]
    fn wetterlage_nie_abgeschnitten() {
        let platz = BREITE - 32 - kern::glatt::breite(Schrift::Riesig, "−28") - LUFT;
        // (die Sprache gilt für alle Tests zugleich, darum Deutsch von Hand)
        let deutsch = ["Klar", "Teils bewölkt", "Bewölkt", "Nebel", "Nieselregen", "Regen", "Schnee", "Gewitter"];
        let alt = ["outdated", "veraltet", "from 20:00", "von 20:00", "from yesterday", "von gestern", "from 28.12.", "vom 28.12."];
        for text in [0, 2, 3, 45, 51, 61, 71, 95].map(crate::wetter::art_text).into_iter().chain(deutsch).chain(alt) {
            let b = kern::glatt::breite(Schrift::Klein, text);
            println!("{text}: {b} von {platz}");
            assert!(b <= platz, "„{text}“: {b} von {platz}");
        }
    }

    /// Während der Abruf läuft, wählt jemand einen anderen Ort: Das Wetter
    /// des alten stand dann bis zu 30 Minuten unter dem neuen Namen.
    #[test]
    fn anderer_ort_waehrend_des_abrufs() {
        use crate::wetter::Ort;
        static FALL: AtomicU32 = AtomicU32::new(0);
        struct Netz;
        impl kern::abruf::Abrufer for Netz {
            fn text(&self, _: &str) -> Result<(i32, String), String> {
                let fall = FALL.load(Relaxed);
                if fall > 0 {
                    crate::konfig::wetter_ort_setzen(&Ort { name: "Bern".into(), lat: 46.948, lon: 7.4474 });
                }
                if fall == 2 {
                    return Err("Zeitüberschreitung".into());
                }
                Ok((200, r#"{"current":{"time":"2026-11-25T14:30","temperature_2m":4.6,"relative_humidity_2m":81,"weather_code":61,"wind_speed_10m":12.3},"daily":{"time":["2026-11-25"],"weather_code":[61],"temperature_2m_max":[6.1],"temperature_2m_min":[1.2]}}"#.into()))
            }
        }
        let tmp = std::env::temp_dir().join(format!("esp32os_widget_ort_{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("settings")).unwrap();
        kern::datei::einhaengen("/sys", &tmp);
        assert!(kern::abruf::abrufer_setzen(Box::new(Netz)));
        let alt = Ort { name: "Zürich".into(), lat: 47.3769, lon: 8.5417 };
        let mut ist = Vec::new();
        for fall in 0..3 {
            assert!(crate::konfig::wetter_ort_setzen(&alt));
            FALL.store(fall, Relaxed);
            let neu = wetter_abrufen(&crate::konfig::wetter_ort().unwrap(), 1000);
            ist.push((neu, wetter().is_some(), NAECHSTER_ABRUF.load(Relaxed)));
        }
        let _ = std::fs::remove_dir_all(&tmp);
        // gleicher Ort; anderer Ort; anderer Ort und kein Netz: gleich nochmals
        assert_eq!(ist, [(true, true, 2800), (false, false, 0), (false, false, 0)]);
    }

    #[test]
    fn wetter_text_hin_und_zurueck() {
        for nacht in [false, true] {
            let w = WetterKurz { temp: -3.4, code: 61, stand: "14:30".into(), nacht, um: 1_798_000_000 };
            assert_eq!(wetter_aus_text(&wetter_text(&w)), Some(w));
        }
        // ein Stand ohne Zeit (alte Fassung) gilt als alt
        assert!(wetter_aus_text("5.0;3;14:30;n").is_some_and(|w| w.nacht && w.um == 0 && !w.frisch(Some(1_800_000_000))));
        let um = 1_797_940_800; // 22.12.2026 12:00 UTC
        let jetzt = kern::zeit::lokal(i64::from(um));
        assert_eq!([2, 5, 20, 50].map(|h| von_wann(um, jetzt + h * 3600)), ["from 13:00", "from 13:00", "from yesterday", "from 22.12."]);
        assert_eq!(wetter_aus_text("x;1;"), None);
        assert_eq!(wetter_aus_text("5.0;3;").map(|w| w.stand), Some(String::new()));
    }

    #[test]
    fn kacheln_je_nach_stand() {
        let mut s = Stand { an: 0x0F, minute: Some(0), ort: None, wetter: None, akku: None, wecker: None, wecker_tage: 127, schlummert: None, termin: None, monat: None, notiz: None, foto: Default::default(), musik: None };
        let k: Vec<Kachel> = kacheln(&s, 8, 400).iter().map(|k| k.0).collect();
        assert_eq!(k, [Kachel::Uhr, Kachel::Wetter], "ohne Akkumessung und Wecker");
        s.akku = Some(80);
        s.wecker = Some(7 * 60);
        let l = kacheln(&s, 8, 400);
        assert_eq!(l.iter().map(|k| k.0).collect::<Vec<_>>(), ALLE[..4]);
        s.an = 0x1F;
        s.termin = Some(TerminKurz { morgen: false, zeit: "14:30".into(), titel: "Zahnarzt".into() });
        assert_eq!(kacheln(&s, 8, 400).last().map(|k| k.0), Some(Kachel::Termin));
        s.termin = None;
        assert_eq!(l[1].1, 8 + HOEHE + RAND);
        // zu wenig Höhe: was nicht mehr passt, fällt weg
        assert_eq!(kacheln(&s, 8, 160).iter().map(|k| k.0).collect::<Vec<_>>(), [Kachel::Uhr, Kachel::Wetter]);
        s.an = Kachel::Akku.bit();
        assert_eq!(kacheln(&s, 8, 400).iter().map(|k| k.0).collect::<Vec<_>>(), [Kachel::Akku]);
    }

    /// Neu gezeichnet wird nur, was sich geändert hat.
    #[test]
    fn inhalt_je_kachel() {
        let a = Stand { an: 0x0F, minute: Some(6 * 3600), ort: None, wetter: None, akku: Some(80), wecker: Some(7 * 60), wecker_tage: 127, schlummert: None, termin: None, monat: None, notiz: None, foto: Default::default(), musik: None };
        let mut b = a.clone();
        b.minute = Some(6 * 3600 + 60);
        let anders = |x: &Stand, y: &Stand| ALLE.into_iter().filter(|k| k.inhalt(x) != k.inhalt(y)).collect::<Vec<_>>();
        assert_eq!(anders(&a, &b), [Kachel::Uhr]);
        // nach dem Klingeln: der nächste Wecker ist morgen
        b.minute = Some(7 * 3600);
        assert_eq!(anders(&a, &b), [Kachel::Uhr, Kachel::Wecker]);
        // Z133: 1.1.1970 war ein Donnerstag; nur montags: der Tag steht da,
        // und der Sperrbildschirm zeigt ihn erst am Vortag
        let mut c = Stand { wecker_tage: 1, ..a };
        assert_eq!((wecker_tag(&c).as_str(), c.wecker_bald()), ("Mon", None));
        c.minute = Some(3 * 86_400 + 8 * 3600);
        assert_eq!((wecker_tag(&c).as_str(), c.wecker_bald()), ("tomorrow", Some(7 * 60)));
        // schlummert er, steht dort, wann er wieder klingelt (auch ein
        // Wecker, der nur einmal klingelt und schon aus ist)
        c.schlummert = Some(7 * 60 + 10);
        assert_eq!(c.wecker_bald(), Some(7 * 60 + 10));
        c.wecker = None;
        assert_eq!(c.wecker_bald(), Some(7 * 60 + 10));
        // und die Kachel auf dem Desktop bleibt, mit derselben Zeit
        assert!(c.sichtbar().contains(&Kachel::Wecker));
        assert_eq!(Kachel::Wecker.inhalt(&c), (Some(7 * 60 + 10), "Snoozing until".into()));
        // ohne neuen Abruf (kein WLAN) altert das Wetter: nach drei Stunden
        // steht dort, von wann es ist, nach einem Tag wird es grau
        c.wetter = Some(WetterKurz { temp: 5.0, code: 61, stand: String::new(), nacht: false, um: 1_797_940_800 });
        let nach = |h: i64| Stand { minute: Some(kern::zeit::lokal(1_797_940_800) + h * 3600), ..c.clone() };
        let wetter = |a, b| Kachel::Wetter.inhalt(&nach(a)) == Kachel::Wetter.inhalt(&nach(b));
        assert_eq!([wetter(0, 2), wetter(2, 4), wetter(4, 5), wetter(5, 20), wetter(20, 25)], [true, false, true, false, false]);
    }

    #[test]
    fn datum_deutsch_und_englisch() {
        // 2026-12-20 ist ein Sonntag
        let l = kern::zeit::tage_aus_datum(2026, 12, 20) * 86_400 + 3600;
        let d = datum_text(l);
        assert!(d == "Sunday, Dec 20" || d == "Sonntag, 20.12.", "{d}");
    }
}
