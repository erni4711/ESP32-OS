//! Q2: Wetter (eigene App; die ColibriOS-Weather braucht einen
//! OpenWeatherMap-Schlüssel – PLAN Q2). Daten von Open-Meteo (frei, ohne
//! API-Schlüssel): aktuelles Wetter und Vorschau für 5 Tage. Ort per Suche
//! (Open-Meteo-Geocoding) über die Bildschirmtastatur, gespeichert in den
//! Einstellungen (`konfig`, Schlüssel wetter_*); die Einstellungen starten
//! die Suche mit dem Argument „ort“. Deutsch/Englisch, verständliche Meldung
//! ohne WLAN. Abruf über `kern::abruf` (Board: HTTPS wie das Update).
//! Z42: unter den Knöpfen steht, von wann die Messung ist („Stand 14:30“,
//! Ortszeit des Orts aus `current.time`).
//! Z118: Tipp auf einen Tag zeigt seinen Verlauf: Temperatur als Kurve,
//! Regenwahrscheinlichkeit, alle drei Stunden ein Symbol. Blättern mit den
//! Pfeilen oder durch Wischen. Nicht im Stil „KolibriOS“.
//! Z124: Beim Öffnen steht gleich der letzte Stand da, während der neue
//! lädt; ohne WLAN führt ein Knopf zum Einrichten, danach lädt es von selbst.

use crate::fuehler::{Messung, messung};
use kern::sprache::t;
use kern::sys;

const FX: i32 = 20;
const FY: i32 = 2;
const FW: i32 = 600;
const FH: i32 = 308;
pub const K_ORT: u32 = 2;
pub const K_NEU: u32 = 3;
pub const K_ZURUECK: u32 = 4;
/// „WLAN einrichten“ und „Neu laden“ in der leeren Anzeige (Z124)
pub const K_WLAN: u32 = 5;
pub const K_NOCHMAL: u32 = 6;
pub const K_TREFFER: u32 = 10;
/// Tag der Vorschau: K_TAG + Stelle; in seinem Verlauf voriger und nächster.
pub const K_TAG: u32 = 30;
pub const K_VORIGER: u32 = 40;
pub const K_NAECHSTER: u32 = 41;

// ------------------------------------------------------------ JSON (klein)

/// Kleiner JSON-Wert (nur was Open-Meteo liefert).
#[derive(Clone, Debug, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    Zahl(f64),
    Text(String),
    Liste(Vec<J>),
    Objekt(Vec<(String, J)>),
}

impl J {
    pub fn feld(&self, k: &str) -> Option<&J> {
        match self {
            J::Objekt(v) => v.iter().find(|(n, _)| n == k).map(|(_, w)| w),
            _ => None,
        }
    }
    pub fn zahl(&self) -> Option<f64> {
        if let J::Zahl(z) = self { Some(*z) } else { None }
    }
    pub fn text(&self) -> Option<&str> {
        if let J::Text(s) = self { Some(s) } else { None }
    }
    pub fn liste(&self) -> &[J] {
        if let J::Liste(v) = self { v } else { &[] }
    }
}

/// JSON lesen; `None` bei Fehlern.
pub fn json(s: &str) -> Option<J> {
    let b = s.as_bytes();
    let mut i = 0;
    let w = wert(b, &mut i)?;
    leer(b, &mut i);
    (i == b.len()).then_some(w)
}

fn leer(b: &[u8], i: &mut usize) {
    while *i < b.len() && b[*i].is_ascii_whitespace() {
        *i += 1;
    }
}

fn wert(b: &[u8], i: &mut usize) -> Option<J> {
    leer(b, i);
    match *b.get(*i)? {
        b'{' => {
            *i += 1;
            let mut v = Vec::new();
            leer(b, i);
            if b.get(*i) == Some(&b'}') {
                *i += 1;
                return Some(J::Objekt(v));
            }
            loop {
                leer(b, i);
                let J::Text(k) = wert(b, i)? else { return None };
                leer(b, i);
                if b.get(*i) != Some(&b':') {
                    return None;
                }
                *i += 1;
                v.push((k, wert(b, i)?));
                leer(b, i);
                match b.get(*i)? {
                    b',' => *i += 1,
                    b'}' => {
                        *i += 1;
                        return Some(J::Objekt(v));
                    }
                    _ => return None,
                }
            }
        }
        b'[' => {
            *i += 1;
            let mut v = Vec::new();
            leer(b, i);
            if b.get(*i) == Some(&b']') {
                *i += 1;
                return Some(J::Liste(v));
            }
            loop {
                v.push(wert(b, i)?);
                leer(b, i);
                match b.get(*i)? {
                    b',' => *i += 1,
                    b']' => {
                        *i += 1;
                        return Some(J::Liste(v));
                    }
                    _ => return None,
                }
            }
        }
        b'"' => {
            *i += 1;
            let mut s = Vec::new();
            loop {
                let c = *b.get(*i)?;
                *i += 1;
                match c {
                    b'"' => return String::from_utf8(s).ok().map(J::Text),
                    b'\\' => {
                        let e = *b.get(*i)?;
                        *i += 1;
                        match e {
                            b'n' => s.push(b'\n'),
                            b't' => s.push(b'\t'),
                            b'u' => {
                                let h = std::str::from_utf8(b.get(*i..*i + 4)?).ok()?;
                                *i += 4;
                                let c = char::from_u32(u32::from_str_radix(h, 16).ok()?).unwrap_or('?');
                                let mut buf = [0u8; 4];
                                s.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                            }
                            x => s.push(x),
                        }
                    }
                    x => s.push(x),
                }
            }
        }
        b't' if b[*i..].starts_with(b"true") => {
            *i += 4;
            Some(J::Bool(true))
        }
        b'f' if b[*i..].starts_with(b"false") => {
            *i += 5;
            Some(J::Bool(false))
        }
        b'n' if b[*i..].starts_with(b"null") => {
            *i += 4;
            Some(J::Null)
        }
        _ => {
            let a = *i;
            while *i < b.len() && matches!(b[*i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                *i += 1;
            }
            std::str::from_utf8(&b[a..*i]).ok()?.parse().ok().map(J::Zahl)
        }
    }
}

// ------------------------------------------------------------ Daten

/// Ein Ort (Suche bzw. Einstellungen).
#[derive(Clone, Debug, PartialEq)]
pub struct Ort {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

/// Ein Tag der Vorschau.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub datum: String,
    pub code: u32,
    pub max: f64,
    pub min: f64,
}

/// Aktuelles Wetter und Vorschau.
#[derive(Clone, Debug, PartialEq)]
pub struct Wetter {
    pub temp: f64,
    pub code: u32,
    pub wind: f64,
    pub feuchte: f64,
    pub tage: Vec<Tag>,
    /// Z42: Zeit der Messung „HH:MM“ (Ortszeit), falls geliefert
    pub stand: Option<String>,
    /// Z128: dort ist es gerade dunkel
    pub nacht: bool,
}

/// Eine Stunde der Vorhersage (Z118).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stunde {
    pub h: u8,
    pub temp: f32,
    pub code: u8,
    /// Regenwahrscheinlichkeit in Prozent
    pub regen: u8,
    pub hell: bool,
}

