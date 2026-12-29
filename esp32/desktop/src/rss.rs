//! Z59: Nachrichten (RSS/Atom). Bis zu vier Feeds stehen oben als Reiter
//! (Schlüssel `rss` der Konfiguration, `Name=URL;…`; ohne Eintrag drei
//! Vorgaben). Ein Reiter lädt den Feed und zeigt die Meldungen (Titel,
//! Datum); ein Tipp zeigt die Meldung mit Text, „Im Browser“ öffnet den
//! Link. „+“ fügt einen Feed hinzu, „…“ oder ein Tipp auf den offenen Reiter
//! lädt neu oder entfernt ihn. Wischen schiebt Liste und Text.
//!
//! Gelesen werden RSS 2.0 (`item`: title, link, description, pubDate) und
//! Atom (`entry`: title, link href, summary/content, updated) – ohne
//! XML-Bibliothek: CDATA, Entitäten und HTML im Text werden entfernt.

use crate::Satz;
use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use kern::abruf::{Nebenher, STAPEL_TLS};
use kern::glatt;
use kern::grafik::Zeichner;
use kern::sprache::t;
use kern::sys;

pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;
pub const MAX_FEEDS: usize = 4;
const MAX_MELDUNGEN: usize = 60;
/// Reiter der Feeds (+ Nummer)
pub const K_REITER: u32 = 10;
pub const K_NEU: u32 = 20;
/// Menü des offenen Feeds (neu laden, entfernen)
pub const K_MEHR: u32 = 21;
/// nach einem Fehler: noch einmal laden
pub const K_LADEN: u32 = 22;
pub const K_ZURUECK: u32 = 23;
pub const K_BROWSER: u32 = 24;
/// ohne WLAN: „WLAN einrichten“ (Z124)
pub const K_WLAN: u32 = 25;
/// Meldungen (+ Nummer in der Liste)
pub const K_MELDUNG: u32 = 30;

/// Arbeitsbereich: Breite, Höhe.
const IW: i32 = FW - 10;
fn ih() -> i32 {
    FH - 53 + crate::hoeher(24)
}
/// Kopf: Reiter und runde Knöpfe bzw. „Zurück“ (44 px)
const KOPF_CY: i32 = 24;
/// Sicht der Liste bzw. des Textes (bis zum unteren Rand)
fn sicht() -> Lage {
    (0, 50, IW, ih() - 50)
}
/// Platz für einen Hinweis unter ihr
const HINWEIS_H: i32 = 46;
const ZEILE_H: i32 = 48;
/// Lesetext: linker Rand, Breite, Zeilenabstand
const TEXT_X: i32 = 18;
const TEXT_B: i32 = IW - 2 * TEXT_X - 4;
const TEXT_H: i32 = 23;
/// Zeilenabstand der Überschrift
const TITEL_H: i32 = 28;

/// Vorgaben ohne gespeicherte Feeds: Adressen, die nicht weiterleiten (jeder
/// Umweg kostet am Gerät eine neue verschlüsselte Verbindung, 0,6 s).
pub const VORGABEN: [(&str, &str); 3] = [
    ("Tagesschau", "https://www.tagesschau.de/infoservices/alle-meldungen-100~rss2.xml"),
    ("SRF News", "https://www.srf.ch/news/bnf/rss/1646"),
    ("heise", "https://www.heise.de/rss/heise-atom.xml"),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meldung {
    pub titel: String,
    pub link: String,
    pub text: String,
    pub datum: String,
}

// ------------------------------------------------------------ Lesen

/// Inhalt der Blöcke `<tag …>…</tag>` (Tagname genau, auch mit Präfix).
fn bloecke<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let mut v = Vec::new();
    let auf = format!("<{tag}");
    let zu = format!("</{tag}>");
    let mut rest = xml;
    while let Some(i) = rest.find(&auf) {
        let nach = &rest[i + auf.len()..];
        // genau dieser Tag (nicht <itemFoo)
        if !nach.starts_with(['>', ' ', '\n', '\r', '\t', '/']) {
            rest = nach;
            continue;
        }
        let Some(ende_kopf) = nach.find('>') else { break };
        if nach[..ende_kopf].ends_with('/') {
            v.push("");
            rest = &nach[ende_kopf + 1..];
            continue;
        }
        let inhalt = &nach[ende_kopf + 1..];
        let Some(e) = inhalt.find(&zu) else { break };
        v.push(&inhalt[..e]);
        rest = &inhalt[e + zu.len()..];
    }
    v
}

/// Erstes Feld `tag` im Block (roh).
fn feld<'a>(block: &'a str, tag: &str) -> Option<&'a str> {
    bloecke(block, tag).into_iter().next()
}

/// Kopf `<tag …>` (Attribute) aller Vorkommen.
fn koepfe<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let auf = format!("<{tag}");
    let mut v = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find(&auf) {
        let nach = &rest[i + auf.len()..];
        if nach.starts_with([' ', '\n', '\r', '\t']) {
            if let Some(e) = nach.find('>') {
                v.push(&nach[..e]);
            }
        }
        rest = nach;
    }
    v
}

fn attribut(kopf: &str, name: &str) -> Option<String> {
    for q in ['"', '\''] {
        let such = format!("{name}={q}");
        let mut rest = kopf;
        while let Some(i) = rest.find(&such) {
            // ganzes Wort (nicht data-href)
            let davor = rest[..i].chars().last();
            let wert = &rest[i + such.len()..];
            if davor.is_none_or(|c| c.is_whitespace()) {
                return wert.find(q).map(|e| entitaeten(&wert[..e]));
            }
            rest = wert;
        }
    }
    None
}

/// HTML-/XML-Entitäten auflösen.
pub fn entitaeten(s: &str) -> String {
    let mut aus = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        aus.push_str(&rest[..i]);
        let nach = &rest[i + 1..];
        let ende = nach.bytes().take(11).position(|b| b == b';');
        let ersatz = ende.and_then(|e| {
            let n = &nach[..e];
            let c = match n {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "shy" => Some('\u{AD}'),
                "auml" => Some('ä'),
                "ouml" => Some('ö'),
                "uuml" => Some('ü'),
                "Auml" => Some('Ä'),
                "Ouml" => Some('Ö'),
                "Uuml" => Some('Ü'),
                "szlig" => Some('ß'),
                "eacute" => Some('é'),
                "egrave" => Some('è'),
                "agrave" => Some('à'),
                "ndash" => Some('–'),
                "mdash" => Some('—'),
                "hellip" => Some('…'),
                "laquo" => Some('«'),
                "raquo" => Some('»'),
                "bdquo" => Some('„'),
                "ldquo" => Some('“'),
                "rdquo" => Some('”'),
                "lsquo" => Some('‘'),
                "rsquo" => Some('’'),
                "euro" => Some('€'),
                _ => n
                    .strip_prefix("#x")
                    .or_else(|| n.strip_prefix("#X"))
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| n.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            }?;
            Some((c, e))
        });
        match ersatz {
            Some((c, e)) => {
                aus.push(c);
                rest = &nach[e + 1..];
            }
            None => {
                aus.push('&');
                rest = nach;
            }
        }
    }
    aus.push_str(rest);
    aus
}

