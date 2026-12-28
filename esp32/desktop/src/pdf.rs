//! PDF lesen und Seiten zeichnen („Wenn Zeit bleibt“, PDF-Betrachter).
//!
//! Eigene, kleine Umsetzung (MuPDF, das KolibriOS nutzt, steht unter
//! AGPL-3.0 und passt nicht zur GPL-2.0 von ESP32-OS):
//!
//! - Datei: Querverweis-Tabelle oder -Strom (PDF 1.5) samt `/Prev`-Kette,
//!   Objektströme; ist der Querverweis kaputt, werden die Objekte in der
//!   Datei gesucht. Filter: Flate (mit PNG-Prädiktoren), ASCIIHex, ASCII85,
//!   DCT (JPEG über den Dekoder des Systems).
//! - Seiten: Seitenbaum mit geerbten Ressourcen und Grösse, Inhaltsströme
//!   mit Pfaden (gefüllt/gezogen), Farben (Grau, RGB, CMYK), Text,
//!   Bildern und Formular-XObjects.
//! - Text: Breiten aus der Schrift (`/Widths`, `/W`), Zeichen über
//!   `/ToUnicode`, die Kodierung bzw. `/Differences`. Eingebettete
//!   Schriften (TrueType, CFF, Type 1; `pdf_schrift.rs`) als Umrisse
//!   geglättet gefüllt; ohne eingebettete Schrift mit der Systemschrift,
//!   auf die Schriftgrösse geglättet skaliert.
//!
//! Beschnitt (`W`), Muster, Schattierungen und Transparenzgruppen werden
//! nicht ausgewertet (Inhalt wird ohne sie gezeichnet).

#[path = "pdf_ccitt.rs"]
mod ccitt;
#[path = "pdf_schrift.rs"]
mod schrift;

use kern::ordnen::Ordnen;
use kern::sprache::t;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

// ------------------------------------------------------------ Objekte

#[derive(Clone, Debug, PartialEq)]
pub enum Obj {
    Null,
    Bool(bool),
    Zahl(f64),
    Text(Vec<u8>),
    Name(Vec<u8>),
    Feld(Vec<Obj>),
    Dict(BTreeMap<Vec<u8>, Obj>),
    Strom(BTreeMap<Vec<u8>, Obj>, Vec<u8>),
    Ref(u32, u16),
}

impl Obj {
    pub fn zahl(&self) -> Option<f64> {
        if let Obj::Zahl(z) = self { Some(*z) } else { None }
    }
    pub fn name(&self) -> Option<&[u8]> {
        if let Obj::Name(n) = self { Some(n) } else { None }
    }
    pub fn feld(&self) -> Option<&[Obj]> {
        if let Obj::Feld(f) = self { Some(f) } else { None }
    }
    pub fn dict(&self) -> Option<&BTreeMap<Vec<u8>, Obj>> {
        match self {
            Obj::Dict(d) | Obj::Strom(d, _) => Some(d),
            _ => None,
        }
    }
    fn get(&self, k: &str) -> Option<&Obj> {
        self.dict().and_then(|d| d.get(k.as_bytes()))
    }
}

/// Fehler beim Lesen (Text für die Anzeige).
pub type Ergebnis<T> = Result<T, String>;

// ------------------------------------------------------------ Lexer

fn ist_leer(c: u8) -> bool {
    matches!(c, 0 | 9 | 10 | 12 | 13 | 32)
}