/// Prozent-Kodierung für die Suche.
fn kodiert(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b == b'-' || b == b'.' {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

pub fn such_url(name: &str) -> String {
    format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=5&language={}&format=json",
        kodiert(name.trim()),
        kern::sprache::kuerzel(kern::sprache::aktuell())
    )
}

pub fn wetter_url(o: &Ort) -> String {
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}&current=temperature_2m,relative_humidity_2m,weather_code,wind_speed_10m,is_day&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=5",
        o.lat, o.lon
    )
}

/// Dasselbe mit den Stunden (die Kachel auf dem Desktop braucht sie nicht).
pub fn stunden_url(o: &Ort) -> String {
    wetter_url(o) + "&hourly=temperature_2m,weather_code,precipitation_probability,is_day"
}

/// Treffer der Ortssuche („Name, Region, Land“).
pub fn orte_lesen(s: &str) -> Option<Vec<Ort>> {
    let j = json(s)?;
    Some(
        j.feld("results")
            .map(|r| r.liste())
            .unwrap_or(&[])
            .iter()
            .filter_map(|e| {
                let mut name = e.feld("name")?.text()?.to_string();
                for k in ["admin1", "country"] {
                    if let Some(x) = e.feld(k).and_then(J::text)
                        && !x.is_empty()
                        && x != name
                    {
                        name = format!("{name}, {x}");
                    }
                }
                Some(Ort { name, lat: e.feld("latitude")?.zahl()?, lon: e.feld("longitude")?.zahl()? })
            })
            .collect(),
    )
}

/// Antwort der Vorhersage lesen.
pub fn wetter_lesen(s: &str) -> Option<Wetter> {
    wetter_aus(&json(s)?)
}

/// Die Stunden des Tages `datum` („JJJJ-MM-TT“); fehlt etwas darin, entfällt
/// die Stunde.
pub fn stunden_aus(j: &J, datum: &str) -> Vec<Stunde> {
    let Some(h) = j.feld("hourly") else { return Vec::new() };
    let liste = |k: &str| h.feld(k).map_or(&[][..], J::liste);
    let (zeit, temp, code, regen, hell) = (
        liste("time"),
        liste("temperature_2m"),
        liste("weather_code"),
        liste("precipitation_probability"),
        liste("is_day"),
    );
    let zahl = |v: &[J], i: usize| v.get(i).and_then(J::zahl);
    zeit.iter()
        .enumerate()
        .filter_map(|(i, z)| {
            let (tag, uhr) = z.text()?.split_once('T')?;
            let h = uhr.get(..2)?.parse().ok().filter(|h| *h < 24)?;
            (tag == datum).then_some(())?;
            Some(Stunde {
                h,
                temp: zahl(temp, i)? as f32,
                code: zahl(code, i)? as u8,
                regen: zahl(regen, i).unwrap_or(0.0).clamp(0.0, 100.0) as u8,
                hell: zahl(hell, i) != Some(0.0),
            })
        })
        .collect()
}

fn wetter_aus(j: &J) -> Option<Wetter> {
    let c = j.feld("current")?;
    let d = j.feld("daily")?;
    // `null` bleibt als None an seiner Stelle (gefiltert rutschten die
    // folgenden Tage auf die Werte des Vortags); ein Tag mit null entfällt
    let zahlen = |k: &str| -> Vec<Option<f64>> {
        d.feld(k).map(|v| v.liste().iter().map(J::zahl).collect()).unwrap_or_default()
    };
    let (codes, max, min) = (zahlen("weather_code"), zahlen("temperature_2m_max"), zahlen("temperature_2m_min"));
    let tage = d
        .feld("time")?
        .liste()
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            Some(Tag {
                datum: t.text()?.to_string(),
                code: (*codes.get(i)?)? as u32,
                max: (*max.get(i)?)?,
                min: (*min.get(i)?)?,
            })
        })
        .collect();
    Some(Wetter {
        temp: c.feld("temperature_2m")?.zahl()?,
        code: c.feld("weather_code")?.zahl()? as u32,
        wind: c.feld("wind_speed_10m").and_then(J::zahl).unwrap_or(0.0),
        feuchte: c.feld("relative_humidity_2m").and_then(J::zahl).unwrap_or(0.0),
        tage,
        stand: c
            .feld("time")
            .and_then(J::text)
            .and_then(|t| t.split_once('T'))
            .map(|(_, z)| z.chars().take(5).collect())
            .filter(|z: &String| z.len() == 5),
        nacht: c.feld("is_day").and_then(J::zahl) == Some(0.0),
    })
}

/// Art des Wetters (WMO-Code), für Text und Bild.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Art {
    Klar,
    Wolkig,
    Bedeckt,
    Nebel,
    Niesel,
    Regen,
    Schnee,
    Gewitter,
}

pub fn art(code: u32) -> Art {
    match code {
        0 | 1 => Art::Klar,
        2 => Art::Wolkig,
        3 => Art::Bedeckt,
        45 | 48 => Art::Nebel,
        51..=57 => Art::Niesel,
        61..=67 | 80..=82 => Art::Regen,
        71..=77 | 85 | 86 => Art::Schnee,
        95..=99 => Art::Gewitter,
        _ => Art::Bedeckt,
    }
}

pub fn art_text(code: u32) -> &'static str {
    match art(code) {
        Art::Klar => t("Clear", "Klar"),
        Art::Wolkig => t("Partly cloudy", "Teils bewölkt"),
        Art::Bedeckt => t("Cloudy", "Bewölkt"),
        Art::Nebel => t("Fog", "Nebel"),
        Art::Niesel => t("Drizzle", "Nieselregen"),
        Art::Regen => t("Rain", "Regen"),
        Art::Schnee => t("Snow", "Schnee"),
        Art::Gewitter => t("Thunderstorm", "Gewitter"),
    }
}

/// Wochentag (0 = Montag) aus „JJJJ-MM-TT“.
pub fn wochentag(datum: &str) -> Option<usize> {
    Some((tage_aus(datum)? + 3).rem_euclid(7) as usize)
}

/// Tage seit 1970 aus „JJJJ-MM-TT“.
fn tage_aus(datum: &str) -> Option<i64> {
    let mut t = datum.split('-').map(|x| x.parse::<i64>().ok());
    let (j, m, d) = (t.next()??, t.next()??, t.next()??);
    // Tage seit 1970-01-01 (Donnerstag)
    let (j2, m2) = if m <= 2 { (j - 1, m + 9) } else { (j, m - 3) };
    let era = j2.div_euclid(400);
    let yoe = j2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// Kurzer Wochentag, 0 = Montag.
pub(crate) fn tagname(i: usize) -> &'static str {
    const EN: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const DE: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
    t(EN[i % 7], DE[i % 7])
}

// ------------------------------------------------------------ Zeichnen