/// HTML-Tags entfernen. Review Z59: „<“ beginnt nur einen Tag, wenn ein
/// Buchstabe, „/“, „!“ oder „?“ folgt – „Preis < 5“ bleibt Text.
fn ohne_tags(s: &str) -> String {
    let mut aus = String::with_capacity(s.len());
    let mut im_tag = false;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '<' if !im_tag && it.peek().is_some_and(|n| n.is_ascii_alphabetic() || matches!(n, '/' | '!' | '?')) => {
                im_tag = true;
                aus.push(' ');
            }
            '>' if im_tag => im_tag = false,
            c if !im_tag => aus.push(c),
            _ => {}
        }
    }
    aus
}

/// Rohtext eines Felds lesbar machen: CDATA, Entitäten (auch doppelt
/// kodiertes HTML), Tags, Leerraum.
pub fn saeubern(s: &str) -> String {
    let s = s.replace("<![CDATA[", "").replace("]]>", "");
    let s = ohne_tags(&entitaeten(&ohne_tags(&s)));
    let s = ohne_tags(&entitaeten(&s));
    darstellbar(&s).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Was die Schrift kennt, bleibt („Zitat“, 5 €); die Pixelschrift im Stil
/// „KolibriOS“ kennt nur Unicode bis U+058A (Latein, Griechisch, Kyrillisch):
/// Gedankenstriche usw. dort als ASCII. Unbekanntes (Emoji, …) wird ein
/// Leerzeichen statt eines Kästchens, Unsichtbares (Trennstellen) fällt weg.
pub fn darstellbar(s: &str) -> String {
    let alt = kern::thema::oldschool();
    let mut aus = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{AD}' | '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FE0F}' | '\u{FEFF}' => {}
            // (U+0080 bis U+009F: Zeichen aus Windows-1252, von Radiosendern)
            '\u{A0}'.. if !alt && kern::glatt::kennt(Schrift::Text, c) => aus.push(c),
            '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{96}' | '\u{97}' => aus.push('-'),
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{2032}' | '\u{2039}' | '\u{203A}' | '\u{91}' | '\u{92}' => aus.push('\''),
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{2033}' | '\u{84}' | '\u{93}' | '\u{94}' => aus.push('"'),
            '\u{2026}' | '\u{85}' => aus.push_str("..."),
            '\u{2022}' => aus.push('·'),
            '\u{20AC}' | '\u{80}' => aus.push_str("EUR"),
            c if (c as u32) < 0x58B => aus.push(c),
            _ => aus.push(' '),
        }
    }
    aus
}

const MONATE: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Datum kurz: „21.12.2026 10:15“ aus RFC 822 (RSS) oder ISO 8601 (Atom);
/// unbekannt: wie geliefert.
pub fn datum_kurz(s: &str) -> String {
    let s = s.trim();
    // ISO: 2026-12-21T10:15:00Z
    // Review Z59: nur reines ASCII schneiden (sonst Absturz mitten im Zeichen)
    let gelesen = if s.is_ascii() && s.len() >= 16 && s.as_bytes()[4] == b'-' && s.as_bytes()[10] == b'T' {
        ortszeit(&s[8..10], s[5..7].parse().unwrap_or(0), &s[..4], &s[11..])
    } else {
        // RFC 822: Sat, 21 Dec 2026 10:15:00 +0100
        let mut teile = s.split_once(',').map_or(s, |(_, r)| r).trim_start().splitn(4, ' ');
        let mut teil = || teile.next().unwrap_or("");
        let (tag, monat, jahr, zeit) = (teil(), teil(), teil(), teil());
        MONATE.iter().position(|n| monat.eq_ignore_ascii_case(n)).and_then(|m| ortszeit(tag, m as u32 + 1, jahr, zeit))
    };
    gelesen.unwrap_or_else(|| s.to_string())
}

/// Zeitzonen mit Namen (RFC 822 und die hiesigen), Stunden vor UTC.
const ZONEN: [(&str, i64); 18] = [("Z", 0), ("GMT", 0), ("UT", 0), ("UTC", 0), ("WET", 0), ("BST", 1), ("CET", 1), ("MEZ", 1), ("CEST", 2), ("MESZ", 2), ("EST", -5), ("EDT", -4), ("CST", -6), ("CDT", -5), ("MST", -7), ("MDT", -6), ("PDT", -7), ("PST", -8)];

/// Datum und `zeit` („10:15:00 +0100“, „…Z“, „… GMT“) in der Zeit, die hier
/// gilt; ohne Zone oder mit einer unbekannten bleibt sie, wie sie ist.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn ortszeit(tag: &str, m: u32, jahr: &str, zeit: &str) -> Option<String> {
    use kern::zeit::{datum_aus_tagen, lokal, tage_aus_datum};
    let zahl = |s: Option<&str>| s.and_then(|s| s.parse::<i64>().ok());
    // „10:15“ und „1015“
    let minuten = |s: &str| Some(zahl(s.get(..2))? * 60 + zahl(s.get(2..4)).or(zahl(s.get(3..5)))?);
    let mut l = tage_aus_datum(jahr.parse::<u16>().ok()?.into(), m, tag.parse::<u8>().ok()?.into()) * 86_400 + minuten(zeit)? * 60;
    let zone = match zeit.find(['+', '-']) {
        Some(ab) => minuten(zeit.get(ab + 1..)?).map(|m| if zeit.as_bytes()[ab] == b'-' { -m } else { m }),
        None => {
            let name = zeit.trim_start_matches(|c: char| !c.is_ascii_alphabetic());
            ZONEN.iter().find(|z| name.trim_end().eq_ignore_ascii_case(z.0)).map(|z| z.1 * 60)
        }
    };
    if let Some(zone) = zone {
        l = lokal(l - zone * 60);
    }
    let (y, m, d) = datum_aus_tagen(l.div_euclid(86_400));
    let s = l.rem_euclid(86_400) / 60;
    Some(format!("{d:02}.{m:02}.{y} {:02}:{:02}", s / 60, s % 60))
}