fn ist_trenner(c: u8) -> bool {
    matches!(c, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

/// Zerleger über einem Byte-Bereich (Datei oder Inhaltsstrom).
pub struct Leser<'a> {
    d: &'a [u8],
    pub pos: usize,
    /// Schachtelung von Feldern/Wörterbüchern (Stapel schützen)
    tiefe: u32,
}

/// Tiefste Schachtelung von [ ] und << >> (danach: kaputt). 64 brauchten am PC
/// 41 KB Stapel; das Programm hat 48 KB, und der Seitenbaum steht auch darauf.
const MAX_SCHACHTELUNG: u32 = 32;

#[derive(Clone, Debug, PartialEq)]
pub enum Wort {
    Obj(Obj),
    /// Operator bzw. Schlüsselwort (obj, endobj, stream, R, Tj …)
    Op(Vec<u8>),
    FeldAuf,
    FeldZu,
    DictAuf,
    DictZu,
}

/// Höchstens so viele Elemente je Feld (Z20; reicht für /Kids, /W, /Index).
const MAX_FELD: usize = 70_000;

impl<'a> Leser<'a> {
    pub fn neu(d: &'a [u8], pos: usize) -> Leser<'a> {
        Leser { d, pos, tiefe: 0 }
    }

    fn leer_ueberspringen(&mut self) {
        while self.pos < self.d.len() {
            let c = self.d[self.pos];
            if ist_leer(c) {
                self.pos += 1;
            } else if c == b'%' {
                while self.pos < self.d.len() && !matches!(self.d[self.pos], 10 | 13) {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    pub fn wort(&mut self) -> Option<Wort> {
        self.leer_ueberspringen();
        let d = self.d;
        let c = *d.get(self.pos)?;
        match c {
            b'[' => {
                self.pos += 1;
                Some(Wort::FeldAuf)
            }
            b']' => {
                self.pos += 1;
                Some(Wort::FeldZu)
            }
            b'<' if d.get(self.pos + 1) == Some(&b'<') => {
                self.pos += 2;
                Some(Wort::DictAuf)
            }
            b'>' if d.get(self.pos + 1) == Some(&b'>') => {
                self.pos += 2;
                Some(Wort::DictZu)
            }
            b'<' => {
                self.pos += 1;
                let mut h = Vec::new();
                while self.pos < d.len() && d[self.pos] != b'>' {
                    if d[self.pos].is_ascii_hexdigit() {
                        h.push(d[self.pos]);
                    }
                    self.pos += 1;
                }
                self.pos += 1;
                if h.len() % 2 == 1 {
                    h.push(b'0');
                }
                Some(Wort::Obj(Obj::Text(h.chunks(2).map(|p| hex(p[0]) << 4 | hex(p[1])).collect())))
            }
            b'(' => Some(Wort::Obj(Obj::Text(self.klammertext()))),
            b'/' => {
                self.pos += 1;
                let mut n = Vec::new();
                while self.pos < d.len() && !ist_leer(d[self.pos]) && !ist_trenner(d[self.pos]) {
                    if d[self.pos] == b'#' && self.pos + 2 < d.len() && d[self.pos + 1].is_ascii_hexdigit() && d[self.pos + 2].is_ascii_hexdigit() {
                        n.push(hex(d[self.pos + 1]) << 4 | hex(d[self.pos + 2]));
                        self.pos += 3;
                    } else {
                        n.push(d[self.pos]);
                        self.pos += 1;
                    }
                }
                Some(Wort::Obj(Obj::Name(n)))
            }
            b'{' | b'}' | b')' | b'>' => {
                self.pos += 1;
                Some(Wort::Op(vec![c]))
            }
            _ => {
                let a = self.pos;
                while self.pos < d.len() && !ist_leer(d[self.pos]) && !ist_trenner(d[self.pos]) {
                    self.pos += 1;
                }
                let w = &d[a..self.pos];
                if w.is_empty() {
                    self.pos += 1;
                    return Some(Wort::Op(vec![c]));
                }
                if let Some(z) = zahl(w) {
                    return Some(Wort::Obj(Obj::Zahl(z)));
                }
                Some(match w {
                    b"true" => Wort::Obj(Obj::Bool(true)),
                    b"false" => Wort::Obj(Obj::Bool(false)),
                    b"null" => Wort::Obj(Obj::Null),
                    _ => Wort::Op(w.to_vec()),
                })
            }
        }
    }

    fn klammertext(&mut self) -> Vec<u8> {
        let d = self.d;
        self.pos += 1;
        let mut tiefe = 1;
        let mut t = Vec::new();
        while self.pos < d.len() {
            let c = d[self.pos];
            self.pos += 1;
            match c {
                b'(' => {
                    tiefe += 1;
                    t.push(c);
                }
                b')' => {
                    tiefe -= 1;
                    if tiefe == 0 {
                        break;
                    }
                    t.push(c);
                }
                b'\\' => {
                    let Some(&e) = d.get(self.pos) else { break };
                    self.pos += 1;
                    match e {
                        b'n' => t.push(10),
                        b'r' => t.push(13),
                        b't' => t.push(9),
                        b'b' => t.push(8),
                        b'f' => t.push(12),
                        b'0'..=b'7' => {
                            let mut v = u32::from(e - b'0');
                            for _ in 0..2 {
                                match d.get(self.pos) {
                                    Some(&o @ b'0'..=b'7') => {
                                        v = v * 8 + u32::from(o - b'0');
                                        self.pos += 1;
                                    }
                                    _ => break,
                                }
                            }
                            t.push(v as u8);
                        }
                        13 => {
                            if d.get(self.pos) == Some(&10) {
                                self.pos += 1;
                            }
                        }
                        10 => {}
                        _ => t.push(e),
                    }
                }
                _ => t.push(c),
            }
        }
        t
    }

    /// Ein ganzes Objekt (Felder und Wörterbücher verschachtelt; „n g R“
    /// als Verweis). None am Ende oder bei einem Operator.
    pub fn objekt(&mut self) -> Option<Obj> {
        let w = self.wort()?;
        self.aus_wort(w)
    }

    fn aus_wort(&mut self, w: Wort) -> Option<Obj> {
        if matches!(w, Wort::FeldAuf | Wort::DictAuf) {
            if self.tiefe >= MAX_SCHACHTELUNG {
                return None;
            }
            self.tiefe += 1;
            let o = self.aus_wort_innen(w);
            self.tiefe -= 1;
            return o;
        }
        self.aus_wort_innen(w)
    }

    fn aus_wort_innen(&mut self, w: Wort) -> Option<Obj> {
        match w {
            Wort::Obj(Obj::Zahl(n)) => {
                // „n g R“?
                let merk = self.pos;
                if n >= 0.0 && n.fract() == 0.0 {
                    if let Some(Wort::Obj(Obj::Zahl(g))) = self.wort() {
                        if g.fract() == 0.0 && self.wort() == Some(Wort::Op(b"R".to_vec())) {
                            return Some(Obj::Ref(n as u32, g as u16));
                        }
                    }
                }
                self.pos = merk;
                Some(Obj::Zahl(n))
            }
            Wort::Obj(o) => Some(o),
            Wort::FeldAuf => {
                let mut f = Vec::new();
                loop {
                    match self.wort()? {
                        Wort::FeldZu => break,
                        w => match self.aus_wort(w) {
                            // Z20: höchstens MAX_FELD Elemente (der Rest wird
                            // gelesen und verworfen) – ein Feld aus Millionen
                            // Zahlen belegte sonst ein Vielfaches des Stroms
                            Some(o) if f.len() < MAX_FELD => f.push(o),
                            _ => continue,
                        },
                    }
                }
                Some(Obj::Feld(f))
            }
            Wort::DictAuf => {
                let mut d = BTreeMap::new();
                loop {
                    match self.wort()? {
                        Wort::DictZu => break,
                        Wort::Obj(Obj::Name(k)) => {
                            let w = self.wort()?;
                            if w == Wort::DictZu {
                                break;
                            }
                            if let Some(v) = self.aus_wort(w) {
                                d.insert(k, v);
                            }
                        }
                        _ => {}
                    }
                }
                Some(Obj::Dict(d))
            }
            _ => None,
        }
    }
}

fn hex(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        b'A'..=b'F' => c - b'A' + 10,
        _ => 0,
    }
}

fn zahl(w: &[u8]) -> Option<f64> {
    if !w.iter().all(|c| c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'.')) || !w.iter().any(u8::is_ascii_digit) {
        return None;
    }
    let s = std::str::from_utf8(w).ok()?;
    kern::zahl::lesen(s).or_else(|| {
        // „--5“ oder „5.“ u. ä. tolerant lesen
        let t: String = s.chars().skip_while(|c| *c == '-' && s.starts_with("--")).collect();
        kern::zahl::lesen(t.trim_end_matches('.'))
    })
}

// ------------------------------------------------------------ Datei

/// Y4: Bytes einer PDF-Datei, die nicht ganz in den Speicher passt –
/// blockweise gelesen (`pdfbetrachter.rs`: aus der Datei).
pub trait Quelle {
    fn laenge(&self) -> usize;
    /// Ab `pos` in `buf` lesen; Anzahl gelesener Bytes
    fn lesen(&self, pos: usize, buf: &mut [u8]) -> usize;
}

/// Blockgrösse und Anzahl Blöcke im Cache (Teil-Lesen)
const BLOCK: usize = 16 * 1024;
const BLOECKE: usize = 16;

enum Daten {
    Ganz(Vec<u8>),
    Teile { q: Box<dyn Quelle>, laenge: usize, bloecke: RefCell<Vec<(usize, Rc<Vec<u8>>)>> },
}

impl Daten {
    fn len(&self) -> usize {
        match self {
            Daten::Ganz(d) => d.len(),
            Daten::Teile { laenge, .. } => *laenge,
        }
    }

    fn block(&self, nr: usize) -> Rc<Vec<u8>> {
        let Daten::Teile { q, laenge, bloecke } = self else { return Rc::new(Vec::new()) };
        let mut b = bloecke.borrow_mut();
        if let Some(i) = b.iter().position(|(n, _)| *n == nr) {
            let e = b.remove(i);
            let d = e.1.clone();
            b.insert(0, e);
            return d;
        }
        let pos = nr * BLOCK;
        let mut v = vec![0u8; BLOCK.min(laenge.saturating_sub(pos))];
        let n = q.lesen(pos, &mut v);
        v.truncate(n);
        let d = Rc::new(v);
        b.insert(0, (nr, d.clone()));
        b.truncate(BLOECKE);
        d
    }

    /// Bytes `pos..pos+n` (am Dateiende kürzer)
    fn fenster(&self, pos: usize, n: usize) -> Cow<'_, [u8]> {
        let laenge = self.len();
        let pos = pos.min(laenge);
        let n = n.min(laenge - pos);
        match self {
            Daten::Ganz(d) => Cow::Borrowed(&d[pos..pos + n]),
            Daten::Teile { q, .. } => {
                if n > 4 * BLOCK {
                    let mut v = vec![0u8; n];
                    let k = q.lesen(pos, &mut v);
                    v.truncate(k);
                    return Cow::Owned(v);
                }
                let mut v = Vec::with_capacity(n);
                let mut p = pos;
                while p < pos + n {
                    let b = self.block(p / BLOCK);
                    let a = p % BLOCK;
                    let e = (a + pos + n - p).min(b.len());
                    if a >= e {
                        break;
                    }
                    v.extend_from_slice(&b[a..e]);
                    p += e - a;
                }
                Cow::Owned(v)
            }
        }
    }

    /// `muster` ab `pos` suchen (in Stücken), höchstens bis `bis`
    fn suchen(&self, muster: &[u8], pos: usize, bis: usize) -> Option<usize> {
        const STUECK: usize = 256 * 1024;
        let bis = bis.min(self.len());
        let mut p = pos;
        while p < bis {
            let w = self.fenster(p, (bis - p).min(STUECK + muster.len()));
            if let Some(i) = w.windows(muster.len()).position(|x| x == muster) {
                return Some(p + i);
            }
            if w.len() <= muster.len() {
                return None;
            }
            p += w.len() - muster.len() + 1;
        }
        None
    }
}

/// Geöffnete PDF-Datei.
pub struct Pdf {
    d: Daten,
    /// Objektnummer → Ort: (false, Byte-Versatz) bzw. (true, Objektstrom, Index)
    xref: BTreeMap<u32, Ort>,
    trailer: BTreeMap<Vec<u8>, Obj>,
    /// Seiten (Wörterbücher mit geerbten Werten)
    pub seiten: Vec<Seite>,
    /// Z20: die Datei hat mehr als MAX_SEITEN Seiten (nur die ersten sind da)
    pub seiten_gekuerzt: bool,
    /// Zuletzt entpackte Objektströme (vorn der neueste): jedes Objekt darin
    /// würde sonst den ganzen Strom neu entpacken.
    objektstroeme: RefCell<Vec<(u32, Rc<Objektstrom>)>>,
    /// Laufende Objekt-Auflösungen (Verweise auf sich selbst, z. B. /Length
    /// oder Filter eines Objektstroms aus demselben Strom, enden hier)
    aufloesungen: std::cell::Cell<u32>,
}

/// So viele Objekt-Auflösungen dürfen ineinander laufen.
const MAX_AUFLOESUNG: u32 = 16;

/// Höchstens so viele Seiten (Z20: darüber ist `seiten_gekuerzt` gesetzt).
pub const MAX_SEITEN: usize = 5000;

/// Entpackter Objektstrom: Daten, Beginn des ersten Objekts, Versätze.
struct Objektstrom {
    daten: Vec<u8>,
    erste: usize,
    orte: Vec<usize>,
}

/// Höchstens so viele Einträge in Breiten-/Unicode-Tabellen einer Schrift
/// (ein Unicode-Plane und etwas Rand; mehr ist kaputt).
const MAX_ZUORDNUNG: usize = 70_000;

/// So viele entpackte Objektströme bleiben im Speicher.
const OBJEKTSTROEME: usize = 4;

#[derive(Clone, Copy, Debug)]
enum Ort {
    Datei(usize),
    InStrom(u32, u32),
}

/// Eine Seite: Grösse (MediaBox, in Punkt), Drehung, Inhalt, Ressourcen.
#[derive(Clone, Debug)]
pub struct Seite {
    pub kasten: [f64; 4],
    pub drehung: i32,
    inhalt: Vec<Obj>,
    ressourcen: Obj,
}

impl Pdf {
    pub fn oeffnen(d: Vec<u8>) -> Ergebnis<Pdf> {
        Pdf::oeffnen_daten(Daten::Ganz(d))
    }

    /// Y4: Datei, die nicht ganz in den Speicher passt (blockweise lesen)
    pub fn oeffnen_quelle(q: Box<dyn Quelle>) -> Ergebnis<Pdf> {
        let laenge = q.laenge();
        Pdf::oeffnen_daten(Daten::Teile { q, laenge, bloecke: RefCell::new(Vec::new()) })
    }

    fn oeffnen_daten(d: Daten) -> Ergebnis<Pdf> {
        {
            let kopf = d.fenster(0, 1100);
            if !kopf.starts_with(b"%PDF") && !kopf.windows(5).take(1024).any(|w| w == b"%PDF-") {
                return Err(t("This is not a PDF file", "Das ist keine PDF-Datei").into());
            }
        }
        let mut p = Pdf { d, xref: BTreeMap::new(), trailer: BTreeMap::new(), seiten: Vec::new(), seiten_gekuerzt: false, objektstroeme: RefCell::new(Vec::new()), aufloesungen: std::cell::Cell::new(0) };
        let gesucht = p.xref_lesen().is_err() || p.trailer.get(b"Root".as_slice()).is_none();
        if gesucht {
            p.xref_suchen();
        }
        let verschluesselt = |p: &Pdf| p.trailer.get(b"Encrypt".as_slice()).is_some();
        let mut liste = p.seitenliste();
        // Z20: die Querverweise zeigen ins Leere (verschoben, falsche
        // Nummern) – einmal aus den Objekten der Datei selbst neu aufbauen
        if liste.is_err() && !gesucht && !verschluesselt(&p) {
            p.xref.clear();
            p.trailer.clear();
            p.objektstroeme.borrow_mut().clear();
            p.xref_suchen();
            let zweite = p.seitenliste();
            if zweite.is_ok() {
                liste = zweite;
            }
        }
        if verschluesselt(&p) {
            return Err(t("This PDF has a password and can't be opened here", "Diese PDF-Datei hat ein Passwort und lässt sich hier nicht öffnen").into());
        }
        // (woran es genau liegt, steht im Protokoll)
        let mut liste = liste.map_err(|f| {
            kern::sys::debug_text(&format!("PDF: {f}\n"));
            t("This PDF file is damaged", "Diese PDF-Datei ist beschädigt")
        })?;
        // Z20: mehr als MAX_SEITEN Seiten – der Betrachter zeigt es an
        p.seiten_gekuerzt = liste.len() > MAX_SEITEN;
        liste.truncate(MAX_SEITEN);
        p.seiten = liste;
        Ok(p)
    }

    /// Wurzel → Seitenbaum → Liste der Seiten (Fehler: nichts davon da).
    fn seitenliste(&self) -> Ergebnis<Vec<Seite>> {
        let wurzel = self.trailer.get(b"Root".as_slice()).cloned().ok_or("ohne Wurzel (/Root)")?;
        let wurzel = self.aufloesen(&wurzel);
        let seiten = wurzel.get("Pages").cloned().ok_or("ohne Seitenbaum")?;
        let mut liste = Vec::new();
        self.seiten_sammeln(&seiten, (None, None), None, 0, &mut liste, 0, &mut std::collections::BTreeSet::new());
        if liste.is_empty() {
            return Err("ohne Seiten".into());
        }
        Ok(liste)
    }

    fn xref_lesen(&mut self) -> Ergebnis<()> {
        let laenge = self.d.len();
        let ende = laenge.saturating_sub(1100);
        let mut pos = {
            let schwanz = self.d.fenster(ende, laenge - ende);
            let s = schwanz.windows(9).rposition(|w| w == b"startxref").ok_or("startxref fehlt")? + 9;
            let mut l = Leser::neu(&schwanz, s);
            l.objekt().and_then(|o| o.zahl()).ok_or("startxref")? as usize
        };
        let mut gesehen = Vec::new();
        while pos > 0 && pos < laenge && !gesehen.contains(&pos) {
            gesehen.push(pos);
            let tabelle = self.d.fenster(pos, 4).starts_with(b"xref");
            let trailer = if tabelle { self.xref_tabelle(pos)? } else { self.xref_strom(pos)? };
            for (k, v) in &trailer {
                self.trailer.entry(k.clone()).or_insert_with(|| v.clone());
            }
            // Hybrid-Dateien: zusätzlicher Querverweis-Strom
            if let Some(x) = trailer.get(b"XRefStm".as_slice()).and_then(Obj::zahl) {
                let _ = self.xref_strom(x as usize);
            }
            pos = trailer.get(b"Prev".as_slice()).and_then(Obj::zahl).map_or(0, |z| z as usize);
        }
        Ok(())
    }

    /// Fenster ab `pos` lesen und `f` darauf anwenden; liefert `f` nichts
    /// oder reicht das Gelesene bis ans Fensterende (abgeschnitten?), mit
    /// grösserem Fenster erneut. `f` gibt (Ergebnis, verbrauchte Bytes).
    /// Teil-Lesen: höchstens 1 MB und nur, wenn der Heap es hergibt (jedes
    /// Fenster ist dort eine Kopie).
    fn mit_fenster<T>(&self, pos: usize, f: impl Fn(&[u8]) -> Option<(T, usize)>) -> Option<T> {
        let teile = matches!(self.d, Daten::Teile { .. });
        for groesse in [4 * 1024, 64 * 1024, 1 << 20, 16 << 20] {
            if teile && (groesse > 1 << 20 || !speicher_reicht(groesse as u64 * 2)) {
                return None;
            }
            let w = self.d.fenster(pos, groesse);
            let am_ende = w.len() < groesse;
            match f(&w) {
                Some((x, n)) if am_ende || n + 16 < w.len() => return Some(x),
                None if am_ende => return None,
                _ => {}
            }
        }
        None
    }

    fn xref_tabelle(&mut self, pos: usize) -> Ergebnis<BTreeMap<Vec<u8>, Obj>> {
        let mut abs = pos + 4;
        loop {
            // Kopf eines Abschnitts („erste n“) oder „trailer“
            let (kopf, erste, n) = {
                let w = self.d.fenster(abs, 256);
                let mut l = Leser::neu(&w, 0);
                match l.wort() {
                    Some(Wort::Obj(Obj::Zahl(erste))) => {
                        let n = l.objekt().and_then(|o| o.zahl()).ok_or("xref")?;
                        (l.pos, erste as u32, Some(n.clamp(0.0, 10_000_000.0) as usize))
                    }
                    Some(Wort::Op(w)) if w == b"trailer" => (l.pos, 0, None),
                    _ => return Err("xref-Tabelle".into()),
                }
            };
            let Some(n) = n else {
                return self.mit_fenster(abs + kopf, |w| {
                    let mut l = Leser::neu(w, 0);
                    let d = l.objekt()?.dict()?.clone();
                    Some((d, l.pos))
                })
                .ok_or_else(|| "trailer".into());
            };
            // Einträge: je 20 Byte (mit Rand für abweichenden Leerraum), in
            // Blöcken zu 4096 Einträgen (Teil-Lesen: nie die ganze Tabelle)
            abs += kopf;
            let mut i = 0;
            while i < n {
                let k = (n - i).min(4096);
                let w = self.d.fenster(abs, k * 21 + 64).into_owned();
                let mut l = Leser::neu(&w, 0);
                for j in 0..k {
                    let off = l.objekt().and_then(|o| o.zahl()).ok_or("xref")?;
                    let _gen = l.objekt();
                    let art = l.wort();
                    let nr = erste.wrapping_add((i + j) as u32);
                    if art == Some(Wort::Op(b"n".to_vec())) && off > 0.0 {
                        self.xref.entry(nr).or_insert(Ort::Datei(off as usize));
                    }
                }
                abs += l.pos;
                i += k;
            }
        }
    }

    fn xref_strom(&mut self, pos: usize) -> Ergebnis<BTreeMap<Vec<u8>, Obj>> {
        let (_, o) = self.objekt_bei(pos).ok_or("xref-Strom")?;
        let Obj::Strom(dict, _) = &o else { return Err("xref-Strom".into()) };
        let daten = self.strom_daten(&o)?;
        let w: Vec<usize> = dict.get(b"W".as_slice()).and_then(Obj::feld).ok_or("/W")?.iter().map(|z| z.zahl().unwrap_or(0.0) as usize).collect();
        // je Feld höchstens 8 Byte, Zeile nicht leer (sonst liefe die
        // Schleife über /Size ohne Daten)
        if w.len() < 3 || w.iter().any(|&b| b > 8) || w[..3].iter().sum::<usize>() == 0 {
            return Err("/W".into());
        }
        let groesse = dict.get(b"Size".as_slice()).and_then(Obj::zahl).unwrap_or(0.0) as u32;
        let index: Vec<u32> = dict
            .get(b"Index".as_slice())
            .and_then(Obj::feld)
            .map(|f| f.iter().map(|z| z.zahl().unwrap_or(0.0) as u32).collect())
            .unwrap_or_else(|| vec![0, groesse]);
        let breite = w[0] + w[1] + w[2];
        let lies = |b: &[u8]| b.iter().fold(0usize, |a, &c| a << 8 | usize::from(c));
        let mut z = 0;
        for paar in index.chunks(2) {
            let (erste, n) = (paar[0], *paar.get(1).unwrap_or(&0));
            for i in 0..n {
                let Some(e) = daten.get(z * breite..(z + 1) * breite) else { break };
                z += 1;
                let art = if w[0] == 0 { 1 } else { lies(&e[..w[0]]) };
                let f2 = lies(&e[w[0]..w[0] + w[1]]);
                let f3 = lies(&e[w[0] + w[1]..]);
                let ort = match art {
                    1 => Ort::Datei(f2),
                    2 => Ort::InStrom(f2 as u32, f3 as u32),
                    _ => continue,
                };
                self.xref.entry(erste + i).or_insert(ort);
            }
        }
        Ok(dict.clone())
    }

    /// Querverweis kaputt: alle „n g obj“ in der Datei sammeln, Trailer aus
    /// dem letzten „trailer“ bzw. dem Katalog. Stückweise (Teil-Lesen).
    fn xref_suchen(&mut self) {
        const STUECK: usize = 1 << 20;
        const RAND: usize = 256;
        let laenge = self.d.len();
        let mut neu = BTreeMap::new();
        let mut katalog = None;
        let mut letzter_trailer = None;
        let mut basis = 0;
        loop {
            let d = self.d.fenster(basis, STUECK);
            let letztes = basis + d.len() >= laenge;
            // gezählt wird ab RAND (davor: Ziffern des vorigen Stücks) bis
            // RAND vor dem Ende (dahinter: Blick nach /Catalog)
            // kurzes Stück mitten in der Datei (Lesefehler): Ende der Suche
            if !letztes && d.len() < 2 * RAND {
                break;
            }
            let von = if basis == 0 { 0 } else { RAND };
            let bis = if letztes { d.len() } else { d.len() - RAND };
            // Fundstellen, die vor `bis` beginnen (auch über `bis` hinaus
            // reichend): das nächste Stück beginnt genau bei `bis`
            let mut i = von;
            while let Some(o) = d[i..(bis + 3).min(d.len()).max(i)].windows(4).position(|w| w == b" obj").map(|o| o + i) {
                i = o + 4;
                // davor „nr gen“: Ziffern, Leerzeichen, Ziffern
                let ziffern_zurueck = |mut j: usize| {
                    while j > 0 && d[j - 1].is_ascii_digit() {
                        j -= 1;
                    }
                    j
                };
                let gen_anfang = ziffern_zurueck(o);
                if gen_anfang == o || gen_anfang == 0 || !ist_leer(d[gen_anfang - 1]) {
                    continue;
                }
                let start = ziffern_zurueck(gen_anfang - 1);
                if start == gen_anfang - 1 {
                    continue;
                }
                let Some(nr) = std::str::from_utf8(&d[start..gen_anfang - 1]).ok().and_then(|s| s.parse::<u32>().ok()) else { continue };
                neu.insert(nr, Ort::Datei(basis + start));
                if katalog.is_none() && d[o..(o + 200).min(d.len())].windows(8).any(|w| w == b"/Catalog") {
                    katalog = Some(nr);
                }
            }
            if let Some(t) = d[von..(bis + 6).min(d.len())].windows(7).rposition(|w| w == b"trailer") {
                letzter_trailer = Some(basis + von + t);
            }
            if letztes || d.is_empty() {
                break;
            }
            basis += bis - RAND;
        }
        for (k, v) in neu {
            self.xref.insert(k, v);
        }
        if let Some(t) = letzter_trailer
            && let Some(td) = self.mit_fenster(t + 7, |w| {
                let mut l = Leser::neu(w, 0);
                let d = l.objekt()?.dict()?.clone();
                Some((d, l.pos))
            })
        {
            for (k, v) in td {
                self.trailer.entry(k).or_insert(v);
            }
        }
        if self.trailer.get(b"Root".as_slice()).is_none()
            && let Some(k) = katalog
        {
            self.trailer.insert(b"Root".to_vec(), Obj::Ref(k, 0));
        }
    }

    /// Objekt „n g obj … endobj“ ab `pos` (mit Strom).
    fn objekt_bei(&self, pos: usize) -> Option<(u32, Obj)> {
        let (nr, o, strom_ab) = self.mit_fenster(pos, |w| {
            let mut l = Leser::neu(w, 0);
            let nr = l.objekt()?.zahl()? as u32;
            let _gen = l.objekt()?;
            if l.wort()? != Wort::Op(b"obj".to_vec()) {
                return None;
            }
            let o = l.objekt()?;
            let mut strom = None;
            if matches!(o, Obj::Dict(_)) {
                let vorher = l.pos;
                if l.wort() == Some(Wort::Op(b"stream".to_vec())) {
                    strom = Some(l.pos);
                } else {
                    l.pos = vorher;
                }
            }
            let n = l.pos;
            Some(((nr, o, strom), n))
        })?;
        let (Some(rel), Obj::Dict(dict)) = (strom_ab, &o) else { return Some((nr, o)) };
        let laenge = self.d.len();
        let mut a = pos + rel;
        let zeilenende = self.d.fenster(a, 2).into_owned();
        if zeilenende.first() == Some(&13) {
            a += 1;
        }
        if self.d.fenster(a, 1).first() == Some(&10) {
            a += 1;
        }
        let len = dict.get(b"Length".as_slice()).map(|v| self.aufloesen(v)).and_then(|v| v.zahl()).map(|z| z as usize);
        let ende = match len {
            Some(n) if a.checked_add(n).is_some_and(|e| e <= laenge) && self.d.fenster(a + n, 20).windows(9).any(|w| w == b"endstream") => a + n,
            _ => {
                let p = self.d.suchen(b"endstream", a, laenge)?;
                let mut e = p;
                while e > a && matches!(self.d.fenster(e - 1, 1).first(), Some(10 | 13)) {
                    e -= 1;
                }
                e
            }
        };
        // Ströme, die nicht in den Speicher passen, bleiben leer (Bild →
        // Ersatzfläche) statt das Programm zu beenden. Auch wenn die Datei
        // ganz im Speicher liegt: Das hier ist eine Kopie davon
        let daten = if !speicher_reicht((ende - a) as u64 * 2) {
            Vec::new()
        } else {
            self.d.fenster(a, ende - a).into_owned()
        };
        Some((nr, Obj::Strom(dict.clone(), daten)))
    }

    /// Objekt `nr` holen (aus der Datei oder einem Objektstrom).
    pub fn objekt(&self, nr: u32) -> Obj {
        self.objekt_tief(nr, 0)
    }

    fn objekt_tief(&self, nr: u32, tiefe: u32) -> Obj {
        let laufend = self.aufloesungen.get();
        if tiefe > 8 || laufend >= MAX_AUFLOESUNG {
            return Obj::Null;
        }
        self.aufloesungen.set(laufend + 1);
        let o = self.objekt_tief_innen(nr, tiefe);
        self.aufloesungen.set(laufend);
        o
    }

    fn objekt_tief_innen(&self, nr: u32, tiefe: u32) -> Obj {
        match self.xref.get(&nr) {
            // Z20: steht dort ein anderes Objekt (verschobene Querverweise),
            // gilt es nicht – sonst zeigte der Betrachter still falsche Inhalte
            Some(Ort::Datei(p)) => self.objekt_bei(*p).filter(|(n, _)| *n == nr).map_or(Obj::Null, |(_, o)| o),
            Some(Ort::InStrom(s, idx)) => {
                let Some(os) = self.objektstrom(*s, tiefe) else { return Obj::Null };
                let Some(&off) = os.orte.get(*idx as usize) else { return Obj::Null };
                let mut l = Leser::neu(&os.daten, os.erste + off);
                l.objekt().unwrap_or(Obj::Null)
            }
            None => Obj::Null,
        }
    }

    /// Objektstrom `s` entpackt – aus dem Zwischenspeicher oder neu.
    fn objektstrom(&self, s: u32, tiefe: u32) -> Option<Rc<Objektstrom>> {
        let gefunden = self.objektstroeme.borrow().iter().position(|(n, _)| *n == s);
        if let Some(i) = gefunden {
            let mut c = self.objektstroeme.borrow_mut();
            let e = c.remove(i);
            let os = e.1.clone();
            c.insert(0, e);
            return Some(os);
        }
        let strom = self.objekt_tief(s, tiefe + 1);
        let daten = self.strom_daten(&strom).ok()?;
        let n = strom.get("N").and_then(Obj::zahl).unwrap_or(0.0) as usize;
        let erste = strom.get("First").and_then(Obj::zahl).unwrap_or(0.0) as usize;
        let mut l = Leser::neu(&daten, 0);
        let mut orte = Vec::new();
        for _ in 0..n.min(1_000_000) {
            let (Some(_), Some(b)) = (l.objekt().and_then(|o| o.zahl()), l.objekt().and_then(|o| o.zahl())) else { break };
            orte.push(b as usize);
        }
        let os = Rc::new(Objektstrom { daten, erste, orte });
        let mut c = self.objektstroeme.borrow_mut();
        c.insert(0, (s, os.clone()));
        c.truncate(OBJEKTSTROEME);
        Some(os)
    }

    /// Verweis auflösen (mehrstufig), sonst das Objekt selbst.
    pub fn aufloesen(&self, o: &Obj) -> Obj {
        let mut o = o.clone();
        for _ in 0..8 {
            match o {
                Obj::Ref(n, _) => o = self.objekt(n),
                _ => return o,
            }
        }
        Obj::Null
    }

    fn feld_von(&self, o: Option<&Obj>) -> Vec<Obj> {
        match o.map(|o| self.aufloesen(o)) {
            Some(Obj::Feld(f)) => f,
            Some(Obj::Null) | None => Vec::new(),
            Some(o) => vec![o],
        }
    }

    /// Seitenbaum ablaufen; geerbt werden MediaBox, CropBox, Resources und
    /// Rotate. Jeder Knoten nur einmal (`besucht`) – ein Knoten, der auf sich
    /// selbst zeigt, liefe sonst exponentiell lange.
    #[allow(clippy::too_many_arguments)]
    fn seiten_sammeln(&self, knoten: &Obj, (kasten, zuschnitt): (Option<[f64; 4]>, Option<[f64; 4]>), res: Option<Obj>, drehung: i32, aus: &mut Vec<Seite>, tiefe: u32, besucht: &mut std::collections::BTreeSet<u32>) {
        if tiefe > 32 || aus.len() > MAX_SEITEN {
            return;
        }
        if let Obj::Ref(nr, _) = knoten
            && !besucht.insert(*nr)
        {
            return;
        }
        let k = self.aufloesen(knoten);
        let kasten = k.get("MediaBox").map(|v| self.aufloesen(v)).and_then(|v| kasten_aus(&v)).or(kasten);
        let zuschnitt = k.get("CropBox").map(|v| self.aufloesen(v)).and_then(|v| kasten_aus(&v)).or(zuschnitt);
        // Z20: unaufgelöst merken – ein Verweis statt einer tiefen Kopie des
        // Wörterbuchs je Seite (aufgelöst wird beim Zeichnen)
        let res = k.get("Resources").cloned().or(res);
        let drehung = k.get("Rotate").and_then(|v| self.aufloesen(v).zahl()).map_or(drehung, |z| z as i32);
        if let Some(kinder) = k.get("Kids") {
            for kind in self.feld_von(Some(kinder)) {
                self.seiten_sammeln(&kind, (kasten, zuschnitt), res.clone(), drehung, aus, tiefe + 1, besucht);
            }
            return;
        }
        if k.dict().is_none() {
            return;
        }
        let kasten = zuschnitt.or(kasten).unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let inhalt = self.feld_von(k.get("Contents"));
        aus.push(Seite { kasten, drehung: drehung.rem_euclid(360), inhalt, ressourcen: res.unwrap_or(Obj::Null) });
    }

    /// Daten eines Stroms nach seinen Filtern.
    pub fn strom_daten(&self, o: &Obj) -> Ergebnis<Vec<u8>> {
        let Obj::Strom(dict, roh) = o else { return Err("kein Strom".into()) };
        let filter = self.feld_von(dict.get(b"Filter".as_slice()));
        let parms = self.feld_von(dict.get(b"DecodeParms".as_slice()).or(dict.get(b"DP".as_slice())));
        let mut d = roh.clone();
        for (i, f) in filter.iter().enumerate() {
            let name = f.name().unwrap_or(b"");
            d = match name {
                b"FlateDecode" | b"Fl" => {
                    let roh = flate(&d, entpack_grenze())?;
                    let p = parms.get(i).map(|p| self.aufloesen(p));
                    praediktor(roh, p.as_ref())
                }
                b"LZWDecode" | b"LZW" => {
                    let p = parms.get(i).map(|p| self.aufloesen(p));
                    let frueh = p.as_ref().and_then(|p| p.get("EarlyChange").and_then(Obj::zahl)).is_none_or(|z| z != 0.0);
                    praediktor(lzw(&d, frueh, entpack_grenze()), p.as_ref())
                }
                b"RunLengthDecode" | b"RL" => lauflaenge(&d, entpack_grenze()),
                b"ASCIIHexDecode" | b"AHx" => ascii_hex(&d),
                b"ASCII85Decode" | b"A85" => ascii85(&d, entpack_grenze()),
                // Y4: Fax-Bilder (Gruppe 3/4)
                b"CCITTFaxDecode" | b"CCF" => {
                    let p = parms.get(i).map(|p| self.aufloesen(p));
                    let z = |k: &str, std: f64| p.as_ref().and_then(|p| p.get(k).map(|v| self.aufloesen(v))).and_then(|v| v.zahl()).unwrap_or(std);
                    let w = |k: &str| matches!(p.as_ref().and_then(|p| p.get(k).map(|v| self.aufloesen(v))), Some(Obj::Bool(true)));
                    let parameter = ccitt::Parameter {
                        k: z("K", 0.0) as i32,
                        spalten: z("Columns", 1728.0).max(1.0) as usize,
                        zeilen: z("Rows", 0.0).max(0.0) as usize,
                        byte_ausgerichtet: w("EncodedByteAlign"),
                        schwarz_ist_1: w("BlackIs1"),
                    };
                    ccitt::dekodieren(&d, &parameter, entpack_grenze())
                }
                // Bilder: Rohdaten bleiben für den Bild-Dekoder
                b"DCTDecode" | b"DCT" | b"JPXDecode" => return Ok(d),
                n => return Err(format!("Filter {} nicht unterstützt", String::from_utf8_lossy(n))),
            };
        }
        Ok(d)
    }
}

/// LZW (PDF 7.4.4): Codes 9–12 Bit, 256 = Tabelle leeren, 257 = Ende;
/// `frueh` = EarlyChange (Breite wächst einen Code früher, Standard).
fn lzw(d: &[u8], frueh: bool, max: usize) -> Vec<u8> {
    const KEIN: u16 = u16::MAX;
    let mut praefix = vec![KEIN; 4096];
    let mut letztes = vec![0u8; 4096];
    let mut laenge = vec![0u16; 4096];
    for i in 0..256 {
        letztes[i] = i as u8;
        laenge[i] = 1;
    }
    let erstes = |mut c: usize, praefix: &[u16], letztes: &[u8]| {
        while praefix[c] != KEIN {
            c = praefix[c] as usize;
        }
        letztes[c]
    };
    let (mut n, mut breite) = (258usize, 9u32);
    let (mut puffer, mut bits) = (0u32, 0u32);
    let mut vorher: Option<usize> = None;
    let mut aus = Vec::new();
    for &b in d {
        puffer = (puffer << 8 | u32::from(b)) & 0xFF_FFFF;
        bits += 8;
        while bits >= breite {
            bits -= breite;
            let code = (puffer >> bits) as usize & ((1 << breite) - 1);
            if code == 256 {
                n = 258;
                breite = 9;
                vorher = None;
                continue;
            }
            if code == 257 {
                return aus;
            }
            let c = match vorher {
                None if code < 256 => code,
                None => return aus,
                Some(v) => {
                    if code > n || (code == n && n >= 4096) {
                        return aus;
                    }
                    // neuer Eintrag: voriger Code + erstes Zeichen des
                    // aktuellen (bei code == n: des vorigen, „KwKwK“)
                    let erster = erstes(if code == n { v } else { code }, &praefix, &letztes);
                    if n < 4096 {
                        praefix[n] = v as u16;
                        letztes[n] = erster;
                        laenge[n] = laenge[v] + 1;
                        n += 1;
                    }
                    code
                }
            };
            let len = laenge[c] as usize;
            let start = aus.len();
            if start + len > max {
                return aus;
            }
            aus.resize(start + len, 0);
            let mut k = c;
            for i in (0..len).rev() {
                aus[start + i] = letztes[k];
                if praefix[k] != KEIN {
                    k = praefix[k] as usize;
                }
            }
            vorher = Some(c);
            let grenze = n + usize::from(frueh);
            breite = match grenze {
                0..512 => 9,
                512..1024 => 10,
                1024..2048 => 11,
                _ => 12,
            };
        }
    }
    aus
}

/// RunLength (PDF 7.4.5): Länge 0–127 = n+1 Bytes wörtlich, 129–255 =
/// nächstes Byte 257−n mal, 128 = Ende.
fn lauflaenge(d: &[u8], max: usize) -> Vec<u8> {
    let mut aus = Vec::new();
    let mut i = 0;
    while i < d.len() && aus.len() <= max {
        let n = d[i] as usize;
        i += 1;
        match n {
            0..=127 => {
                let e = (i + n + 1).min(d.len());
                aus.extend_from_slice(&d[i..e]);
                i = e;
            }
            128 => break,
            _ => {
                if let Some(&b) = d.get(i) {
                    aus.extend(std::iter::repeat_n(b, 257 - n));
                }
                i += 1;
            }
        }
    }
    aus
}

/// Reicht der Speicher des Programms für `bytes` am Stück (mit Reserve)?
/// Ohne eigenen Heap (Werkzeuge am PC) immer.
pub fn speicher_reicht(bytes: u64) -> bool {
    let frei = kern::sys::programm_speicher_frei().is_none_or(|f| f as u64 >= bytes + 512 * 1024);
    let am_stueck = kern::sys::programm_speicher_groesster_block().is_none_or(|g| g as u64 >= bytes + 64 * 1024);
    frei && am_stueck
}

// ------------------------------------------------------------ Farbräume

/// Farbraum (Inhaltsströme und Bilder).
#[derive(Clone, Debug, PartialEq)]
enum Raum {
    Grau,
    Rgb,
    Cmyk,
    /// CIE L*a*b* (nach sRGB, Weisspunkt D65)
    Lab,
    /// Separation/DeviceN: `n` Farbanteile (0 = Papier). Mit Typ-2-Funktion
    /// (C0, C1, N) in den Ersatzraum, sonst Grau nach der Farbmenge.
    Tinte { n: usize, ersatz: Box<Raum>, funktion: Option<(Vec<f64>, Vec<f64>, f64)> },
    /// Indexed: Grundraum und Farbtabelle
    Index(Box<Raum>, Vec<u8>),
    /// Muster (Pattern) werden nicht gezeichnet: mittleres Grau
    Muster,
}

impl Raum {
    fn komponenten(&self) -> usize {
        match self {
            Raum::Grau | Raum::Index(..) | Raum::Muster => 1,
            Raum::Rgb | Raum::Lab => 3,
            Raum::Cmyk => 4,
            Raum::Tinte { n, .. } => *n,
        }
    }

    /// Farbe nach `cs`/`CS` (PDF 8.6.8): schwarz bzw. volle Farbe.
    fn anfang(&self) -> u32 {
        match self {
            Raum::Cmyk => self.farbe(&[0.0, 0.0, 0.0, 1.0]),
            Raum::Tinte { n, .. } => self.farbe(&vec![1.0; *n]),
            _ => self.farbe(&vec![0.0; self.komponenten()]),
        }
    }

    fn farbe(&self, z: &[f64]) -> u32 {
        let k = |i: usize| z.get(i).copied().unwrap_or(0.0);
        match self {
            Raum::Grau => grau(k(0)),
            Raum::Rgb => rgb(k(0), k(1), k(2)),
            Raum::Cmyk => cmyk(k(0), k(1), k(2), k(3)),
            Raum::Lab => lab(k(0), k(1), k(2)),
            Raum::Tinte { n, ersatz, funktion } => match funktion {
                Some((c0, c1, e)) if *n == 1 => {
                    let t = k(0).clamp(0.0, 1.0).powf(*e);
                    // ungleich lange C0/C1 (unsauber erzeugt): fehlende Werte
                    // wie die Vorgaben C0 = 0, C1 = 1
                    let w: Vec<f64> = (0..c0.len().max(c1.len()))
                        .map(|i| {
                            let (a, b) = (c0.get(i).copied().unwrap_or(0.0), c1.get(i).copied().unwrap_or(1.0));
                            a + t * (b - a)
                        })
                        .collect();
                    ersatz.farbe(&w)
                }
                _ => {
                    let menge = (0..*n).map(k).sum::<f64>() / (*n).max(1) as f64;
                    grau(1.0 - menge.clamp(0.0, 1.0))
                }
            },
            Raum::Index(basis, tab) => {
                let bk = basis.komponenten();
                let i = k(0).round().max(0.0) as usize * bk;
                let w: Vec<f64> = (0..bk).map(|j| tab.get(i + j).map_or(0.0, |&v| f64::from(v) / 255.0)).collect();
                basis.farbe(&w)
            }
            Raum::Muster => 0xFF80_8080,
        }
    }
}

/// CIE L*a*b* → sRGB (Weisspunkt D65).
fn lab(l: f64, a: f64, b: f64) -> u32 {
    let fy = (l + 16.0) / 116.0;
    let (fx, fz) = (fy + a / 500.0, fy - b / 200.0);
    let g = |t: f64| if t > 6.0 / 29.0 { t * t * t } else { 3.0 * (6.0f64 / 29.0).powi(2) * (t - 4.0 / 29.0) };
    let (x, y, z) = (0.9505 * g(fx), g(fy), 1.089 * g(fz));
    let s = |c: f64| {
        let c = c.clamp(0.0, 1.0);
        if c <= 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
    };
    rgb(
        s(3.2406 * x - 1.5372 * y - 0.4986 * z),
        s(-0.9689 * x + 1.8758 * y + 0.0415 * z),
        s(0.0557 * x - 0.2040 * y + 1.0570 * z),
    )
}

impl Pdf {
    /// Farbraum aus Name bzw. Feld (ohne Ressourcen-Namen, siehe
    /// `Zeichner::raum_name`).
    fn raum(&self, o: &Obj, tiefe: u32) -> Raum {
        let o = self.aufloesen(o);
        match &o {
            Obj::Name(n) => match n.as_slice() {
                b"DeviceRGB" | b"CalRGB" | b"RGB" => Raum::Rgb,
                b"DeviceCMYK" | b"CMYK" => Raum::Cmyk,
                b"Pattern" => Raum::Muster,
                _ => Raum::Grau,
            },
            Obj::Feld(f) if tiefe < 4 => {
                let art = f.first().and_then(Obj::name).unwrap_or(b"");
                match art {
                    b"ICCBased" => {
                        let n = f.get(1).map(|v| self.aufloesen(v)).and_then(|v| v.get("N").and_then(Obj::zahl)).unwrap_or(3.0);
                        match n as u32 {
                            1 => Raum::Grau,
                            4 => Raum::Cmyk,
                            _ => Raum::Rgb,
                        }
                    }
                    b"CalGray" => Raum::Grau,
                    b"CalRGB" => Raum::Rgb,
                    b"Lab" => Raum::Lab,
                    b"Indexed" | b"I" => {
                        let basis = f.get(1).map_or(Raum::Rgb, |b| self.raum(b, tiefe + 1));
                        let mut tab = match f.get(3).map(|v| self.aufloesen(v)) {
                            Some(Obj::Text(t)) => t,
                            Some(st @ Obj::Strom(..)) => self.strom_daten(&st).unwrap_or_default(),
                            _ => Vec::new(),
                        };
                        // Z20: höchstens 256 Farben zu höchstens 32 Komponenten
                        // (die Tabelle wird mit jedem `q` kopiert)
                        tab.truncate(256 * 32);
                        Raum::Index(Box::new(basis), tab)
                    }
                    b"Separation" | b"DeviceN" => {
                        let n = if art == b"Separation" {
                            1
                        } else {
                            f.get(1).map(|v| self.aufloesen(v)).and_then(|v| v.feld().map(<[Obj]>::len)).unwrap_or(1)
                        };
                        let ersatz = f.get(2).map_or(Raum::Grau, |b| self.raum(b, tiefe + 1));
                        let fu = f.get(3).map(|v| self.aufloesen(v));
                        let funktion = fu.as_ref().filter(|fu| fu.get("FunctionType").and_then(Obj::zahl) == Some(2.0)).map(|fu| {
                            let feld = |k: &str, std: f64| {
                                fu.get(k).map(|v| self.aufloesen(v)).and_then(|v| v.feld().map(|f| f.iter().filter_map(Obj::zahl).collect())).unwrap_or_else(|| vec![std])
                            };
                            (feld("C0", 0.0), feld("C1", 1.0), fu.get("N").and_then(Obj::zahl).unwrap_or(1.0))
                        });
                        // Z20: höchstens 32 Farbstoffe (PDF-Grenze für DeviceN) –
                        // die Farbe kostet je Bildpunkt O(n)
                        Raum::Tinte { n: n.clamp(1, 32), ersatz: Box::new(ersatz), funktion }
                    }
                    b"Pattern" => Raum::Muster,
                    _ if f.len() == 1 => self.raum(&f[0], tiefe + 1),
                    _ => Raum::Grau,
                }
            }
            _ => Raum::Grau,
        }
    }
}

fn kasten_aus(o: &Obj) -> Option<[f64; 4]> {
    let f = o.feld()?;
    if f.len() < 4 {
        return None;
    }
    let z: Vec<f64> = f.iter().map(|v| v.zahl().unwrap_or(0.0)).collect();
    let k = [z[0].min(z[2]), z[1].min(z[3]), z[0].max(z[2]), z[1].max(z[3])];
    // Z20: leere oder unendliche Kästen zählen nicht (dann gilt der geerbte
    // Kasten bzw. die Standardgrösse)
    (k.iter().all(|v| v.is_finite()) && k[2] - k[0] > 0.0 && k[3] - k[1] > 0.0).then_some(k)
}

/// zlib (2 Byte Kopf) oder rohes Deflate.
fn flate(d: &[u8], max: usize) -> Ergebnis<Vec<u8>> {
    let kopf = d.len() > 2 && d[0] & 0x0F == 8 && (u16::from(d[0]) << 8 | u16::from(d[1])) % 31 == 0;
    let roh = if kopf { &d[2..] } else { d };
    kolibri::dekoder::inflate_max(roh, d.len().saturating_mul(4), max).map_err(|_| t("Flate data damaged or too large", "Flate-Daten beschädigt oder zu gross").to_string())
}

/// Grösste Länge entpackter Daten eines Stroms: was gerade in den Speicher
/// des Programms passt (Platz zum Umkopieren beim Wachsen), höchstens
/// 16 MB. Am Board nähme der Kern sonst Speicher aus dem System-Heap, bis
/// die Firmware abbricht.
fn entpack_grenze() -> usize {
    let frei = kern::sys::programm_speicher_frei().map_or(usize::MAX, |f| f.saturating_sub(512 * 1024) / 3);
    frei.min(16 << 20)
}

/// Prädiktoren: PNG (Predictor ≥ 10) und TIFF 2 bei 8 Bit je Komponente
/// (TIFF 2 mit anderer Tiefe: Abweichung Z1, Daten bleiben wie sie sind).
fn praediktor(d: Vec<u8>, p: Option<&Obj>) -> Vec<u8> {
    let Some(p) = p else { return d };
    let pred = p.get("Predictor").and_then(Obj::zahl).unwrap_or(1.0) as u32;
    if pred < 2 || (pred > 2 && pred < 10) {
        return d;
    }
    let farben = p.get("Colors").and_then(Obj::zahl).unwrap_or(1.0) as usize;
    let bits = p.get("BitsPerComponent").and_then(Obj::zahl).unwrap_or(8.0) as usize;
    let spalten = p.get("Columns").and_then(Obj::zahl).unwrap_or(1.0) as usize;
    let bpp = farben.saturating_mul(bits).div_ceil(8).max(1);
    // unsinnige Zeilenlänge (länger als die Daten, Überlauf): Daten bleiben
    let Some(zeile) = spalten.checked_mul(farben).and_then(|z| z.checked_mul(bits)).map(|z| z.div_ceil(8)) else { return d };
    if zeile == 0 || zeile > d.len() {
        return d;
    }
    if pred == 2 {
        let mut d = d;
        if bits == 8 {
            for z in d.chunks_mut(zeile) {
                for i in bpp..z.len() {
                    z[i] = z[i].wrapping_add(z[i - bpp]);
                }
            }
        }
        return d;
    }
    let mut aus = Vec::with_capacity(d.len());
    let mut vorige = vec![0u8; zeile];
    for z in d.chunks(zeile + 1) {
        if z.len() < 2 {
            break;
        }
        let (art, roh) = (z[0], &z[1..]);
        let mut cur = vec![0u8; zeile];
        for i in 0..roh.len().min(zeile) {
            let a = if i >= bpp { cur[i - bpp] } else { 0 };
            let b = vorige[i];
            let c = if i >= bpp { vorige[i - bpp] } else { 0 };
            cur[i] = roh[i].wrapping_add(match art {
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => {
                    let p = i16::from(a) + i16::from(b) - i16::from(c);
                    let (pa, pb, pc) = ((p - i16::from(a)).abs(), (p - i16::from(b)).abs(), (p - i16::from(c)).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => 0,
            });
        }
        aus.extend_from_slice(&cur);
        vorige = cur;
    }
    aus
}

fn ascii_hex(d: &[u8]) -> Vec<u8> {
    let h: Vec<u8> = d.iter().copied().take_while(|&c| c != b'>').filter(u8::is_ascii_hexdigit).collect();
    h.chunks(2).map(|p| hex(p[0]) << 4 | hex(*p.get(1).unwrap_or(&b'0'))).collect()
}

fn ascii85(d: &[u8], max: usize) -> Vec<u8> {
    let mut aus = Vec::new();
    let mut gruppe = [0u32; 5];
    let mut n = 0;
    // Z20: ein führendes „<~“ gehört nicht zu den Daten („<“ ist sonst eine Ziffer)
    let d = d.trim_ascii_start();
    let d = d.strip_prefix(b"<~").unwrap_or(d);
    for &c in d {
        // Z20: Ausgabe begrenzen („z“ liefert 4 Byte je Eingabebyte)
        if aus.len() >= max {
            break;
        }
        match c {
            b'~' => break,
            b'z' if n == 0 => aus.extend_from_slice(&[0, 0, 0, 0]),
            b'!'..=b'u' => {
                gruppe[n] = u32::from(c - b'!');
                n += 1;
                if n == 5 {
                    let v = gruppe.iter().fold(0u64, |a, &g| a * 85 + u64::from(g)) as u32;
                    aus.extend_from_slice(&v.to_be_bytes());
                    n = 0;
                }
            }
            _ => {}
        }
    }
    if n > 1 {
        for g in gruppe.iter_mut().skip(n) {
            *g = 84;
        }
        let v = gruppe.iter().fold(0u64, |a, &g| a * 85 + u64::from(g)) as u32;
        aus.extend_from_slice(&v.to_be_bytes()[..n - 1]);
    }
    aus
}

// ------------------------------------------------------------ Schriften

/// Schrift einer Seite: Breiten, Zeichenzuordnung, Bytes je Code.
struct Schrift {
    zwei_byte: bool,
    erste: u32,
    breiten: Vec<f64>,
    cid_breiten: BTreeMap<u32, f64>,
    standard_breite: f64,
    unicode: BTreeMap<u32, String>,
    kodierung: [char; 256],
    /// Y4: eingebettetes Programm und was zur Glyphenwahl nötig ist
    programm: Option<Rc<schrift::Programm>>,
    /// Glyphnamen aus `/Differences`
    namen: Vec<Option<Vec<u8>>>,
    /// `/Encoding` im PDF angegeben (sonst gilt die der Schrift)
    eigene_kodierung: bool,
    /// FontDescriptor-Flag „symbolisch“
    symbolisch: bool,
    /// Type0: CID → Glyphe (`/CIDToGIDMap`), None = Identität
    cid_gid: Option<Vec<u16>>,
    /// Type0 mit Identity-H/V (Code = CID); andere CMaps: Systemschrift
    identitaet: bool,
    /// Z120: Schnitt für den Ersatz, wenn das PDF keine Schrift mitbringt
    schnitt: Schnitt,
}

impl Schrift {
    fn laden(pdf: &Pdf, o: &Obj) -> Schrift {
        let o = pdf.aufloesen(o);
        let art = o.get("Subtype").and_then(Obj::name).unwrap_or(b"");
        let zwei_byte = art == b"Type0";
        let mut s = Schrift {
            zwei_byte,
            erste: o.get("FirstChar").and_then(|v| pdf.aufloesen(v).zahl()).unwrap_or(0.0) as u32,
            breiten: pdf.feld_von(o.get("Widths")).iter().map(|v| pdf.aufloesen(v).zahl().unwrap_or(0.0)).collect(),
            cid_breiten: BTreeMap::new(),
            standard_breite: if zwei_byte { 1000.0 } else { 0.0 },
            unicode: BTreeMap::new(),
            kodierung: kodierung_basis(b"StandardEncoding"),
            programm: None,
            namen: vec![None; 256],
            eigene_kodierung: o.get("Encoding").is_some(),
            symbolisch: false,
            cid_gid: None,
            identitaet: false,
            schnitt: Schnitt::default(),
        };
        s.schnitt = Schnitt::nach_name(o.get("BaseFont").map(|v| pdf.aufloesen(v)).as_ref().and_then(Obj::name).unwrap_or(b""));
        // Type3: Breiten im Glyphenraum, umgerechnet mit /FontMatrix (sonst
        // wie alle Schriften Tausendstel der Schriftgrösse)
        if art == b"Type3" {
            let a = pdf.feld_von(o.get("FontMatrix")).first().and_then(|v| pdf.aufloesen(v).zahl()).unwrap_or(0.001);
            for w in &mut s.breiten {
                *w *= a * 1000.0;
            }
        }
        if zwei_byte && let Some(nach) = pdf.feld_von(o.get("DescendantFonts")).first() {
            let nach = pdf.aufloesen(nach);
            if let Some(dw) = nach.get("DW").and_then(|v| pdf.aufloesen(v).zahl()) {
                s.standard_breite = dw;
            }
            let w = pdf.feld_von(nach.get("W"));
            let mut i = 0;
            while i < w.len() {
                let a = pdf.aufloesen(&w[i]).zahl().unwrap_or(0.0) as u32;
                match w.get(i + 1).map(|v| pdf.aufloesen(v)) {
                    Some(Obj::Feld(f)) => {
                        for (k, v) in f.iter().enumerate().take(MAX_ZUORDNUNG.saturating_sub(s.cid_breiten.len())) {
                            s.cid_breiten.insert(a.saturating_add(k as u32), pdf.aufloesen(v).zahl().unwrap_or(0.0));
                        }
                        i += 2;
                    }
                    Some(Obj::Zahl(b)) => {
                        let breite = w.get(i + 2).and_then(|v| pdf.aufloesen(v).zahl()).unwrap_or(0.0);
                        let platz = MAX_ZUORDNUNG.saturating_sub(s.cid_breiten.len()) as u32;
                        for c in a..=(b as u32).min(a.saturating_add(platz.min(65535))) {
                            s.cid_breiten.insert(c, breite);
                        }
                        i += 3;
                    }
                    _ => break,
                }
            }
        }
        // Kodierung einfacher Schriften
        match o.get("Encoding").map(|v| pdf.aufloesen(v)) {
            Some(Obj::Name(n)) => s.kodierung = kodierung_basis(&n),
            Some(e @ Obj::Dict(_)) => {
                if let Some(b) = e.get("BaseEncoding").and_then(Obj::name) {
                    s.kodierung = kodierung_basis(b);
                }
                let mut code = 0u32;
                for v in pdf.feld_von(e.get("Differences")) {
                    match v {
                        Obj::Zahl(z) => code = z as u32,
                        Obj::Name(n) => {
                            if let Some(c) = glyphname(&n).or_else(|| schrift::name_zeichen(&n))
                                && (code as usize) < 256
                            {
                                s.kodierung[code as usize] = c;
                            }
                            if (code as usize) < 256 {
                                s.namen[code as usize] = Some(n.clone());
                            }
                            code += 1;
                        }
                        _ => {}
                    }
                }
            }
            _ => {
                if !zwei_byte {
                    s.kodierung = kodierung_basis(b"WinAnsiEncoding");
                }
            }
        }
        if let Some(tu) = o.get("ToUnicode").map(|v| pdf.aufloesen(v))
            && let Ok(d) = pdf.strom_daten(&tu)
        {
            s.unicode = cmap_lesen(&d);
        }
        s.programm_laden(pdf, &o);
        s
    }

    /// Y4: eingebettete Schrift aus dem FontDescriptor (bei Type0 aus der
    /// Nachfahrin)
    fn programm_laden(&mut self, pdf: &Pdf, o: &Obj) {
        let quelle = if self.zwei_byte {
            let Some(nach) = pdf.feld_von(o.get("DescendantFonts")).first().map(|v| pdf.aufloesen(v)) else { return };
            self.identitaet = matches!(o.get("Encoding").map(|v| pdf.aufloesen(v)), Some(Obj::Name(n)) if n == b"Identity-H" || n == b"Identity-V");
            if let Some(m @ Obj::Strom(..)) = nach.get("CIDToGIDMap").map(|v| pdf.aufloesen(v))
                && let Ok(d) = pdf.strom_daten(&m)
            {
                self.cid_gid = Some(d.chunks_exact(2).map(|p| u16::from_be_bytes([p[0], p[1]])).collect());
            }
            nach
        } else {
            o.clone()
        };
        let Some(fd) = quelle.get("FontDescriptor").map(|v| pdf.aufloesen(v)) else { return };
        self.symbolisch = fd.get("Flags").and_then(|v| pdf.aufloesen(v).zahl()).is_some_and(|f| (f as u32) & 4 != 0);
        let (strom, format) = if let Some(f) = fd.get("FontFile2") {
            (f, schrift::Format::TrueType)
        } else if let Some(f) = fd.get("FontFile3") {
            (f, schrift::Format::Cff)
        } else if let Some(f) = fd.get("FontFile") {
            let f2 = pdf.aufloesen(f);
            let l = |k: &str| f2.get(k).and_then(|v| pdf.aufloesen(v).zahl()).unwrap_or(0.0).max(0.0) as usize;
            let (l1, l2) = (l("Length1"), l("Length2"));
            (f, schrift::Format::Type1(l1, l2))
        } else {
            return;
        };
        let Ok(d) = pdf.strom_daten(&pdf.aufloesen(strom)) else { return };
        self.programm = schrift::Programm::laden(format, d).map(Rc::new);
    }

    /// Y4: Glyphe eines Codes im eingebetteten Programm
    fn glyphe(&self, c: u32) -> Option<u32> {
        let p = self.programm.as_ref()?;
        if self.zwei_byte {
            if !self.identitaet {
                return None;
            }
            if p.ist_cid() {
                return p.nach_cid(c);
            }
            let g = match &self.cid_gid {
                Some(m) => u32::from(*m.get(c as usize)?),
                None => c,
            };
            return (g < p.anzahl().max(1)).then_some(g);
        }
        let code = c & 0xFF;
        // 1. Name aus /Differences
        if let Some(n) = &self.namen[code as usize]
            && let Some(g) = p.nach_name(n)
        {
            return Some(g);
        }
        let zeichen = self.kodierung[code as usize];
        if p.ist_truetype() {
            // TrueType: Unicode-Tabelle (nicht symbolisch), sonst Symbol-/Mac-Tabelle
            if !self.symbolisch
                && zeichen != '\0'
                && let Some(g) = p.nach_zeichen(zeichen)
            {
                return Some(g);
            }
            return p.nach_code(code).or_else(|| (zeichen != '\0').then(|| p.nach_zeichen(zeichen)).flatten());
        }
        // CFF/Type 1: ohne eigene Kodierung bzw. symbolisch die der Schrift
        if (!self.eigene_kodierung || self.symbolisch)
            && let Some(g) = p.nach_code(code)
        {
            return Some(g);
        }
        if zeichen != '\0'
            && let Some(g) = p.nach_zeichen(zeichen)
        {
            return Some(g);
        }
        p.nach_code(code)
    }

    /// Codes eines Textes (1 oder 2 Byte).
    fn codes(&self, t: &[u8]) -> Vec<u32> {
        if self.zwei_byte {
            t.chunks(2).map(|p| u32::from(p[0]) << 8 | u32::from(*p.get(1).unwrap_or(&0))).collect()
        } else {
            t.iter().map(|&b| u32::from(b)).collect()
        }
    }

    /// Breite eines Codes in Tausendstel der Schriftgrösse.
    fn breite(&self, c: u32) -> f64 {
        if self.zwei_byte {
            return *self.cid_breiten.get(&c).unwrap_or(&self.standard_breite);
        }
        let w = c.checked_sub(self.erste).and_then(|i| self.breiten.get(i as usize)).copied().unwrap_or(0.0);
        if w > 0.0 {
            return w;
        }
        // Die 14 Standardschriften dürfen ohne /Widths stehen (Z120)
        if self.breiten.is_empty() { self.schnitt.breite(self.kodierung[(c & 0xFF) as usize]) } else { 500.0 }
    }

    fn text(&self, c: u32) -> String {
        if let Some(u) = self.unicode.get(&c) {
            return u.clone();
        }
        if self.zwei_byte {
            return char::from_u32(c).filter(|ch| !ch.is_control()).map_or(String::new(), String::from);
        }
        let ch = self.kodierung[(c & 0xFF) as usize];
        if ch == '\0' { String::new() } else { ch.to_string() }
    }
}

/// Vorschub der Zeichen 0x20–0x7E in den Standardschriften (Tausendstel der
/// Schriftgrösse, aus den veröffentlichten Metriken).
#[rustfmt::skip]
const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];
#[rustfmt::skip]
const HELVETICA_FETT: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667,
    611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556,
    278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584,
];
#[rustfmt::skip]
const TIMES: [u16; 95] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722, 667, 667, 722, 611,
    556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667, 556, 611, 722, 722, 944, 722,
    722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500,
    278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541,
];
#[rustfmt::skip]
const TIMES_FETT: [u16; 95] = [
    250, 333, 555, 500, 500, 1000, 833, 278, 333, 333, 500, 570, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500, 930, 722, 667, 722, 722, 667,
    611, 778, 778, 389, 500, 778, 667, 944, 722, 778, 611, 778, 722, 556, 667, 722, 722, 1000, 722,
    722, 667, 333, 278, 333, 581, 500, 333, 500, 556, 444, 556, 444, 333, 500, 556, 278, 333, 556,
    278, 833, 556, 500, 556, 556, 444, 389, 333, 556, 500, 722, 500, 500, 444, 394, 220, 394, 520,
];

/// Ersatzschnitt für eine Schrift, die das PDF nur nennt (Z120).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Schnitt {
    pub fett: bool,
    /// feste Breite (Courier)
    pub fest: bool,
    /// Breiten von Times statt Helvetica
    serifen: bool,
}

impl Schnitt {
    fn nach_name(n: &[u8]) -> Schnitt {
        let n = n.to_ascii_lowercase();
        let hat = |s: &str| n.windows(s.len()).any(|w| w == s.as_bytes());
        Schnitt {
            fett: hat("bold") || hat("black") || hat("heavy"),
            fest: hat("courier") || hat("mono") || hat("consol"),
            serifen: hat("times") || hat("serif") && !hat("sans") || hat("georgia") || hat("roman"),
        }
    }
    /// Vorschub eines Zeichens, wenn das PDF keinen nennt.
    fn breite(self, c: char) -> f64 {
        if self.fest {
            return 600.0;
        }
        let t = match (self.serifen, self.fett) {
            (false, false) => &HELVETICA,
            (false, true) => &HELVETICA_FETT,
            (true, false) => &TIMES,
            (true, true) => &TIMES_FETT,
        };
        // Umlaute und Akzente sind so breit wie der Grundbuchstabe
        let c = match c {
            '\u{A0}' => ' ',
            '\u{AD}' => '-',
            'À'..='Å' => 'A',
            'Ç' => 'C',
            'È'..='Ë' => 'E',
            'Ì'..='Ï' => 'I',
            'Ñ' => 'N',
            'Ò'..='Ö' | 'Ø' => 'O',
            'Ù'..='Ü' => 'U',
            'Ý' | 'Ÿ' => 'Y',
            'à'..='å' => 'a',
            'ç' => 'c',
            'è'..='ë' => 'e',
            'ì'..='ï' => 'i',
            'ñ' => 'n',
            'ò'..='ö' | 'ø' => 'o',
            'ù'..='ü' => 'u',
            'ý' | 'ÿ' => 'y',
            'Š' => 'S',
            'š' => 's',
            'Ž' => 'Z',
            'ž' => 'z',
            '‘' | '’' | '‚' => ',',
            '“' | '”' | '„' => '`',
            '…' | '—' | '™' | '‰' | 'Æ' | 'Œ' => return 1000.0,
            '•' => return 350.0,
            '°' => return 400.0,
            c => c,
        };
        (c as usize).checked_sub(0x20).and_then(|i| t.get(i)).map_or(556.0, |&b| f64::from(b))
    }
}

/// ToUnicode-CMap: bfchar und bfrange.
fn cmap_lesen(d: &[u8]) -> BTreeMap<u32, String> {
    let mut m = BTreeMap::new();
    let mut l = Leser::neu(d, 0);
    let hex_zahl = |t: &[u8]| t.iter().fold(0u32, |a, &b| a << 8 | u32::from(b));
    let utf16 = |t: &[u8]| {
        let u: Vec<u16> = t.chunks(2).map(|p| u16::from(p[0]) << 8 | u16::from(*p.get(1).unwrap_or(&0))).collect();
        String::from_utf16_lossy(&u)
    };
    while let Some(w) = l.wort() {
        match w {
            Wort::Op(o) if o == b"beginbfchar" => loop {
                let merk = l.pos;
                match (l.objekt(), l.objekt()) {
                    (Some(Obj::Text(a)), Some(Obj::Text(b))) => {
                        // Z20: wie bei bfrange höchstens MAX_ZUORDNUNG Einträge
                        if m.len() < MAX_ZUORDNUNG {
                            m.insert(hex_zahl(&a), utf16(&b));
                        }
                    }
                    _ => {
                        l.pos = merk;
                        break;
                    }
                }
            },
            Wort::Op(o) if o == b"beginbfrange" => loop {
                let merk = l.pos;
                let (Some(Obj::Text(a)), Some(Obj::Text(b))) = (l.objekt(), l.objekt()) else {
                    l.pos = merk;
                    break;
                };
                let (a, b) = (hex_zahl(&a), hex_zahl(&b));
                match l.objekt() {
                    Some(Obj::Text(ziel)) => {
                        let mut u: Vec<u16> = ziel.chunks(2).map(|p| u16::from(p[0]) << 8 | u16::from(*p.get(1).unwrap_or(&0))).collect();
                        let platz = MAX_ZUORDNUNG.saturating_sub(m.len()) as u32;
                        for c in a..=b.min(a.saturating_add(platz.min(0xFFFF))) {
                            m.insert(c, String::from_utf16_lossy(&u));
                            if let Some(x) = u.last_mut() {
                                *x = x.wrapping_add(1);
                            }
                        }
                    }
                    Some(Obj::Feld(f)) => {
                        for (k, z) in f.iter().enumerate().take(MAX_ZUORDNUNG.saturating_sub(m.len())) {
                            if let Obj::Text(t) = z {
                                m.insert(a.saturating_add(k as u32), utf16(t));
                            }
                        }
                    }
                    _ => break,
                }
            },
            _ => {}
        }
    }
    m
}

/// Grundkodierungen (WinAnsi, MacRoman, Standard): Zeichen je Code.
fn kodierung_basis(name: &[u8]) -> [char; 256] {
    let mut k = ['\0'; 256];
    for (i, c) in k.iter_mut().enumerate().take(127).skip(32) {
        *c = i as u8 as char;
    }
    match name {
        b"WinAnsiEncoding" => {
            const W: [u16; 32] = [
                0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019, 0x201C,
                0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
            ];
            for (i, &u) in W.iter().enumerate() {
                k[128 + i] = char::from_u32(u32::from(u)).unwrap_or('\0');
            }
            for (i, c) in k.iter_mut().enumerate().skip(160) {
                *c = char::from_u32(i as u32).unwrap_or('\0');
            }
        }
        b"MacRomanEncoding" => {
            const M: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»… ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{F8FF}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";
            for (i, c) in M.chars().enumerate().take(128) {
                k[128 + i] = c;
            }
        }
        _ => {
            // Standard: Anführungszeichen wie im Adobe-Satz
            k[0x27] = '\u{2019}';
            k[0x60] = '\u{2018}';
            for (code, c) in [(0xA1, '¡'), (0xA2, '¢'), (0xA3, '£'), (0xA5, '¥'), (0xA7, '§'), (0xAA, '“'), (0xAB, '«'), (0xB1, '–'), (0xB7, '•'), (0xBA, '”'), (0xBB, '»'), (0xD0, '—'), (0xE1, 'Æ'), (0xF1, 'æ'), (0xFB, 'ß')] {
                k[code] = c;
            }
        }
    }
    k
}

/// Häufige Glyphnamen (Differences) → Zeichen; „uniXXXX“ und „gXX“-artige
/// Namen ohne Zuordnung bleiben leer.
fn glyphname(n: &[u8]) -> Option<char> {
    if n.len() == 1 && n[0].is_ascii_alphabetic() {
        return Some(n[0] as char);
    }
    if let Some(h) = n.strip_prefix(b"uni")
        && h.len() == 4
    {
        return u32::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok().and_then(char::from_u32);
    }
    const NAMEN: &[(&str, char)] = &[
        ("space", ' '), ("exclam", '!'), ("quotedbl", '"'), ("numbersign", '#'), ("dollar", '$'), ("percent", '%'), ("ampersand", '&'),
        ("quoteright", '\u{2019}'), ("quotesingle", '\''), ("parenleft", '('), ("parenright", ')'), ("asterisk", '*'), ("plus", '+'), ("comma", ','),
        ("hyphen", '-'), ("period", '.'), ("slash", '/'), ("zero", '0'), ("one", '1'), ("two", '2'), ("three", '3'), ("four", '4'), ("five", '5'),
        ("six", '6'), ("seven", '7'), ("eight", '8'), ("nine", '9'), ("colon", ':'), ("semicolon", ';'), ("less", '<'), ("equal", '='),
        ("greater", '>'), ("question", '?'), ("at", '@'), ("bracketleft", '['), ("backslash", '\\'), ("bracketright", ']'), ("underscore", '_'),
        ("quoteleft", '\u{2018}'), ("braceleft", '{'), ("bar", '|'), ("braceright", '}'), ("asciitilde", '~'), ("adieresis", 'ä'), ("odieresis", 'ö'),
        ("udieresis", 'ü'), ("Adieresis", 'Ä'), ("Odieresis", 'Ö'), ("Udieresis", 'Ü'), ("germandbls", 'ß'), ("eacute", 'é'), ("egrave", 'è'),
        ("agrave", 'à'), ("ccedilla", 'ç'), ("endash", '–'), ("emdash", '—'), ("bullet", '•'), ("quotedblleft", '“'), ("quotedblright", '”'),
        ("quotedblbase", '„'), ("ellipsis", '…'), ("fi", 'ﬁ'), ("fl", 'ﬂ'), ("Euro", '€'), ("degree", '°'), ("section", '§'), ("copyright", '©'),
        ("registered", '®'), ("trademark", '™'), ("minus", '−'), ("multiply", '×'), ("guillemotleft", '«'), ("guillemotright", '»'),
    ];
    let s = std::str::from_utf8(n).ok()?;
    NAMEN.iter().find(|(k, _)| *k == s).map(|(_, c)| *c)
}

// ------------------------------------------------------------ Zeichnen

/// Ziel einer Seite: RGBA-Bildpunkte (0xAARRGGBB wie `kolibri::dekoder`).
pub struct Leinwand {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
    /// H4: statt `px` in der Farbtiefe des Bildschirms (RGB565). In
    /// Gerätepunkten ist eine Seite bis zu viermal so gross, so bleibt es
    /// beim Doppelten.
    pub px565: Vec<u16>,
}

impl Leinwand {
    /// `a`/255 von `farbe` über den Bildpunkt `i` legen.
    #[inline]
    fn ueber(&mut self, i: usize, farbe: u32, a: u32) {
        let m = |d: u32| {
            let m = |s: u32| ((farbe >> s & 255) * a + (d >> s & 255) * (255 - a)) / 255;
            m(16) << 16 | m(8) << 8 | m(0)
        };
        if self.px565.is_empty() {
            let d = &mut self.px[i];
            *d = 0xFF00_0000 | m(*d);
        } else {
            let d = &mut self.px565[i];
            *d = kern::grafik::zu565(if a >= 255 { farbe } else { m(kern::grafik::von565(*d)) });
        }
    }

    /// Bildpunkt mit `farbe` übermalen (oberstes Byte = Deckkraft).
    #[inline]
    fn malen(&mut self, i: usize, farbe: u32) {
        match farbe >> 24 {
            0 => {}
            a => self.ueber(i, farbe, a),
        }
    }

    /// Ebenso die Bildpunkte `von..bis`.
    fn reihe(&mut self, von: usize, bis: usize, farbe: u32) {
        if farbe >> 24 < 255 {
            (von..bis).for_each(|i| self.malen(i, farbe));
        } else if self.px565.is_empty() {
            self.px[von..bis].fill(farbe);
        } else {
            self.px565[von..bis].fill(kern::grafik::zu565(farbe));
        }
    }
}

/// H4: Teil einer Seite, die am Stück nicht in den Speicher passt (Bildpunkte
/// der ganzen Seite); entsteht in RGB565.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Stueck {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// Abbildung (a b c d e f) wie in PDF: x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy, Debug)]
struct M([f64; 6]);

impl M {
    const EINS: M = M([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    fn mal(self, o: M) -> M {
        // self danach o (Zeilenvektor · self · o)
        let [a, b, c, d, e, f] = self.0;
        let [p, q, r, s, t, u] = o.0;
        M([a * p + b * r, a * q + b * s, c * p + d * r, c * q + d * s, e * p + f * r + t, e * q + f * s + u])
    }
    fn punkt(&self, x: f64, y: f64) -> (f64, f64) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }
    fn skala(&self) -> f64 {
        let [a, b, c, d, ..] = self.0;
        ((a * d - b * c).abs()).sqrt()
    }
    fn invers(&self) -> Option<M> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if det.abs() < 1e-12 {
            return None;
        }
        Some(M([d / det, -b / det, -c / det, a / det, (c * f - d * e) / det, (b * e - a * f) / det]))
    }
}

#[derive(Clone)]
struct Zustand {
    ctm: M,
    fuellfarbe: u32,
    strichfarbe: u32,
    fuell_raum: Raum,
    strich_raum: Raum,
    strichbreite: f64,
    /// Strichmuster (Längen im Benutzerraum, an/aus im Wechsel) und Anfang
    muster: Vec<f64>,
    phase: f64,
    /// Deckkraft beim Füllen (auch Text, Bilder) und Ziehen, 0..1 (ca/CA)
    deck_fuell: f64,
    deck_strich: f64,
    // Text
    schrift: Option<usize>,
    groesse: f64,
    zeichenabstand: f64,
    wortabstand: f64,
    hskala: f64,
    zeilenabstand: f64,
    hebung: f64,
    textmodus: i32,
}

/// Gesammelter Text einer Seite (für Suche/Kopieren und Tests).
#[derive(Default, Debug)]
pub struct TextStueck {
    pub text: String,
    pub x: f64,
    pub y: f64,
    /// Ende der Grundlinie und Schriftgrösse (Bildpunkte)
    pub ende: (f64, f64),
    pub h: f64,
    /// je Zeichen von `text`: Breite bis zu seinem Ende (nur im Verhältnis)
    pub breiten: Vec<f32>,
}

/// K282: für den Vergleich: klein, ohne Leerraum (Dateien setzen Wörter oft
/// aus Stücken zusammen) und ohne weiche Trennstriche
pub fn suchtext(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace() && *c != '\u{AD}').flat_map(char::to_lowercase).collect()
}