/// Wettersymbol im Stil „KolibriOS“: einfarbige Kreise und Balken.
fn altes_symbol(z: &mut kern::grafik::Zeichner<'_>, x: i32, y: i32, g: i32, code: u32) {
    let balken = |z: &mut kern::grafik::Zeichner<'_>, x: i32, y: i32, w: i32, h: i32, c: u32| {
        z.fuellen565(x, y, w, h, kern::grafik::zu565(c))
    };
    let kreis = |z: &mut kern::grafik::Zeichner<'_>, cx: i32, cy: i32, r: i32, c: u32| {
        for dy in -r..=r {
            let dx = ((r * r - dy * dy) as f32).sqrt() as i32;
            balken(z, cx - dx, cy + dy, 2 * dx + 1, 1, c);
        }
    };
    let a = art(code);
    let sonne = 0xF2B705;
    let grau = if matches!(a, Art::Gewitter | Art::Regen) { 0x7A8494 } else { 0xA9B4C2 };
    let wolke = |z: &mut kern::grafik::Zeichner<'_>, y: i32| {
        kreis(z, x + g * 3 / 8, y + g / 2, g / 4, grau);
        kreis(z, x + g * 5 / 8, y + g * 2 / 5, g * 3 / 10, grau);
        balken(z, x + g / 8, y + g / 2, g * 3 / 4, g / 4, grau);
    };
    match a {
        Art::Klar => kreis(z, x + g / 2, y + g / 2, g * 3 / 10, sonne),
        Art::Wolkig => {
            kreis(z, x + g * 2 / 3, y + g / 3, g / 4, sonne);
            wolke(z, y + g / 8);
        }
        Art::Bedeckt => wolke(z, y),
        Art::Nebel => {
            for i in 0..3 {
                balken(z, x + g / 8, y + g / 4 + i * g / 5, g * 3 / 4, (g / 12).max(2), 0x9AA4B0);
            }
        }
        Art::Niesel | Art::Regen | Art::Schnee | Art::Gewitter => {
            wolke(z, y - g / 8);
            for i in 0..if a == Art::Niesel { 2 } else { 3 } {
                let (px, py) = (x + g / 4 + i * g / 4, y + g * 3 / 4);
                match a {
                    Art::Schnee => kreis(z, px, py, (g / 16).max(2), 0x8FB8E0),
                    Art::Gewitter if i == 1 => {
                        for k in 0..(g / 5).max(3) {
                            balken(z, px - k / 2, py - g / 10 + k, (g / 16).max(2), 1, sonne);
                        }
                    }
                    _ => balken(z, px, py - g / 16, (g / 24).max(2), (g / 6).max(3), 0x3A7AC0),
                }
            }
        }
    }
}

/// Farben der Wettersymbole je Grund.
pub(crate) struct Farbsatz {
    /// Wolke: Schattenseite und Oberseite; dieselbe bei Regen und Gewitter
    wolke: (u32, u32),
    trueb: (u32, u32),
    /// Regen und Schnee, Nebel, Mond
    pub nass: u32,
    pub nebel: u32,
    pub mond: u32,
}

impl Farbsatz {
    pub fn wolke(&self, trueb: bool) -> (u32, u32) {
        if trueb { self.trueb } else { self.wolke }
    }
    /// Passend zum Design.
    pub fn jetzt() -> &'static Farbsatz {
        farbsatz(kern::thema::farben())
    }
}

/// Auf weissen Karten und hellem Glas muss die Wolke zu sehen sein.
/// Farben der Wetterbilder zu den Farben der Fläche darunter.
pub(crate) fn farbsatz(f: &kern::thema::Farben) -> &'static Farbsatz {
    if f.dunkel { &AUF_DUNKEL } else { &AUF_HELL }
}

static AUF_HELL: Farbsatz = Farbsatz {
    wolke: (0x8E9FB8, 0xC6D1DF),
    trueb: (0x8D9AAD, 0xB9C4D3),
    nass: 0x2C6FDA,
    nebel: kern::thema::HELL.text2,
    mond: 0xF6B73C,
};
pub(crate) static AUF_DUNKEL: Farbsatz = Farbsatz {
    wolke: (0x9FB0C8, 0xE6EDF7),
    trueb: (0x66748A, 0x93A1B6),
    nass: 0x7DB4FF,
    nebel: kern::thema::DUNKEL.text2,
    mond: 0xFFCB57,
};
/// Klein auf Fotos und Glas (Sperrbildschirm): fast weiss.
pub(crate) static AUF_BILD: Farbsatz = Farbsatz {
    wolke: (0xC4D2E8, 0xFFFFFF),
    trueb: (0xAFC0DA, 0xEEF3FB),
    nass: 0xD3E6FF,
    nebel: 0xFFFFFF,
    mond: 0xFFD87A,
};

/// Z81: Wettersymbol mit glatten Kanten, `g` Punkte gross, linke obere Ecke
/// bei (x, y): Sonne, weisse Wolke mit Schattenseite, Regen, Schnee, Blitz.
pub fn z_symbol(z: &mut kern::grafik::Zeichner<'_>, x: i32, y: i32, g: i32, code: u32) {
    z_symbol_mit(z, (x, y, g), code, Farbsatz::jetzt());
}

/// Dasselbe mit den Farben `f`.
pub(crate) fn z_symbol_mit(z: &mut kern::grafik::Zeichner<'_>, (x, y, g): (i32, i32, i32), code: u32, f: &Farbsatz) {
    if kern::thema::oldschool() {
        return altes_symbol(z, x, y, g, code);
    }
    use kern::grafik::Ecken;
    // Lagen im 64er Raster
    let p = |v: i32| (v * g + 32) / 64;
    let kreis = |z: &mut kern::grafik::Zeichner<'_>, cx: i32, cy: i32, r: i32, c: u32| {
        let d = p(2 * r);
        z.rund(x + p(cx) - d / 2, y + p(cy) - d / 2, d, d, Ecken::rund(d / 2), c);
    };
    let sonne = |z: &mut kern::grafik::Zeichner<'_>, cx: i32, cy: i32, r: i32, strahlen: bool| {
        if strahlen {
            for (dx, dy) in [(0, -10), (7, -7), (10, 0), (7, 7), (0, 10), (-7, 7), (-10, 0), (-7, -7)] {
                let punkt = |k: i32| {
                    ((x * 640 + (cx * 10 + dx * k / 10) * g) / 64, (y * 640 + (cy * 10 + dy * k / 10) * g) / 64)
                };
                z.strich(punkt((r + 5) * 10), punkt((r + 10) * 10), p(4) * 10, 0xF6B73C);
            }
        }
        kreis(z, cx, cy, r, 0xF6B73C);
        kreis(z, cx - 1, cy - 1, r - 2, 0xFFCB57);
    };
    // Wolke: dunklere Unterseite, helle Oberseite (im dunklen Design gedämpft)
    let wolke = |z: &mut kern::grafik::Zeichner<'_>, dy: i32, trueb: bool| {
        let (unten, oben) = f.wolke(trueb);
        for (c, h) in [(unten, 2), (oben, 0)] {
            kreis(z, 20, 34 + dy + h, 10, c);
            kreis(z, 33, 28 + dy + h, 13, c);
            kreis(z, 45, 35 + dy + h, 9, c);
            z.rund(x + p(12), y + p(33 + dy + h), p(41), p(11), Ecken::rund(p(5)), c);
        }
    };
    let strich = |z: &mut kern::grafik::Zeichner<'_>, a: (i32, i32), b: (i32, i32), d: i32, c: u32| {
        let q = |(px, py): (i32, i32)| ((x * 640 + px * 10 * g) / 64, (y * 640 + py * 10 * g) / 64);
        z.strich(q(a), q(b), p(d * 10).max(12), c);
    };
    let blau = f.nass;
    match art(code) {
        Art::Klar => sonne(z, 32, 32, 14, true),
        Art::Wolkig => {
            sonne(z, 42, 21, 11, false);
            wolke(z, 4, false);
        }
        Art::Bedeckt => wolke(z, 0, false),
        Art::Nebel => {
            wolke(z, -8, false);
            for (i, (a, b)) in [(12, 52), (18, 56), (10, 46)].into_iter().enumerate() {
                strich(z, (a, 44 + i as i32 * 6), (b, 44 + i as i32 * 6), 3, f.nebel);
            }
        }
        a @ (Art::Niesel | Art::Regen) => {
            wolke(z, -6, a == Art::Regen);
            for px in if a == Art::Regen { &[20, 32, 44][..] } else { &[26, 40][..] } {
                strich(z, (px + 1, 44), (px - 2, if a == Art::Regen { 53 } else { 49 }), 3, blau);
            }
        }
        Art::Schnee => {
            wolke(z, -6, false);
            for (px, py) in [(20, 46), (32, 51), (44, 46)] {
                kreis(z, px, py, 3, blau);
            }
        }
        Art::Gewitter => {
            wolke(z, -6, true);
            strich(z, (35, 37), (28, 47), 4, 0xF6B73C);
            strich(z, (28, 47), (36, 46), 4, 0xF6B73C);
            strich(z, (36, 46), (30, 57), 4, 0xF6B73C);
        }
    }
}