/// Feed lesen: (Titel des Feeds, Meldungen).
pub fn lesen(xml: &str) -> (String, Vec<Meldung>) {
    let atom = !xml.contains("<item") && xml.contains("<entry");
    let bl = bloecke(xml, if atom { "entry" } else { "item" });
    let kopf_ende = xml.find(if atom { "<entry" } else { "<item" }).unwrap_or(xml.len());
    let feed_titel = feld(&xml[..kopf_ende], "title").map(saeubern).unwrap_or_default();
    let meldungen = bl
        .into_iter()
        .take(MAX_MELDUNGEN)
        .map(|b| {
            let titel = feld(b, "title").map(saeubern).unwrap_or_default();
            let link = if atom {
                let k = koepfe(b, "link");
                let besser = k.iter().find(|k| attribut(k, "rel").is_none_or(|r| r == "alternate")).or(k.first());
                besser.and_then(|k| attribut(k, "href")).unwrap_or_default()
            } else {
                feld(b, "link").map(saeubern).unwrap_or_default()
            };
            let text = ["description", "summary", "content:encoded", "content"]
                .iter()
                .find_map(|f| feld(b, f).map(saeubern).filter(|s| !s.is_empty()))
                .unwrap_or_default();
            let datum = ["pubDate", "updated", "published", "dc:date"].iter().find_map(|f| feld(b, f)).map(|d| datum_kurz(&saeubern(d))).unwrap_or_default();
            Meldung { titel, link, text, datum }
        })
        .filter(|m| !m.titel.is_empty() || !m.text.is_empty())
        .collect();
    (feed_titel, meldungen)
}

/// Zeilen zu höchstens `breite` Zeichen (an Wortgrenzen, lange Wörter
/// werden geteilt).
pub fn umbrechen(s: &str, breite: usize) -> Vec<String> {
    let mut zeilen = Vec::new();
    let mut z = String::new();
    for wort in s.split_whitespace() {
        let mut wort: Vec<char> = wort.chars().collect();
        loop {
            let n = z.chars().count();
            let platz = if n == 0 { breite } else { breite.saturating_sub(n + 1) };
            if wort.len() <= platz {
                if n > 0 {
                    z.push(' ');
                }
                z.extend(wort.iter());
                break;
            }
            if n > 0 {
                zeilen.push(std::mem::take(&mut z));
                continue;
            }
            // Wort länger als eine Zeile
            zeilen.push(wort.drain(..breite).collect());
        }
    }
    if !z.is_empty() {
        zeilen.push(z);
    }
    zeilen
}

/// Feeds aus der Konfiguration (`Name=URL;…`), sonst die Vorgaben.
pub fn feeds_lesen(s: Option<&str>) -> Vec<(String, String)> {
    match s {
        None => VORGABEN.iter().map(|(n, u)| (n.to_string(), u.to_string())).collect(),
        Some(s) => s
            .split(';')
            .filter_map(|e| e.split_once('='))
            .map(|(n, u)| (n.trim().to_string(), u.trim().to_string()))
            .filter(|(n, u)| !n.is_empty() && (u.starts_with("https://") || u.starts_with("http://")))
            .take(MAX_FEEDS)
            .collect(),
    }
}

pub fn feeds_text(f: &[(String, String)]) -> String {
    f.iter().map(|(n, u)| format!("{}={}", n.replace([';', '='], " "), u.replace(';', "%3B"))).collect::<Vec<_>>().join(";")
}

/// Eingabe zu einer Adresse: ohne Schema „https://“ davor.
pub fn adresse(s: &str) -> String {
    let s = s.trim();
    if s.contains("://") { s.to_string() } else { format!("https://{s}") }
}

/// Name aus der Adresse (Rechnername ohne „www.“).
pub fn name_aus_url(u: &str) -> String {
    let rest = u.split_once("://").map_or(u, |(_, r)| r);
    let host = rest.split(['/', '?', ':']).next().unwrap_or(rest);
    host.trim_start_matches("www.").chars().take(14).collect()
}

// ------------------------------------------------------------ Anzeige

/// Was eine Meldung unten bzw. in der leeren Liste bedeutet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hinweis {
    Laedt,
    Fehler,
    Info,
}

/// Offene Meldung, umbrochen auf die Breite des Fensters.
struct Umbruch {
    /// im Stil „KolibriOS“ (andere Schrift, andere Breiten)
    alt: bool,
    titel: Vec<String>,
    text: Vec<String>,
}

impl Umbruch {
    fn neu(m: &Meldung) -> Umbruch {
        Umbruch {
            alt: kern::thema::oldschool(),
            titel: if m.titel.is_empty() { Vec::new() } else { umbruch(Schrift::Gross, &m.titel, TEXT_B) },
            text: if m.text.is_empty() { Vec::new() } else { umbruch(Schrift::Text, &m.text, TEXT_B) },
        }
    }

    /// Höhe von Titel, Datum und Text.
    fn hoehe(&self) -> i32 {
        self.titel.len() as i32 * TITEL_H + 40 + self.text.len().max(1) as i32 * TEXT_H + 16
    }

    /// Hier beginnt der Text, unter Titel und Datum.
    fn kopf(&self) -> i32 {
        6 + self.titel.len() as i32 * TITEL_H + 24 + 6
    }
}

#[derive(Default)]
struct Zustand {
    feeds: Vec<(String, String)>,
    aktiv: usize,
    /// Seit wann (1/100 s)
    aktiv_ab: u32,
    /// geladene Meldungen je Feed
    geladen: Vec<Option<Vec<Meldung>>>,
    lauf: Bildlauf,
    /// offene Meldung (Index), ihr Umbruch und Bildlauf
    offen: Option<usize>,
    umbruch: Option<Umbruch>,
    text: Bildlauf,
    meldung: Option<(Satz, Hinweis)>,
    /// Adresse des Feeds, der gerade kommt
    kommt: Option<(String, Nebenher<Result<Vec<Meldung>, Satz>>)>,
}

static ZUSTAND: crate::Textmerker = crate::Textmerker::neu();
static MELDUNG: crate::Textmerker = crate::Textmerker::neu();

/// Für Tests: die angezeigte Meldung (Fehler, Hinweis).
pub fn meldung() -> String {
    MELDUNG.holen()
}

/// Für Tests: „Feed N, Meldungen M, offen O, oben X, Text T“ (X, T in
/// Bildpunkten).
pub fn zuletzt() -> String {
    ZUSTAND.holen()
}

// Inter kennt kein Griechisch und Kyrillisch: Kommt so ein Zeichen vor, steht
// die ganze Zeile in der Systemschrift (8 Punkte je Zeichen). Auch für die
// Titel von Musik und Internetradio.

fn fremd(stil: Schrift, s: &str) -> bool {
    !kern::thema::oldschool() && s.chars().any(|c| c as u32 >= 0x180 && (c as u32) < 0x58B && !glatt::kennt(stil, c))
}