/// Wo `gesucht` ([`suchtext`]) steht: je Fund das erste und das letzte
/// Zeichen als (Textstück, wievieltes Zeichen darin).
pub fn fundstellen(texte: &[TextStueck], gesucht: &str) -> Vec<[(u32, u32); 2]> {
    // zu jedem Byte des verglichenen Textes, woher es kommt
    let (mut ganz, mut orte) = (String::new(), Vec::new());
    for (i, t) in texte.iter().enumerate() {
        for (k, c) in t.text.chars().enumerate() {
            ganz += &suchtext(c.encode_utf8(&mut [0; 4]));
            orte.resize(ganz.len(), (i as u32, k as u32));
        }
    }
    let mut funde = Vec::new();
    let mut ab = 0;
    while !gesucht.is_empty() && let Some(i) = ganz[ab..].find(gesucht).map(|i| i + ab) {
        ab = i + gesucht.len();
        funde.push([orte[i], orte[ab - 1]]);
    }
    funde
}

/// Text der Seite `i` samt Lage in Punkten von oben links, ohne sie zu zeigen.
pub fn seitentext(pdf: &Pdf, i: usize) -> Vec<TextStueck> {
    let nichts = |_: char, _: Schnitt, _: f32| Buchstabe::Pixel([0; 16]);
    stueck_zeichnen(pdf, i, 1.0, Stueck { x: 0, y: 0, w: 1, h: 1 }, &nichts).map_or(Vec::new(), |r| r.1)
}