/// Zustand des Programms.
#[derive(Default)]
struct Zustand {
    ort: Option<Ort>,
    wetter: Option<Wetter>,
    meldung: Option<String>,
    /// Ortssuche: Treffer zum Antippen
    treffer: Vec<Ort>,
    /// Z118: Stunden je Tag (wie `Wetter::tage`) und der gezeigte Tag
    stunden: Vec<Vec<Stunde>>,
    tag: Option<usize>,
    /// Z128: seit wann sich das grosse Symbol bewegt (1/100 s)
    beginn: u32,
    /// Z163: gezeigte Messung im Raum
    innen: Option<Messung>,
}

/// Das grosse Symbol der Wetteranzeige.
const BILD: (i32, i32, i32) = (18, 44, 84);
/// Zeit zwischen zwei Bildern seiner Bewegung (1/100 s).
const BILD_TAKT: u32 = 5;

/// Zuletzt geladenes Wetter, bis zum Ausschalten.
#[derive(Clone)]
struct Letztes {
    ort: Ort,
    /// Kalendertag des Abrufs: morgen stimmt „Heute“ nicht mehr
    tag: i64,
    wetter: Wetter,
    stunden: Vec<Vec<Stunde>>,
}

static LETZTES: std::sync::Mutex<Option<Letztes>> = std::sync::Mutex::new(None);

fn heute() -> i64 {
    kern::zeit::lokal(kern::zeit::unix()).div_euclid(86_400)
}

impl Zustand {
    /// Den letzten Stand übernehmen, wenn er noch zu Ort und Tag passt.
    fn erinnern(&mut self) {
        let Some(o) = self.ort.as_ref().filter(|_| !kern::thema::oldschool()) else { return };
        // gespeichert sind die Koordinaten gerundet
        let gleich = |l: &Ort| l.name == o.name && (l.lat - o.lat).abs() < 0.001 && (l.lon - o.lon).abs() < 0.001;
        if let Some(l) = crate::widgets::holen(&LETZTES).filter(|l| gleich(&l.ort) && l.tag == heute()) {
            (self.wetter, self.stunden) = (Some(l.wetter), l.stunden);
        }
    }

    /// Bewegt sich gerade das grosse Symbol? Dann die Sekunden seit Beginn.
    fn bewegt(&self) -> Option<f32> {
        let da = self.wetter.is_some() && self.treffer.is_empty() && !self.tag.is_some_and(|i| self.hat_verlauf(i));
        (da && crate::klangbild::Klangbild::an()).then(|| sys::zeitzaehler().wrapping_sub(self.beginn) as f32 / 100.0)
    }
    /// Nächstes Bild des grossen Symbols.
    fn bild_weiter(&self) {
        let (Some(t), Some(w)) = (self.bewegt(), &self.wetter) else { return };
        sys::neuzeichnen(3);
        crate::ui::grund((BILD.0, BILD.1, BILD.2, BILD.2));
        sys::malen(|m| crate::wetterbild::malen(m, BILD, w.code, w.nacht, Some(t)));
        sys::neuzeichnen(2);
    }

    /// Gibt es den Verlauf dieses Tages?
    fn hat_verlauf(&self, i: usize) -> bool {
        self.stunden.get(i).is_some_and(|s| s.len() > 3)
            && self.wetter.as_ref().is_some_and(|w| i < w.tage.len().min(5))
    }
    /// Zum nächsten (1) oder vorigen (−1) Tag; false, wenn es keinen gibt.
    fn blaettern(&mut self, um: i32) -> bool {
        let Some(neu) = self.tag.and_then(|t| t.checked_add_signed(um as isize)).filter(|i| self.hat_verlauf(*i))
        else {
            return false;
        };
        self.tag = Some(neu);
        sys::uebergang(-24 * um);
        true
    }
}

/// Glatter Verlauf durch die Werte (Catmull-Rom); `t` zählt in Werten.
fn dazwischen(v: &[Stunde], t: f32) -> f32 {
    let t = t.clamp(0.0, (v.len() - 1) as f32);
    let i = (t as usize).min(v.len() - 1);
    let u = t - i as f32;
    let w = |d: i32| v[(i as i32 + d).clamp(0, v.len() as i32 - 1) as usize].temp;
    let (a, b, c, d) = (w(-1), w(0), w(1), w(2));
    0.5 * (2.0 * b + (c - a) * u + (2.0 * a - 5.0 * b + 4.0 * c - d) * u * u + (3.0 * b - a - 3.0 * c + d) * u * u * u)
}

/// Kurve im Verlauf: links, Breite, höchster und tiefster Punkt; darunter die
/// Balken für den Regen auf ihrer Grundlinie.
const VX: i32 = 36;
const VB: i32 = 518;
const VOBEN: i32 = 118;
const VUNTEN: i32 = 164;
const REGEN_H: i32 = 26;
const REGEN_Y: i32 = 222;