pub(crate) fn textbreite(stil: Schrift, s: &str) -> i32 {
    if fremd(stil, s) { s.chars().count() as i32 * 8 } else { glatt::breite(stil, s) }
}

/// Umbrechen auf `max` Bildpunkte.
pub(crate) fn umbruch(stil: Schrift, s: &str, max: i32) -> Vec<String> {
    if fremd(stil, s) { umbrechen(s, (max / 8) as usize) } else { glatt::umbrechen(stil, s, max) }
}

/// Wie [`ui::z_text`], mit der Systemschrift für fremde Zeichen.
pub(crate) fn z_zeile(z: &mut Zeichner<'_>, x: i32, cy: i32, max: i32, stil: Schrift, s: &str, farbe: u32) {
    if !fremd(stil, s) {
        ui::z_text(z, x, cy, max, stil, s, farbe);
        return;
    }
    let (n, platz) = (s.chars().count() as i32, max / 8);
    let zeigen = if n > platz { platz - 2 } else { n };
    let punkte = if n > platz { ".." } else { "" };
    for (i, c) in s.chars().take(zeigen.max(0) as usize).chain(punkte.chars()).enumerate() {
        kern::schrift::glatt_zeichnen(z, &[c as u32], kern::schrift::Kodierung::Utf8, 1, x + 8 * i as i32, cy - 8, kern::grafik::zu565(farbe));
    }
}

fn meldungen(z: &Zustand) -> &[Meldung] {
    z.geladen.get(z.aktiv).and_then(|g| g.as_deref()).unwrap_or(&[])
}

/// Die offene Meldung.
fn offen(z: &Zustand) -> Option<usize> {
    z.offen.filter(|&i| i < meldungen(z).len())
}

/// Schwebt unten eine Meldung über der Liste oder dem Text?
fn mit_hinweis(z: &Zustand) -> bool {
    z.meldung.is_some() && (!meldungen(z).is_empty() || z.feeds.is_empty())
}