/// Fundstellen gelb hinterlegen.
pub fn markieren(l: &mut Leinwand, texte: &[TextStueck], gesucht: &str) {
    let funde = fundstellen(texte, gesucht);
    for (n, t, [von, bis]) in funde.iter().flat_map(|f| (f[0].0..=f[1].0).filter_map(|n| Some((n, texte.get(n as usize)?, *f)))) {
        let lage = |a: f64, b: f64, max: usize| (a.max(0.0) as usize).min(max)..(b.max(0.0).ceil() as usize).min(max);
        // Ende des Zeichens `k` (−1: Anfang) auf der Grundlinie
        let bei = |k: isize| {
            let w = |k: isize| usize::try_from(k).ok().and_then(|k| t.breiten.get(k)).map_or(0.0, |w| f64::from(*w));
            let anteil = w(k) / w(t.breiten.len() as isize - 1).max(1e-6);
            (t.x + (t.ende.0 - t.x) * anteil, t.y + (t.ende.1 - t.y) * anteil)
        };
        let a = bei(if n == von.0 { von.1 as isize - 1 } else { -1 });
        let b = bei(if n == bis.0 { bis.1 as isize } else { t.breiten.len() as isize - 1 });
        let (x, y) = ((a.0.min(b.0), a.0.max(b.0)), (a.1.min(b.1), a.1.max(b.1)));
        for zeile in lage(y.0 - t.h * 0.85, y.1 + t.h * 0.25, l.h) {
            for i in lage(x.0, x.1, l.w).map(|s| zeile * l.w + s) {
                if l.px565.is_empty() {
                    l.px[i] = l.px[i] & 0xFFFF_FF00 | (l.px[i] & 255) / 4;
                } else {
                    l.px565[i] = l.px565[i] & 0xFFE0 | (l.px565[i] & 31) / 4;
                }
            }
        }
    }
}

/// Ersatz für ein Zeichen, dessen Schrift im PDF fehlt.
pub enum Buchstabe {
    /// Pixelschrift: 8×16-Bitmap, 16 Zeilen, Bit 0 links
    Pixel([u8; 16]),
    /// Geglättete Schrift: Glyphe, Grundlinie ab Zeilenoberkante,
    /// Schriftgrösse, für die sie gerechnet ist
    Glatt(kern::glatt::Glyphe<'static>, i32, f32),
    /// Umriss im Textraum und sein Vorschub
    Umriss(schrift::Umriss, f32),
}

/// Buchstabe für Zeichen, Schnitt und Höhe in Bildpunkten – vom Aufrufer,
/// damit pdf.rs ohne die Schriften des Systems testbar bleibt.
pub type GlyphenQuelle<'a> = &'a dyn Fn(char, Schnitt, f32) -> Buchstabe;

/// Z120: Buchstabe aus den Schriften des Systems: Inter (fett, wenn der Name
/// es sagt), für Courier JetBrains Mono; im Stil „KolibriOS“ und für Zeichen,
/// die dort fehlen, die Pixelschrift.
pub fn systemschrift(c: char, s: Schnitt, hoehe: f32) -> Buchstabe {
    use kern::glatt;
    if !kern::thema::oldschool() {
        // (Kennung, Schriftgrösse), aufsteigend; zuletzt die mit Griechisch und Kyrillisch
        let satz: &[(u8, f32)] = match (s.fest, s.fett) {
            (true, _) => &[(1, 40.0 / 3.0), (2, 80.0 / 3.0)],
            (_, false) => &[(10, 13.0), (12, 15.0), (21, 18.0), (22, 24.0), (16, 34.0)],
            (_, true) => &[(11, 13.0), (13, 15.0), (14, 17.0), (15, 24.0), (23, 34.0)],
        };
        let ab = satz.iter().position(|&(_, g)| g >= hoehe * 0.95).unwrap_or(satz.len() - 1);
        let umrisse = kern::umriss::an();
        let hol = |&(k, g): &(u8, f32)| {
            if umrisse {
                return umriss_holen(k, c, hoehe);
            }
            glatt::glyphe(k, c as u32).map(|q| Buchstabe::Glatt(q, glatt::grund_von(k), g))
        };
        if let Some(b) = satz[ab..].iter().find_map(hol).or_else(|| satz[..ab].iter().rev().find_map(hol)).or_else(|| hol(&(1, 40.0 / 3.0))) {
            return b;
        }
    }
    Buchstabe::Pixel(kern::schrift::glyphe(c))
}

/// H4: Zeichen der Systemschrift `kennung` als Umriss, so fein geteilt, wie es
/// `hoehe` Bildpunkte brauchen.
fn umriss_holen(kennung: u8, c: char, hoehe: f32) -> Option<Buchstabe> {
    let hoehe = hoehe.clamp(4.0, 400.0);
    let mut u = schrift::Umriss::new();
    let mut ende = None;
    let vorschub = kern::umriss::form(kennung, c, hoehe, |a, b| {
        let t = |p: (f32, f32)| (p.0 / hoehe, -p.1 / hoehe);
        if ende != Some(a) {
            u.push(vec![t(a)]);
        }
        if let Some(zug) = u.last_mut() {
            zug.push(t(b));
        }
        ende = Some(b);
    })?;
    Some(Buchstabe::Umriss(u, vorschub / hoehe))
}

struct Zeichner<'a> {
    pdf: &'a Pdf,
    l: &'a mut Leinwand,
    schriften: Vec<(Vec<u8>, Rc<Schrift>)>,
    /// Z20: geladene Schriften nach Objektnummer (für die ganze Seite)
    schrift_lager: Vec<(u32, Rc<Schrift>)>,
    /// Schriften ab hier gehören zum laufenden Formular (gleiche Namen,
    /// andere Ressourcen); Indizes davor bleiben gültig
    schrift_basis: usize,
    glyphe: GlyphenQuelle<'a>,
    pub texte: Vec<TextStueck>,
    tiefe: u32,
    /// Operatoren der ganzen Seite (auch in Formularen)
    ops: u32,
    /// Z20: Zeitpunkt (`sys::zeit_ns`), ab dem die Seite abgebrochen wird
    frist: u64,
    /// Z20: Seite abgebrochen (Zeitgrenze oder MAX_OPS) – sie ist gekürzt
    abbruch: bool,
    /// Z20: Objektnummern der Formulare, die gerade gezeichnet werden
    formen: Vec<u32>,
}

/// Höchstens so viele Operatoren je Seite, so tiefer q-Stapel.
const MAX_OPS: u32 = 2_000_000;
const MAX_STAPEL: usize = 64;
/// Z20: Höchstens so viele Punkte je Pfad und Textstücke je Seite.
const MAX_PFAD_PUNKTE: usize = 60_000;
const MAX_TEXTE: usize = 20_000;
/// Z20: so viele Schriften bleiben für die Seite geladen.
const MAX_SCHRIFT_LAGER: usize = 16;
/// Z20: Zeitgrenze je Seite in Millisekunden. Eine präparierte Seite (lauter
/// ganzseitige Füllungen, Formulare, die sich vervielfachen) liess den
/// Betrachter sonst ohne Ende rechnen; danach wird gezeigt, was fertig ist.
pub const ZEIT_GRENZE_MS: u32 = 30_000;

/// Seite `i` mit `skala` Bildpunkten je Punkt zeichnen; liefert den Text
/// und ob die Seite gekürzt ist (Zeitgrenze, zu viele Operatoren, Inhalt
/// zu gross).
pub fn seite_zeichnen_voll(pdf: &Pdf, i: usize, skala: f64, glyphe: GlyphenQuelle<'_>) -> Ergebnis<(Leinwand, Vec<TextStueck>, bool)> {
    seite_zeichnen_frist(pdf, i, skala, glyphe, ZEIT_GRENZE_MS)
}

/// Wie [`seite_zeichnen_voll`], mit der Zeitgrenze als Wert (für Tests).
fn seite_zeichnen_frist(pdf: &Pdf, i: usize, skala: f64, glyphe: GlyphenQuelle<'_>, grenze_ms: u32) -> Ergebnis<(Leinwand, Vec<TextStueck>, bool)> {
    seite_rastern(pdf, i, skala, None, glyphe, grenze_ms)
}

/// H4: nur den Teil `stueck` der Seite.
pub fn stueck_zeichnen(pdf: &Pdf, i: usize, skala: f64, stueck: Stueck, glyphe: GlyphenQuelle<'_>) -> Ergebnis<(Leinwand, Vec<TextStueck>, bool)> {
    seite_rastern(pdf, i, skala, Some(stueck), glyphe, ZEIT_GRENZE_MS)
}

/// Grösse der Seite `i` in Bildpunkten, ungerundet.
pub fn seite_masse(pdf: &Pdf, i: usize, skala: f64) -> Option<(f64, f64)> {
    let s = pdf.seiten.get(i)?;
    let (bw, bh) = ((s.kasten[2] - s.kasten[0]) * skala, (s.kasten[3] - s.kasten[1]) * skala);
    Some(if s.drehung == 90 || s.drehung == 270 { (bh, bw) } else { (bw, bh) })
}

fn seite_rastern(pdf: &Pdf, i: usize, skala: f64, stueck: Option<Stueck>, glyphe: GlyphenQuelle<'_>, grenze_ms: u32) -> Ergebnis<(Leinwand, Vec<TextStueck>, bool)> {
    let s = pdf.seiten.get(i).ok_or("keine solche Seite")?;
    let [x0, _, _, y1] = s.kasten;
    let (w, h) = seite_masse(pdf, i, skala).ok_or("keine solche Seite")?;
    let max = if stueck.is_some() { 32_000.0 } else { 4000.0 };
    let (w, h) = (w.round().clamp(1.0, max) as usize, h.round().clamp(1.0, max) as usize);
    let teil = stueck.unwrap_or(Stueck { x: 0, y: 0, w, h });
    let (lw, lh) = (teil.w.max(1), teil.h.max(1));
    if !speicher_reicht((lw * lh * if stueck.is_some() { 2 } else { 4 }) as u64) {
        return Err(format!("{} ({lw}×{lh})", t("not enough memory for the page", "zu wenig Speicher für die Seite")));
    }
    let mut l = Leinwand { w: lw, h: lh, px: Vec::new(), px565: Vec::new() };
    if stueck.is_some() {
        l.px565 = vec![0xFFFF; lw * lh];
    } else {
        l.px = vec![0xFFFF_FFFF; lw * lh];
    }
    // Seite → Bildpunkte: verschieben, skalieren, y umdrehen, drehen.
    // /Rotate dreht im Uhrzeigersinn: bei 90 wird die linke Kante oben,
    // (u, v) → (w − v, u); bei 270 (u, v) → (v, h − u).
    let basis = M([skala, 0.0, 0.0, -skala, -x0 * skala, y1 * skala]);
    let dreh = match s.drehung {
        90 => M([0.0, 1.0, -1.0, 0.0, w as f64, 0.0]),
        180 => M([-1.0, 0.0, 0.0, -1.0, w as f64, h as f64]),
        270 => M([0.0, -1.0, 1.0, 0.0, 0.0, h as f64]),
        _ => M::EINS,
    };
    let start = Zustand {
        ctm: basis.mal(dreh).mal(M([1.0, 0.0, 0.0, 1.0, -(teil.x as f64), -(teil.y as f64)])),
        fuellfarbe: 0xFF00_0000,
        strichfarbe: 0xFF00_0000,
        fuell_raum: Raum::Grau,
        strich_raum: Raum::Grau,
        strichbreite: 1.0,
        muster: Vec::new(),
        phase: 0.0,
        deck_fuell: 1.0,
        deck_strich: 1.0,
        schrift: None,
        groesse: 12.0,
        zeichenabstand: 0.0,
        wortabstand: 0.0,
        hskala: 1.0,
        zeilenabstand: 0.0,
        hebung: 0.0,
        textmodus: 0,
    };
    let frist = kern::sys::zeit_ns().saturating_add(u64::from(grenze_ms) * 1_000_000);
    let mut z = Zeichner { pdf, l: &mut l, schriften: Vec::new(), schrift_lager: Vec::new(), schrift_basis: 0, glyphe, texte: Vec::new(), tiefe: 0, ops: 0, frist, abbruch: false, formen: Vec::new() };
    let mut inhalt = Vec::new();
    // Z20: alle Inhaltsströme zusammen höchstens so viel wie ein entpackter
    // Strom (100 Verweise auf denselben grossen Strom füllten den Speicher)
    let grenze = entpack_grenze();
    let mut inhalt_gekuerzt = false;
    for c in &s.inhalt {
        if inhalt.len() >= grenze {
            inhalt_gekuerzt = true;
            break;
        }
        let Ok(d) = pdf.strom_daten(&pdf.aufloesen(c)) else {
            // ein Inhaltsstrom lässt sich nicht lesen: die Seite ist unvollständig
            inhalt_gekuerzt = true;
            continue;
        };
        {
            // ein einzelner Strom über der Grenze wird gekürzt – das meldet
            // die Seite ebenfalls als gekürzt
            if d.len() > grenze - inhalt.len() {
                inhalt_gekuerzt = true;
            }
            inhalt.extend_from_slice(&d[..d.len().min(grenze - inhalt.len())]);
            inhalt.push(b'\n');
        }
    }
    let res = pdf.aufloesen(&s.ressourcen);
    z.inhalt(&inhalt, &res, start);
    let gekuerzt = z.abbruch || inhalt_gekuerzt;
    let texte = std::mem::take(&mut z.texte);
    Ok((l, texte, gekuerzt))
}

/// Wie [`seite_zeichnen_voll`], ohne die Meldung „gekürzt“.
pub fn seite_zeichnen(pdf: &Pdf, i: usize, skala: f64, glyphe: GlyphenQuelle<'_>) -> Ergebnis<(Leinwand, Vec<TextStueck>)> {
    seite_zeichnen_voll(pdf, i, skala, glyphe).map(|(l, t, _)| (l, t))
}

