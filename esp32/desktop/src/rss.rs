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
const IH: i32 = FH - 53;
/// Kopf: Reiter und runde Knöpfe bzw. „Zurück“ (44 px)
const KOPF_CY: i32 = 24;
/// Sicht der Liste bzw. des Textes (bis zum unteren Rand)
const SICHT: Lage = (0, 50, IW, IH - 50);
const ZEILE_H: i32 = 48;
/// Lesetext: linker Rand, Breite, Zeilenabstand
const TEXT_X: i32 = 18;
const TEXT_B: i32 = IW - 2 * TEXT_X - 4;
const TEXT_H: i32 = 23;
/// Zeilenabstand der Überschrift
const TITEL_H: i32 = 28;

/// Vorgaben ohne gespeicherte Feeds.
pub const VORGABEN: [(&str, &str); 3] = [
    ("Tagesschau", "https://www.tagesschau.de/xml/rss2/"),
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
        let ende = nach.find(';').filter(|&e| e <= 10);
        let ersatz = ende.and_then(|e| {
            let n = &nach[..e];
            let c = match n {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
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

/// Die Systemschrift kennt Unicode bis U+058A (Latein, Griechisch,
/// Kyrillisch): Gedankenstriche, typografische Anführungszeichen usw. als
/// ASCII, Unbekanntes (Emoji, …) als Leerzeichen statt Kästchen.
pub fn darstellbar(s: &str) -> String {
    let mut aus = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{2010}'..='\u{2015}' | '\u{2212}' => aus.push('-'),
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{2032}' | '\u{2039}' | '\u{203A}' => aus.push('\''),
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{2033}' => aus.push('"'),
            '\u{2026}' => aus.push_str("..."),
            '\u{2022}' => aus.push('·'),
            '\u{20AC}' => aus.push_str("EUR"),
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
    if s.len() >= 16 && s.is_char_boundary(16) && s[..16].is_ascii() && s.as_bytes()[4] == b'-' && s.as_bytes()[10] == b'T' {
        return format!("{}.{}.{} {}", &s[8..10], &s[5..7], &s[..4], &s[11..16]);
    }
    // RFC 822: Sat, 21 Dec 2026 10:15:00 +0100
    let teile: Vec<&str> = s.split_once(',').map_or(s, |(_, r)| r).split_whitespace().collect();
    if let [tag, monat, jahr, zeit, ..] = teile.as_slice() {
        if let Some(m) = MONATE.iter().position(|n| monat.eq_ignore_ascii_case(n)) {
            let tag: u32 = tag.parse().unwrap_or(0);
            return format!("{tag:02}.{:02}.{jahr} {}", m + 1, zeit.get(..5).unwrap_or(zeit));
        }
    }
    s.to_string()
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
}

#[derive(Default)]
struct Zustand {
    feeds: Vec<(String, String)>,
    aktiv: usize,
    /// geladene Meldungen je Feed
    geladen: Vec<Option<Vec<Meldung>>>,
    lauf: Bildlauf,
    /// offene Meldung (Index), ihr Umbruch und Bildlauf
    offen: Option<usize>,
    umbruch: Option<Umbruch>,
    text: Bildlauf,
    meldung: Option<(Satz, Hinweis)>,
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
    !kern::thema::oldschool() && s.chars().any(|c| c as u32 >= 0x180 && (c as u32) < 0x58B && glatt::glyphe(stil as u8, c as u32).is_none())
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

fn zeichnen(z: &mut Zustand) {
    zeichnen_teil(z, true);
}

/// `alles` false: nur die Liste bzw. den Text malen (Bildlauf); die Knöpfe
/// entstehen neu.
fn zeichnen_teil(z: &mut Zustand, alles: bool) {
    // Umbruch zuerst (andere Schrift nach einem Wechsel des Stils)
    let offen = z.offen.filter(|&i| i < meldungen(z).len());
    match offen {
        Some(i) if z.umbruch.as_ref().is_none_or(|u| u.alt != kern::thema::oldschool()) => z.umbruch = Some(Umbruch::neu(&meldungen(z)[i])),
        None => z.umbruch = None,
        _ => {}
    }
    sys::neuzeichnen(1);
    if alles {
        sys::fenster_fuellend((FX, FY, FW, FH), 0xF4F5F7, t("News", "Nachrichten"));
        ui::seite();
    } else {
        sys::malbereich(Some(SICHT));
        ui::grund(SICHT);
    }
    let n = meldungen(z).len();
    match (offen, z.umbruch.take()) {
        (Some(i), Some(u)) => {
            z.text.setzen(z.text.oben, u.hoehe(), SICHT.3);
            lesen_zeichnen(z, &meldungen(z)[i], &u);
            z.umbruch = Some(u);
        }
        _ => {
            z.lauf.setzen(z.lauf.oben, n as i32 * ZEILE_H, SICHT.3);
            reiter_zeichnen(z);
            if n > 0 {
                sys::malbereich(Some(SICHT));
                liste_zeichnen(z);
            } else {
                leer_zeichnen(z);
            }
        }
    }
    // geschoben: Linie zwischen Kopf und Inhalt
    if kern::thema::oldschool() && (if offen.is_some() { z.text.oben } else { z.lauf.oben }) > 0 {
        sys::malen(|m| ui::z_linie(m, ui::farben(), 8, SICHT.1, IW - 16));
    }
    // über einer Liste oder einem Text schwebt die Meldung unten
    if let Some((s, was)) = z.meldung.as_ref().filter(|_| n > 0 || z.feeds.is_empty()) {
        ui::grund((0, IH - 46, IW, 46));
        ui::meldung((10, IH - 42, IW - 20, 34), &s.text(), *was != Hinweis::Fehler);
    }
    sys::malbereich(None);
    MELDUNG.setzen(&z.meldung.as_ref().map_or(String::new(), |(m, _)| m.text()));
    ZUSTAND.setzen(&format!("Feed {}, Meldungen {n}, offen {:?}, oben {}, Text {}", z.aktiv, z.offen, z.lauf.oben, z.text.oben));
    sys::neuzeichnen(2);
}

/// Runder Knopf im Kopf.
fn rund(id: u32, cx: i32, was: Zeichen) {
    sys::malen(|m| ui::z_rund(m, ui::farben(), cx, KOPF_CY, 20, was));
    ui::ziel(id, (cx - 22, KOPF_CY - 22, 44, 44));
}

/// Kopf der Liste: ein Reiter je Feed, rechts „+“ und das Menü des Feeds.
fn reiter_zeichnen(z: &Zustand) {
    if z.feeds.is_empty() {
        return;
    }
    let mut x = IW - 30;
    rund(K_MEHR, x, Zeichen::Mehr);
    if z.feeds.len() < MAX_FEEDS {
        x -= 48;
        rund(K_NEU, x, Zeichen::Plus);
    }
    let namen: Vec<&str> = z.feeds.iter().map(|f| f.0.as_str()).collect();
    let b = (x - 22 - 8 - 8).min(namen.len() as i32 * 160);
    ui::reiter(K_REITER, (8, KOPF_CY - 23, b, 46), &namen, z.aktiv);
}

/// Meldungen: Titel, darunter Quelle und Zeit.
fn liste_zeichnen(z: &Zustand) {
    let f = ui::farben();
    let liste = meldungen(z);
    let quelle = z.feeds.get(z.aktiv).map_or("", |f| f.0.as_str());
    let unten: Vec<String> = z.lauf.zeilen(liste.len(), ZEILE_H, SICHT.3).map(|(i, _)| if liste[i].datum.is_empty() { quelle.to_string() } else { format!("{quelle} · {}", liste[i].datum) }).collect();
    let inhalt = liste.len() as i32 * ZEILE_H;
    let mut kanten = ui::Kanten::neu(SICHT, z.lauf.oben, inhalt);
    sys::malen(|m| {
        kanten.z_merken(m);
        for ((i, y), unten) in z.lauf.zeilen(liste.len(), ZEILE_H, SICHT.3).zip(&unten) {
            let y = SICHT.1 + y;
            let titel = if liste[i].titel.is_empty() { &liste[i].text } else { &liste[i].titel };
            z_zeile(m, TEXT_X, y + 16, TEXT_B - 26, Schrift::Text, titel, f.text);
            z_zeile(m, TEXT_X, y + 34, TEXT_B - 26, Schrift::Klein, unten, f.text2);
            ui::z_zeichen(m, IW - 26, y + ZEILE_H / 2, 16, Zeichen::Vor, f.text3);
            if i + 1 < liste.len() {
                ui::z_linie(m, f, TEXT_X, y + ZEILE_H - 1, IW - TEXT_X - 18);
            }
        }
        kanten.z_malen(m);
        ui::z_bildlauf(m, f, (IW - 8, SICHT.1 + 4, 3, SICHT.3 - 12), inhalt, SICHT.3, z.lauf.oben);
    });
    for (i, y) in z.lauf.zeilen(liste.len(), ZEILE_H, SICHT.3) {
        ui::ziel_in(K_MELDUNG + i as u32, (8, SICHT.1 + y, IW - 20, ZEILE_H), SICHT);
    }
}

/// Das Board hat WLAN, ist aber nicht verbunden.
/// (im Stil „KolibriOS“ alles wie früher)
fn wlan_fehlt() -> bool {
    !kern::thema::oldschool() && kern::wlan::vorhanden() && !kern::wlan::zustand().verbunden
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

/// Offene Meldung: Kopf mit „Zurück“ und „Im Browser“, darunter Titel, Datum
/// und Text zum Schieben.
fn lesen_zeichnen(z: &Zustand, m: &Meldung, u: &Umbruch) {
    let f = ui::farben();
    let quelle = z.feeds.get(z.aktiv).map_or("", |f| f.0.as_str());
    let im_browser = t("Open in browser", "Im Browser");
    let b = glatt::breite(Schrift::TextFett, im_browser) + 48;
    rund(K_ZURUECK, 30, Zeichen::Zurueck);
    sys::zurueck_setzen(K_ZURUECK);
    sys::malen(|p| z_zeile(p, 62, KOPF_CY, IW - 8 - b - 12 - 62, Schrift::Titel, quelle, f.text));
    if !m.link.is_empty() {
        ui::knopf_mit(K_BROWSER, (IW - 8 - b, KOPF_CY - 21, b, 42), Art::Haupt, Some(Zeichen::Welt), im_browser);
    }
    let oben = z.text.oben;
    let kanten = ui::Kanten::merken(SICHT, oben, u.hoehe());
    sys::malbereich(Some(SICHT));
    sys::malen(|p| {
        let (_, sy, _, sh) = SICHT;
        let mut y = sy + 6 - oben;
        // Zeile zeichnen, wenn sie zu sehen ist
        let mut zeile = |stil: Schrift, s: &str, farbe: u32, h: i32| {
            if y + h > sy && y < sy + sh {
                z_zeile(p, TEXT_X, y + h / 2, TEXT_B, stil, s, farbe);
            }
            y += h;
        };
        // die Pixelschrift kennt nur eine Grösse: Titel in der Akzentfarbe
        let titel = if u.alt { kern::thema::akzent_text() } else { f.text };
        for s in &u.titel {
            zeile(Schrift::Gross, s, titel, TITEL_H);
        }
        zeile(Schrift::Klein, &m.datum, f.text2, 24);
        zeile(Schrift::Klein, "", f.text2, 6);
        if u.text.is_empty() {
            zeile(Schrift::Text, t("No text - open it in the browser.", "Kein Text - im Browser öffnen."), f.text2, TEXT_H);
        }
        for s in &u.text {
            zeile(Schrift::Text, s, f.text, TEXT_H);
        }
        kanten.z_malen(p);
        ui::z_bildlauf(p, f, (IW - 8, sy + 4, 3, sh - 12), u.hoehe(), sh, oben);
    });
}

fn laden(z: &mut Zustand) {
    let Some((name, url)) = z.feeds.get(z.aktiv).cloned() else { return };
    z.meldung = Some((Satz::mit("Loading", "Lade", format!("{name} ...")), Hinweis::Laedt));
    zeichnen(z);
    let ergebnis = match kern::abruf::text(&url) {
        Ok((200, s)) => {
            let (_, m) = lesen(&s);
            if m.is_empty() { Err(Satz::neu("No news found in this feed", "Keine Meldungen im Feed gefunden")) } else { Ok(m) }
        }
        Ok((st, _)) => Err(Satz::mit("Feed not available", "Feed nicht erreichbar", format!("(HTTP {st})"))),
        // ohne WLAN: sagen, wo man es einschaltet
        Err(_) if !kern::wlan::zustand().verbunden => Err(Satz::neu("No Wi-Fi - connect in Settings > Wi-Fi", "Kein WLAN - in Einstellungen > WLAN verbinden")),
        Err(e) => Err(Satz::mit("Could not load:", "Laden fehlgeschlagen:", e.to_string())),
    };
    sys::debug_text(&format!("RSS: {name} – {:?}", ergebnis.as_ref().map(Vec::len).map_err(Satz::text)));
    z.geladen.resize(z.feeds.len(), None);
    match ergebnis {
        Ok(m) => {
            z.geladen[z.aktiv] = Some(m);
            z.meldung = None;
        }
        Err(e) => z.meldung = Some((e, Hinweis::Fehler)),
    }
    z.lauf = Bildlauf::default();
}

fn speichern(z: &Zustand) {
    crate::konfig::rss_setzen(&feeds_text(&z.feeds));
}

fn neu(z: &mut Zustand) {
    // ohne „https://“ getippt (auf der Bildschirmtastatur mühsam): ergänzen
    let Some(url) = crate::dateimanager::name_dialog(t("Feed address (e.g. example.org/feed)", "Feed-Adresse (z. B. beispiel.ch/feed)"), "") else { return };
    let url = adresse(&url);
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.len() < 12 || url.contains(' ') {
        z.meldung = Some((Satz::neu("Invalid address", "Ungültige Adresse"), Hinweis::Fehler));
        return;
    }
    let vorgabe = name_aus_url(&url);
    // Abbrechen heisst: keinen Feed hinzufügen
    let Some(name) = crate::dateimanager::name_dialog(t("Name of the feed", "Name des Feeds"), &vorgabe) else { return };
    z.feeds.push((name.replace([';', '='], " "), url));
    z.geladen.push(None);
    z.aktiv = z.feeds.len() - 1;
    speichern(z);
    laden(z);
}

/// Menü des offenen Feeds beim Knopf `id`: neu laden oder entfernen.
fn feed_menue(z: &mut Zustand, id: u32) {
    let (x, y) = kern::kern_abschnitt(|| ui::knopf_mitte("rss", id)).unwrap_or((FX + 60, FY + 90));
    match kolibri::dialog::kontextmenue(x, y, &[t("Reload", "Neu laden"), t("Remove feed", "Feed entfernen"), t("Cancel", "Abbrechen")]) {
        Some(0) => laden(z),
        Some(1) => {
            let i = z.aktiv;
            let (n, _) = z.feeds.remove(i);
            z.geladen.remove(i);
            z.aktiv = z.aktiv.min(z.feeds.len().saturating_sub(1));
            z.lauf = Bildlauf::default();
            speichern(z);
            z.meldung = Some((Satz::mit("Removed:", "Entfernt:", n), Hinweis::Info));
            if z.geladen.get(z.aktiv).is_some_and(Option::is_none) {
                laden(z);
            }
        }
        _ => {}
    }
}

/// Programm „rss“.
pub fn programm() {
    let feeds = feeds_lesen(crate::konfig::rss().as_deref());
    let mut z = Zustand { geladen: vec![None; feeds.len()], feeds, ..Default::default() };
    sys::maske(0x27);
    zeichnen(&mut z);
    if !z.feeds.is_empty() {
        laden(&mut z);
        zeichnen(&mut z);
    }
    let mut ohne_wlan = wlan_fehlt();
    loop {
        match sys::warte_ereignis_max(100) {
            // das WLAN ist da, und noch steht nichts in der Liste
            0 => {
                let fehlt = wlan_fehlt();
                if core::mem::replace(&mut ohne_wlan, fehlt) && !fehlt && matches!(z.meldung, Some((_, Hinweis::Fehler))) && meldungen(&z).is_empty() {
                    laden(&mut z);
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
                if !meldungen(&z).is_empty() || z.feeds.is_empty() {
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
                                let _ = kern::datei::starten("/sys/browser", &m.link);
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
                            // offener Reiter: neu laden oder entfernen
                            feed_menue(&mut z, id);
                        } else {
                            z.aktiv = i;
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
                let s = sys::rollen().1;
                if s != 0 && blaettern(&mut z, s) {
                    zeichnen_teil(&mut z, false);
                }
            }
            _ => {}
        }
    }
}

/// Liste bzw. offenen Text um `px` Punkte schieben; true = bewegt.
fn blaettern(z: &mut Zustand, px: i32) -> bool {
    match &z.umbruch {
        Some(u) if z.offen.is_some() => z.text.schieben(px, u.hoehe(), SICHT.3),
        _ => {
            let n = meldungen(z).len() as i32;
            z.lauf.schieben(px, n * ZEILE_H, SICHT.3)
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
        assert_eq!(m[1].text, "Nur Inhalt - mit");
        assert_eq!(saeubern("„Zitat“ – 5 € … ‘x’ 🙂 Ωж"), "\"Zitat\" - 5 EUR ... 'x' Ωж");
        assert_eq!(m[1].datum, "");
        let (titel, m) = lesen(ATOM);
        assert_eq!(titel, "heise");
        assert_eq!(m, vec![Meldung { titel: "Atom-Meldung".into(), link: "https://example.org/a?x=1&y=2".into(), text: "Kurz gefasst".into(), datum: "21.12.2026 10:15".into() }]);
        assert_eq!(lesen("kein xml").1, vec![]);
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
        assert_eq!(datum_kurz("Tue, 1 Dec 2026 23:59:59 GMT"), "01.12.2026 23:59");
        assert_eq!(datum_kurz("gestern"), "gestern");
        // Review Z59: kein Absturz bei Nicht-ASCII
        assert_eq!(datum_kurz("2026-1é21T10:15"), "2026-1é21T10:15");
        assert_eq!(datum_kurz("2026-12-21T10:1é"), "2026-12-21T10:1é");
        assert_eq!(saeubern("Inflation &lt; 2 Prozent"), "Inflation < 2 Prozent");
        assert_eq!(saeubern("<![CDATA[Preis < 5 <b>EUR</b>]]>"), "Preis < 5 EUR");
    }
}