/// Z118: Verlauf eines Tages.
fn verlauf_zeichnen(z: &Zustand, tag: usize) {
    use crate::ui::{self, Schrift, Zeichen};
    let (Some(wt), Some(st)) = (&z.wetter, z.stunden.get(tag)) else { return };
    let f = ui::farben();
    let w = FW - 10;
    let d = &wt.tage[tag];
    let titel = tage_aus(&d.datum).map_or_else(String::new, |t| crate::widgets::datum_text(t * 86_400));
    ui::kopf(K_ZURUECK, &titel);
    let (kalt, warm) = st.iter().fold((f32::MAX, f32::MIN), |(a, b), s| (a.min(s.temp), b.max(s.temp)));
    let spanne = (warm - kalt).max(3.0);
    let x_von = |h: f32| VX as f32 + h * VB as f32 / 23.0;
    // Stelle in der Liste zu einem x: die Stunden fehlen höchstens am Rand
    let erste = f32::from(st[0].h);
    let hoehe = |t: f32| VUNTEN as f32 - (dazwischen(st, t) - kalt) / spanne * (VUNTEN - VOBEN) as f32;
    let y_bei = |x: f32| hoehe((x - VX as f32) * 23.0 / VB as f32 - erste);
    let jetzt = (tag == 0)
        .then(|| wt.stand.as_ref())
        .flatten()
        .and_then(|s| Some(s.get(..2)?.parse::<f32>().ok()? + s.get(3..5)?.parse::<f32>().ok()? / 60.0));
    let kurz = format!("{}, {} / {}", art_text(d.code), temp(d.min), temp(d.max));
    sys::malen(|m| {
        ui::z_rechts(m, if tag > 0 { w - 104 } else { w - 60 }, 24, 190, Schrift::Klein, &kurz, f.text2);
        for (x, was, da) in [(w - 74, Zeichen::Zurueck, tag > 0), (w - 30, Zeichen::Vor, z.hat_verlauf(tag + 1))] {
            if da {
                ui::z_rund(m, f, x, 24, 17, was);
            }
        }
        ui::z_karte(m, f, (10, 50, w - 20, 200));
    });
    sys::malen(|m| {
        // Regen als Balken; die höchste Wahrscheinlichkeit steht darüber
        m.schleier(VX - 8, REGEN_Y, VB + 16, 1, f.text2, 10);
        for s in st.iter().filter(|s| s.regen > 0) {
            let (x, h) = (x_von(f32::from(s.h)) as i32, (i32::from(s.regen) * REGEN_H / 100).max(2));
            ui::z_schleier(m, (x - 6, REGEN_Y - h, 12, h), 3, (0x3A8DF0, 200));
        }
        let (von, bis) = (x_von(erste) as i32, x_von(f32::from(st[st.len() - 1].h)) as i32);
        crate::wlananalyse::z_kurve(m, (von, bis), REGEN_Y - REGEN_H - 4, &y_bei, 0xF0A030, true);
        if let Some(h) = jetzt {
            let x = x_von(h.min(23.0));
            m.schleier(x as i32, 92, 1, REGEN_Y - 92, f.text2, 14);
            m.scheibe(x as i32, y_bei(x) as i32, 12, 0xFFFFFF);
            m.scheibe(x as i32, y_bei(x) as i32, 8, kern::thema::akzent());
        }
    });
    sys::malen(|m| {
        for (i, s) in st.iter().enumerate().filter(|(_, s)| s.h % 3 == 0) {
            let x = x_von(f32::from(s.h)) as i32;
            crate::wetterbild::malen(m, (x - 15, 57, 30), s.code.into(), !s.hell, None);
            ui::z_mitte(m, x - 25, hoehe(i as f32) as i32 - 14, 50, Schrift::KleinFett, &temp(s.temp.into()), f.text);
            ui::z_mitte(m, x - 25, 236, 50, Schrift::Klein, &format!("{:02}:00", s.h), f.text2);
        }
        if let Some(s) = st.iter().max_by_key(|s| s.regen).filter(|s| s.regen >= 20) {
            let x = (x_von(f32::from(s.h)) as i32).clamp(VX + 14, VX + VB - 14);
            ui::z_mitte(
                m,
                x - 30,
                REGEN_Y - REGEN_H * i32::from(s.regen) / 100 - 9,
                60,
                Schrift::Klein,
                &format!("{} %", s.regen),
                f.text2,
            );
        }
    });
    if tag > 0 {
        ui::ziel(K_VORIGER, (w - 96, 2, 44, 44));
    }
    if z.hat_verlauf(tag + 1) {
        ui::ziel(K_NAECHSTER, (w - 52, 2, 44, 44));
    }
}

/// Temperatur, gerundet: „−3°“.
pub(crate) fn temp(v: f64) -> String {
    crate::minus(&format!("{}°", v.round() as i64))
}

/// Wetter im Stil „KolibriOS“: grosses Symbol, Werte als Text, fünf weisse
/// Felder für die Tage.
fn alt_zeichnen(z: &Zustand, w: i32) {
    use crate::alt::{breit, knopf, kuerzen, rechteck, text, text_mal};
    let blau = kern::thema::akzent();
    let ort = z.ort.as_ref().map_or(t("No place chosen yet.", "Noch kein Ort gewählt."), |o| o.name.as_str());
    text(12, 12, &kuerzen(ort, ((w - 260) / 8) as usize), 0x202020);
    if let Some(wt) = &z.wetter {
        sys::malen(|m| z_symbol(m, 16, 40, 96, wt.code));
        text_mal(130, 50, &temp(wt.temp), 0x202020, 2);
        text(130, 90, art_text(wt.code), 0x404040);
        text(
            130,
            112,
            &format!(
                "{} {} km/h   {} {} %",
                t("Wind", "Wind"),
                wt.wind.round() as i64,
                t("Humidity", "Feuchte"),
                wt.feuchte.round() as i64
            ),
            0x606060,
        );
        if let Some(s) = &wt.stand {
            text(w - 236, 44, &format!("{} {s}", t("As of", "Stand")), 0x707880);
        }
        if let Some(m) = &z.innen {
            text(w - 236, 64, &innen_text(m), 0x404040);
        }
        let sw = (w - 24) / 5;
        for (i, tag) in wt.tage.iter().take(5).enumerate() {
            let (x, y) = (12 + i as i32 * sw, 150);
            rechteck((x + 2, y, sw - 6, 96), 0xFFFFFF);
            let name = if i == 0 { t("Today", "Heute") } else { wochentag(&tag.datum).map_or("", tagname) };
            text(x + (sw - breit(name)) / 2, y + 8, name, 0x202020);
            sys::malen(|m| z_symbol(m, x + (sw - 40) / 2, y + 28, 40, tag.code));
            let s = format!("{} / {}", temp(tag.max), temp(tag.min));
            text(x + (sw - breit(&s)) / 2, y + 74, &s, 0x404040);
        }
    }
    if let Some(m) = &z.meldung {
        let farbe = if m.ends_with("...") { 0x1A5A9A } else { 0xB03020 };
        text(12, if z.wetter.is_some() { 134 } else { 48 }, &kuerzen(m, ((w - 24) / 8) as usize), farbe);
    }
    if let Some(m) = z.innen.filter(|_| z.wetter.is_none()) {
        text(12, 72, &innen_text(&m), 0x202020);
    }
    let name = if z.ort.is_some() { t("Place", "Ort") } else { t("Choose place", "Ort wählen") };
    knopf(K_ORT, (w - 236, 4, 110, 32), blau, name, 0xFFFFFF);
    knopf(K_NEU, (w - 120, 4, 110, 32), blau, t("Refresh", "Neu laden"), 0xFFFFFF);
}

/// Breite der Werte im Raum neben dem Wetter von draussen.
const INNEN_B: i32 = 110;

fn innen_text(m: &Messung) -> String {
    format!("{} {}, {} %", t("Indoors", "Drinnen"), m.grad(), m.prozent)
}