impl Zeichner<'_> {
    fn inhalt(&mut self, d: &[u8], res: &Obj, start: Zustand) {
        if self.tiefe > 6 {
            return;
        }
        self.tiefe += 1;
        let mut gs = start;
        let mut stapel: Vec<Zustand> = Vec::new();
        let mut args: Vec<Obj> = Vec::new();
        let mut pfad: Vec<Vec<(f64, f64)>> = Vec::new();
        let mut cur = (0.0, 0.0);
        let (mut tm, mut tlm) = (M::EINS, M::EINS);
        let mut l = Leser::neu(d, 0);
        let mut zu_tief = 0u32;
        // Z20: Punkte des laufenden Pfads (Obergrenze MAX_PFAD_PUNKTE)
        let mut pfad_punkte = 0usize;
        let mut xobjekte: Option<Obj> = None;
        while let Some(w) = l.wort() {
            let op = match w {
                Wort::Op(o) => o,
                w => {
                    if let Some(o) = l.aus_wort_pub(w) {
                        // Z20: Operanden ohne Operator (Strom aus lauter
                        // Zahlen) nicht endlos sammeln
                        if args.len() >= 256 {
                            args.drain(..128);
                        }
                        args.push(o);
                    }
                    continue;
                }
            };
            self.ops += 1;
            // Z20: Zeitgrenze je Seite – die halbfertige Seite wird gezeigt
            if self.ops > MAX_OPS || self.abbruch || (self.ops % 64 == 0 && self.zeit_um()) {
                self.abbruch = true;
                break;
            }
            let n = |i: usize| args.get(i).and_then(Obj::zahl).unwrap_or(0.0);
            let punkt = |x: f64, y: f64, g: &Zustand| g.ctm.punkt(x, y);
            match op.as_slice() {
                // zu tiefes q: nur zählen (das passende Q stellt nichts her)
                b"q" if stapel.len() >= MAX_STAPEL => zu_tief += 1,
                b"q" => stapel.push(gs.clone()),
                b"Q" if zu_tief > 0 => zu_tief -= 1,
                b"Q" => {
                    if let Some(z) = stapel.pop() {
                        gs = z;
                    }
                }
                b"cm" => gs.ctm = M([n(0), n(1), n(2), n(3), n(4), n(5)]).mal(gs.ctm),
                b"w" => gs.strichbreite = n(0),
                b"d" => {
                    gs.muster = args.first().and_then(Obj::feld).map(|f| f.iter().filter_map(Obj::zahl).collect()).unwrap_or_default();
                    gs.phase = n(1);
                }
                b"gs" => {
                    let e = args.first().and_then(Obj::name).and_then(|name| {
                        res.get("ExtGState").map(|v| self.pdf.aufloesen(v)).and_then(|v| v.dict().and_then(|d| d.get(name).cloned()))
                    });
                    if let Some(e) = e {
                        let e = self.pdf.aufloesen(&e);
                        self.grafikzustand(&e, &mut gs);
                    }
                }
                b"g" => (gs.fuell_raum, gs.fuellfarbe) = (Raum::Grau, grau(n(0))),
                b"G" => (gs.strich_raum, gs.strichfarbe) = (Raum::Grau, grau(n(0))),
                b"rg" => (gs.fuell_raum, gs.fuellfarbe) = (Raum::Rgb, rgb(n(0), n(1), n(2))),
                b"RG" => (gs.strich_raum, gs.strichfarbe) = (Raum::Rgb, rgb(n(0), n(1), n(2))),
                b"k" => (gs.fuell_raum, gs.fuellfarbe) = (Raum::Cmyk, cmyk(n(0), n(1), n(2), n(3))),
                b"K" => (gs.strich_raum, gs.strichfarbe) = (Raum::Cmyk, cmyk(n(0), n(1), n(2), n(3))),
                b"sc" | b"scn" | b"SC" | b"SCN" => {
                    let z: Vec<f64> = args.iter().filter_map(Obj::zahl).collect();
                    let raum = if op[0] == b's' { &gs.fuell_raum } else { &gs.strich_raum };
                    // Muster (/P1 scn) werden nicht gezeichnet: Grau
                    let f = if z.is_empty() { Raum::Muster.farbe(&z) } else { raum.farbe(&z) };
                    if op[0] == b's' {
                        gs.fuellfarbe = f;
                    } else {
                        gs.strichfarbe = f;
                    }
                }
                b"cs" | b"CS" => {
                    let raum = args.first().map_or(Raum::Grau, |name| self.raum_name(res, name));
                    if op == b"cs" {
                        gs.fuellfarbe = raum.anfang();
                        gs.fuell_raum = raum;
                    } else {
                        gs.strichfarbe = raum.anfang();
                        gs.strich_raum = raum;
                    }
                }
                // Z20: höchstens MAX_PFAD_PUNKTE Punkte je Pfad (Speicher und
                // Rechenzeit beim Füllen wachsen mit jedem Punkt)
                b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"re" if pfad_punkte >= MAX_PFAD_PUNKTE => {}
                b"m" => {
                    cur = punkt(n(0), n(1), &gs);
                    pfad.push(vec![cur]);
                    pfad_punkte += 1;
                }
                b"l" => {
                    cur = punkt(n(0), n(1), &gs);
                    pfad_punkte += 1;
                    if let Some(t) = pfad.last_mut() {
                        t.push(cur);
                    } else {
                        pfad.push(vec![cur]);
                    }
                }
                b"c" | b"v" | b"y" => {
                    let (p1, p2, p3) = match op.as_slice() {
                        b"c" => (punkt(n(0), n(1), &gs), punkt(n(2), n(3), &gs), punkt(n(4), n(5), &gs)),
                        b"v" => (cur, punkt(n(0), n(1), &gs), punkt(n(2), n(3), &gs)),
                        _ => (punkt(n(0), n(1), &gs), punkt(n(2), n(3), &gs), punkt(n(2), n(3), &gs)),
                    };
                    let p0 = cur;
                    pfad_punkte += 12;
                    let t = pfad.last_mut();
                    if let Some(t) = t {
                        for k in 1..=12 {
                            let s = k as f64 / 12.0;
                            let u = 1.0 - s;
                            t.push((
                                u * u * u * p0.0 + 3.0 * u * u * s * p1.0 + 3.0 * u * s * s * p2.0 + s * s * s * p3.0,
                                u * u * u * p0.1 + 3.0 * u * u * s * p1.1 + 3.0 * u * s * s * p2.1 + s * s * s * p3.1,
                            ));
                        }
                    }
                    cur = p3;
                }
                b"h" => {
                    if let Some(t) = pfad.last_mut()
                        && let Some(&a) = t.first()
                    {
                        t.push(a);
                        pfad_punkte += 1;
                    }
                }
                b"re" => {
                    let (x, y, w, h) = (n(0), n(1), n(2), n(3));
                    pfad.push(vec![punkt(x, y, &gs), punkt(x + w, y, &gs), punkt(x + w, y + h, &gs), punkt(x, y + h, &gs), punkt(x, y, &gs)]);
                    cur = punkt(x, y, &gs);
                    pfad_punkte += 5;
                }
                b"f" | b"F" | b"f*" => {
                    fuellen(self.l, &pfad, mit_deckkraft(gs.fuellfarbe, gs.deck_fuell), op == b"f*");
                    pfad.clear();
                }
                b"B" | b"B*" | b"b" | b"b*" => {
                    // Z20: b/b* schliessen den Teilpfad vor dem Strich (die
                    // letzte Kante fehlte; das Füllen schliesst von selbst)
                    if op[0] == b'b' {
                        schliessen(&mut pfad);
                    }
                    fuellen(self.l, &pfad, mit_deckkraft(gs.fuellfarbe, gs.deck_fuell), op.ends_with(b"*"));
                    self.strich(&pfad, &gs);
                    pfad.clear();
                }
                b"S" | b"s" => {
                    if op == b"s" {
                        schliessen(&mut pfad);
                    }
                    self.strich(&pfad, &gs);
                    pfad.clear();
                }
                b"n" => pfad.clear(),
                // Text
                b"BT" => {
                    tm = M::EINS;
                    tlm = M::EINS;
                }
                b"Tf" => {
                    let name = args.first().and_then(Obj::name).unwrap_or(b"").to_vec();
                    gs.schrift = Some(self.schrift_holen(res, &name));
                    gs.groesse = n(1);
                }
                b"Tc" => gs.zeichenabstand = n(0),
                b"Tw" => gs.wortabstand = n(0),
                b"Tz" => gs.hskala = n(0) / 100.0,
                b"TL" => gs.zeilenabstand = n(0),
                b"Ts" => gs.hebung = n(0),
                b"Tr" => gs.textmodus = n(0) as i32,
                b"Td" => {
                    tlm = M([1.0, 0.0, 0.0, 1.0, n(0), n(1)]).mal(tlm);
                    tm = tlm;
                }
                b"TD" => {
                    gs.zeilenabstand = -n(1);
                    tlm = M([1.0, 0.0, 0.0, 1.0, n(0), n(1)]).mal(tlm);
                    tm = tlm;
                }
                b"Tm" => {
                    tlm = M([n(0), n(1), n(2), n(3), n(4), n(5)]);
                    tm = tlm;
                }
                b"T*" => {
                    tlm = M([1.0, 0.0, 0.0, 1.0, 0.0, -gs.zeilenabstand]).mal(tlm);
                    tm = tlm;
                }
                b"Tj" | b"'" | b"\"" => {
                    if op == b"'" || op == b"\"" {
                        if op == b"\"" {
                            gs.wortabstand = n(0);
                            gs.zeichenabstand = n(1);
                        }
                        tlm = M([1.0, 0.0, 0.0, 1.0, 0.0, -gs.zeilenabstand]).mal(tlm);
                        tm = tlm;
                    }
                    if let Some(Obj::Text(t)) = args.pop() {
                        self.text(&t, &gs, &mut tm);
                    }
                }
                b"TJ" => {
                    if !args.is_empty()
                        && let Obj::Feld(f) = args.swap_remove(0)
                    {
                        for e in f {
                            match e {
                                Obj::Text(t) => self.text(&t, &gs, &mut tm),
                                Obj::Zahl(z) => {
                                    let dx = -z / 1000.0 * gs.groesse * gs.hskala;
                                    tm = M([1.0, 0.0, 0.0, 1.0, dx, 0.0]).mal(tm);
                                }
                                _ => {}
                            }
                        }
                    }
                }
                b"Do" => {
                    if let Some(name) = args.first().and_then(Obj::name) {
                        // Z20: das Wörterbuch je Inhalt nur einmal auflösen
                        // (vorher je `Do` eine tiefe Kopie)
                        let xd = xobjekte.get_or_insert_with(|| res.get("XObject").map(|v| self.pdf.aufloesen(v)).unwrap_or(Obj::Null));
                        let x = xd.dict().and_then(|d| d.get(name).cloned());
                        if let Some(x) = x {
                            // Z20: ein Formular, das sich selbst aufruft (auch
                            // über Umwege), nur einmal je Kette
                            let nr = if let Obj::Ref(nr, _) = &x { Some(*nr) } else { None };
                            if !nr.is_some_and(|n| self.formen.contains(&n)) {
                                self.formen.extend(nr);
                                self.xobjekt(&self.pdf.aufloesen(&x), res, &gs);
                                if nr.is_some() {
                                    self.formen.pop();
                                }
                            }
                        }
                    }
                }
                b"BI" => self.inline_bild(d, &mut l, res, &gs),
                _ => {}
            }
            args.clear();
            if pfad.is_empty() {
                pfad_punkte = 0;
            }
        }
        self.tiefe -= 1;
    }

    /// Z20: Zeitgrenze der Seite erreicht? (bleibt danach gesetzt)
    fn zeit_um(&mut self) -> bool {
        if !self.abbruch && kern::sys::zeit_ns() >= self.frist {
            self.abbruch = true;
        }
        self.abbruch
    }

    fn schrift_holen(&mut self, res: &Obj, name: &[u8]) -> usize {
        if let Some(i) = self.schriften[self.schrift_basis..].iter().position(|(n, _)| n == name) {
            return self.schrift_basis + i;
        }
        let o = res.get("Font").map(|v| self.pdf.aufloesen(v)).and_then(|v| v.dict().and_then(|d| d.get(name).cloned())).unwrap_or(Obj::Null);
        let s = self.schrift_laden(&o);
        self.schriften.push((name.to_vec(), s));
        self.schriften.len() - 1
    }

    /// Z20: Schrift laden – über einen Verweis nur einmal je Seite. Ein
    /// Formular, das hundertmal gezeichnet wird, lud seine Schriften sonst
    /// hundertmal (jedes Mal Schriftdatei entpacken und lesen).
    fn schrift_laden(&mut self, o: &Obj) -> Rc<Schrift> {
        let Obj::Ref(nr, _) = o else {
            return Rc::new(Schrift::laden(self.pdf, o));
        };
        if let Some((_, s)) = self.schrift_lager.iter().find(|(n, _)| n == nr) {
            return s.clone();
        }
        let s = Rc::new(Schrift::laden(self.pdf, &self.pdf.aufloesen(o)));
        if self.schrift_lager.len() < MAX_SCHRIFT_LAGER {
            self.schrift_lager.push((*nr, s.clone()));
        }
        s
    }

    fn text(&mut self, t: &[u8], gs: &Zustand, tm: &mut M) {
        let Some(si) = gs.schrift else { return };
        // Z20: höchstens 64 KB je Text (ein Tj mit Megabytes vervielfachte
        // sich sonst im Speicher), dazu die Zeitgrenze der Seite
        let codes = self.schriften[si].1.codes(&t[..t.len().min(65_536)]);
        let mut stueck = TextStueck::default();
        let mut weit = 0.0;
        for (nr, c) in codes.into_iter().enumerate() {
            if nr % 64 == 63 && self.zeit_um() {
                break;
            }
            let (zeichen, breite) = {
                let s = &self.schriften[si].1;
                (s.text(c), s.breite(c))
            };
            // Textraum → Seite: Tm · CTM, Grösse und Hebung
            let trm = M([gs.groesse * gs.hskala, 0.0, 0.0, gs.groesse, 0.0, gs.hebung]).mal(*tm).mal(gs.ctm);
            let (gx, gy) = trm.punkt(0.0, 0.0);
            if stueck.text.is_empty() {
                stueck.x = gx;
                stueck.y = gy;
                stueck.h = trm.0[2].hypot(trm.0[3]);
            }
            stueck.text.push_str(&zeichen);
            // Tr 3/7 unsichtbar (z. B. OCR-Ebene), 1/5 nur gezogen (Strichfarbe),
            // sonst gefüllt
            let farbe = match gs.textmodus {
                3 | 7 => None,
                1 | 5 => Some(mit_deckkraft(gs.strichfarbe, gs.deck_strich)),
                _ => Some(mit_deckkraft(gs.fuellfarbe, gs.deck_fuell)),
            };
            if let Some(farbe) = farbe {
                // Y4: eingebettete Schrift als Umriss, sonst Systemschrift
                let s = &self.schriften[si].1;
                match s.glyphe(c).and_then(|g| s.programm.as_ref()?.umriss(g)) {
                    Some(u) => umriss_zeichnen(self.l, &u, &trm, farbe),
                    None => {
                        let hoehe = trm.0[2].hypot(trm.0[3]) as f32;
                        for ch in zeichen.chars() {
                            match (self.glyphe)(ch, s.schnitt, hoehe) {
                                Buchstabe::Pixel(g) => glyphe_zeichnen(self.l, g, &trm, breite / 1000.0, farbe),
                                Buchstabe::Glatt(g, grund, em) => glatt_zeichnen(self.l, &g, grund, em, &trm, breite / 1000.0, farbe),
                                Buchstabe::Umriss(mut u, natur) => {
                                    umriss_einpassen(&mut u, natur, (breite / 1000.0) as f32);
                                    umriss_zeichnen(self.l, &u, &trm, farbe);
                                }
                            }
                        }
                    }
                }
            }
            let wort = if !self.schriften[si].1.zwei_byte && c == 32 { gs.wortabstand } else { 0.0 };
            let dx = (breite / 1000.0 * gs.groesse + gs.zeichenabstand + wort) * gs.hskala;
            *tm = M([1.0, 0.0, 0.0, 1.0, dx, 0.0]).mal(*tm);
            weit += dx;
            stueck.breiten.extend(zeichen.chars().map(|_| weit as f32));
        }
        if !stueck.text.is_empty() && self.texte.len() < MAX_TEXTE {
            stueck.ende = tm.mal(gs.ctm).punkt(0.0, gs.hebung);
            self.texte.push(stueck);
        }
    }

    fn xobjekt(&mut self, x: &Obj, res: &Obj, gs: &Zustand) {
        // Z20: jedes Formular entpackt seinen Strom neu, jedes Bild wird neu
        // dekodiert – nicht ohne die Zeitgrenze der Seite
        if self.zeit_um() {
            return;
        }
        let art = x.get("Subtype").and_then(Obj::name).unwrap_or(b"");
        if art == b"Form" {
            let Ok(d) = self.pdf.strom_daten(x) else { return };
            let mut g = gs.clone();
            if let Some(m) = x.get("Matrix").and_then(Obj::feld)
                && m.len() == 6
            {
                let z: Vec<f64> = m.iter().map(|v| v.zahl().unwrap_or(0.0)).collect();
                g.ctm = M([z[0], z[1], z[2], z[3], z[4], z[5]]).mal(g.ctm);
            }
            let eigene = x.get("Resources").map(|v| self.pdf.aufloesen(v));
            let r = eigene.unwrap_or_else(|| res.clone());
            // Schriften des Formulars eigens (gleiche Namen, andere Schrift);
            // die geerbte Schrift (gs.schrift) zeigt weiter auf ihren Eintrag
            let basis = std::mem::replace(&mut self.schrift_basis, self.schriften.len());
            self.inhalt(&d, &r, g);
            self.schriften.truncate(self.schrift_basis);
            self.schrift_basis = basis;
            return;
        }
        if art != b"Image" {
            return;
        }
        match bild_dekodieren(self.pdf, x, gs.fuellfarbe) {
            Some(b) => bild_zeichnen(self.l, &b, &gs.ctm, gs.deck_fuell),
            None => bild_ersatz(self.l, &gs.ctm),
        }
    }

    /// Pfad ziehen mit Breite, Strichmuster und Deckkraft aus `gs`.
    fn strich(&mut self, pfad: &[Vec<(f64, f64)>], gs: &Zustand) {
        let k = gs.ctm.skala();
        let breite = (gs.strichbreite * k).max(1.0);
        let farbe = mit_deckkraft(gs.strichfarbe, gs.deck_strich);
        if gs.muster.is_empty() {
            ziehen(self.l, pfad, farbe, breite);
        } else {
            let muster: Vec<f64> = gs.muster.iter().map(|m| m * k).collect();
            ziehen(self.l, &stricheln(pfad, &muster, gs.phase * k), farbe, breite);
        }
    }

    /// Farbraum für `cs`/`CS`: Gerätename oder Name in /ColorSpace der
    /// Ressourcen.
    fn raum_name(&self, res: &Obj, name: &Obj) -> Raum {
        match name.name() {
            Some(b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" | b"Pattern" | b"CalRGB" | b"CalGray") => self.pdf.raum(name, 0),
            Some(n) => res
                .get("ColorSpace")
                .map(|v| self.pdf.aufloesen(v))
                .and_then(|v| v.dict().and_then(|d| d.get(n).cloned()))
                .map_or(Raum::Grau, |cs| self.pdf.raum(&cs, 0)),
            None => self.pdf.raum(name, 0),
        }
    }

    /// Grafikzustand aus /ExtGState: Linienbreite, Strichmuster, Schrift,
    /// Deckkraft.
    fn grafikzustand(&mut self, e: &Obj, gs: &mut Zustand) {
        let pdf = self.pdf;
        let wert = |k: &str| e.get(k).map(|v| pdf.aufloesen(v));
        if let Some(w) = wert("LW").and_then(|v| v.zahl()) {
            gs.strichbreite = w;
        }
        if let Some(a) = wert("ca").and_then(|v| v.zahl()) {
            gs.deck_fuell = a.clamp(0.0, 1.0);
        }
        if let Some(a) = wert("CA").and_then(|v| v.zahl()) {
            gs.deck_strich = a.clamp(0.0, 1.0);
        }
        if let Some(Obj::Feld(d)) = wert("D") {
            gs.muster = d.first().map(|v| pdf.aufloesen(v)).and_then(|v| v.feld().map(|m| m.iter().filter_map(Obj::zahl).collect())).unwrap_or_default();
            gs.phase = d.get(1).and_then(Obj::zahl).unwrap_or(0.0);
        }
        if let Some(Obj::Feld(f)) = wert("Font")
            && let (Some(Obj::Ref(nr, generation)), Some(groesse)) = (f.first(), f.get(1).and_then(Obj::zahl))
        {
            let schluessel = format!("\0gs {nr} {generation}").into_bytes();
            let i = match self.schriften[self.schrift_basis..].iter().position(|(n, _)| *n == schluessel) {
                Some(i) => self.schrift_basis + i,
                None => {
                    let s = self.schrift_laden(&Obj::Ref(*nr, *generation));
                    self.schriften.push((schluessel, s));
                    self.schriften.len() - 1
                }
            };
            gs.schrift = Some(i);
            gs.groesse = groesse;
        }
    }

    /// Eingebettetes Bild `BI <Paare> ID <Daten> EI` (PDF 8.9.7, mit den
    /// Abkürzungen der Schlüssel und Namen).
    fn inline_bild(&mut self, d: &[u8], l: &mut Leser, res: &Obj, gs: &Zustand) {
        let mut dict = BTreeMap::new();
        loop {
            match l.wort() {
                Some(Wort::Op(o)) if o == b"ID" => break,
                Some(w) => {
                    let Some(Obj::Name(k)) = l.aus_wort_pub(w) else { return };
                    let Some(v) = l.objekt() else { return };
                    dict.insert(abk_schluessel(&k).to_vec(), abk_wert(&v));
                }
                None => return,
            }
        }
        // Farbraum als Name aus den Ressourcen
        if let Some(Obj::Name(n)) = dict.get(b"ColorSpace".as_slice())
            && !matches!(n.as_slice(), b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" | b"Indexed")
            && let Some(cs) = res.get("ColorSpace").map(|v| self.pdf.aufloesen(v)).and_then(|v| v.dict().and_then(|c| c.get(n.as_slice()).cloned()))
        {
            dict.insert(b"ColorSpace".to_vec(), cs);
        }
        // Daten ab dem einen Leerzeichen nach „ID“; ohne Filter feste Länge,
        // sonst bis „EI“ zwischen Leerraum
        let start = (l.pos + 1).min(d.len());
        let o = Obj::Dict(dict);
        let zahl = |k: &str| o.get(k).and_then(Obj::zahl).unwrap_or(0.0).max(0.0);
        let ende = if o.get("Filter").is_none() {
            let maske = o.get("ImageMask") == Some(&Obj::Bool(true));
            let bpc = if maske { 1.0 } else { zahl("BitsPerComponent").max(1.0) };
            let n = if maske { 1 } else { self.pdf.raum(o.get("ColorSpace").unwrap_or(&Obj::Name(b"DeviceGray".to_vec())), 0).komponenten() };
            let zeile = (zahl("Width") * n as f64 * bpc / 8.0).ceil() as usize;
            zeile.checked_mul(zahl("Height") as usize).and_then(|n| start.checked_add(n)).map_or(d.len(), |e| e.min(d.len()))
        } else {
            (start..d.len().saturating_sub(1))
                .find(|&i| ist_leer(d[i]) && d[i + 1..].starts_with(b"EI") && d.get(i + 3).is_none_or(|&c| ist_leer(c)))
                .unwrap_or(d.len())
        };
        // hinter „EI“ weiterlesen
        l.pos = d[ende..].windows(2).position(|w| w == b"EI").map_or(d.len(), |p| ende + p + 2);
        let Obj::Dict(dict) = o else { return };
        let x = Obj::Strom(dict, d[start..ende].to_vec());
        match bild_dekodieren(self.pdf, &x, gs.fuellfarbe) {
            Some(b) => bild_zeichnen(self.l, &b, &gs.ctm, gs.deck_fuell),
            None => bild_ersatz(self.l, &gs.ctm),
        }
    }
}

/// Abgekürzte Schlüssel eingebetteter Bilder (PDF Tabelle 91).
fn abk_schluessel(k: &[u8]) -> &[u8] {
    match k {
        b"BPC" => b"BitsPerComponent",
        b"CS" => b"ColorSpace",
        b"D" => b"Decode",
        b"DP" => b"DecodeParms",
        b"F" => b"Filter",
        b"H" => b"Height",
        b"IM" => b"ImageMask",
        b"I" => b"Interpolate",
        b"W" => b"Width",
        b"L" => b"Length",
        _ => k,
    }
}

/// Abgekürzte Namen eingebetteter Bilder (Farbräume, Filter; Tabelle 92).
fn abk_wert(v: &Obj) -> Obj {
    match v {
        Obj::Name(n) => Obj::Name(
            match n.as_slice() {
                b"G" => b"DeviceGray".as_slice(),
                b"RGB" => b"DeviceRGB",
                b"CMYK" => b"DeviceCMYK",
                b"I" => b"Indexed",
                b"AHx" => b"ASCIIHexDecode",
                b"A85" => b"ASCII85Decode",
                b"LZW" => b"LZWDecode",
                b"Fl" => b"FlateDecode",
                b"RL" => b"RunLengthDecode",
                b"CCF" => b"CCITTFaxDecode",
                b"DCT" => b"DCTDecode",
                n => n,
            }
            .to_vec(),
        ),
        Obj::Feld(f) => Obj::Feld(f.iter().map(abk_wert).collect()),
        o => o.clone(),
    }
}

/// Farbe mit Deckkraft `a` (0..1) im obersten Byte.
fn mit_deckkraft(farbe: u32, a: f64) -> u32 {
    (farbe & 0xFF_FFFF) | ((a.clamp(0.0, 1.0) * 255.0).round() as u32) << 24
}

/// Pfad nach Strichmuster (Längen in Bildpunkten, an/aus im Wechsel) in
/// sichtbare Stücke teilen; jeder Teilpfad beginnt das Muster neu bei
/// `phase` (PDF 8.4.3.6). Ungerade Länge: Muster doppelt.
/// Operator `h` (auch in `s`, `b`, `b*`): letzten Teilpfad zum Anfang schliessen.
fn schliessen(pfad: &mut [Vec<(f64, f64)>]) {
    if let Some(t) = pfad.last_mut()
        && let (Some(&a), Some(&b)) = (t.first(), t.last())
        && a != b
    {
        t.push(a);
    }
}

fn stricheln(pfad: &[Vec<(f64, f64)>], muster: &[f64], phase: f64) -> Vec<Vec<(f64, f64)>> {
    let m: Vec<f64> = if muster.len() % 2 == 1 { muster.iter().chain(muster).copied().collect() } else { muster.to_vec() };
    let summe: f64 = m.iter().sum();
    // negatives oder winziges Muster (unter einem Bildpunkt): durchgezogen
    if m.iter().any(|v| *v < 0.0) || summe < 1.0 {
        return pfad.to_vec();
    }
    let mut aus = Vec::new();
    // Z20: Grenze nach Stücken und nach Punkten (vorher 200 000 Stücke)
    let mut punkte = 0usize;
    for t in pfad {
        let mut p = phase.rem_euclid(summe);
        let mut i = 0;
        while p >= m[i] {
            p -= m[i];
            i = (i + 1) % m.len();
        }
        let mut rest = m[i] - p;
        let mut an = i % 2 == 0;
        let mut stueck: Vec<(f64, f64)> = Vec::new();
        if an && let Some(&a) = t.first() {
            stueck.push(a);
        }
        for s in t.windows(2) {
            let (a, b) = (s[0], s[1]);
            let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            let mut pos = 0.0;
            while len - pos > 1e-9 {
                let schritt = rest.min(len - pos);
                pos += schritt;
                rest -= schritt;
                let q = (a.0 + (b.0 - a.0) * pos / len, a.1 + (b.1 - a.1) * pos / len);
                if an {
                    stueck.push(q);
                    punkte += 1;
                }
                if rest <= 1e-9 {
                    i = (i + 1) % m.len();
                    rest = m[i];
                    an = !an;
                    if an {
                        stueck = vec![q];
                    } else {
                        aus.push(std::mem::take(&mut stueck));
                        if aus.len() > 20_000 || punkte > 60_000 {
                            return aus;
                        }
                    }
                }
            }
        }
        if an && stueck.len() > 1 {
            aus.push(stueck);
        }
    }
    aus
}

fn grau(g: f64) -> u32 {
    let v = (g.clamp(0.0, 1.0) * 255.0).round() as u32;
    0xFF00_0000 | v << 16 | v << 8 | v
}

fn rgb(r: f64, g: f64, b: f64) -> u32 {
    let k = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    0xFF00_0000 | k(r) << 16 | k(g) << 8 | k(b)
}

fn cmyk(c: f64, m: f64, y: f64, k: f64) -> u32 {
    rgb((1.0 - c) * (1.0 - k), (1.0 - m) * (1.0 - k), (1.0 - y) * (1.0 - k))
}

/// Pfad füllen (Mittelpunkt je Bildpunkt, Nonzero bzw. Even-Odd).
fn fuellen(l: &mut Leinwand, pfad: &[Vec<(f64, f64)>], farbe: u32, gerade_ungerade: bool) {
    // Kanten in f32 (der P4 hat nur dafür eine FPU): (unten, oben, x bei
    // unten, Steigung dx/dy, Richtung)
    let kanten: Vec<(f32, f32, f32, f32, i32)> = pfad
        .iter()
        .flat_map(|t| {
            let mut k: Vec<_> = t.windows(2).map(|p| (p[0], p[1])).collect();
            if let (Some(&a), Some(&b)) = (t.first(), t.last())
                && a != b
            {
                k.push((b, a));
            }
            k
        })
        .filter(|(a, b)| a.1 != b.1)
        .map(|(a, b)| {
            let (lo, hi, r) = if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) };
            (lo.1 as f32, hi.1 as f32, lo.0 as f32, ((hi.0 - lo.0) / (hi.1 - lo.1)) as f32, r)
        })
        .collect();
    if kanten.is_empty() {
        return;
    }
    let y0 = kanten.iter().map(|k| k.0).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
    let y1 = (kanten.iter().map(|k| k.1).fold(f32::MIN, f32::max).ceil().max(0.0) as usize).min(l.h);
    let mut schnitte: Vec<(f32, i32)> = Vec::new();
    for y in y0..y1 {
        let yc = y as f32 + 0.5;
        schnitte.clear();
        for &(lo, hi, x0, steigung, r) in &kanten {
            if yc >= lo && yc < hi {
                schnitte.push((x0 + (yc - lo) * steigung, r));
            }
        }
        schnitte.ordnen_nach(|p, q| p.0.total_cmp(&q.0));
        let mut wind = 0;
        for i in 0..schnitte.len() {
            wind = if gerade_ungerade { wind ^ 1 } else { wind + schnitte[i].1 };
            if wind != 0
                && let Some(n) = schnitte.get(i + 1)
            {
                let xa = (schnitte[i].0 + 0.5).floor().max(0.0) as usize;
                let xb = ((n.0 + 0.5).floor().max(0.0) as usize).min(l.w);
                if xa < xb {
                    l.reihe(y * l.w + xa, y * l.w + xb, farbe);
                }
            }
        }
    }
}

/// Pfad ziehen: jede Strecke als Viereck der Breite `breite`.
fn ziehen(l: &mut Leinwand, pfad: &[Vec<(f64, f64)>], farbe: u32, breite: f64) {
    let h = breite / 2.0;
    for t in pfad {
        for p in t.windows(2) {
            let (a, b) = (p[0], p[1]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = (dx * dx + dy * dy).sqrt();
            if len < 1e-9 {
                continue;
            }
            let (nx, ny) = (-dy / len * h, dx / len * h);
            // Enden etwas verlängert, damit Ecken geschlossen wirken
            let (ex, ey) = (dx / len * h * 0.5, dy / len * h * 0.5);
            let q = vec![
                (a.0 + nx - ex, a.1 + ny - ey),
                (b.0 + nx + ex, b.1 + ny + ey),
                (b.0 - nx + ex, b.1 - ny + ey),
                (a.0 - nx - ex, a.1 - ny - ey),
                (a.0 + nx - ex, a.1 + ny - ey),
            ];
            // dünne Linien: wenigstens ein Bildpunkt breit
            if breite <= 1.5 {
                linie(l, a, b, farbe);
            } else {
                fuellen(l, &[q], farbe, false);
            }
        }
    }
}

fn linie(l: &mut Leinwand, a: (f64, f64), b: (f64, f64), farbe: u32) {
    let n = ((b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil() as usize).clamp(1, 20000);
    let (dx, dy) = (((b.0 - a.0) / n as f64) as f32, ((b.1 - a.1) / n as f64) as f32);
    let (mut x, mut y) = (a.0 as f32, a.1 as f32);
    for _ in 0..=n {
        if x >= 0.0 && y >= 0.0 && (x as usize) < l.w && (y as usize) < l.h {
            l.malen(y as usize * l.w + x as usize, farbe);
        }
        x += dx;
        y += dy;
    }
}

/// Buchstaben der Systemschrift auf die Breite bringen, die das PDF für das
/// Zeichen vorsieht: gestaucht oder gedehnt (in Grenzen), der Rest wird als
/// Rand verteilt.
fn umriss_einpassen(u: &mut schrift::Umriss, natur: f32, breite: f32) {
    if natur <= 0.0 {
        return;
    }
    let dehnung = (breite / natur).clamp(0.6, 1.2);
    let rand = (breite - natur * dehnung) / 2.0;
    u.iter_mut().flatten().for_each(|p| p.0 = rand + p.0 * dehnung);
}

/// Y4: Umriss einer eingebetteten Glyphe (Textraum) mit `trm` abbilden und
/// geglättet füllen.
fn umriss_zeichnen(l: &mut Leinwand, u: &schrift::Umriss, trm: &M, farbe: u32) {
    let [a, b, c, d, e, f] = trm.0.map(|v| v as f32);
    let pfad: Vec<Vec<(f32, f32)>> = u.iter().map(|z| z.iter().map(|&(x, y)| (a * x + c * y + e, b * x + d * y + f)).collect()).collect();
    fuellen_glatt(l, &pfad, farbe);
}

/// Füllen (Regel „nonzero“) mit Kantenglättung: 4 Teilzeilen je Bildpunkt,
/// waagrecht anteilige Abdeckung.
fn fuellen_glatt(l: &mut Leinwand, pfad: &[Vec<(f32, f32)>], farbe: u32) {
    let mut kanten: Vec<(f32, f32, f32, f32, i32)> = Vec::new();
    let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for t in pfad {
        for p in t.windows(2) {
            let (a, b) = (p[0], p[1]);
            x0 = x0.min(a.0);
            x1 = x1.max(a.0);
            y0 = y0.min(a.1);
            y1 = y1.max(a.1);
            if a.1 != b.1 {
                let (lo, hi, r) = if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) };
                kanten.push((lo.1, hi.1, lo.0, (hi.0 - lo.0) / (hi.1 - lo.1), r));
            }
        }
    }
    if kanten.is_empty() || x1 < 0.0 || y1 < 0.0 || x0 >= l.w as f32 || y0 >= l.h as f32 || x1 - x0 > 4000.0 || y1 - y0 > 4000.0 {
        return;
    }
    let bx0 = x0.floor().max(0.0) as usize;
    let bx1 = (x1.ceil().max(0.0) as usize + 1).min(l.w);
    if bx0 >= bx1 {
        return;
    }
    let mut abd = vec![0f32; bx1 - bx0];
    let mut schnitte: Vec<(f32, i32)> = Vec::new();
    let alpha = (farbe >> 24) as f32 / 255.0;
    for y in y0.floor().max(0.0) as usize..(y1.ceil().max(0.0) as usize).min(l.h) {
        abd.iter_mut().for_each(|v| *v = 0.0);
        for s in 0..4 {
            let yc = y as f32 + (s as f32 + 0.5) / 4.0;
            schnitte.clear();
            for &(lo, hi, xa, steigung, r) in &kanten {
                if yc >= lo && yc < hi {
                    schnitte.push((xa + (yc - lo) * steigung, r));
                }
            }
            schnitte.ordnen_nach(|p, q| p.0.total_cmp(&q.0));
            let mut wind = 0;
            for i in 0..schnitte.len() {
                wind += schnitte[i].1;
                if wind == 0 {
                    continue;
                }
                let Some(n) = schnitte.get(i + 1) else { break };
                let xa = schnitte[i].0.max(bx0 as f32);
                let xb = n.0.min(bx1 as f32);
                if xa >= xb {
                    continue;
                }
                let (ia, ib) = (xa as usize - bx0, (xb as usize).min(bx1 - 1) - bx0);
                if ia == ib {
                    abd[ia] += xb - xa;
                } else {
                    abd[ia] += (ia + bx0 + 1) as f32 - xa;
                    for v in &mut abd[ia + 1..ib] {
                        *v += 1.0;
                    }
                    abd[ib] += xb - (ib + bx0) as f32;
                }
            }
        }
        for (i, &v) in (y * l.w + bx0..).zip(&abd) {
            let a = ((v / 4.0).min(1.0) * alpha * 255.0) as u32;
            if a > 0 {
                l.ueber(i, farbe, a);
            }
        }
    }
}

/// Glyphe in die Zelle (0,0)…(Breite,1) des Textraums `trm` zeichnen:
/// geglättet (Abdeckung je Bildpunkt aus 4×4 Proben der 8×16-Bitmap).
fn glyphe_zeichnen(l: &mut Leinwand, g: [u8; 16], trm: &M, breite: f64, farbe: u32) {
    // Zelle: Grundlinie y=0, Oberkante ~0.8 (Versalhöhe), Unterlänge ~-0.2
    let zw = breite.clamp(0.25, 1.2);
    let ecken = [trm.punkt(0.0, -0.22), trm.punkt(zw, -0.22), trm.punkt(zw, 0.88), trm.punkt(0.0, 0.88)];
    let (x0, x1) = (ecken.iter().map(|p| p.0).fold(f64::MAX, f64::min), ecken.iter().map(|p| p.0).fold(f64::MIN, f64::max));
    let (y0, y1) = (ecken.iter().map(|p| p.1).fold(f64::MAX, f64::min), ecken.iter().map(|p| p.1).fold(f64::MIN, f64::max));
    if x1 < 0.0 || y1 < 0.0 || x0 >= l.w as f64 || y0 >= l.h as f64 || x1 - x0 > 2000.0 {
        return;
    }
    let Some(inv) = trm.invers() else { return };
    // Bitmap: 8 breit, 16 hoch; Zeile 0 oben. Bildpunkt (x, y) → Textraum
    // (u, v) = inv → Spalte u·8/zw, Zeile (0,88 − v)·16/1,1. Das ist affin:
    // in f32 mit festen Schritten je Probe (der P4 rechnet f64 in Software).
    let [a, b, c, d, e, f] = inv.0;
    let (ku, kv) = (8.0 / zw, 16.0 / 1.10);
    let (sa, sc, se) = ((a * ku) as f32, (c * ku) as f32, (e * ku) as f32);
    let (ta, tc, tf) = ((-b * kv) as f32, (-d * kv) as f32, ((0.88 - f) * kv) as f32);
    let mut proben = [(0f32, 0f32); 16];
    for (k, p) in proben.iter_mut().enumerate() {
        let (ox, oy) = (((k % 4) as f32 + 0.5) / 4.0, ((k / 4) as f32 + 0.5) / 4.0);
        *p = (sa * ox + sc * oy, ta * ox + tc * oy);
    }
    for py in y0.floor().max(0.0) as usize..(y1.ceil() as usize).min(l.h) {
        for px in x0.floor().max(0.0) as usize..(x1.ceil() as usize).min(l.w) {
            let (s0, t0) = (sa * px as f32 + sc * py as f32 + se, ta * px as f32 + tc * py as f32 + tf);
            let mut treffer = 0;
            for &(ds, dt) in &proben {
                let (s, t) = (s0 + ds, t0 + dt);
                // Systemschrift: Bit 0 ist der linke Bildpunkt
                if (0.0..8.0).contains(&s) && (0.0..16.0).contains(&t) && g[t as usize] >> (s as u32) & 1 == 1 {
                    treffer += 1;
                }
            }
            let a = treffer * 255 / 16 * (farbe >> 24) / 255;
            if a > 0 {
                l.ueber(py * l.w + px, farbe, a);
            }
        }
    }
}