/// Die Liste bzw. der offene Text als Rollfläche; None: Es gibt keine.
fn mit_sicht<R>(z: &mut Zustand, f: impl FnOnce(&ui::Rollbild<'_>, &mut Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> Option<R> {
    let (x, y, b, h) = sicht();
    // unten steht der Hinweis
    let h = if mit_hinweis(z) { h - HINWEIS_H } else { h };
    let bild = |inhalt: i32| ui::Rollbild::neu((x, y, b, h), inhalt).leiste((IW - 8, y + 4, 3, h - 12), 0);
    let e;
    if let Some(i) = offen(z) {
        let u = z.umbruch.as_ref()?;
        let mut lauf = z.text;
        e = f(&bild(u.hoehe()).nr(0, 1000 + i as u32).zeilen(u.kopf(), TEXT_H), &mut lauf, &mut |teil| text_malen(&meldungen(z)[i], u, teil));
        z.text = lauf;
    } else {
        let n = meldungen(z).len() as i32;
        if n == 0 {
            return None;
        }
        let mut lauf = z.lauf;
        e = f(&bild(n * ZEILE_H).nr(0, z.aktiv as u32).zeilen(0, ZEILE_H), &mut lauf, &mut |teil| liste_malen(z, teil));
        z.lauf = lauf;
    }
    Some(e)
}

/// „KolibriOS“: Ist der Inhalt geschoben, trennt eine Linie ihn vom Kopf.
fn linie(z: &Zustand) {
    if kern::thema::oldschool() {
        let l = (8, sicht().1 - 1, IW - 16, 1);
        ui::grund(l);
        if (if offen(z).is_some() { z.text.oben } else { z.lauf.oben }) > 0 {
            sys::malen(|m| ui::z_linie(m, ui::farben(), l.0, l.1, l.2));
        }
    }
}

fn merken(z: &Zustand) {
    ZUSTAND.setzen(&format!("Feed {}, Meldungen {}, offen {:?}, oben {}, Text {}", z.aktiv, meldungen(z).len(), z.offen, z.lauf.oben, z.text.oben));
}

fn zeichnen(z: &mut Zustand) {
    // Umbruch zuerst (andere Schrift nach einem Wechsel des Stils)
    let offen = offen(z);
    match offen {
        Some(i) if z.umbruch.as_ref().is_none_or(|u| u.alt != kern::thema::oldschool()) => z.umbruch = Some(Umbruch::neu(&meldungen(z)[i])),
        None => z.umbruch = None,
        _ => {}
    }
    sys::neuzeichnen(1);
    sys::fenster_fuellend((FX, FY, FW, FH + crate::hoeher(24)), 0xF4F5F7, t("News", "Nachrichten"));
    ui::seite();
    match offen {
        Some(i) => lesekopf_zeichnen(z, &meldungen(z)[i]),
        None => reiter_zeichnen(z),
    }
    if mit_sicht(z, |r, lauf, malen| r.zeichnen(lauf, malen)).is_none() {
        leer_zeichnen(z);
    }
    linie(z);
    if let Some((s, was)) = z.meldung.as_ref().filter(|_| mit_hinweis(z)) {
        ui::meldung((10, ih() - 42 - crate::hoeher(8), IW - 20, 34), &s.text(), *was != Hinweis::Fehler);
    }
    MELDUNG.setzen(&z.meldung.as_ref().map_or(String::new(), |(m, _)| m.text()));
    merken(z);
    sys::neuzeichnen(2);
}

/// Runder Knopf im Kopf.
fn rund(id: u32, (cx, cy): (i32, i32), was: Zeichen) {
    sys::malen(|m| ui::z_rund(m, ui::farben(), cx, cy, 20, was));
    ui::ziel(id, (cx - 22, cy - 22, 44, 44));
}

/// Kopf der Liste: ein Reiter je Feed, rechts „+“ und das Menü des Feeds.
fn reiter_zeichnen(z: &Zustand) {
    if z.feeds.is_empty() {
        return;
    }
    // die Reiter oben wie in den anderen Programmen
    let cy = kopf_cy();
    rund(K_MEHR, (IW - 30, cy), Zeichen::Mehr);
    if z.feeds.len() < MAX_FEEDS {
        rund(K_NEU, (IW - 78, cy), Zeichen::Plus);
    }
    let (schiene, namen) = schiene(z);
    ui::reiter(K_REITER, schiene, &namen, z.aktiv);
}

fn kopf_cy() -> i32 {
    if kern::thema::oldschool() { KOPF_CY } else { ui::REITER_H / 2 }
}

/// Lage der Reiter und was darauf steht.
fn schiene(z: &Zustand) -> (ui::Lage, Vec<&str>) {
    let n = z.feeds.len();
    let x = if n < MAX_FEEDS { IW - 78 } else { IW - 30 };
    ((8, kopf_cy() - 23, (x - 22 - 8 - 8).min(n as i32 * 160), 46), z.feeds.iter().map(|f| f.0.as_str()).collect())
}

/// Meldungen: Titel, darunter Quelle und Zeit.
fn liste_malen(z: &Zustand, teil: &ui::Teil) {
    let f = ui::farben();
    let liste = meldungen(z);
    let quelle = z.feeds.get(z.aktiv).map_or("", |f| f.0.as_str());
    for (i, y) in teil.zeilen(liste.len(), ZEILE_H) {
        let l = &liste[i];
        let unten = if l.datum.is_empty() { quelle.to_string() } else { format!("{quelle} · {}", l.datum) };
        sys::malen(|m| {
            z_zeile(m, TEXT_X, y + 16, TEXT_B - 26, Schrift::Text, if l.titel.is_empty() { &l.text } else { &l.titel }, f.text);
            z_zeile(m, TEXT_X, y + 34, TEXT_B - 26, Schrift::Klein, &unten, f.text2);
            ui::z_zeichen(m, IW - 26, y + ZEILE_H / 2, 16, Zeichen::Vor, f.text3);
            if i + 1 < liste.len() {
                ui::z_linie(m, f, TEXT_X, y + ZEILE_H - 1, IW - TEXT_X - 18);
            }
        });
        teil.ziel(K_MELDUNG + i as u32, (8, y, IW - 20, ZEILE_H));
    }
}

/// Nicht verbunden, auch solange das WLAN noch startet.
/// (im Stil „KolibriOS“ alles wie früher)
fn wlan_fehlt() -> bool {
    !kern::thema::oldschool() && !kern::wlan::zustand().verbunden
}

/// Keine Meldungen: lädt, Fehler mit „Neu laden“ bzw. „WLAN einrichten“ oder
/// noch kein Feed.
fn leer_zeichnen(z: &Zustand) {
    let f = ui::farben();
    let ohne = z.feeds.is_empty();
    let ohne_wlan = wlan_fehlt();
    let s = z.meldung.as_ref().map_or(String::new(), |(m, _)| m.text());
    let (was, farbe, gross, klein) = match &z.meldung {
        _ if ohne => (Zeichen::Zeitung, kern::thema::akzent_text(), t("No feeds yet", "Noch keine Feeds"), t("Add the address of an RSS or Atom feed.", "Füge die Adresse eines RSS- oder Atom-Feeds hinzu.")),
        Some((_, Hinweis::Laedt)) => (Zeichen::Laden, kern::thema::akzent_text(), s.as_str(), ""),
        Some(_) if ohne_wlan => (Zeichen::WlanAus, f.text2, t("No Wi-Fi", "Kein WLAN"), t("Connect to load the news.", "Verbinden, um die Meldungen zu laden.")),
        Some(_) => (Zeichen::Warnung, f.orange, t("Nothing loaded", "Nichts geladen"), s.as_str()),
        None => return,
    };
    if !kern::thema::oldschool() {
        let l = if ohne { (8, 0, IW - 16, 210) } else { sicht() };
        let laedt = !ohne && matches!(z.meldung, Some((_, Hinweis::Laedt)));
        let y = crate::netzwerk::leerzustand(l, was, gross, klein, !laedt);
        if ohne {
            crate::netzwerk::leerknopf(K_NEU, l, y, Some(Zeichen::Plus), t("Add feed", "Feed hinzufügen"));
        } else if ohne_wlan && !laedt {
            crate::netzwerk::leerknopf(K_WLAN, l, y, None, t("Set up Wi-Fi", "WLAN einrichten"));
        } else if !laedt {
            crate::netzwerk::leerknopf(K_LADEN, l, y, None, t("Reload", "Neu laden"));
        }
        return;
    }
    let mitte = IW / 2;
    // ohne Feeds gibt es keinen Kopf
    let y = if ohne { 22 } else { 60 };
    sys::malen(|m| {
        ui::z_schleier(m, (mitte - 28, y, 56, 56), 28, (farbe, if f.dunkel { 60 } else { 34 }));
        ui::z_zeichen(m, mitte, y + 28, 24, was, farbe);
        ui::z_mitte(m, 20, y + 80, IW - 40, Schrift::Titel, gross, f.text);
        ui::z_mitte(m, 20, y + 105, IW - 40, Schrift::Text, klein, f.text2);
    });
    let knopf = |id: u32, was: Zeichen, s: &str| ui::knopf_mit(id, (mitte - 95, y + 128, 190, 44), Art::Haupt, Some(was), s);
    if ohne {
        knopf(K_NEU, Zeichen::Plus, t("Add feed", "Feed hinzufügen"));
    } else if !matches!(z.meldung, Some((_, Hinweis::Laedt))) {
        if ohne_wlan {
            knopf(K_WLAN, Zeichen::Wlan3, t("Set up Wi-Fi", "WLAN einrichten"));
        } else {
            knopf(K_LADEN, Zeichen::Aktualisieren, t("Reload", "Neu laden"));
        }
    }
}

/// Kopf der offenen Meldung: „Zurück“ und „Im Browser“.
fn lesekopf_zeichnen(z: &Zustand, m: &Meldung) {
    let f = ui::farben();
    let quelle = z.feeds.get(z.aktiv).map_or("", |f| f.0.as_str());
    let im_browser = t("Open in browser", "Im Browser");
    let b = glatt::breite(Schrift::TextFett, im_browser) + 48;
    rund(K_ZURUECK, (30, KOPF_CY), Zeichen::Zurueck);
    sys::zurueck_setzen(K_ZURUECK);
    sys::malen(|p| z_zeile(p, 62, KOPF_CY, IW - 8 - b - 12 - 62, Schrift::Titel, quelle, f.text));
    if !m.link.is_empty() {
        ui::knopf_mit(K_BROWSER, (IW - 8 - b, KOPF_CY - 21, b, 42), Art::Haupt, Some(Zeichen::Welt), im_browser);
    }
}

/// Offene Meldung: Titel, Datum und Text.
fn text_malen(m: &Meldung, u: &Umbruch, teil: &ui::Teil) {
    let f = ui::farben();
    // die Pixelschrift kennt nur eine Grösse: Titel in der Akzentfarbe
    let titel = if u.alt { kern::thema::akzent_text() } else { f.text };
    let kopf = u.kopf();
    sys::malen(|p| {
        let mut zeile = |c: i32, h: i32, stil: Schrift, s: &str, farbe: u32| {
            if teil.trifft(c, h) {
                z_zeile(p, TEXT_X, teil.y(c) + h / 2, TEXT_B, stil, s, farbe);
            }
        };
        for (i, s) in u.titel.iter().enumerate() {
            zeile(6 + i as i32 * TITEL_H, TITEL_H, Schrift::Gross, s, titel);
        }
        zeile(kopf - 30, 24, Schrift::Klein, &m.datum, f.text2);
        if u.text.is_empty() {
            zeile(kopf, TEXT_H, Schrift::Text, t("No text. Open it in the browser.", "Kein Text. Im Browser öffnen."), f.text2);
        }
        for (i, y) in teil.zeilen_ab(kopf, u.text.len(), TEXT_H) {
            z_zeile(p, TEXT_X, y + TEXT_H / 2, TEXT_B, Schrift::Text, &u.text[i], f.text);
        }
    });
}

/// Den offenen Feed holen, während alles andere weitergeht. Kommt gerade ein
/// anderer, ist er danach an der Reihe ([`angekommen`]): Zwei verschlüsselte
/// Verbindungen zugleich fasst der Speicher nicht.
fn laden(z: &mut Zustand) {
    let Some((name, _)) = z.feeds.get(z.aktiv) else { return };
    z.meldung = Some((Satz::mit("Loading", "Lade", format!("{name}...")), Hinweis::Laedt));
    abruf_starten(z);
}

fn abruf_starten(z: &mut Zustand) {
    if z.kommt.is_none()
        && let Some((name, url)) = z.feeds.get(z.aktiv).cloned()
    {
        z.kommt = Some((url.clone(), Nebenher::neu(STAPEL_TLS, move || holen(&name, &url))));
    }
}

/// Ist ein Feed da? Dann gehört er zu seiner Adresse, auch wenn inzwischen ein
/// anderer offen ist. Liefert, ob neu zu zeichnen ist.
fn angekommen(z: &mut Zustand) -> bool {
    if self::offen(z).is_some() {
        // (Wer gerade liest, dem wechselt die Liste nicht unter der Hand)
        return false;
    }
    let Some((url, ergebnis)) = z.kommt.as_ref().and_then(|(url, n)| Some((url.clone(), n.fertig()?))) else { return false };
    z.kommt = None;
    z.geladen.resize(z.feeds.len(), None);
    let feed = z.feeds.iter().position(|f| f.1 == url);
    let offen = feed == Some(z.aktiv);
    match ergebnis {
        Ok(m) => {
            if let Some(i) = feed {
                z.geladen[i] = Some(m);
            }
            if offen {
                z.meldung.take_if(|m| m.1 == Hinweis::Laedt);
                z.lauf = Bildlauf::default();
            }
        }
        Err(e) if offen => z.meldung = Some((e, Hinweis::Fehler)),
        Err(_) => {}
    }
    // Der offene wartet noch, oder er soll neu kommen
    let fehlt = z.geladen.get(z.aktiv).is_some_and(Option::is_none);
    let hinweis = z.meldung.as_ref().map(|m| m.1);
    if !offen && (hinweis == Some(Hinweis::Laedt) || fehlt && hinweis != Some(Hinweis::Fehler)) {
        abruf_starten(z);
    }
    offen
}

fn holen(name: &str, url: &str) -> Result<Vec<Meldung>, Satz> {
    let ergebnis = match kern::abruf::text(url) {
        Ok((200, s)) => {
            let (_, m) = lesen(&s);
            if m.is_empty() { Err(Satz::neu("No news found in this feed", "Keine Meldungen im Feed gefunden")) } else { Ok(m) }
        }
        Ok((404 | 410, _)) => Err(Satz::neu("The feed is no longer at this address.", "Den Feed gibt es unter dieser Adresse nicht mehr.")),
        Ok((st, _)) => {
            sys::debug_text(&format!("RSS: HTTP {st}"));
            Err(Satz::neu("The feed doesn't answer. Try again later.", "Der Feed antwortet nicht. Versuche es später nochmals."))
        }
        // ohne WLAN: sagen, wo man es einschaltet
        Err(_) if !kern::wlan::zustand().verbunden => Err(Satz::neu("No Wi-Fi. Connect in Settings, Wi-Fi", "Kein WLAN. In den Einstellungen verbinden")),
        Err(e) => {
            // (der Grund ist ein Kürzel des Netzteils: nur ins Log)
            sys::debug_text(&format!("RSS: {e}"));
            Err(Satz::neu("The feed doesn't answer. Try again later.", "Der Feed antwortet nicht. Versuche es später nochmals."))
        }
    };
    sys::debug_text(&format!("RSS: {name} – {:?}", ergebnis.as_ref().map(Vec::len).map_err(Satz::text)));
    ergebnis
}

/// Diese Feeds zeigen. Geladenes und der offene Reiter gehören zum Feed,
/// nicht zu seiner Stelle.
fn uebernehmen(z: &mut Zustand, feeds: Vec<(String, String)>) {
    let alt = core::mem::replace(&mut z.feeds, feeds);
    let mut geladen = core::mem::take(&mut z.geladen);
    z.geladen = z.feeds.iter().map(|f| alt.iter().position(|a| a == f).and_then(|i| geladen.get_mut(i)?.take())).collect();
    match alt.get(z.aktiv).and_then(|o| z.feeds.iter().position(|f| f == o)) {
        Some(i) => z.aktiv = i,
        None => {
            z.aktiv = z.aktiv.min(z.feeds.len().saturating_sub(1));
            (z.offen, z.lauf) = (None, Bildlauf::default());
        }
    }
}

/// Frisch lesen, ändern, speichern: Ein zweites Fenster kann inzwischen
/// selbst etwas gespeichert haben.
fn aendern(z: &mut Zustand, f: impl FnOnce(&mut Vec<(String, String)>)) {
    let mut v = feeds_lesen(crate::konfig::rss().as_deref());
    f(&mut v);
    let text = feeds_text(&v);
    crate::konfig::rss_setzen(&text);
    uebernehmen(z, feeds_lesen(Some(&text)));
}

/// Kein Platz mehr, vielleicht wegen eines zweiten Fensters: zeigen, womit.
fn voll(z: &mut Zustand) {
    uebernehmen(z, feeds_lesen(crate::konfig::rss().as_deref()));
    if z.geladen.get(z.aktiv).is_some_and(Option::is_none) {
        laden(z);
    }
    z.meldung = Some((Satz::neu("List is full (4 feeds)", "Liste ist voll (4 Feeds)"), Hinweis::Info));
}

fn neu(z: &mut Zustand) {
    if feeds_lesen(crate::konfig::rss().as_deref()).len() >= MAX_FEEDS {
        voll(z);
        return;
    }
    // ohne „https://“ getippt (auf der Bildschirmtastatur mühsam): ergänzen
    // vertippt: nochmals fragen, das Getippte bleibt stehen
    let (mut frage, mut getippt) = (t("Feed address (e.g. example.org/feed)", "Feed-Adresse (z. B. beispiel.ch/feed)"), String::new());
    let url = loop {
        let Some(s) = crate::dateimanager::name_dialog(frage, &getippt) else { return };
        let url = adresse(&s);
        if (url.starts_with("https://") || url.starts_with("http://")) && url.len() >= 12 && !url.contains(' ') {
            break url;
        }
        (frage, getippt) = (t("Not an address, e.g. example.org/feed", "Keine Adresse, z. B. beispiel.ch/feed"), s);
    };
    let vorgabe = name_aus_url(&url);
    // Abbrechen heisst: keinen Feed hinzufügen
    let Some(name) = crate::dateimanager::titel_dialog(t("Name of the feed", "Name des Feeds"), &vorgabe) else { return };
    let name = name.replace([';', '='], " ").trim().to_string();
    if name.is_empty() {
        return;
    }
    let mut platz = true;
    aendern(z, |v| {
        platz = v.len() < MAX_FEEDS;
        if platz {
            v.push((name, url));
        }
    });
    if !platz {
        voll(z);
        return;
    }
    z.aktiv = z.feeds.len() - 1;
    laden(z);
}

/// Menü des offenen Feeds beim Knopf `id`: neu laden oder entfernen.
fn feed_menue(z: &mut Zustand, id: u32) {
    let (x, y) = kern::kern_abschnitt(|| ui::knopf_mitte("rss", id)).unwrap_or((FX + 60, FY + 90));
    match kolibri::dialog::kontextmenue(x, y, &[t("Reload", "Neu laden"), t("Remove feed", "Feed entfernen"), t("Cancel", "Abbrechen")]) {
        Some(0) => laden(z),
        Some(1) => {
            let Some(feed) = z.feeds.get(z.aktiv).cloned() else { return };
            aendern(z, |v| {
                if let Some(i) = v.iter().position(|f| *f == feed) {
                    v.remove(i);
                }
            });
            z.lauf = Bildlauf::default();
            z.meldung = Some((Satz::mit("Removed:", "Entfernt:", feed.0), Hinweis::Info));
            if z.geladen.get(z.aktiv).is_some_and(Option::is_none) {
                laden(z);
            }
        }
        _ => {}
    }
}

/// Programm „rss“.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    let feeds = feeds_lesen(crate::konfig::rss().as_deref());
    let mut z = Zustand { geladen: vec![None; feeds.len()], feeds, ..Default::default() };
    sys::maske(0x27);
    laden(&mut z);
    zeichnen(&mut z);
    let mut ohne_wlan = wlan_fehlt();
    loop {
        if angekommen(&mut z) {
            zeichnen(&mut z);
        }
        // (kommt etwas aus dem Netz, öfter nachsehen)
        match sys::warte_ereignis_max(if z.kommt.is_some() { 3 } else { 100 }) {
            // das WLAN kam oder ging, und noch steht nichts in der Liste
            0 => {
                let fehlt = wlan_fehlt();
                if core::mem::replace(&mut ohne_wlan, fehlt) != fehlt && matches!(z.meldung, Some((_, Hinweis::Fehler))) && meldungen(&z).is_empty() {
                    if !fehlt {
                        laden(&mut z);
                    }
                    zeichnen(&mut z);
                }
            }
            1 => zeichnen(&mut z),
            2 => {
                let k = sys::taste();
                // Escape: aus der Meldung zurück
                if k & 0xFF != 1 && (k >> 8 & 0xFF) == 27 && z.offen.take().is_some() {
                    zeichnen(&mut z);
                }
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                // Gelesenes wegräumen; ein Fehler ohne Liste bleibt stehen
                let laedt = matches!(z.meldung, Some((_, Hinweis::Laedt)));
                if !laedt && !meldungen(&z).is_empty() || z.feeds.is_empty() {
                    z.meldung = None;
                }
                match id {
                    1 => return,
                    K_NEU => neu(&mut z),
                    K_MEHR => feed_menue(&mut z, id),
                    K_LADEN => laden(&mut z),
                    K_WLAN => {
                        crate::einstellungen::oeffnen("wifi");
                    }
                    K_ZURUECK => {
                        z.offen = None;
                        sys::uebergang(20);
                    }
                    K_BROWSER => {
                        if let Some(m) = z.offen.and_then(|i| meldungen(&z).get(i)) {
                            sys::debug_text(&format!("RSS: Browser {}", m.link));
                            if crate::anwendungen().iter().any(|a| a.programm == "browser") {
                                crate::shell::im_browser(&m.link);
                            } else {
                                z.meldung = Some((Satz::neu("No browser on this device", "Kein Browser auf diesem Gerät"), Hinweis::Fehler));
                            }
                        }
                    }
                    id if id >= K_MELDUNG && ((id - K_MELDUNG) as usize) < meldungen(&z).len() => {
                        z.offen = Some((id - K_MELDUNG) as usize);
                        sys::uebergang(-20);
                        z.umbruch = None;
                        z.text = Bildlauf::default();
                    }
                    id if (K_REITER..K_REITER + MAX_FEEDS as u32).contains(&id) && ((id - K_REITER) as usize) < z.feeds.len() => {
                        let i = (id - K_REITER) as usize;
                        if i == z.aktiv {
                            // offener Reiter: neu laden oder entfernen (nicht
                            // beim Doppeltipp, der ihn eben öffnete)
                            if !crate::doppeltipp(z.aktiv_ab) {
                                feed_menue(&mut z, id);
                            }
                        } else {
                            let (l, namen) = schiene(&z);
                            ui::reiter_gleiten(K_REITER, l, &namen, z.aktiv, i);
                            (z.aktiv, z.aktiv_ab) = (i, sys::zeitzaehler());
                            z.lauf = Bildlauf::default();
                            z.meldung = None;
                            if z.geladen[i].is_none() {
                                laden(&mut z);
                            }
                        }
                    }
                    _ => {}
                }
                zeichnen(&mut z);
            }
            6 => {
                if mit_sicht(&mut z, |r, lauf, malen| r.rollen(lauf, malen)).unwrap_or_else(|| {
                    sys::rollen();
                    false
                }) {
                    linie(&z);
                    merken(&z);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RSS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel>
<title>Beispiel &amp; Co</title><link>https://example.org/</link>
<item><title><![CDATA[Erste Meldung: Ä & Ö]]></title><link>https://example.org/1</link>
<description>&lt;p&gt;Ein &lt;b&gt;fetter&lt;/b&gt; Text &amp;amp; mehr&lt;/p&gt;</description>
<pubDate>Mon, 21 Dec 2026 09:05:00 +0100</pubDate></item>
<item><title>Zweite</title><link>https://example.org/2</link><content:encoded><![CDATA[<p>Nur <i>Inhalt</i> &#8211; mit &#x263A;</p>]]></content:encoded></item>
<itemFoo>kein Eintrag</itemFoo>
</channel></rss>"#;

    const ATOM: &str = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom"><title type="text">heise</title>
<entry><title>Atom-Meldung</title><link rel="enclosure" href="https://x/bild.jpg"/><link rel="alternate" type="text/html" href="https://example.org/a?x=1&amp;y=2"/>
<summary type="html">Kurz &lt;em&gt;gefasst&lt;/em&gt;</summary><updated>2026-12-21T10:15:00+01:00</updated></entry></feed>"#;

    #[test]
    fn rss_und_atom() {
        let (titel, m) = lesen(RSS);
        assert_eq!(titel, "Beispiel & Co");
        assert_eq!(m.len(), 2);
        assert_eq!(m[0], Meldung { titel: "Erste Meldung: Ä & Ö".into(), link: "https://example.org/1".into(), text: "Ein fetter Text & mehr".into(), datum: "21.12.2026 09:05".into() });
        assert_eq!(m[1].text, "Nur Inhalt – mit");
        assert_eq!(saeubern("„Zitat“ – 5 € … ‘x’ 🙂 Ωж″"), "„Zitat“ – 5 € … ‘x’ Ωж\"");
        // Trennstellen sind unsichtbar, Windows-1252 von alten Radiosendern
        assert_eq!(saeubern("Donau\u{AD}dampf&shy;schiff\u{200B}fahrt ❤\u{FE0F}"), "Donaudampfschifffahrt");
        assert_eq!(darstellbar("Don\u{92}t \u{96} a\u{85}"), "Don't - a...");
        assert_eq!(m[1].datum, "");
        let (titel, m) = lesen(ATOM);
        assert_eq!(titel, "heise");
        assert_eq!(m, vec![Meldung { titel: "Atom-Meldung".into(), link: "https://example.org/a?x=1&y=2".into(), text: "Kurz gefasst".into(), datum: "21.12.2026 10:15".into() }]);
        assert_eq!(lesen("kein xml").1, vec![]);
    }

    /// Ältere Feeds in ISO-8859-1 oder Windows-1252, wie sie die Firmware
    /// nach dem Abruf umwandelt.
    #[test]
    fn umlaute_aus_alten_feeds() {
        let feed = |titel: &[u8], art: &str| [format!("<?xml version=\"1.0\" encoding=\"{art}\"?><rss><channel><title>News</title><item><title>").as_bytes(), titel, b"</title></item></channel></rss>"].concat();
        for (titel, art, soll) in [(&b"Z\xFCrich"[..], "ISO-8859-1", "Zürich"), (b"M\xFCnchen f\xFCr \x84alle\x93", "windows-1252", "München für „alle“"), ("Zürich – „neu“".as_bytes(), "UTF-8", "Zürich – „neu“")] {
            assert_eq!(lesen(&crate::musikinfo::fremder_text(&feed(titel, art))).1[0].titel, soll, "{art}");
        }
    }

    #[test]
    fn umbruch_feeds_namen() {
        assert_eq!(umbrechen("eins zwei drei vier", 9), vec!["eins zwei", "drei vier"]);
        assert_eq!(umbrechen("abcdefghijkl x", 5), vec!["abcde", "fghij", "kl x"]);
        assert!(umbrechen("", 5).is_empty());
        assert_eq!(feeds_lesen(None).len(), 3);
        assert_eq!(feeds_lesen(Some("")), vec![]);
        let f = vec![("A;B".to_string(), "https://a.b/x;y".to_string()), ("C".into(), "http://c".into())];
        assert_eq!(feeds_lesen(Some(&feeds_text(&f))), vec![("A B".into(), "https://a.b/x%3By".into()), ("C".into(), "http://c".into())]);
        assert_eq!(feeds_lesen(Some("x=ftp://a;y=https://b")), vec![("y".into(), "https://b".into())]);
        assert_eq!(name_aus_url("https://www.heise.de/rss/x.xml"), "heise.de");
        assert_eq!(adresse(" heise.de/rss "), "https://heise.de/rss");
        assert_eq!(adresse("http://a.b/c"), "http://a.b/c");
        // in der Zeit, die hier gilt (Standard: Zürich)
        assert_eq!(datum_kurz("Tue, 1 Dec 2026 22:59:59 GMT"), "01.12.2026 23:59");
        assert_eq!(datum_kurz("Thu, 31 Dec 2026 23:30:00 +0000"), "01.01.2027 00:30");
        assert_eq!(datum_kurz("Wed, 1 Jul 2026 08:05:00 -0400"), "01.07.2026 14:05");
        assert_eq!(datum_kurz("Mon, 21 Dec 2026 10:15:00 +0100"), "21.12.2026 10:15");
        assert_eq!(datum_kurz("Mon, 21 Dec 2026 10:15:00 -0500 (EST)"), "21.12.2026 16:15");
        assert_eq!(datum_kurz("2026-12-21T10:15:00Z"), "21.12.2026 11:15");
        assert_eq!(datum_kurz("2026-07-21T10:15:00.123+02:00"), "21.07.2026 10:15");
        assert_eq!(datum_kurz("Mon, 21 Dec 2026 10:15:00 MEZ"), "21.12.2026 10:15");
        assert_eq!(datum_kurz("Tue, 21 Jul 2026 10:15:00 CEST"), "21.07.2026 10:15");
        assert_eq!(datum_kurz("Mon, 21 Dec 2026 10:15:00 EST"), "21.12.2026 16:15");
        // unbekannt: wie geliefert
        assert_eq!(datum_kurz("Mon, 21 Dec 2026 10:15:00 SGT"), "21.12.2026 10:15");
        assert_eq!(datum_kurz("2026-12-21T10:15"), "21.12.2026 10:15");
        assert_eq!(datum_kurz("Mon, 21 Dec 2026 10:15"), "21.12.2026 10:15");
        assert_eq!(datum_kurz("gestern"), "gestern");
        // Review Z59: kein Absturz bei Nicht-ASCII
        assert_eq!(datum_kurz("2026-1é21T10:15"), "2026-1é21T10:15");
        assert_eq!(datum_kurz("2026-12-21T10:1é"), "2026-12-21T10:1é");
        assert_eq!(saeubern("Inflation &lt; 2 Prozent"), "Inflation < 2 Prozent");
        assert_eq!(saeubern("<![CDATA[Preis < 5 <b>EUR</b>]]>"), "Preis < 5 EUR");
    }
}