fn zeichnen(z: &Zustand) {
    use crate::ui::{self, Art as Knopf, Schrift, Zeichen};
    let f = ui::farben();
    sys::neuzeichnen(1);
    sys::fenster_fuellend((FX, FY, FW, FH), ui::fenstergrund(0xEEF2F7), t("Weather", "Wetter"));
    ui::seite();
    let w = FW - 10;
    if !z.treffer.is_empty() {
        // Zurück zur Wetteranzeige ohne Auswahl (wie in den anderen Programmen)
        ui::kopf(K_ZURUECK, t("Choose a place", "Ort wählen"));
        for (i, o) in z.treffer.iter().enumerate() {
            ui::wert_zeile(
                K_TREFFER + i as u32,
                (20, 48 + i as i32 * 40, w - 40, 40),
                &o.name,
                "",
                i + 1 < z.treffer.len(),
            );
        }
        sys::neuzeichnen(2);
        return;
    }
    if kern::thema::oldschool() {
        alt_zeichnen(z, w);
        sys::neuzeichnen(2);
        return;
    }
    if let Some(tag) = z.tag.filter(|i| z.hat_verlauf(*i)) {
        verlauf_zeichnen(z, tag);
        sys::neuzeichnen(2);
        return;
    }
    ui::knopf_mit(K_NEU, (w - 54, 0, 46, 40), Knopf::Normal, Some(Zeichen::Aktualisieren), "");
    let ort = if z.ort.is_some() { t("Place", "Ort") } else { t("Choose place", "Ort wählen") };
    let ob = kern::glatt::breite(Schrift::TextFett, ort) + 46;
    ui::knopf_mit(
        K_ORT,
        (w - 60 - ob, 0, ob, 40),
        if z.ort.is_some() { Knopf::Normal } else { Knopf::Haupt },
        Some(Zeichen::Ort),
        ort,
    );
    let platz = w - 60 - ob - 30;
    let laeuft = |m: &str| m.ends_with("...");
    match (&z.ort, &z.wetter) {
        (None, _) => {
            ui::text(
                18,
                if z.innen.is_some() { 12 } else { 20 },
                platz,
                Schrift::Titel,
                t("No place chosen yet", "Noch kein Ort gewählt"),
                f.text,
            );
            if let Some(m) = &z.innen {
                ui::text(18, 32, platz, Schrift::Klein, &innen_text(m), f.text2);
            }
        }
        (Some(o), wt) => {
            // von wann die Werte sind; was gerade läuft oder nicht ging
            let stand = wt.as_ref().and_then(|w| w.stand.as_ref()).map(|s| format!("{} {s}", t("As of", "Stand")));
            let innen = z.innen.filter(|_| wt.is_none()).map(|m| (innen_text(&m), f.text2));
            let zeile = match (&z.meldung, stand) {
                (Some(m), Some(s)) if wt.is_some() && !laeuft(m) => Some((format!("{s} · {m}"), f.orange)),
                (Some(m), _) if wt.is_some() => Some((m.clone(), if laeuft(m) { f.text2 } else { f.orange })),
                (_, s) => s.map(|s| (s, f.text2)).or(innen),
            };
            ui::text(18, if zeile.is_some() { 12 } else { 20 }, platz, Schrift::Titel, &o.name, f.text);
            if let Some((s, farbe)) = zeile {
                ui::text(18, 32, platz, Schrift::Klein, &s, farbe);
            }
        }
    }
    if let Some(wt) = &z.wetter {
        let (temperatur, seit) = (temp(wt.temp), z.bewegt());
        sys::malen(|m| {
            crate::wetterbild::malen(m, BILD, wt.code, wt.nacht, seit);
            let b = ui::z_text(m, 118, 84, 160, Schrift::Uhr, &temperatur, f.text);
            // Z163: rechts die Werte im Raum
            let innen = if z.innen.is_some() { INNEN_B } else { 0 };
            ui::z_text(m, 118 + b + 14, 72, w - 150 - b - innen, Schrift::Titel, art_text(wt.code), f.text);
            let details = format!(
                "{} {} km/h, {} {} %",
                t("Wind", "Wind"),
                wt.wind.round() as i64,
                t("humidity", "Feuchte"),
                wt.feuchte.round() as i64
            );
            ui::z_text(m, 118 + b + 14, 96, w - 150 - b - innen, Schrift::Klein, &details, f.text2);
            if let Some(i) = &z.innen {
                ui::z_rechts(m, w - 20, 72, INNEN_B, Schrift::Titel, &i.grad(), f.text);
                ui::z_rechts(
                    m,
                    w - 20,
                    96,
                    INNEN_B,
                    Schrift::Klein,
                    &format!("{} · {} %", t("Indoors", "Drinnen"), i.prozent),
                    f.text2,
                );
            }
        });
        // Vorschau: je Tag Symbol, Höchst- und Tiefstwert mit Balken in der
        // Spanne aller Tage
        let tage: Vec<_> = wt.tage.iter().take(5).collect();
        let (kalt, warm) = tage.iter().fold((f64::MAX, f64::MIN), |(a, b), d| (a.min(d.min), b.max(d.max)));
        let spanne = (warm - kalt).max(1.0);
        let sw = (w - 20) / 5;
        sys::malen(|m| {
            ui::z_karte(m, f, (10, 136, w - 20, 114));
            for (i, tag) in tage.iter().enumerate() {
                let x = 10 + i as i32 * sw;
                let name = if i == 0 { t("Today", "Heute") } else { wochentag(&tag.datum).map_or("", tagname) };
                let (stil, farbe) = if i == 0 { (Schrift::KleinFett, f.text) } else { (Schrift::Klein, f.text2) };
                ui::z_mitte(m, x, 150, sw, stil, name, farbe);
                if z.hat_verlauf(i) {
                    ui::z_zeichen(
                        m,
                        x + sw / 2 + kern::glatt::breite(stil, name) / 2 + 9,
                        150,
                        12,
                        Zeichen::Vor,
                        f.text2,
                    );
                }
                z_symbol(m, x + (sw - 44) / 2, 158, 44, tag.code);
                let (min, max) = (temp(tag.min), temp(tag.max));
                ui::z_text(m, x + 12, 218, 40, Schrift::Klein, &min, f.text2);
                ui::z_rechts(m, x + sw - 10, 218, 40, Schrift::KleinFett, &max, f.text);
                let (bx, bb) = (x + 12, sw - 24);
                ui::z_schleier(m, (bx, 234, bb, 5), 2, f.bahn);
                let a = ((tag.min - kalt) / spanne * f64::from(bb)) as i32;
                let e = ((tag.max - kalt) / spanne * f64::from(bb)) as i32;
                ui::z_schleier(m, (bx + a, 234, (e - a).max(6), 5), 2, (0xF0A030, 256));
            }
        });
        for i in (0..tage.len()).filter(|i| z.hat_verlauf(*i)) {
            ui::ziel(K_TAG + i as u32, (10 + i as i32 * sw + 2, 138, sw - 4, 110));
        }
    } else if let Some(m) = z.meldung.as_deref().filter(|m| !laeuft(m)) {
        // nichts zu zeigen: warum, und was hilft
        let ohne = !kern::wlan::zustand().verbunden;
        let (was, titel, satz) = match m.split_once(": ") {
            _ if ohne => (
                Zeichen::WlanAus,
                t("No Wi-Fi", "Kein WLAN"),
                t("Connect to load the forecast.", "Verbinden, um die Vorhersage zu laden."),
            ),
            Some((a, b)) => (Zeichen::Warnung, a, b),
            None => (Zeichen::Warnung, m, ""),
        };
        let ky = crate::netzwerk::leerzustand((12, 44, w - 24, 206), was, titel, satz, true);
        let l = (w / 2 - 90, ky, 180, 44);
        if ohne {
            ui::knopf(K_WLAN, l, Knopf::Haupt, t("Set up Wi-Fi", "WLAN einrichten"));
        } else if z.ort.is_some() {
            ui::knopf_mit(K_NOCHMAL, l, Knopf::Haupt, Some(Zeichen::Aktualisieren), t("Load again", "Neu laden"));
        }
    } else {
        let satz = z.meldung.as_deref().unwrap_or(if z.ort.is_none() {
            t("Choose a place to see the forecast", "Ort wählen, um die Vorhersage zu sehen")
        } else {
            ""
        });
        sys::malen(|m| {
            z_symbol(m, w / 2 - 40, 84, 80, 2);
            ui::z_mitte(m, 0, 190, w, Schrift::Text, satz, f.text2);
        });
    }
    sys::neuzeichnen(2);
}