/// Z120: Buchstabe der geglätteten Schrift, auf die Breite gebracht, die das
/// PDF für das Zeichen vorsieht.
fn glatt_zeichnen(l: &mut Leinwand, g: &kern::glatt::Glyphe<'_>, grund: i32, em: f32, trm: &M, breite: f64, farbe: u32) {
    if g.b == 0 || g.h == 0 || g.vorschub <= 0 {
        return;
    }
    // Textraum je Punkt der Glyphe: waagrecht gestaucht oder gedehnt (in
    // Grenzen, der Rest wird als Rand verteilt), senkrecht 1/em
    let natur = f64::from(g.vorschub) / f64::from(em);
    let dehnung = (breite / natur).clamp(0.6, 1.2);
    let rand = (breite - natur * dehnung) / 2.0;
    let (sx, sy) = (dehnung / f64::from(em), 1.0 / f64::from(em));
    let (u0, u1) = (rand + f64::from(g.dx) * sx, rand + f64::from(g.dx + g.b) * sx);
    let (v0, v1) = (f64::from(grund - g.dy) * sy, f64::from(grund - g.dy - g.h) * sy);
    let ecken = [trm.punkt(u0, v0), trm.punkt(u1, v0), trm.punkt(u0, v1), trm.punkt(u1, v1)];
    let (x0, x1) = (ecken.iter().map(|p| p.0).fold(f64::MAX, f64::min), ecken.iter().map(|p| p.0).fold(f64::MIN, f64::max));
    let (y0, y1) = (ecken.iter().map(|p| p.1).fold(f64::MAX, f64::min), ecken.iter().map(|p| p.1).fold(f64::MIN, f64::max));
    if x1 < 0.0 || y1 < 0.0 || x0 >= l.w as f64 || y0 >= l.h as f64 || x1 - x0 > 2000.0 || y1 - y0 > 2000.0 {
        return;
    }
    let Some(inv) = trm.invers() else { return };
    // Bildpunkt → Glyphe, affin in f32 (der P4 rechnet f64 in Software)
    let [a, b, c, d, e, f] = inv.0;
    let (ku, kv) = (1.0 / sx, 1.0 / sy);
    let (sa, sc, se) = ((a * ku) as f32, (c * ku) as f32, ((e - u0) * ku) as f32);
    let (ta, tc, tf) = ((-b * kv) as f32, (-d * kv) as f32, ((v0 - f) * kv) as f32);
    let je_zeile = (g.b as usize).div_ceil(2);
    let deckung = |s: i32, t: i32| -> f32 {
        if s < 0 || t < 0 || s >= g.b || t >= g.h {
            return 0.0;
        }
        f32::from(g.px[t as usize * je_zeile + s as usize / 2] >> (4 * (s & 1)) & 15)
    };
    let voll = (farbe >> 24) as f32 / (4.0 * 15.0);
    for py in y0.floor().max(0.0) as usize..(y1.ceil().max(0.0) as usize + 1).min(l.h) {
        for px in x0.floor().max(0.0) as usize..(x1.ceil().max(0.0) as usize + 1).min(l.w) {
            // vier Proben je Bildpunkt, jede zwischen vier Punkten gemittelt
            let mut summe = 0.0;
            for (ox, oy) in [(0.25f32, 0.25f32), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let (x, y) = (px as f32 + ox, py as f32 + oy);
                let (s, t) = (sa * x + sc * y + se - 0.5, ta * x + tc * y + tf - 0.5);
                let (si, ti) = (s.floor(), t.floor());
                let (sf, tf) = (s - si, t - ti);
                let (si, ti) = (si as i32, ti as i32);
                if si < -1 || ti < -1 || si >= g.b || ti >= g.h {
                    continue;
                }
                let oben = deckung(si, ti) * (1.0 - sf) + deckung(si + 1, ti) * sf;
                let unten = deckung(si, ti + 1) * (1.0 - sf) + deckung(si + 1, ti + 1) * sf;
                summe += oben * (1.0 - tf) + unten * tf;
            }
            let a = (summe * voll) as u32;
            if a > 0 {
                l.ueber(py * l.w + px, farbe, a);
            }
        }
    }
}

/// Bild-XObject oder eingebettetes Bild als RGBA: DCT über den Dekoder,
/// sonst Rohdaten im Farbraum (mit /Decode); Masken: ImageMask in der
/// Füllfarbe `fuell`, /Mask als Farbschlüssel oder Maskenbild, /SMask als
/// Deckkraft (mit /Matte). None: Filter fehlt (JBIG2, JPEG 2000),
/// Daten kaputt oder zu wenig Speicher – dann zeichnet der Aufrufer
/// `bild_ersatz`.
fn bild_dekodieren(pdf: &Pdf, x: &Obj, fuell: u32) -> Option<kolibri::dekoder::Rgba> {
    let mut b = bild_roh(pdf, x, fuell, false)?;
    match (x.get("SMask").map(|v| pdf.aufloesen(v)), x.get("Mask").map(|v| pdf.aufloesen(v))) {
        (Some(sm @ Obj::Strom(..)), _) => {
            if let Some(m) = bild_roh(pdf, &sm, 0xFF00_0000, false) {
                let matte: Option<Vec<f64>> = sm.get("Matte").and_then(Obj::feld).map(|f| f.iter().filter_map(Obj::zahl).collect());
                let matte = matte.map(|m| match m.len() {
                    1 => grau(m[0]),
                    4 => cmyk(m[0], m[1], m[2], m[3]),
                    _ => rgb(m.first().copied().unwrap_or(0.0), m.get(1).copied().unwrap_or(0.0), m.get(2).copied().unwrap_or(0.0)),
                });
                maske_anwenden(&mut b, &m, |p| p & 255, matte);
            }
        }
        (_, Some(mk @ Obj::Strom(..))) => {
            // Maskenbild wie eine Schablone: gemalt = deckend
            if let Some(m) = bild_roh(pdf, &mk, 0xFF00_0000, true) {
                maske_anwenden(&mut b, &m, |p| p >> 24, None);
            }
        }
        _ => {}
    }
    Some(b)
}

/// Deckkraft aus dem Maskenbild `m` (nächster Nachbar bei anderer Grösse)
/// in `b` übernehmen; `matte`: Farbe, mit der die Bildfarben vorab
/// gemischt sind (PDF 11.6.5.3) – wird herausgerechnet.
fn maske_anwenden(b: &mut kolibri::dekoder::Rgba, m: &kolibri::dekoder::Rgba, deckkraft: impl Fn(u32) -> u32, matte: Option<u32>) {
    for y in 0..b.h {
        let my = (u64::from(y) * u64::from(m.h) / u64::from(b.h)) as u32;
        for x in 0..b.w {
            let mx = (u64::from(x) * u64::from(m.w) / u64::from(b.w)) as u32;
            let a = deckkraft(m.px[(my * m.w + mx) as usize]).min(255);
            let p = &mut b.px[(y * b.w + x) as usize];
            let mut c = *p;
            if let Some(mt) = matte
                && a > 0
            {
                let k = |s: u32| {
                    let (f, h) = ((c >> s & 255) as i32, (mt >> s & 255) as i32);
                    ((h + (f - h) * 255 / a as i32).clamp(0, 255) as u32) << s
                };
                c = (c & 0xFF00_0000) | k(16) | k(8) | k(0);
            }
            *p = (c & 0xFF_FFFF) | ((c >> 24) * a / 255) << 24;
        }
    }
}

/// Bilddaten ohne /SMask und /Mask-Bild (die braucht `bild_dekodieren`).
/// `als_maske`: wie ImageMask lesen (Maskenbild von /Mask).
fn bild_roh(pdf: &Pdf, x: &Obj, fuell: u32, als_maske: bool) -> Option<kolibri::dekoder::Rgba> {
    let zahl = |k: &str| x.get(k).map(|v| pdf.aufloesen(v)).and_then(|v| v.zahl());
    let (w, h) = (zahl("Width")?.max(0.0) as u32, zahl("Height")?.max(0.0) as u32);
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 16_000_000 {
        return None;
    }
    let filter = pdf.feld_von(x.get("Filter"));
    let hat = |namen: &[&[u8]]| filter.iter().any(|f| f.name().is_some_and(|n| namen.contains(&n)));
    if hat(&[b"JPXDecode", b"JBIG2Decode"]) {
        return None;
    }
    let ist_dct = hat(&[b"DCTDecode", b"DCT"]);
    // Ergebnis 4 Byte je Bildpunkt; der JPEG-Dekoder braucht etwa ebenso
    // viel zum Arbeiten
    let bytes = u64::from(w) * u64::from(h) * 4;
    if !speicher_reicht(if ist_dct { bytes * 2 } else { bytes }) {
        return None;
    }
    let d = pdf.strom_daten(x).ok()?;
    let decode: Vec<f64> = x.get("Decode").map(|v| pdf.aufloesen(v)).and_then(|v| v.feld().map(|f| f.iter().filter_map(Obj::zahl).collect())).unwrap_or_default();
    // /Mask als Feld: Farbschlüssel (Bereiche der Rohwerte je Komponente)
    let schluessel: Vec<u32> = match x.get("Mask").map(|v| pdf.aufloesen(v)) {
        Some(Obj::Feld(f)) => f.iter().filter_map(|v| pdf.aufloesen(v).zahl()).map(|z| z.max(0.0) as u32).collect(),
        _ => Vec::new(),
    };
    if ist_dct {
        let mut b = kolibri::dekoder::dekodieren(&d).ok().and_then(|(_, mut v)| v.pop())?;
        // /Decode (z. B. [1 0] = negatives Graubild) auf die dekodierten
        // Werte; Grau: ein Paar für alle drei Kanäle. Bei CMYK-JPEGs liefert
        // der Dekoder schon RGB – dort nicht (Abweichung Z1).
        let komp = pdf.raum(x.get("ColorSpace").unwrap_or(&Obj::Name(b"DeviceRGB".to_vec())), 0).komponenten();
        if komp <= 3 && decode.len() >= 2 * komp && decode.chunks(2).take(komp).any(|p| p != [0.0, 1.0]) {
            let tab: Vec<[u8; 256]> = (0..3)
                .map(|k| {
                    let (a, z) = (decode[2 * k.min(komp - 1)], decode[2 * k.min(komp - 1) + 1]);
                    let mut t = [0u8; 256];
                    for (v, e) in t.iter_mut().enumerate() {
                        *e = ((a + v as f64 / 255.0 * (z - a)).clamp(0.0, 1.0) * 255.0).round() as u8;
                    }
                    t
                })
                .collect();
            for p in &mut b.px {
                let k = |s: u32, i: usize| u32::from(tab[i][(*p >> s & 255) as usize]) << s;
                *p = (*p & 0xFF00_0000) | k(16, 0) | k(8, 1) | k(0, 2);
            }
        }
        let n = schluessel.len() / 2;
        if n > 0 {
            for p in &mut b.px {
                let k = [*p >> 16 & 255, *p >> 8 & 255, *p & 255];
                let komp = |i: usize| if n == 1 { *p & 255 } else { k[i.min(2)] };
                if (0..n.min(3)).all(|i| schluessel[2 * i] <= komp(i) && komp(i) <= schluessel[2 * i + 1]) {
                    *p &= 0xFF_FFFF;
                }
            }
        }
        return Some(b);
    }
    let maske = als_maske || x.get("ImageMask") == Some(&Obj::Bool(true));
    let bpc = if maske { 1 } else { zahl("BitsPerComponent").unwrap_or(8.0) as usize };
    if !matches!(bpc, 1 | 2 | 4 | 8 | 16) {
        return None;
    }
    let raum = if maske { Raum::Grau } else { pdf.raum(x.get("ColorSpace").unwrap_or(&Obj::Name(b"DeviceGray".to_vec())), 0) };
    let n = raum.komponenten();
    let max = ((1u64 << bpc) - 1) as f64;
    // /Decode je Komponente; Standard [0 1], Lab [0 100 −100 100 −100 100],
    // Indexed [0 2^bpc−1]
    let bereich = |k: usize| -> (f64, f64) {
        match decode.get(2 * k..2 * k + 2) {
            Some(&[a, b]) => (a, b),
            _ => match (&raum, k) {
                (Raum::Index(..), _) => (0.0, max),
                (Raum::Lab, 0) => (0.0, 100.0),
                (Raum::Lab, _) => (-100.0, 100.0),
                _ => (0.0, 1.0),
            },
        }
    };
    let invers = maske && bereich(0).0 >= 0.5;
    // Z20: ohne Überlauf auf 32 Bit (sonst zu kurze Zeilen und ein Zugriff
    // ausserhalb); passt die Rechnung nicht, bleibt das Bild durchsichtig
    let zeile = (w as usize).checked_mul(n).and_then(|v| v.checked_mul(bpc)).map_or(usize::MAX / 2, |v| v.div_ceil(8));
    // Die entpackten Daten liegen jetzt neben dem fertigen Bild: nochmals
    // schauen, ob es Platz hat
    if kern::sys::programm_speicher_groesster_block().is_some_and(|g| (g as u64) < bytes + 64 * 1024) {
        return None;
    }
    let mut px = Vec::with_capacity((w * h) as usize);
    let mut werte = vec![0.0f64; n];
    // Häufige Fälle ohne Fliesskomma je Bildpunkt: eine Komponente bis 8 Bit
    // (Grau, Indexed, Sonderfarbe) über eine Tabelle aller Werte; 8 Bit RGB
    // und CMYK ohne /Decode direkt
    let tabelle: Option<Vec<u32>> = (!maske && n == 1 && bpc <= 8 && schluessel.is_empty()).then(|| {
        let (a, b) = bereich(0);
        (0..1u32 << bpc).map(|i| raum.farbe(&[a + f64::from(i) * (b - a) / max])).collect()
    });
    let direkt = !maske && bpc == 8 && decode.is_empty() && schluessel.is_empty();
    let rgb8 = direkt && raum == Raum::Rgb;
    let cmyk8 = direkt && raum == Raum::Cmyk;
    for y in 0..h as usize {
        // fehlende Zeilen (abgeschnittene Daten) bleiben durchsichtig
        let Some(z) = y.checked_mul(zeile).and_then(|a| d.get(a..a.checked_add(zeile)?)) else {
            px.resize((w * h) as usize, 0);
            break;
        };
        for xi in 0..w as usize {
            let roh = |k: usize| -> u32 {
                let bit = (xi * n + k) * bpc;
                match bpc {
                    8 => u32::from(z[bit / 8]),
                    16 => u32::from(z[bit / 8]) << 8 | u32::from(z[bit / 8 + 1]),
                    _ => u32::from(z[bit / 8]) >> (8 - bpc - bit % 8) & ((1 << bpc) - 1),
                }
            };
            let c = if let Some(tab) = &tabelle {
                tab[roh(0) as usize]
            } else if rgb8 {
                let o = xi * 3;
                0xFF00_0000 | u32::from(z[o]) << 16 | u32::from(z[o + 1]) << 8 | u32::from(z[o + 2])
            } else if cmyk8 {
                let o = xi * 4;
                let k = 255 - u32::from(z[o + 3]);
                let f = |i: usize| (255 - u32::from(z[o + i])) * k / 255;
                0xFF00_0000 | f(0) << 16 | f(1) << 8 | f(2)
            } else if maske {
                // Schablone: 0 = in der Füllfarbe malen, 1 = durchsichtig
                // (/Decode [1 0] kehrt um)
                if (roh(0) == 0) != invers { fuell | 0xFF00_0000 } else { 0 }
            } else if schluessel.len() >= 2 * n && (0..n).all(|k| schluessel[2 * k] <= roh(k) && roh(k) <= schluessel[2 * k + 1]) {
                0
            } else {
                for (k, wert) in werte.iter_mut().enumerate() {
                    let (a, b) = bereich(k);
                    *wert = a + f64::from(roh(k)) * (b - a) / max;
                }
                raum.farbe(&werte)
            };
            px.push(c);
        }
    }
    Some(kolibri::dekoder::Rgba { w, h, px, delay: 0 })
}

/// Nicht darstellbares Bild (Filter fehlt, zu wenig Speicher): hellgraue
/// Fläche mit Rand und Kreuz, damit die Stelle als Bild erkennbar bleibt.
fn bild_ersatz(l: &mut Leinwand, ctm: &M) {
    let e = [ctm.punkt(0.0, 0.0), ctm.punkt(1.0, 0.0), ctm.punkt(1.0, 1.0), ctm.punkt(0.0, 1.0)];
    fuellen(l, &[vec![e[0], e[1], e[2], e[3], e[0]]], 0xFFE4_E4E4, false);
    for (a, b) in [(e[0], e[1]), (e[1], e[2]), (e[2], e[3]), (e[3], e[0]), (e[0], e[2]), (e[1], e[3])] {
        linie(l, a, b, 0xFFA0_A0A0);
    }
}

/// Bild in das Einheitsquadrat der Abbildung `ctm` zeichnen, auch gedreht:
/// nächster Nachbar, in Gerätepunkten (RGB565) gefiltert.
fn bild_zeichnen(l: &mut Leinwand, b: &kolibri::dekoder::Rgba, ctm: &M, deckkraft: f64) {
    let deck = (deckkraft.clamp(0.0, 1.0) * 255.0).round() as u32;
    let ecken = [ctm.punkt(0.0, 0.0), ctm.punkt(1.0, 0.0), ctm.punkt(1.0, 1.0), ctm.punkt(0.0, 1.0)];
    let x0 = ecken.iter().map(|p| p.0).fold(f64::MAX, f64::min).floor().max(0.0) as usize;
    let x1 = (ecken.iter().map(|p| p.0).fold(f64::MIN, f64::max).ceil().max(0.0) as usize).min(l.w);
    let y0 = ecken.iter().map(|p| p.1).fold(f64::MAX, f64::min).floor().max(0.0) as usize;
    let y1 = (ecken.iter().map(|p| p.1).fold(f64::MIN, f64::max).ceil().max(0.0) as usize).min(l.h);
    let Some(inv) = ctm.invers() else { return };
    // Bildpunkt-Mitte → Einheitsquadrat (u, v) → Spalte u·w, Zeile (1 − v)·h
    // (Bildzeile 0 oben); affin, also in f32 mit festen Schritten je Punkt
    let [a, bb, c, d, e, f] = inv.0;
    let (bw, bh) = (f64::from(b.w), f64::from(b.h));
    let (sa, sc, se) = ((a * bw) as f32, (c * bw) as f32, ((0.5 * a + 0.5 * c + e) * bw) as f32);
    let (ta, tc, tf) = ((-bb * bh) as f32, (-d * bh) as f32, ((1.0 - (0.5 * bb + 0.5 * d + f)) * bh) as f32);
    let (bwf, bhf) = (b.w as f32, b.h as f32);
    let glatt = !l.px565.is_empty();
    // Bildpunkte der Quelle je Punkt der Seite: verkleinert mehrere Proben
    let fein = sa.abs().max(sc.abs()).max(ta.abs()).max(tc.abs());
    let n = (fein.ceil() as i32).clamp(1, 4);
    let punkt = |x: i32, y: i32| b.px[(y.clamp(0, b.h as i32 - 1) as u32 * b.w + x.clamp(0, b.w as i32 - 1) as u32) as usize];
    // Farbe an der Stelle (s, t) der Quelle, gewichtet mit der Deckkraft
    let probe = |s: f32, t: f32| -> u32 {
        let (mut summe, mut deckung) = ([0f32; 3], 0f32);
        let mut dazu = |c: u32, g: f32| {
            let g = g * (c >> 24) as f32;
            deckung += g;
            for (i, v) in summe.iter_mut().enumerate() {
                *v += (c >> (8 * i) & 255) as f32 * g;
            }
        };
        if fein <= 1.0 {
            let (s, t) = (s - 0.5, t - 0.5);
            let (i, j) = (s.floor(), t.floor());
            let (u, v) = (s - i, t - j);
            for (dx, dy, g) in [(0, 0, (1.0 - u) * (1.0 - v)), (1, 0, u * (1.0 - v)), (0, 1, (1.0 - u) * v), (1, 1, u * v)] {
                dazu(punkt(i as i32 + dx, j as i32 + dy), g);
            }
        } else {
            let g = 1.0 / (n * n) as f32;
            let f = |k: i32| (k as f32 + 0.5) / n as f32 - 0.5;
            for k in 0..n * n {
                let (u, v) = (f(k % n), f(k / n));
                dazu(punkt((s + sa * u + sc * v).floor() as i32, (t + ta * u + tc * v).floor() as i32), g);
            }
        }
        if deckung < 0.5 {
            return 0;
        }
        let k = |i: usize| (summe[i] / deckung + 0.5) as u32 & 255;
        ((deckung + 0.5) as u32).min(255) << 24 | k(2) << 16 | k(1) << 8 | k(0)
    };
    for py in y0..y1 {
        let (mut s, mut t) = (sa * x0 as f32 + sc * py as f32 + se, ta * x0 as f32 + tc * py as f32 + tf);
        for px in x0..x1 {
            let innen = s >= 0.0 && s < bwf && t > 0.0 && t <= bhf;
            let (bs, bt) = (s, t);
            s += sa;
            t += ta;
            if !innen {
                continue;
            }
            let c = if glatt { probe(bs, bt) } else { b.px[((bt as u32).min(b.h - 1) * b.w + (bs as u32).min(b.w - 1)) as usize] };
            l.malen(py * l.w + px, (c & 0xFF_FFFF) | ((c >> 24) * deck / 255) << 24);
        }
    }
}

impl Leser<'_> {
    /// Für den Inhaltsstrom: Wort zu Objekt (Felder, Wörterbücher).
    fn aus_wort_pub(&mut self, w: Wort) -> Option<Obj> {
        self.aus_wort(w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PDF aus Objekten zusammensetzen (klassische Querverweis-Tabelle).
    fn pdf_bauen(objekte: &[Vec<u8>], xref_falsch: bool) -> Vec<u8> {
        let mut d = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut orte = Vec::new();
        for (i, o) in objekte.iter().enumerate() {
            orte.push(d.len());
            d.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            d.extend_from_slice(o);
            d.extend_from_slice(b"\nendobj\n");
        }
        let xref = d.len();
        d.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objekte.len() + 1).as_bytes());
        for o in &orte {
            d.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        d.extend_from_slice(
            format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", objekte.len() + 1, if xref_falsch { 7 } else { xref }).as_bytes(),
        );
        d
    }

    fn strom(dict: &str, daten: &[u8]) -> Vec<u8> {
        let mut v = format!("<< {dict} /Length {} >>\nstream\n", daten.len()).into_bytes();
        v.extend_from_slice(daten);
        v.extend_from_slice(b"\nendstream");
        v
    }

    fn voll(_: char, _: Schnitt, _: f32) -> Buchstabe {
        Buchstabe::Pixel([0xFF; 16])
    }

    // ------------------------------------------------ Y4: eingebettete Schriften

    fn leer(_: char, _: Schnitt, _: f32) -> Buchstabe {
        Buchstabe::Pixel([0; 16])
    }

    /// Seite 100×100: „A“ in /F1 (Grösse 100) am Ursprung; Schrift als
    /// Objekt 5, Beschreibung 6, Programm 7. Gibt die Leinwand zurück.
    fn schrift_seite(schrift: &str, beschreibung: &str, programm: Vec<u8>) -> Leinwand {
        let o = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 100 100] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
            strom("", b"BT /F1 100 Tf 0 0 Td <41> Tj ET"),
            schrift.as_bytes().to_vec(),
            beschreibung.as_bytes().to_vec(),
            programm,
        ];
        let p = Pdf::oeffnen(pdf_bauen(&o, false)).expect("PDF");
        seite_zeichnen(&p, 0, 1.0, &leer).expect("Seite").0
    }

    /// Quadrat der Glyphe (100,0)–(600,700) in Tausendstel: Seite
    /// x 10–60, y 0–70 (Bild: Zeilen 30–100). Innen schwarz, aussen weiss.
    fn quadrat_pruefen(l: &Leinwand, was: &str) {
        let f = |x: usize, y: usize| l.px[y * l.w + x] & 0xFF_FFFF;
        assert_eq!(f(35, 65), 0, "{was}: innen");
        assert_eq!(f(12, 35), 0, "{was}: innen links oben");
        assert_eq!(f(58, 97), 0, "{was}: innen rechts unten");
        assert_eq!(f(5, 65), 0xFF_FFFF, "{was}: links daneben");
        assert_eq!(f(70, 65), 0xFF_FFFF, "{was}: rechts daneben");
        assert_eq!(f(35, 25), 0xFF_FFFF, "{was}: darüber");
        // Kante geglättet: Übergang zwischen Schwarz und Weiss
        let kante: Vec<u32> = (8..13).map(|x| f(x, 65) & 0xFF).collect();
        assert!(kante.windows(2).all(|w| w[0] >= w[1]), "{was}: Kante {kante:?}");
    }

    fn be16(v: &mut Vec<u8>, x: u16) {
        v.extend_from_slice(&x.to_be_bytes());
    }

    /// TrueType mit .notdef und Glyphe 1 (Quadrat), cmap (3,1): „A“ → 1
    fn truetype_quadrat(zusammengesetzt: bool) -> Vec<u8> {
        let mut g1 = Vec::new();
        for v in [1i16, 100, 0, 600, 700, 3, 0] {
            be16(&mut g1, v as u16);
        }
        g1.extend_from_slice(&[1, 1, 1, 1]);
        for v in [100i16, 500, 0, -500, 0, 0, 700, 0] {
            be16(&mut g1, v as u16);
        }
        let mut glyf = g1.clone();
        let mut loca = vec![0u16, 0, (g1.len() / 2) as u16];
        if zusammengesetzt {
            // Glyphe 2 = Glyphe 1, um (0,0) versetzt; cmap zeigt dann auf 2
            let mut g2 = Vec::new();
            for v in [-1i16, 100, 0, 600, 700] {
                be16(&mut g2, v as u16);
            }
            be16(&mut g2, 0x0001 | 0x0002); // Wörter, Versatz
            be16(&mut g2, 1);
            be16(&mut g2, 0);
            be16(&mut g2, 0);
            glyf.extend_from_slice(&g2);
            loca.push((glyf.len() / 2) as u16);
        }
        let n = loca.len() - 1;
        let mut head = vec![0u8; 54];
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        let mut maxp = vec![0, 0, 0x50, 0];
        be16(&mut maxp, n as u16);
        let mut lo = Vec::new();
        for v in &loca {
            be16(&mut lo, *v);
        }
        let ziel = if zusammengesetzt { 2u16 } else { 1 };
        let mut sub = Vec::new();
        for v in [4u16, 32, 0, 4, 4, 1, 0, 0x41, 0xFFFF, 0, 0x41, 0xFFFF, ziel.wrapping_sub(0x41), 1, 0, 0] {
            be16(&mut sub, v);
        }
        let mut cmap = Vec::new();
        for v in [0u16, 1, 3, 1, 0, 12] {
            be16(&mut cmap, v);
        }
        cmap.extend_from_slice(&sub);
        let tabellen: [(&[u8; 4], Vec<u8>); 5] = [(b"cmap", cmap), (b"glyf", glyf), (b"head", head), (b"loca", lo), (b"maxp", maxp)];
        let mut d = vec![0, 1, 0, 0];
        be16(&mut d, 5);
        d.extend_from_slice(&[0; 6]);
        let mut versatz = 12 + 16 * tabellen.len();
        let mut daten = Vec::new();
        for (tag, inhalt) in &tabellen {
            d.extend_from_slice(*tag);
            d.extend_from_slice(&[0; 4]);
            d.extend_from_slice(&(versatz as u32).to_be_bytes());
            d.extend_from_slice(&(inhalt.len() as u32).to_be_bytes());
            let mut i = inhalt.clone();
            while i.len() % 4 != 0 {
                i.push(0);
            }
            versatz += i.len();
            daten.extend_from_slice(&i);
        }
        d.extend_from_slice(&daten);
        d
    }

    /// Zahlen eines Charstrings (Type 1 und 2 gleich kodiert)
    fn cs_zahl(v: &mut Vec<u8>, z: i32) {
        match z {
            -107..=107 => v.push((z + 139) as u8),
            108..=1131 => {
                let w = z - 108;
                v.extend_from_slice(&[(247 + w / 256) as u8, (w % 256) as u8]);
            }
            -1131..=-108 => {
                let w = -z - 108;
                v.extend_from_slice(&[(251 + w / 256) as u8, (w % 256) as u8]);
            }
            _ => unreachable!(),
        }
    }

    fn cs(teile: &[&[i32]]) -> Vec<u8> {
        // Teile: Zahlen…, zuletzt der Operator (negativ = 12 x)
        let mut v = Vec::new();
        for t in teile {
            let (op, zahlen) = t.split_last().unwrap();
            for &z in zahlen {
                cs_zahl(&mut v, z);
            }
            if *op < 0 {
                v.extend_from_slice(&[12, (-op) as u8]);
            } else {
                v.push(*op as u8);
            }
        }
        v
    }

    /// CFF (Type1C): .notdef und „A“ (SID 34) als Quadrat; Standardkodierung
    fn cff_quadrat() -> Vec<u8> {
        let a = cs(&[&[100, 0, 21], &[500, 0, 5], &[0, 700, 5], &[-500, 0, 5], &[14]]);
        let notdef = cs(&[&[14]]);
        let zahl5 = |v: &mut Vec<u8>, z: u32| {
            v.push(29);
            v.extend_from_slice(&z.to_be_bytes());
        };
        // Kopf, Namen-INDEX
        let mut d = vec![1, 0, 4, 1, 0, 1, 1, 1, 2, b'Q'];
        let top_laenge = 5 + 1 + 5 + 1 + 1 + 5 + 1;
        let top_index = 2 + 1 + 2 + top_laenge;
        let charset = d.len() + top_index + 2 + 2;
        let charstrings = charset + 3;
        let cs_index = 2 + 1 + 3 + notdef.len() + a.len();
        let private = charstrings + cs_index;
        let mut top = Vec::new();
        zahl5(&mut top, charset as u32);
        top.push(15);
        zahl5(&mut top, charstrings as u32);
        top.push(17);
        top.push(139);
        zahl5(&mut top, private as u32);
        top.push(18);
        assert_eq!(top.len(), top_laenge);
        d.extend_from_slice(&[0, 1, 1, 1, 1 + top_laenge as u8]);
        d.extend_from_slice(&top);
        d.extend_from_slice(&[0, 0, 0, 0]); // Strings, globale Unterprogramme
        d.extend_from_slice(&[0, 0, 34]); // charset Format 0: Glyphe 1 = „A“
        d.extend_from_slice(&[0, 2, 1, 1, 1 + notdef.len() as u8, (1 + notdef.len() + a.len()) as u8]);
        d.extend_from_slice(&notdef);
        d.extend_from_slice(&a);
        assert_eq!(d.len(), private);
        d
    }

    fn type1_verschluesseln(d: &[u8], mut r: u16) -> Vec<u8> {
        let mut v = vec![0u8; 4];
        v.extend_from_slice(d);
        v.iter()
            .map(|&p| {
                let c = p ^ (r >> 8) as u8;
                r = u16::from(c).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
                c
            })
            .collect()
    }

    /// Type 1: Klartext und verschlüsselter Teil; „A“ als Quadrat, das
    /// über ein Unterprogramm geschlossen wird
    fn type1_quadrat() -> (Vec<u8>, usize, usize) {
        type1_mit(&mut |_| ())
    }

    /// `f` ändert jedes Stück vor dem Verschlüsseln.
    fn type1_mit(f: &mut dyn FnMut(&mut Vec<u8>)) -> (Vec<u8>, usize, usize) {
        let mut type1_verschluesseln = |d: &[u8], r| {
            let mut d = d.to_vec();
            f(&mut d);
            type1_verschluesseln(&d, r)
        };
        let klar = b"%!PS-AdobeFont-1.0: Q 001\n/FontMatrix [0.001 0 0 0.001 0 0] readonly def\n/Encoding StandardEncoding def\ncurrentfile eexec\n".to_vec();
        let sub = type1_verschluesseln(&cs(&[&[-500, 6], &[9], &[11]]), 4330);
        let a = type1_verschluesseln(&cs(&[&[100, 700, 13], &[0, 0, 21], &[500, 6], &[700, 7], &[0, 10], &[14]]), 4330);
        let nd = type1_verschluesseln(&cs(&[&[0, 250, 13], &[14]]), 4330);
        let mut p = b"dup /Private 8 dict dup begin /RD{string currentfile exch readstring pop}executeonly def /lenIV 4 def\n/Subrs 1 array\n".to_vec();
        p.extend_from_slice(format!("dup 0 {} RD ", sub.len()).as_bytes());
        p.extend_from_slice(&sub);
        p.extend_from_slice(b" NP\nND\n2 index /CharStrings 2 dict dup begin\n");
        p.extend_from_slice(format!("/.notdef {} RD ", nd.len()).as_bytes());
        p.extend_from_slice(&nd);
        p.extend_from_slice(format!(" ND\n/A {} RD ", a.len()).as_bytes());
        p.extend_from_slice(&a);
        p.extend_from_slice(b" ND\nend\nend\n");
        let geheim = type1_verschluesseln(&p, 55665);
        let (l1, l2) = (klar.len(), geheim.len());
        let mut d = klar;
        d.extend_from_slice(&geheim);
        (d, l1, l2)
    }

    /// Beschädigte Schriften: kein Absturz, kein Hänger (Zufall mit fester
    /// Saat; TrueType prüft `tests/kaputte_daten.rs` mit echten).
    #[test]
    fn schriften_beschaedigt() {
        let mut s = 0x9E37_79B9_7F4A_7C15u64;
        let mut z = move |n: usize| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as usize % n.max(1)
        };
        let mut kaputt = |d: &mut Vec<u8>| {
            for _ in 0..z(3) {
                let i = z(d.len());
                match z(6) {
                    0 => d.truncate(i),
                    1 if i + 4 < d.len() => d[i..i + 4].copy_from_slice(&[[0xFF; 4], [0x7F, 0xFF, 0xFF, 0xFF], [0, 0, 0xFF, 0xFF], [0; 4]][z(4)]),
                    2 => d.insert(i.min(d.len()), z(256) as u8),
                    // Operatoren der Umrisse
                    3 if i < d.len() => d[i] = z(32) as u8,
                    _ if i < d.len() => d[i] ^= 1 << z(8),
                    _ => {}
                }
            }
        };
        for i in 0..20_000 {
            let (art, d) = if i % 2 == 0 {
                let mut d = cff_quadrat();
                kaputt(&mut d);
                (schrift::Format::Cff, d)
            } else {
                let (d, l1, l2) = type1_mit(&mut kaputt);
                (schrift::Format::Type1(l1, l2), d)
            };
            let t = std::time::Instant::now();
            if let Some(p) = schrift::Programm::laden(art, d) {
                let _ = (p.nach_name(b"A"), p.nach_zeichen('A'), p.nach_code(65), p.nach_cid(1), p.anzahl());
                for g in [0, 1, 2, 65_535, u32::MAX] {
                    let _ = p.umriss(g);
                }
            }
            assert!(t.elapsed().as_secs() < 2, "Fall {i}: {:?}", t.elapsed());
        }
    }

    #[test]
    fn eingebettete_schriften_als_umriss() {
        let tt_schrift = "<< /Type /Font /Subtype /TrueType /BaseFont /Q /FirstChar 65 /LastChar 65 /Widths [700] /Encoding /WinAnsiEncoding /FontDescriptor 6 0 R >>";
        for zus in [false, true] {
            let l = schrift_seite(tt_schrift, "<< /Type /FontDescriptor /Flags 32 /FontFile2 7 0 R >>", strom("", &truetype_quadrat(zus)));
            quadrat_pruefen(&l, if zus { "TrueType zusammengesetzt" } else { "TrueType" });
        }
        // CFF ohne /Encoding im PDF: Standardkodierung der Schrift
        let l = schrift_seite(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Q /FirstChar 65 /LastChar 65 /Widths [700] /FontDescriptor 6 0 R >>",
            "<< /Type /FontDescriptor /Flags 32 /FontFile3 7 0 R >>",
            strom("/Subtype /Type1C", &cff_quadrat()),
        );
        quadrat_pruefen(&l, "CFF");
        // Type 1 mit /Differences (Code 0x41 → /A)
        let (t1, l1, l2) = type1_quadrat();
        let l = schrift_seite(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Q /FirstChar 65 /LastChar 65 /Widths [700] /Encoding << /Differences [65 /A] >> /FontDescriptor 6 0 R >>",
            "<< /Type /FontDescriptor /Flags 32 /FontFile 7 0 R >>",
            strom(&format!("/Length1 {l1} /Length2 {l2} /Length3 0"), &t1),
        );
        quadrat_pruefen(&l, "Type 1");
        // Type0 mit Identity-H und CIDFontType2 (CID 0x41 = Glyphe über CIDToGIDMap)
        let mut karte = vec![0u8; 0x42 * 2];
        karte[0x41 * 2 + 1] = 1;
        let o = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 100 100] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
            strom("", b"BT /F1 100 Tf 0 0 Td <0041> Tj ET"),
            b"<< /Type /Font /Subtype /Type0 /BaseFont /Q /Encoding /Identity-H /DescendantFonts [8 0 R] >>".to_vec(),
            b"<< /Type /FontDescriptor /Flags 4 /FontFile2 7 0 R >>".to_vec(),
            strom("", &truetype_quadrat(false)),
            b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Q /DW 700 /CIDToGIDMap 9 0 R /FontDescriptor 6 0 R >>".to_vec(),
            strom("", &karte),
        ];
        let p = Pdf::oeffnen(pdf_bauen(&o, false)).expect("PDF");
        quadrat_pruefen(&seite_zeichnen(&p, 0, 1.0, &leer).expect("Seite").0, "Type0/CIDFontType2");
        // ohne eingebettete Schrift: Systemschrift (hier leer) – nichts gezeichnet
        let l = schrift_seite("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>", "<< >>", strom("", b""));
        assert!(l.px.iter().all(|&p| p & 0xFF_FFFF == 0xFF_FFFF), "Systemschrift");
    }

    fn einfach(xref_falsch: bool) -> Vec<u8> {
        let inhalt = b"1 0 0 rg 100 100 200 150 re f\nBT /F1 24 Tf 72 700 Td (Hallo Welt) Tj ET";
        pdf_bauen(
            &[
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 612 792] >>".to_vec(),
                b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
                strom("", inhalt),
                b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            ],
            xref_falsch,
        )
    }

    #[test]
    fn einfache_seite_text_und_rechteck() {
        let p = Pdf::oeffnen(einfach(false)).expect("PDF");
        assert_eq!(p.seiten.len(), 1);
        assert_eq!(p.seiten[0].kasten, [0.0, 0.0, 612.0, 792.0]);
        let (l, texte) = seite_zeichnen(&p, 0, 1.0, &voll).expect("Seite");
        assert_eq!((l.w, l.h), (612, 792));
        let text: String = texte.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(text, "Hallo Welt");
        // Rechteck 100..300 × 100..250 (PDF) → Bildpunkte y 542..692
        assert_eq!(l.px[600 * l.w + 200] & 0xFF_FFFF, 0xFF_0000, "rot gefüllt");
        assert_eq!(l.px[400 * l.w + 200] & 0xFF_FFFF, 0xFF_FFFF, "ausserhalb weiss");
        // Text: Grundlinie y = 792 - 700 = 92, Zeichen bis ~21 px darüber
        let dunkel = (75..92).flat_map(|y| (72..200).map(move |x| (x, y))).filter(|&(x, y)| l.px[y * l.w + x] & 0xFF < 0x80).count();
        assert!(dunkel > 500, "Text gezeichnet ({dunkel} dunkle Bildpunkte)");
    }

    /// /Rotate im Uhrzeigersinn: roter Streifen an der linken Seitenkante
    /// liegt bei 90° oben, bei 180° rechts, bei 270° unten.
    #[test]
    fn drehung_im_uhrzeigersinn() {
        for (grad, (w, h), rot, weiss) in [
            (0, (200, 100), (25, 50), (175, 50)),
            (90, (100, 200), (50, 25), (50, 175)),
            (180, (200, 100), (175, 50), (25, 50)),
            (270, (100, 200), (50, 175), (50, 25)),
        ] {
            let seite = format!("<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Rotate {grad} >>");
            let d = pdf_bauen(
                &[
                    b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                    b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 100] >>".to_vec(),
                    seite.into_bytes(),
                    strom("", b"1 0 0 rg 0 0 50 100 re f"),
                ],
                false,
            );
            let p = Pdf::oeffnen(d).expect("PDF");
            let (l, _) = seite_zeichnen(&p, 0, 1.0, &voll).expect("Seite");
            assert_eq!((l.w, l.h), (w, h), "{grad}°");
            assert_eq!(l.px[rot.1 * l.w + rot.0] & 0xFF_FFFF, 0xFF_0000, "{grad}°: Streifen bei {rot:?}");
            assert_eq!(l.px[weiss.1 * l.w + weiss.0] & 0xFF_FFFF, 0xFF_FFFF, "{grad}°: weiss bei {weiss:?}");
        }
    }

    /// Seite 20×10 pt mit Inhalt, Ressourcen und weiteren Objekten ab Nr. 5.
    fn seite_mit(inhalt: &[u8], res: &str, weitere: &[Vec<u8>]) -> Pdf {
        let mut o = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 20 10] >>".to_vec(),
            format!("<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources {res} >>").into_bytes(),
            strom("", inhalt),
        ];
        o.extend_from_slice(weitere);
        Pdf::oeffnen(pdf_bauen(&o, false)).expect("PDF")
    }

    /// Seite 1:1 zeichnen; Farbe (ohne Deckkraft) an (x, y).
    fn farbe_bei(p: &Pdf, punkte: &[(usize, usize)]) -> Vec<u32> {
        let (l, _) = seite_zeichnen(p, 0, 1.0, &voll).expect("Seite");
        punkte.iter().map(|&(x, y)| l.px[y * l.w + x] & 0xFF_FFFF).collect()
    }

    const LINKS_RECHTS: [(usize, usize); 2] = [(5, 5), (15, 5)];

    #[test]
    fn lzw_und_lauflaenge() {
        // Beispiel aus PDF 7.4.4.2: „-----A---B“
        assert_eq!(lzw(&[0x80, 0x0B, 0x60, 0x50, 0x22, 0x0C, 0x0C, 0x85, 0x01], true, usize::MAX), b"-----A---B");
        // TIFF-LZW aus Pillow (gleiche Breitenwechsel wie EarlyChange 1),
        // 30000 Bytes: alle Breiten 9–12 und Tabellen-Neustart
        let erwartet: Vec<u8> = (0..30000usize).map(|i| if (i / 300) % 3 != 0 { ((i * 7) ^ (i >> 5)) as u8 } else { (i / 600) as u8 }).collect();
        assert_eq!(lzw(include_bytes!("../tests/pdf/lzw_probe.bin"), true, usize::MAX), erwartet);
        assert!(lzw(include_bytes!("../tests/pdf/lzw_probe.bin"), true, 1000).len() <= 1000, "Grenze");
        assert_eq!(lauflaenge(&[2, b'a', b'b', b'c', 254, b'x', 128, b'z'], usize::MAX), b"abcxxx");
    }

    #[test]
    fn strichmuster_und_deckkraft() {
        // [2 2] 0 d: an 0–2, aus 2–4, an 4–6 …
        let p = seite_mit(b"0 G [2 2] 0 d 0 5 m 20 5 l S", "<< >>", &[]);
        assert_eq!(farbe_bei(&p, &[(1, 5), (3, 5), (5, 5), (7, 5)]), [0, 0xFF_FFFF, 0, 0xFF_FFFF]);
        // ExtGState: Deckkraft 0,5 beim Füllen, Linienbreite aus /LW
        let p = seite_mit(b"/GS1 gs 1 0 0 rg 0 0 20 10 re f", "<< /ExtGState << /GS1 << /ca 0.5 /LW 3 >> >> >>", &[]);
        let f = farbe_bei(&p, &[(5, 5)])[0];
        assert!(f >> 16 == 255 && (126..=129).contains(&(f >> 8 & 255)), "halb rot: {f:06x}");
        // Strichmuster aus ExtGState /D
        let p = seite_mit(b"/GS1 gs 0 G 0 5 m 20 5 l S", "<< /ExtGState << /GS1 << /D [[2 2] 0] >> >> >>", &[]);
        assert_eq!(farbe_bei(&p, &[(1, 5), (3, 5)]), [0, 0xFF_FFFF]);
    }

    #[test]
    fn bildmasken() {
        let bild = |zusatz: &str, daten: &[u8]| strom(&format!("/Type /XObject /Subtype /Image /Width 2 /Height 1 {zusatz}"), daten);
        let res = "<< /XObject << /Im 5 0 R >> >>";
        // /SMask: links deckend, rechts durchsichtig
        let p = seite_mit(b"q 20 0 0 10 0 0 cm /Im Do Q", res, &[
            bild("/ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask 6 0 R", &[255, 0, 0, 255, 0, 0]),
            bild("/ColorSpace /DeviceGray /BitsPerComponent 8", &[255, 0]),
        ]);
        assert_eq!(farbe_bei(&p, &LINKS_RECHTS), [0xFF_0000, 0xFF_FFFF]);
        // Schablone in der Füllfarbe: 0 = malen
        let p = seite_mit(b"0 1 0 rg q 20 0 0 10 0 0 cm /Im Do Q", res, &[bild("/ImageMask true", &[0x40])]);
        assert_eq!(farbe_bei(&p, &LINKS_RECHTS), [0x00_FF00, 0xFF_FFFF]);
        // /Decode [1 0] kehrt die Schablone um
        let p = seite_mit(b"0 1 0 rg q 20 0 0 10 0 0 cm /Im Do Q", res, &[bild("/ImageMask true /Decode [1 0]", &[0x40])]);
        assert_eq!(farbe_bei(&p, &LINKS_RECHTS), [0xFF_FFFF, 0x00_FF00]);
        // /Mask als Bild (wie MuPDF: Abtastwert 1 = verdeckt)
        let p = seite_mit(b"0 0 1 rg 0 0 20 10 re f q 20 0 0 10 0 0 cm /Im Do Q", res, &[
            bild("/ColorSpace /DeviceRGB /BitsPerComponent 8 /Mask 6 0 R", &[255, 0, 0, 255, 0, 0]),
            bild("/ImageMask true", &[0x40]),
        ]);
        assert_eq!(farbe_bei(&p, &LINKS_RECHTS), [0xFF_0000, 0x00_00FF]);
        // /Mask als Farbschlüssel: Grauwert 10 liegt in [0 50] → durchsichtig
        let p = seite_mit(b"0 0 1 rg 0 0 20 10 re f q 20 0 0 10 0 0 cm /Im Do Q", res, &[bild("/ColorSpace /DeviceGray /BitsPerComponent 8 /Mask [0 50]", &[10, 200])]);
        assert_eq!(farbe_bei(&p, &LINKS_RECHTS), [0x00_00FF, 0xC8_C8C8]);
        // nicht unterstützter Filter: graue Ersatzfläche statt nichts
        let p = seite_mit(b"q 20 0 0 10 0 0 cm /Im Do Q", res, &[bild("/ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /JBIG2Decode", &[0])]);
        assert_eq!(farbe_bei(&p, &[(10, 2)]), [0xE4_E4E4]);
    }

    #[test]
    fn eingebettete_bilder() {
        let p = seite_mit(b"q 20 0 0 10 0 0 cm BI /W 2 /H 1 /CS /RGB /BPC 8 ID \xFF\x00\x00\x00\x00\xFF EI Q 0 g 0 0 1 1 re f", "<< >>", &[]);
        assert_eq!(farbe_bei(&p, &[(5, 5), (15, 5), (0, 9)]), [0xFF_0000, 0x00_00FF, 0]);
        // mit Filter (ASCIIHex) und Indexed-Farbraum in Kurzform
        let p = seite_mit(b"q 20 0 0 10 0 0 cm BI /W 2 /H 1 /CS [/I /RGB 1 <00FF00FFFF00>] /BPC 8 /F /AHx ID 0001> EI Q", "<< >>", &[]);
        assert_eq!(farbe_bei(&p, &LINKS_RECHTS), [0x00_FF00, 0xFF_FF00]);
    }

    #[test]
    fn farbraeume_im_inhalt() {
        // Sonderfarbe mit Typ-2-Funktion nach CMYK: Tinte 1 = Rot
        let res = "<< /ColorSpace << /CS0 [/Separation /Spot /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 1 0] /N 1 >>] /I0 [/Indexed /DeviceRGB 1 <00FF000000FF>] >> >>";
        let p = seite_mit(b"/CS0 cs 1 sc 0 0 10 10 re f /I0 cs 1 sc 10 0 10 10 re f", res, &[]);
        assert_eq!(farbe_bei(&p, &LINKS_RECHTS), [0xFF_0000, 0x00_00FF]);
        // cs setzt die Anfangsfarbe: Sonderfarbe voll, Lab schwarz
        let res = "<< /ColorSpace << /CS0 [/Separation /Spot /DeviceCMYK << /FunctionType 2 /C1 [0 0 1 0] /N 1 >>] /L [/Lab << /WhitePoint [0.9505 1 1.089] >>] >> >>";
        let p = seite_mit(b"/CS0 cs 0 0 10 10 re f /L cs 100 0 0 scn 10 0 10 10 re f", res, &[]);
        let f = farbe_bei(&p, &LINKS_RECHTS);
        assert_eq!(f[0], 0xFF_FF00, "volle Sonderfarbe gelb");
        assert!(f[1] & 0xFF >= 0xFD && f[1] >> 16 >= 0xFD, "Lab L=100 weiss: {:06x}", f[1]);
    }

    #[test]
    fn textarten_und_schrift_aus_grafikzustand() {
        let schrift = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec();
        let dunkel = |p: &Pdf| {
            let (l, _) = seite_zeichnen(p, 0, 1.0, &voll).expect("Seite");
            l.px.iter().filter(|&&c| c & 0xFF_FFFF != 0xFF_FFFF).map(|&c| c & 0xFF_FFFF).collect::<Vec<_>>()
        };
        // Tr 3: unsichtbar
        let p = seite_mit(b"BT /F1 8 Tf 3 Tr 2 2 Td (AB) Tj ET", "<< /Font << /F1 5 0 R >> >>", &[schrift.clone()]);
        assert!(dunkel(&p).is_empty(), "Tr 3 zeichnet nichts");
        // Tr 1: in der Strichfarbe
        let p = seite_mit(b"1 0 0 RG 0 0 1 rg BT /F1 8 Tf 1 Tr 2 2 Td (AB) Tj ET", "<< /Font << /F1 5 0 R >> >>", &[schrift.clone()]);
        let d = dunkel(&p);
        assert!(!d.is_empty() && d.iter().all(|c| c & 0xFF == c >> 8 & 0xFF && c >> 16 == 0xFF), "rot gezogen");
        // Schrift über /ExtGState /Font
        let p = seite_mit(b"BT /GS1 gs 2 2 Td (AB) Tj ET", "<< /ExtGState << /GS1 << /Font [5 0 R 8] >> >> >>", &[schrift]);
        assert!(!dunkel(&p).is_empty(), "Schrift aus dem Grafikzustand");
    }

    /// Review Z1: kaputte bzw. bösartige Dateien enden mit Fehler oder
    /// leerer Stelle, nie mit Absturz, Stapelüberlauf oder endloser Arbeit.
    #[test]
    fn boesartige_dateien() {
        // 100 000 verschachtelte Felder (Stapel)
        let mut tief = b"0 0 1 rg 0 0 20 10 re f ".to_vec();
        tief.extend(std::iter::repeat_n(b'[', 100_000));
        let p = seite_mit(&tief, "<< >>", &[]);
        assert_eq!(farbe_bei(&p, &[(5, 5)]), [0x00_00FF], "Seite bis dahin gezeichnet");
        let mut l = Leser::neu(&tief[24..], 0);
        assert_eq!(l.objekt(), None, "zu tief verschachtelt");
        // /Length zeigt auf das eigene Objekt; zwei Längen zeigen aufeinander
        let p = seite_mit(b"", "<< /XObject << /A 5 0 R /B 6 0 R >> >>", &[
            b"<< /Length 5 0 R >>\nstream\n0 0 1 rg 0 0 20 10 re f\nendstream".to_vec(),
            b"<< /Length 7 0 R >>\nstream\nx\nendstream".to_vec(),
            b"<< /Length 6 0 R >>\nstream\nx\nendstream".to_vec(),
        ]);
        assert!(matches!(p.objekt(5), Obj::Strom(..)));
        assert!(matches!(p.objekt(6), Obj::Strom(..)));
        // Seitenbaum zeigt auf sich selbst (zweimal) – sonst 2^32 Aufrufe
        let d = pdf_bauen(
            &[
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                b"<< /Type /Pages /Kids [2 0 R 2 0 R 3 0 R] /Count 1 /MediaBox [0 0 20 10] >>".to_vec(),
                b"<< /Type /Page /Parent 2 0 R >>".to_vec(),
            ],
            false,
        );
        let t = std::time::Instant::now();
        assert_eq!(Pdf::oeffnen(d).expect("PDF").seiten.len(), 1);
        assert!(t.elapsed().as_secs() < 2, "Seitenbaum ohne Wiederholung");
        // eingebettetes Bild mit riesigen Massen ohne Filter
        let p = seite_mit(b"BI /W 4294967295 /H 4294967295 /BPC 8 /CS /G ID xyz EI 0 0 1 rg 0 0 20 10 re f", "<< >>", &[]);
        let _ = seite_zeichnen(&p, 0, 1.0, &voll).expect("Seite trotz Bild");
        // Prädiktor mit 200 Mio. Spalten: Daten bleiben, kein Speicher
        let pp = Obj::Dict(BTreeMap::from([(b"Predictor".to_vec(), Obj::Zahl(12.0)), (b"Columns".to_vec(), Obj::Zahl(2e8))]));
        assert_eq!(praediktor(vec![1, 2, 3], Some(&pp)), vec![1, 2, 3]);
        // Deflate-Bombe: 1 MB Nullen, Grenze 64 KB
        let bombe = kolibri::kodierer::zlib(&vec![0u8; 1 << 20]);
        assert!(flate(&bombe, 64 << 10).is_err());
        assert_eq!(flate(&bombe, 2 << 20).map(|v| v.len()), Ok(1 << 20));
        // LZW und RunLength halten ihre Grenze
        assert!(lauflaenge(&[129, 7].repeat(10_000), 1000).len() <= 1000 + 128);
        // q ohne Ende
        let mut viele_q = b"q ".repeat(100_000);
        viele_q.extend_from_slice(b"0 0 1 rg 0 0 20 10 re f");
        assert_eq!(farbe_bei(&seite_mit(&viele_q, "<< >>", &[]), &[(5, 5)]), [0x00_00FF]);
    }

    #[test]
    fn querverweis_strom_ohne_breite_wird_abgelehnt() {
        let mut d = b"%PDF-1.5\n".to_vec();
        let x = d.len();
        d.extend_from_slice(b"1 0 obj\n<< /Type /XRef /Size 2000000000 /W [0 0 0] /Length 0 >>\nstream\n\nendstream\nendobj\n");
        d.extend_from_slice(format!("startxref\n{x}\n%%EOF\n").as_bytes());
        let t = std::time::Instant::now();
        assert!(Pdf::oeffnen(d).is_err());
        assert!(t.elapsed().as_secs() < 2);
    }

    /// Formular erbt die Schrift der Seite (gültiges PDF, vorher Absturz).
    #[test]
    fn formular_erbt_schrift() {
        let schrift = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec();
        let form = strom("/Type /XObject /Subtype /Form /BBox [0 0 20 10]", b"BT 2 2 Td (x) Tj ET");
        let p = seite_mit(b"BT /F1 8 Tf ET /Fm Do", "<< /Font << /F1 5 0 R >> /XObject << /Fm 6 0 R >> >>", &[schrift, form]);
        let (_, texte) = seite_zeichnen(&p, 0, 1.0, &voll).expect("Seite");
        assert_eq!(texte.iter().map(|t| t.text.as_str()).collect::<String>(), "x");
    }

    /// Type3: Breiten im Glyphenraum über /FontMatrix.
    #[test]
    fn type3_breiten_mit_fontmatrix() {
        let p = seite_mit(b"", "<< >>", &[b"<< /Type /Font /Subtype /Type3 /FontMatrix [0.01 0 0 0.01 0 0] /FirstChar 65 /LastChar 65 /Widths [50] >>".to_vec()]);
        assert_eq!(Schrift::laden(&p, &p.objekt(5)).breite(65), 500.0);
    }

    /// Z120: Standardschriften ohne /Widths haben ihre eigenen Breiten; nennt
    /// das PDF Breiten, gelten die.
    #[test]
    fn standardschriften_ohne_breiten() {
        let breite = |zusatz: &str, c: char| {
            let p = seite_mit(b"", "<< >>", &[format!("<< /Type /Font /Subtype /Type1 {zusatz} >>").into_bytes()]);
            // WinAnsi: für diese Zeichen gleich Latin-1
            Schrift::laden(&p, &p.objekt(5)).breite(c as u32)
        };
        for (name, w, i, ae) in [("Helvetica", 944.0, 222.0, 667.0), ("Helvetica-Bold", 944.0, 278.0, 722.0), ("Times-Roman", 944.0, 278.0, 722.0), ("Times-Bold", 1000.0, 278.0, 722.0), ("Courier-Oblique", 600.0, 600.0, 600.0)] {
            let s = format!("/BaseFont /{name}");
            assert_eq!((breite(&s, 'W'), breite(&s, 'i'), breite(&s, 'Ä')), (w, i, ae), "{name}");
        }
        assert_eq!(breite("/BaseFont /Helvetica /FirstChar 87 /Widths [700]", 'W'), 700.0);
        assert_eq!(breite("/BaseFont /Helvetica /FirstChar 87 /Widths [700]", 'i'), 500.0);
    }

    /// Z120: Der Buchstabe der geglätteten Schrift steht auf der Grundlinie,
    /// füllt die vorgesehene Breite und bleibt in seiner Zelle.
    #[test]
    fn glatter_ersatz_sitzt_auf_der_grundlinie() {
        for (groesse, breite) in [(12.0, 0.722), (40.0, 0.722), (40.0, 0.5)] {
            let mut l = Leinwand { w: 80, h: 80, px: vec![0xFFFF_FFFF; 6400], px565: Vec::new() };
            let Buchstabe::Glatt(g, grund, em) = systemschrift('H', Schnitt::default(), groesse as f32) else { panic!("glatte Schrift") };
            // Grundlinie bei y = 60, links bei x = 10 (Bild: y nach unten)
            glatt_zeichnen(&mut l, &g, grund, em, &M([groesse, 0.0, 0.0, -groesse, 10.0, 60.0]), breite, 0xFF00_0000);
            let dunkel: Vec<(usize, usize)> = (0..6400).filter(|&i| l.px[i] & 0xFF < 0x80).map(|i| (i % 80, i / 80)).collect();
            let (x0, x1) = (dunkel.iter().map(|p| p.0).min().unwrap(), dunkel.iter().map(|p| p.0).max().unwrap());
            let (y0, y1) = (dunkel.iter().map(|p| p.1).min().unwrap(), dunkel.iter().map(|p| p.1).max().unwrap());
            assert!((58..=60).contains(&y1), "Grundlinie bei Grösse {groesse}: {y1}");
            let versal = (60 - y0) as f64 / groesse;
            assert!((0.62..0.82).contains(&versal), "Versalhöhe {versal}");
            assert!(x0 >= 10 && (x1 as f64) < 10.0 + breite * groesse, "Zelle {x0}..{x1}");
            assert!((x1 - x0) as f64 > breite * groesse * 0.6, "Breite {x0}..{x1}");
        }
    }

    /// TIFF-Prädiktor 2 (8 Bit) und /Decode [1 0] bei JPEG.
    #[test]
    fn tiff_praediktor_und_jpeg_decode() {
        let pp = Obj::Dict(BTreeMap::from([(b"Predictor".to_vec(), Obj::Zahl(2.0)), (b"Columns".to_vec(), Obj::Zahl(3.0))]));
        assert_eq!(praediktor(vec![10, 1, 1, 5, 5, 5], Some(&pp)), vec![10, 11, 12, 5, 10, 15]);
        let jpeg = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/bilder/foto.jpg")).unwrap();
        let bild = |zusatz: &str| strom(&format!("/Type /XObject /Subtype /Image /Width 640 /Height 480 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode {zusatz}"), &jpeg);
        let res = "<< /XObject << /Im 5 0 R >> >>";
        let normal = farbe_bei(&seite_mit(b"q 20 0 0 10 0 0 cm /Im Do Q", res, &[bild("")]), &[(10, 5)])[0];
        let negativ = farbe_bei(&seite_mit(b"q 20 0 0 10 0 0 cm /Im Do Q", res, &[bild("/Decode [1 0 1 0 1 0]")]), &[(10, 5)])[0];
        assert_eq!(negativ, !normal & 0xFF_FFFF, "Decode [1 0] kehrt um");
    }

    /// Y4: echtes PDF (matplotlib, `werkzeuge/test_pdf_y4.py`): Text in
    /// eingebetteter DejaVu Sans (Type0/CIDFontType2, TrueType-Teilmenge)
    /// und ein CCITT-G4-Faxbild aus einem inkrementellen Update. Die
    /// Glyphen kommen aus der Schrift (die Ersatz-Glyphenquelle `voll`
    /// zeichnete volle Kästchen); das Faxbild hat Rahmen und Schrift.
    /// K282: Suche über Textstücke, Zeilen und Gross/klein hinweg
    #[test]
    fn suche_im_text() {
        let p = Pdf::oeffnen(include_bytes!("../tests/pdf/schrift.pdf").to_vec()).expect("schrift.pdf");
        let texte = seitentext(&p, 0);
        let f = fundstellen(&texte, &suchtext("GRÜSSE aus köln"));
        assert_eq!(f.len(), 1);
        let (_, gezeichnet) = seite_zeichnen(&p, 0, 1.0, &voll).expect("Seite");
        let (t, g) = (&texte[f[0][0].0 as usize], &gezeichnet[f[0][0].0 as usize]);
        assert_eq!((texte.len(), t.y as i32), (gezeichnet.len(), g.y as i32), "gleiche Lage wie gezeichnet");
        assert!(t.ende.0 > t.x && t.h > 5.0 && texte.iter().all(|t| t.breiten.len() == t.text.chars().count()));
        assert!(fundstellen(&texte, "gibtesnicht").is_empty() && fundstellen(&texte, "").is_empty() && fundstellen(&[], "a").is_empty());
        let st = |s: &str| TextStueck { text: s.into(), ..Default::default() };
        assert_eq!(fundstellen(&[st("Ab"), st(""), st("c ab"), st("cab")], "abc"), vec![[(0, 0), (2, 0)], [(2, 2), (3, 0)]]);
        // gelb: Blau geht zurück, sonst nichts
        let (mut l, t) = seite_zeichnen(&p, 0, 1.0, &voll).expect("Seite");
        let vorher = l.px.clone();
        markieren(&mut l, &t, &suchtext("Köln"));
        let anders = vorher.iter().zip(&l.px).filter(|(a, b)| a != b).count();
        assert!((50..20_000).contains(&anders) && vorher.iter().zip(&l.px).all(|(a, b)| a >> 8 == b >> 8), "{anders}");
        if std::env::var_os("PDF_TEXT").is_some() {
            let b = Pdf::oeffnen(include_bytes!("../tests/pdf/bericht.pdf").to_vec()).expect("bericht.pdf");
            (0..b.seiten.len()).for_each(|i| println!("{i}: {:?}", seitentext(&b, i).iter().map(|t| t.text.as_str()).collect::<Vec<_>>()));
        }
    }

    #[test]
    fn schrift_pdf_dejavu_und_fax() {
        let p = Pdf::oeffnen(include_bytes!("../tests/pdf/schrift.pdf").to_vec()).expect("schrift.pdf");
        let (l, texte) = seite_zeichnen(&p, 0, 1.0, &voll).expect("Seite");
        if std::env::var_os("PDF_BILD").is_some() {
            crate::bild_schreiben(std::path::Path::new("../target/y4_schrift.png"), &spatz::image::encode_png(l.w, l.h, &l.px));
        }
        // matplotlib setzt mit Unterschneidung in Stücken
        let ganz: String = texte.iter().map(|s| s.text.as_str()).collect();
        assert!(ganz.contains("Grüsse aus Köln, Bäcker, Übermut – äöü ÄÖÜ ß."), "Text mit Umlauten: {ganz}");
        let zaehlen = |x0: usize, y0: usize, x1: usize, y1: usize, f: &dyn Fn(u32, u32, u32) -> bool| {
            let mut n = 0;
            for y in y0..y1 {
                for x in x0..x1 {
                    let c = l.px[y * l.w + x];
                    n += usize::from(f(c >> 16 & 255, c >> 8 & 255, c & 255));
                }
            }
            n as f64 / ((x1 - x0) * (y1 - y0)) as f64
        };
        // Überschrift (blau, 24 pt) über y = 0,92 der Seite: Glyphen, keine Kästchen
        let titel = zaehlen(48, 40, 420, 70, &|r, _, b| b > 100 && r < 100);
        assert!(titel > 0.08 && titel < 0.5, "Überschrift aus Umrissen: Anteil {titel}");
        // Kantenglättung: Zwischentöne an den Glyphenrändern
        assert!(zaehlen(48, 40, 420, 70, &|r, g, b| b > 150 && r > 60 && r < 200 && g > 60) > 0.0, "geglättete Ränder");
        // Faxbild 360×48 pt bei (58, 380): schwarzer Rahmen und Schrift
        let fax = zaehlen(58, 842 - 428, 418, 842 - 380, &|r, g, b| r < 60 && g < 60 && b < 60);
        assert!(fax > 0.1 && fax < 0.7, "Faxbild: Anteil schwarz {fax}");
        assert!(zaehlen(60, 842 - 428 + 1, 416, 842 - 428 + 2, &|r, g, b| r < 90 && g < 90 && b < 90) > 0.9, "unterer Rahmen");
    }

    /// Y4: PDF über 4 MB aus einem kleinen: inkrementelles Update mit 4 MB
    /// Kommentarzeilen und einem Querverweis, der auf den alten zeigt
    pub(crate) fn gross_mit_update(d: &[u8]) -> Vec<u8> {
        let s = d.windows(9).rposition(|w| w == b"startxref").expect("startxref") + 9;
        let alt: String = String::from_utf8_lossy(&d[s..]).split_whitespace().next().expect("Versatz").to_string();
        let mut v = d.to_vec();
        for _ in 0..(4 << 20) / 64 {
            v.extend_from_slice(b"%...............................................................
");
        }
        let x = v.len();
        v.extend_from_slice(format!("xref
0 1
0000000000 65535 f 
trailer
<< /Size 63 /Root 1 0 R /Prev {alt} >>
startxref
{x}
%%EOF
").as_bytes());
        v
    }

    /// Y4: Teil-Lesen liefert dieselben Seiten wie die ganze Datei – auch mit
    /// kaputtem Querverweis (Suche in Stücken) und Objekten hinter einem
    /// 3-MB-Strom; gelesen wird nur ein Teil der Datei.
    #[test]
    fn teil_lesen_wie_ganz() {
        struct Probe(Vec<u8>, std::rc::Rc<std::cell::Cell<usize>>);
        impl Quelle for Probe {
            fn laenge(&self) -> usize {
                self.0.len()
            }
            fn lesen(&self, pos: usize, buf: &mut [u8]) -> usize {
                let n = buf.len().min(self.0.len().saturating_sub(pos));
                buf[..n].copy_from_slice(&self.0[pos..pos + n]);
                self.1.set(self.1.get() + n);
                n
            }
        }
        let gross = |falsch: bool| {
            let inhalt = b"1 0 0 rg 100 100 200 150 re f
BT /F1 24 Tf 72 700 Td (Hallo Welt) Tj ET";
            let fuell: Vec<u8> = (0..3_000_000u32).map(|i| b'a' + (i % 23) as u8).collect();
            pdf_bauen(
                &[
                    b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                    strom("", &fuell),
                    b"<< /Type /Page /Parent 4 0 R /Contents 5 0 R /Resources << /Font << /F1 6 0 R >> >> >>".to_vec(),
                    b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 612 792] >>".to_vec(),
                    strom("", inhalt),
                    b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
                ],
                falsch,
            )
            .into_iter()
            .collect::<Vec<u8>>()
        };
        // Bericht (Querverweis-Strom) mit inkrementellem Update: 4 MB
        // Kommentar, leerer Querverweis mit /Prev (wie der Betrachter-Test)
        let bericht = gross_mit_update(include_bytes!("../tests/pdf/bericht.pdf"));
        let mut faelle = vec![einfach(false), einfach(true), gross(false), gross(true), bericht];
        // Katalog zeigt auf Seiten 4 statt 2 (gross)
        for f in faelle.iter_mut().skip(2).take(2) {
            let i = f.windows(12).position(|w| w == b"/Pages 2 0 R").expect("Katalog");
            f[i + 7] = b'4';
        }
        for (i, d) in faelle.into_iter().enumerate() {
            let ganz = Pdf::oeffnen(d.clone()).expect("ganz");
            let gelesen = std::rc::Rc::new(std::cell::Cell::new(0));
            let laenge = d.len();
            let teil = Pdf::oeffnen_quelle(Box::new(Probe(d, gelesen.clone()))).expect("Teile");
            assert_eq!(teil.seiten.len(), ganz.seiten.len(), "Fall {i}");
            let (a, ta) = seite_zeichnen(&ganz, 0, 0.5, &voll).expect("Seite ganz");
            let (b, tb) = seite_zeichnen(&teil, 0, 0.5, &voll).expect("Seite Teile");
            assert!(a.px == b.px, "Fall {i}: gleiches Bild");
            assert_eq!(ta.len(), tb.len(), "Fall {i}: Text");
            // mit gültigem Querverweis wird der grosse Strom nie gelesen
            if i == 2 {
                assert!(gelesen.get() < laenge / 4, "nur Teile gelesen: {} von {laenge}", gelesen.get());
            }
        }
    }

    #[test]
    fn kaputter_querverweis_wird_gesucht() {
        let p = Pdf::oeffnen(einfach(true)).expect("PDF trotz falschem startxref");
        assert_eq!(p.seiten.len(), 1);
    }

    /// PDF 1.5: Querverweis-Strom (mit PNG-Prädiktor) und Objektstrom,
    /// Inhalt Flate-gepackt; Type0-Schrift mit ToUnicode und /W-Breiten;
    /// Seite um 90° gedreht.
    #[test]
    fn querverweis_strom_objektstrom_und_cid_schrift() {
        let z = kolibri::kodierer::zlib;
        let cmap: &[u8] = b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n1 begincodespacerange <0000> <FFFF> endcodespacerange\n2 beginbfchar <0003> <0048> <0004> <00FC> endbfchar\n1 beginbfrange <0010> <0012> <0061> endbfrange\nendcmap end end";
        let inhalt = z(b"BT /F1 10 Tf 50 50 Td <000300040010001100120003> Tj ET");
        let kat: &[u8] = b"<< /Type /Catalog /Pages 2 0 R >>";
        let seiten: &[u8] = b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 100] >>";
        let seite: &[u8] = b"<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Resources << /Font << /F1 4 0 R >> >> /Rotate 90 >>";
        let schrift: &[u8] = b"<< /Type /Font /Subtype /Type0 /BaseFont /X /Encoding /Identity-H /DescendantFonts [6 0 R] /ToUnicode 7 0 R >>";
        // Objekte 1..4 liegen im Objektstrom (Nr. 8)
        let mut koerper = Vec::new();
        let mut kopf = String::new();
        for (nr, o) in [(1, kat), (2, seiten), (3, seite), (4, schrift)] {
            kopf.push_str(&format!("{nr} {} ", koerper.len()));
            koerper.extend_from_slice(o);
            koerper.push(b' ');
        }
        let mut objstm = kopf.into_bytes();
        let erste = objstm.len();
        objstm.extend_from_slice(&koerper);
        let mut d = b"%PDF-1.5\n".to_vec();
        // je Objekt: (Art, Feld 2, Feld 3) wie im Querverweis-Strom
        let mut orte = [(0u8, 0usize, 0usize); 10];
        let neu = |d: &mut Vec<u8>, orte: &mut [(u8, usize, usize); 10], nr: usize, o: Vec<u8>| {
            orte[nr] = (1, d.len(), 0);
            d.extend_from_slice(format!("{nr} 0 obj\n").as_bytes());
            d.extend_from_slice(&o);
            d.extend_from_slice(b"\nendobj\n");
        };
        neu(&mut d, &mut orte, 5, strom("/Filter /FlateDecode", &inhalt));
        neu(&mut d, &mut orte, 6, b"<< /Type /Font /Subtype /CIDFontType2 /DW 500 /W [3 [600 700] 16 18 400] >>".to_vec());
        neu(&mut d, &mut orte, 7, strom("", cmap));
        neu(&mut d, &mut orte, 8, strom(&format!("/Type /ObjStm /N 4 /First {erste} /Filter /FlateDecode"), &z(&objstm)));
        for (i, nr) in (1..=4).enumerate() {
            orte[nr] = (2, 8, i);
        }
        // Querverweis-Strom (Nr. 9): W [1 4 1], Zeilen mit PNG-Filter „Up“
        let xpos = d.len();
        orte[9] = (1, xpos, 0);
        let mut roh = Vec::new();
        let mut vorige = [0u8; 6];
        for &(a, b, c) in &orte {
            let b = b as u32;
            let zl = [a, (b >> 24) as u8, (b >> 16) as u8, (b >> 8) as u8, b as u8, c as u8];
            roh.push(2);
            for k in 0..6 {
                roh.push(zl[k].wrapping_sub(vorige[k]));
            }
            vorige = zl;
        }
        let xs = strom("/Type /XRef /Size 10 /W [1 4 1] /Root 1 0 R /Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns 6 >>", &z(&roh));
        d.extend_from_slice(b"9 0 obj\n");
        d.extend_from_slice(&xs);
        d.extend_from_slice(format!("\nendobj\nstartxref\n{xpos}\n%%EOF\n").as_bytes());

        let p = Pdf::oeffnen(d).expect("PDF 1.5");
        assert_eq!(p.seiten.len(), 1);
        assert_eq!(p.seiten[0].drehung, 90);
        let (l, texte) = seite_zeichnen(&p, 0, 2.0, &voll).expect("Seite");
        // gedreht: quer → hochkant
        assert_eq!((l.w, l.h), (200, 400));
        let text: String = texte.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(text, "HüabcH");
        let s = Schrift::laden(&p, &p.objekt(4));
        assert_eq!((s.breite(3), s.breite(4), s.breite(17), s.breite(99)), (600.0, 700.0, 400.0, 500.0));
    }

    #[test]
    fn filter_und_praediktor() {
        assert_eq!(ascii_hex(b"48 61 6C6C6F>"), b"Hallo");
        assert_eq!(ascii85(b"87cURD]i,\"Ebo80~>", usize::MAX), b"Hello World!");
        // PNG „Sub“ über zwei Spalten
        let p = Obj::Dict(BTreeMap::from([(b"Predictor".to_vec(), Obj::Zahl(12.0)), (b"Columns".to_vec(), Obj::Zahl(2.0))]));
        assert_eq!(praediktor(vec![1, 5, 3], Some(&p)), vec![5, 8]);
    }

    #[test]
    fn leser_texte_und_verweise() {
        let mut l = Leser::neu(b"(a\\(b\\)c\\101) /Na#20me 3 0 R [1 2.5 -3] << /K (v) >>", 0);
        assert_eq!(l.objekt(), Some(Obj::Text(b"a(b)cA".to_vec())));
        assert_eq!(l.objekt(), Some(Obj::Name(b"Na me".to_vec())));
        assert_eq!(l.objekt(), Some(Obj::Ref(3, 0)));
        assert_eq!(l.objekt(), Some(Obj::Feld(vec![Obj::Zahl(1.0), Obj::Zahl(2.5), Obj::Zahl(-3.0)])));
        assert!(matches!(l.objekt(), Some(Obj::Dict(_))));
    }

    // ------------------------------------------------ Z20: Grenzen, Querverweise

    #[test]
    fn z20_zeitgrenze_und_operatorgrenze_kuerzen() {
        // 100 000 ganzseitige Füllungen bei 800×400 Bildpunkten
        let p = seite_mit(&b"0 0 20 10 re f\n".repeat(100_000), "<< >>", &[]);
        let t0 = std::time::Instant::now();
        let (l, _, gekuerzt) = seite_zeichnen_frist(&p, 0, 40.0, &voll, 50).expect("Seite");
        assert!(gekuerzt, "Zeitgrenze meldet die gekürzte Seite");
        assert!(t0.elapsed().as_secs() < 5, "Zeitgrenze greift: {:?}", t0.elapsed());
        assert_eq!(l.px[200 * l.w + 400] & 0xFF_FFFF, 0, "was fertig ist, wird gezeigt");
        // mehr als MAX_OPS Operatoren: ebenfalls gekürzt; eine kurze Seite nicht
        let p = seite_mit(&b"n\n".repeat(MAX_OPS as usize + 10), "<< >>", &[]);
        assert!(seite_zeichnen_voll(&p, 0, 1.0, &voll).expect("Seite").2, "Operatorgrenze");
        let p = seite_mit(b"0 0 20 10 re f", "<< >>", &[]);
        assert!(!seite_zeichnen_voll(&p, 0, 1.0, &voll).expect("Seite").2, "ganze Seite");
    }

    #[test]
    fn z20_formular_ruft_sich_selbst_nur_einmal() {
        let form = strom(
            "/Type /XObject /Subtype /Form /BBox [0 0 20 10] /Resources << /XObject << /F 5 0 R >> /ExtGState << /G << /ca 0.5 >> >> >>",
            b"/G gs 1 0 0 rg 0 0 20 10 re f /F Do /F Do",
        );
        let p = seite_mit(b"/F Do", "<< /XObject << /F 5 0 R >> >>", &[form]);
        let f = farbe_bei(&p, &[(5, 5)])[0];
        assert!((f >> 8) & 0xFF > 100, "halb deckendes Rot nur einmal: {f:06x}");
    }

    #[test]
    fn z20_s_und_b_schliessen_den_pfad() {
        let dunkel = |inhalt: &[u8]| farbe_bei(&seite_mit(inhalt, "<< >>", &[]), &[(10, 5)])[0] & 0xFF < 0x60;
        assert!(!dunkel(b"0 G 2 w 2 2 m 18 2 l 18 8 l S"), "S lässt den Pfad offen");
        assert!(dunkel(b"0 G 2 w 2 2 m 18 2 l 18 8 l s"), "s zieht die letzte Kante");
        assert!(!dunkel(b"0 G 1 g 2 w 2 2 m 18 2 l 18 8 l B"), "B lässt offen");
        assert!(dunkel(b"0 G 1 g 2 w 2 2 m 18 2 l 18 8 l b"), "b schliesst");
        assert!(dunkel(b"0 G 1 g 2 w 2 2 m 18 2 l 18 8 l b*"), "b* schliesst");
    }

    #[test]
    fn z20_filter_und_felder_begrenzt() {
        assert_eq!(ascii85(b"<~87cURD]i,\"Ebo80~>", usize::MAX), b"Hello World!", "Vorspann <~");
        assert!(ascii85(&[b'z'; 10_000], 100).len() <= 104, "Ausgabe begrenzt");
        let mut d = b"[".to_vec();
        d.extend_from_slice(&b"0 ".repeat(MAX_FELD + 10_000));
        d.extend_from_slice(b"] 7");
        let mut l = Leser::neu(&d, 0);
        match l.objekt() {
            Some(Obj::Feld(f)) => assert_eq!(f.len(), MAX_FELD),
            o => panic!("Feld erwartet: {o:?}"),
        }
        assert_eq!(l.objekt(), Some(Obj::Zahl(7.0)), "der Rest des Felds ist gelesen");
    }

    #[test]
    fn z20_falsche_querverweise_werden_neu_aufgebaut() {
        let o = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 20 10] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_vec(),
            strom("", b"1 0 0 rg 0 0 20 10 re f"),
        ];
        let gut = pdf_bauen(&o, false);
        let i = gut.windows(9).position(|w| w == b"xref\n0 5\n").expect("xref");
        // Abschnitt beginnt bei 1 statt 0: jede Nummer zeigt auf das Objekt davor
        let mut d = gut.clone();
        d[i + 5] = b'1';
        let p = Pdf::oeffnen(d).expect("öffnet über die Objekte selbst");
        assert_eq!(farbe_bei(&p, &[(5, 5)]), [0xFF_0000], "verschobene Nummern");
        // Einträge von Seite (3) und Inhalt (4) vertauscht: ohne Prüfung der
        // Nummer gälte der Inhaltsstrom als Seite (leere weisse Seite)
        let mut d = gut.clone();
        let (a, b) = (i + 9 + 60, i + 9 + 80);
        let (e3, e4) = (d[a..a + 20].to_vec(), d[b..b + 20].to_vec());
        d[a..a + 20].copy_from_slice(&e4);
        d[b..b + 20].copy_from_slice(&e3);
        let p = Pdf::oeffnen(d).expect("öffnet über die Objekte selbst");
        assert_eq!(farbe_bei(&p, &[(5, 5)]), [0xFF_0000], "vertauschte Einträge");
    }

    #[test]
    fn z20_seitenbaum_grenzen() {
        // Kasten ohne Fläche zählt nicht: der geerbte gilt
        let o = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 20 10] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [5 5 5 5] /Contents 4 0 R >>".to_vec(),
            strom("", b""),
        ];
        let p = Pdf::oeffnen(pdf_bauen(&o, false)).expect("PDF");
        assert_eq!(p.seiten[0].kasten, [0.0, 0.0, 20.0, 10.0]);
        // mehr als MAX_SEITEN Seiten: gekürzt und gemeldet
        let n = MAX_SEITEN + 50;
        let kinder: String = (0..n).map(|i| format!("{} 0 R ", i + 3)).collect();
        let mut o = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            format!("<< /Type /Pages /Kids [{kinder}] /Count {n} /MediaBox [0 0 20 10] >>").into_bytes(),
        ];
        o.extend((0..n).map(|_| b"<< /Type /Page /Parent 2 0 R >>".to_vec()));
        let p = Pdf::oeffnen(pdf_bauen(&o, false)).expect("PDF");
        assert_eq!(p.seiten.len(), MAX_SEITEN);
        assert!(p.seiten_gekuerzt);
        assert!(!seite_mit(b"", "<< >>", &[]).seiten_gekuerzt);
    }
}