/// Fehlertext des Abrufs, ohne WLAN verständlich.
fn abruf_fehler(e: &str) -> String {
    // Z59: Zustand statt gemerktem Ziel (nach dem Verbinden beim Start fehlte es)
    if kern::wlan::zustand().verbunden {
        format!("{}: {e}", t("No weather data", "Keine Wetterdaten"))
    } else {
        t("No Wi-Fi. Connect in Settings, Wi-Fi", "Kein WLAN. In den Einstellungen verbinden").to_string()
    }
}

fn laden(z: &mut Zustand) {
    let Some(o) = z.ort.clone() else { return };
    z.meldung = Some(t("Loading ...", "Lade ...").to_string());
    zeichnen(z);
    match kern::abruf::text(&stunden_url(&o)) {
        Ok((200, s)) => match json(&s).and_then(|j| wetter_aus(&j).map(|w| (w, j))) {
            Some((w, j)) => {
                crate::widgets::wetter_merken(&w);
                z.stunden = w.tage.iter().map(|t| stunden_aus(&j, &t.datum)).collect();
                crate::widgets::setzen(
                    &LETZTES,
                    Some(Letztes { ort: o.clone(), tag: heute(), wetter: w.clone(), stunden: z.stunden.clone() }),
                );
                z.wetter = Some(w);
                z.meldung = None;
            }
            None => z.meldung = Some(t("Weather data not readable", "Wetterdaten nicht lesbar").into()),
        },
        Ok((st, _)) => {
            z.meldung =
                Some(format!("{} (HTTP {st})", t("Weather service not available", "Wetterdienst nicht erreichbar")))
        }
        Err(e) => z.meldung = Some(abruf_fehler(&e)),
    }
    sys::debug_text(&format!("Wetter: {} – {:?}", o.name, z.wetter.as_ref().map(|w| (w.temp, w.code, w.tage.len()))));
}

/// Ortssuche; false = abgebrochen (Dialog geschlossen).
fn suchen(z: &mut Zustand) -> bool {
    let Some(q) = crate::dateimanager::name_dialog(t("Search place", "Ort suchen"), "") else { return false };
    z.meldung = Some(t("Searching ...", "Suche ...").to_string());
    zeichnen(z);
    // Board 25.11.: „zuerich“ findet Open-Meteo nicht (nur „Zürich“) – ohne
    // Treffer noch einmal mit ue/ae/oe als ü/ä/ö
    for (i, frage) in suchvarianten(&q).iter().enumerate() {
        match kern::abruf::text(&such_url(frage)) {
            Ok((200, s)) => match orte_lesen(&s) {
                Some(v) if !v.is_empty() => {
                    z.treffer = v;
                    z.meldung = None;
                    return true;
                }
                _ => z.meldung = Some(format!("{} \"{q}\"", t("No place found for", "Kein Ort gefunden für"))),
            },
            Ok((st, _)) => {
                z.meldung = Some(format!("{} (HTTP {st})", t("Search not available", "Suche nicht erreichbar")));
                return true;
            }
            Err(e) => {
                z.meldung = Some(abruf_fehler(&e));
                return true;
            }
        }
        sys::debug_text(&format!("Wetter: Suche {i} \"{frage}\" ohne Treffer"));
    }
    true
}

/// Suchtexte: wie getippt, dann ue/ae/oe als Umlaut (falls anders).
pub fn suchvarianten(q: &str) -> Vec<String> {
    let mut v = vec![q.to_string()];
    let u = q
        .replace("ue", "ü")
        .replace("ae", "ä")
        .replace("oe", "ö")
        .replace("Ue", "Ü")
        .replace("Ae", "Ä")
        .replace("Oe", "Ö");
    if u != q {
        v.push(u);
    }
    v
}

/// Argument „zeigen:Breite:Länge:Name“: diesen Ort anzeigen, ohne ihn zu
/// speichern (Bildschirmfotos ohne den eigenen Ort).
fn ort_aus_argument(a: &str) -> Option<Ort> {
    let mut t = a.trim().strip_prefix("zeigen:")?.splitn(3, ':');
    let lat: f64 = t.next()?.parse().ok()?;
    let lon: f64 = t.next()?.parse().ok()?;
    let name = t.next()?.trim();
    ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) && !name.is_empty()).then(|| Ort {
        name: name.into(),
        lat,
        lon,
    })
}

/// Programm „wetter“ (Argument „ort“: gleich die Ortssuche, „zeigen:…“ siehe
/// [`ort_aus_argument`], sonst der Ort aus den Einstellungen).
pub fn programm() {
    let mut z = Zustand {
        ort: ort_aus_argument(&kern::argumente()).or_else(crate::konfig::wetter_ort),
        beginn: sys::zeitzaehler(),
        innen: messung(),
        ..Default::default()
    };
    sys::maske(0x27);
    // Wischen im Verlauf: ein Tag je Bewegung
    let (mut wisch, mut wisch_t, mut fertig) = (0i32, 0u32, false);
    let mut netz = kern::wlan::zustand().verbunden;
    z.erinnern();
    // (mit einem Fühler gibt es auch ohne Ort etwas zu zeigen)
    if kern::argumente().trim() == "ort" || z.ort.is_none() && z.innen.is_none() {
        zeichnen(&z);
        // erste Suche ohne gespeicherten Ort abgebrochen: nichts anzuzeigen,
        // die App endet (Dauertest 26.11.: das leere Fenster blieb offen)
        // (mit einem Fühler bleibt der Raum zu zeigen)
        if !suchen(&mut z) && z.ort.is_none() && z.innen.is_none() {
            return;
        }
        zeichnen(&z);
    } else {
        if z.ort.is_some() {
            laden(&mut z);
        }
        zeichnen(&z);
    }
    loop {
        match sys::warte_ereignis_max(if z.bewegt().is_some() { BILD_TAKT } else { 100 }) {
            0 => {
                z.bild_weiter();
                if z.innen != messung() {
                    z.innen = messung();
                    zeichnen(&z);
                }
                // das WLAN ist da, und der letzte Versuch ging daneben
                let da = kern::wlan::zustand().verbunden;
                let vorher = core::mem::replace(&mut netz, da);
                let neu = da && !vorher;
                if neu && z.ort.is_some() && z.meldung.is_some() && z.treffer.is_empty() && !kern::thema::oldschool() {
                    laden(&mut z);
                    zeichnen(&z);
                }
            }
            1 => zeichnen(&z),
            3 => {
                let id = sys::knopf_id() >> 8;
                match id {
                    1 => return,
                    K_WLAN => {
                        crate::einstellungen::oeffnen("wifi");
                    }
                    K_ORT => {
                        let _ = suchen(&mut z);
                        zeichnen(&z);
                    }
                    K_NEU | K_NOCHMAL => {
                        laden(&mut z);
                        zeichnen(&z);
                    }
                    K_ZURUECK => {
                        if z.treffer.is_empty() && z.tag.take().is_some() {
                            sys::uebergang(24);
                        }
                        z.treffer.clear();
                        zeichnen(&z);
                    }
                    K_VORIGER | K_NAECHSTER => {
                        if z.blaettern(if id == K_VORIGER { -1 } else { 1 }) {
                            zeichnen(&z);
                        }
                    }
                    i if (K_TAG..K_TAG + 5).contains(&i) && z.hat_verlauf((i - K_TAG) as usize) => {
                        z.tag = Some((i - K_TAG) as usize);
                        sys::uebergang(-24);
                        zeichnen(&z);
                    }
                    i if i >= K_TREFFER && ((i - K_TREFFER) as usize) < z.treffer.len() => {
                        let o = z.treffer[(i - K_TREFFER) as usize].clone();
                        z.treffer.clear();
                        crate::konfig::wetter_ort_setzen(&o);
                        z.ort = Some(o);
                        z.wetter = None;
                        z.stunden.clear();
                        laden(&mut z);
                        zeichnen(&z);
                    }
                    _ => {}
                }
            }
            6 => {
                let s = sys::maus(7);
                let (sx, sy) = ((s >> 16) as i16 as i32, s as i16 as i32);
                if z.tag.is_none() || !z.treffer.is_empty() || sx == 0 || sx.abs() < sy.abs() {
                    continue;
                }
                let jetzt = sys::zeitzaehler();
                if jetzt.wrapping_sub(core::mem::replace(&mut wisch_t, jetzt)) > 30 {
                    (wisch, fertig) = (0, false);
                }
                wisch += sx;
                if !fertig && wisch.abs() >= 5 {
                    fertig = true;
                    if z.blaettern(wisch.signum()) {
                        zeichnen(&z);
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ort_zum_zeigen() {
        let o = ort_aus_argument("zeigen:46.948:7.4474:Bern").unwrap();
        assert_eq!((o.name.as_str(), o.lat, o.lon), ("Bern", 46.948, 7.4474));
        assert_eq!(ort_aus_argument("zeigen:1:2:Ort: mit Doppelpunkt").unwrap().name, "Ort: mit Doppelpunkt");
        for a in ["", "ort", "zeigen:", "zeigen:91:0:X", "zeigen:0:181:X", "zeigen:1:2:", "zeigen:a:2:X", "1:2:X"] {
            assert!(ort_aus_argument(a).is_none(), "{a}");
        }
    }

    /// Z118: Stunden eines Tages, auch mit Lücken; die Kurve geht durch die
    /// Werte.
    #[test]
    fn stunden_eines_tages() {
        let j = json(
            r#"{"hourly":{"time":["2026-11-25T22:00","2026-11-25T23:00","2026-11-26T00:00","2026-11-26T01:00","2026-11-26T02:00"],"temperature_2m":[3.0,2.5,2.0,null,1.0],"weather_code":[0,1,61,61,3],"precipitation_probability":[0,5,80,90,null],"is_day":[0,0,0,0,1]}}"#,
        )
        .unwrap();
        let v = stunden_aus(&j, "2026-11-26");
        assert_eq!(
            v,
            [
                Stunde { h: 0, temp: 2.0, code: 61, regen: 80, hell: false },
                Stunde { h: 2, temp: 1.0, code: 3, regen: 0, hell: true }
            ]
        );
        assert_eq!(stunden_aus(&j, "2026-11-25").len(), 2);
        assert!(stunden_aus(&j, "2026-11-27").is_empty() && stunden_aus(&J::Null, "2026-11-25").is_empty());
        let v: Vec<Stunde> =
            [1.0f32, 4.0, 2.0].iter().map(|&temp| Stunde { h: 0, temp, code: 0, regen: 0, hell: true }).collect();
        assert_eq!([0.0, 1.0, 2.0, 9.0, -1.0].map(|t| dazwischen(&v, t)), [1.0, 4.0, 2.0, 2.0, 1.0]);
        assert!((2.0..4.0).contains(&dazwischen(&v, 0.5)));
        let o = Ort { name: "Bern".into(), lat: 46.948, lon: 7.4474 };
        assert!(stunden_url(&o).starts_with(&wetter_url(&o)));
    }

    #[test]
    fn json_und_open_meteo() {
        let s = r#"{"latitude":47.36,"current":{"time":"2026-11-25T15:00","temperature_2m":4.6,"relative_humidity_2m":81,"weather_code":61,"wind_speed_10m":12.3},"daily":{"time":["2026-11-25","2026-11-26","2026-11-27"],"weather_code":[61,3,0],"temperature_2m_max":[6.1,5.0,7.9],"temperature_2m_min":[1.2,-0.4,-2.0]}}"#;
        let w = wetter_lesen(s).expect("lesbar");
        assert_eq!((w.temp, w.code, w.feuchte), (4.6, 61, 81.0));
        assert_eq!(w.tage.len(), 3);
        assert_eq!(w.tage[1], Tag { datum: "2026-11-26".into(), code: 3, max: 5.0, min: -0.4 });
        assert_eq!(w.stand.as_deref(), Some("15:00"), "Z42: Zeit der Messung");
        assert_eq!(wetter_lesen(&s.replace("\"time\":\"2026-11-25T15:00\",", "")).expect("ohne Zeit").stand, None);
        // null in der Vorhersage: dieser Tag entfällt, die anderen behalten
        // ihre Werte (vorher rutschte 7,9 auf den 26.)
        let n = s.replace("[6.1,5.0,7.9]", "[6.1,null,7.9]");
        let w = wetter_lesen(&n).expect("lesbar");
        assert_eq!(
            w.tage.iter().map(|t| (t.datum.as_str(), t.max)).collect::<Vec<_>>(),
            [("2026-11-25", 6.1), ("2026-11-27", 7.9)]
        );
        let o = orte_lesen(r#"{"results":[{"name":"Zürich","latitude":47.36667,"longitude":8.55,"country":"Schweiz","admin1":"Zürich"},{"name":"Zurich","latitude":43.4,"longitude":-79.0,"country":"Kanada","admin1":"Ontario"}],"generationtime_ms":0.5}"#).unwrap();
        assert_eq!(o[0].name, "Zürich, Schweiz");
        assert_eq!(o[1].name, "Zurich, Ontario, Kanada");
        assert_eq!(orte_lesen(r#"{"generationtime_ms":0.3}"#), Some(vec![]));
        assert!(json("{\"a\":").is_none());
        assert_eq!(art(0), Art::Klar);
        assert_eq!(art(95), Art::Gewitter);
        assert_eq!(wochentag("2026-11-25"), Some(2)); // Mittwoch
        assert_eq!(wochentag("2024-02-29"), Some(3)); // Donnerstag
        assert!(such_url("St. Gallen").contains("name=St.%20Gallen"));
        assert_eq!(suchvarianten("zuerich"), vec!["zuerich".to_string(), "zürich".to_string()]);
        assert_eq!(suchvarianten("Bern"), vec!["Bern".to_string()]);
    }
}
