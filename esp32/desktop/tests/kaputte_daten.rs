//! Alles, was fremde Daten liest, mit zufällig beschädigten Vorlagen füttern:
//! Bytes kippen, kürzen, Längenfelder auf die Grenzen setzen. Kein Leser darf
//! abstürzen, hängen oder wegen eines Längenfelds den Speicher des Geräts
//! verlangen. Feste Saat; `ZUFALL_SEK` (je Leser, sonst 1) und `ZUFALL_SAAT`
//! für längere Läufe. Auch mit `--target i686-pc-windows-msvc` (das Gerät hat
//! 32 Bit) und mit `CARGO_PROFILE_DEV_OVERFLOW_CHECKS=false`: Am Gerät laufen
//! Zahlen still über, und erst die Folgen davon wären ein Absturz.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, Once};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

// ------------------------------------------------ Speicher je Faden zählen

struct Zaehler;

thread_local! {
    static BELEGT: Cell<isize> = const { Cell::new(0) };
    static SPITZE: Cell<isize> = const { Cell::new(0) };
    static GROESSTER: Cell<usize> = const { Cell::new(0) };
}

fn dazu(n: isize) {
    let _ = BELEGT.try_with(|b| {
        b.set(b.get() + n);
        let _ = SPITZE.try_with(|s| s.set(s.get().max(b.get())));
    });
    if n > 0 {
        let _ = GROESSTER.try_with(|g| g.set(g.get().max(n as usize)));
    }
}

// SAFETY: reicht alles an `System` weiter.
unsafe impl GlobalAlloc for Zaehler {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        dazu(l.size() as isize);
        // (so viel hat kein Gerät: wie dort ablehnen)
        if l.size() > 256 << 20 {
            return core::ptr::null_mut();
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        dazu(l.size() as isize);
        if l.size() > 256 << 20 {
            return core::ptr::null_mut();
        }
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        dazu(-(l.size() as isize));
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, neu: usize) -> *mut u8 {
        dazu(neu as isize - l.size() as isize);
        let _ = GROESSTER.try_with(|g| g.set(g.get().max(neu)));
        if neu > 256 << 20 {
            return core::ptr::null_mut();
        }
        unsafe { System.realloc(p, l, neu) }
    }
}

#[global_allocator]
static A: Zaehler = Zaehler;

// ------------------------------------------------ Zufall

struct Zufall(u64);

impl Zufall {
    fn roh(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn bis(&mut self, n: usize) -> usize {
        (self.roh() >> 11) as usize % n.max(1)
    }
}

/// `d` an ein paar Stellen beschädigen.
fn beschaedigen(z: &mut Zufall, d: &mut Vec<u8>, text: bool) {
    for _ in 0..1 + z.bis(4) {
        if d.is_empty() {
            return;
        }
        // Köpfe stehen vorn: jede zweite Stelle in den ersten 600 Bytes
        let n = d.len();
        let i = if z.bis(2) == 0 { z.bis(n.min(600)) } else { z.bis(n) };
        match z.bis(9) {
            0 | 1 => d[i] ^= 1 << z.bis(8),
            2 => d[i] = z.roh() as u8,
            3 => d[i] = [0, 1, 0x7F, 0x80, 0xFF][z.bis(5)],
            4 | 5 => {
                // Längenfeld
                let werte = [0u32, 1, 2, 3, 7, 0x7FFF, 0x8000, 0xFFFF, 0x1_0000, 0x00FF_FFFF, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFF0, 0xFFFF_FFFC, 0xFFFF_FFFF];
                let w = werte[z.bis(werte.len())];
                let b = 1 + z.bis(4);
                let roh = if z.bis(2) == 0 { w.to_le_bytes() } else { w.rotate_left(8 * (4 - b as u32)).to_be_bytes() };
                for (k, &x) in roh.iter().take(b).enumerate() {
                    if let Some(p) = d.get_mut(i + k) {
                        *p = x;
                    }
                }
            }
            6 => d.truncate(i),
            7 => {
                let k = (1 + z.bis(64)).min(n - i);
                if z.bis(2) == 0 {
                    d.drain(i..i + k);
                } else {
                    let s = d[i..i + k].to_vec();
                    let o = z.bis(n);
                    d.splice(o..o, s);
                }
            }
            _ if text => {
                // eine Zahl im Text riesig machen
                if let Some(o) = d[i..].iter().position(u8::is_ascii_digit) {
                    let zahlen: [&[u8]; 8] = [b"4294967295", b"2147483648", b"-1", b"99999999999999999999", b"0", b"1e308", b"65536", b"-2147483648"];
                    let w = zahlen[z.bis(8)];
                    let ende = i + o + d[i + o..].iter().take_while(|b| b.is_ascii_digit()).count();
                    d.splice(i + o..ende, w.iter().copied());
                }
            }
            _ => {
                let k = (1 + z.bis(16)).min(n - i);
                let w = [0, 0xFF][z.bis(2)];
                d[i..i + k].fill(w);
            }
        }
    }
}

// ------------------------------------------------ Lauf

thread_local! {
    static STELLE: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Je Leser: Beginn des laufenden Falls (ms), 0 = keiner.
static BEGINN: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
/// Der laufende Fall, zum Ablegen, wenn er hängt.
static LAUFEND: [Mutex<(&str, Vec<u8>)>; 64] = [const { Mutex::new(("", Vec::new())) }; 64];
static NUMMER: AtomicU64 = AtomicU64::new(0);

fn uhr() -> u64 {
    static NULL: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    NULL.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

fn ablage(name: &str, was: &str, d: &[u8]) -> String {
    let p = std::env::temp_dir().join(format!("kaputt_{name}_{was}_{}.bin", std::process::id()));
    let _ = std::fs::write(&p, d);
    p.display().to_string()
}

/// So viel Speicher darf ein Leser höchstens auf einmal belegen.
const MB: isize = 1 << 20;

/// `leser` mit beschädigten Fassungen der `vorlagen` rufen. `grenze`:
/// höchstens so viel Speicher (ohne die Datei selbst).
fn pruefen(name: &'static str, text: bool, grenze: isize, vorlagen: &[Vec<u8>], mut leser: impl FnMut(&[u8])) {
    static EINMAL: Once = Once::new();
    EINMAL.call_once(|| {
        std::panic::set_hook(Box::new(|i| {
            let ort = i.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
            STELLE.with(|s| *s.borrow_mut() = format!("{ort}: {i}"));
        }));
        // hängt einer, sagt es dieser Faden
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(Duration::from_millis(500));
                for (b, d) in BEGINN.iter().zip(&LAUFEND) {
                    let t = b.load(Relaxed);
                    if t != 0 && uhr() > t + 60_000 {
                        let d = d.lock().unwrap();
                        eprintln!("panicked: {} hängt: {}", d.0, ablage(d.0, "haengt", &d.1));
                        std::process::exit(101);
                    }
                }
            }
        });
    });
    let sek: f64 = std::env::var("ZUFALL_SEK").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let saat: u64 = std::env::var("ZUFALL_SAAT").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let nr = NUMMER.fetch_add(1, Relaxed) as usize % BEGINN.len();
    let mut z = Zufall(name.bytes().fold(saat.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1, |s, b| s.wrapping_mul(0x100_0000_01B3) ^ u64::from(b)) | 1);
    let mut funde: Vec<(String, String)> = Vec::new();
    let (mut laeufe, mut spitze, mut laengster) = (0u32, 0isize, 0f64);
    let t0 = Instant::now();
    // (die heilen zuerst)
    while (laeufe as usize) < vorlagen.len() || t0.elapsed().as_secs_f64() < sek {
        let i = if (laeufe as usize) < vorlagen.len() { laeufe as usize } else { z.bis(vorlagen.len()) };
        let mut d = vorlagen[i].clone();
        if laeufe as usize >= vorlagen.len() {
            beschaedigen(&mut z, &mut d, text);
        }
        laeufe += 1;
        BEGINN[nr].store(uhr(), Relaxed);
        *LAUFEND[nr].lock().unwrap() = (name, d.clone());
        let davor = BELEGT.get();
        SPITZE.set(davor);
        GROESSTER.set(0);
        let t = Instant::now();
        let r = catch_unwind(AssertUnwindSafe(|| leser(&d)));
        let dauer = t.elapsed().as_secs_f64();
        BEGINN[nr].store(0, Relaxed);
        let (hoch, stueck) = (SPITZE.get() - davor, GROESSTER.get());
        spitze = spitze.max(hoch);
        let mut fund = |kurz: String, was: &str| {
            if !funde.iter().any(|f| f.0 == kurz) && funde.len() < 12 {
                let p = ablage(name, &format!("{was}{}", funde.len()), &d);
                funde.push((kurz, p));
            }
        };
        if r.is_err() {
            fund(STELLE.with(|s| s.borrow().clone()), "absturz");
        }
        if hoch > grenze {
            fund(format!("Speicher über {} KB, grösstes Stück {} KB", grenze / 1024, stueck / 1024).split(", gr").next().unwrap_or("").to_string(), "speicher");
        }
        if dauer > laengster {
            laengster = dauer;
            if dauer > 3.0 {
                fund("dauert über 3 s".into(), "langsam");
            }
        }
    }
    eprintln!("{name}: {laeufe} Läufe, Spitze {} KB, längster {:.0} ms", spitze / 1024, laengster * 1000.0);
    for (was, datei) in &funde {
        eprintln!("{name}: FUND {was} ({datei})");
    }
    assert!(funde.is_empty(), "{name}: {} Funde", funde.len());
}

fn datei(p: &str) -> Vec<u8> {
    let q = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(p);
    std::fs::read(&q).unwrap_or_else(|e| panic!("{}: {e}", q.display()))
}

fn dateien(ordner: &str, endung: &str) -> Vec<Vec<u8>> {
    let q = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(ordner);
    let mut v: Vec<_> = std::fs::read_dir(&q).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == endung)).collect();
    v.sort();
    v.iter().map(|p| std::fs::read(p).unwrap()).filter(|d| d.len() < 600_000).collect()
}

/// Liest wie aus einer Datei.
fn aus(d: &[u8]) -> impl FnMut(u64, &mut [u8]) -> usize + '_ {
    |ab, puf| {
        let r = usize::try_from(ab).ok().and_then(|ab| d.get(ab..)).unwrap_or_default();
        let n = r.len().min(puf.len());
        puf[..n].copy_from_slice(&r[..n]);
        n
    }
}

// ------------------------------------------------ Bilder

fn crc32(d: &[u8]) -> u32 {
    !d.iter().fold(!0u32, |c, &b| (0..8).fold(c ^ u32::from(b), |c, _| if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 }))
}

/// Prüfsummen der PNG-Stücke richten: Sonst hört der Leser gleich auf.
fn png_richten(d: &[u8]) -> Vec<u8> {
    let mut d = d.to_vec();
    let mut i = 8;
    while let Some(k) = d.get(i..i + 4) {
        let n = u32::from_be_bytes([k[0], k[1], k[2], k[3]]) as usize;
        let Some(ende) = i.checked_add(8).and_then(|e| e.checked_add(n)).filter(|&e| e <= d.len().saturating_sub(4)) else { break };
        let c = crc32(&d[i + 4..ende]).to_be_bytes();
        d[ende..ende + 4].copy_from_slice(&c);
        i = ende + 4;
    }
    d
}

/// Wie Bildbetrachter und Vorschau: höchstens 1 MP in 2 MB.
fn bild_lesen(d: &[u8]) {
    use kolibri::dekoder::*;
    let _ = masse(d);
    if let Some(v) = exif_vorschau(d) {
        let _ = jpeg_klein(v, (64, 64), 1 << 20);
    }
    let _ = jpeg_ausrichtung(d);
    let _ = jpeg_klein(d, (64, 64), 2 << 20);
    if let Ok(v) = verkleinert(aus(d), 1 << 20, 2 << 20) {
        assert_eq!(v.bild.px.len(), v.bild.w as usize * v.bild.h as usize);
    }
}

#[test]
fn bilder_jpeg() {
    let mut v = dateien("kolibri/tests/bilder", "jpg");
    v.push(datei("desktop/tests/daten/exif_512.jpg"));
    v.push(datei("desktop/tests/bilder/progressiv.jpg"));
    pruefen("jpeg", false, 3 * MB, &v, bild_lesen);
}

#[test]
fn bilder_png() {
    let mut v = dateien("kolibri/tests/bilder", "png");
    v.push(datei("desktop/tests/bilder/transparent.png"));
    pruefen("png", false, 3 * MB, &v, |d| {
        bild_lesen(d);
        bild_lesen(&png_richten(d));
    });
}

/// Ganz im Speicher (GIF, BMP, Bilder der Programme): Der Aufrufer prüft
/// vorher die Masse, hier darum nur Bilder bis 512 × 512.
#[test]
fn bilder_ganz() {
    let mut v = Vec::new();
    for e in ["png", "jpg", "gif", "bmp"] {
        v.extend(dateien("kolibri/tests/bilder", e));
        v.extend(dateien("desktop/tests/bilder", e));
    }
    v.retain(|d| d.len() < 60_000);
    pruefen("bild_ganz", false, 24 * MB, &v, |d| {
        let d = if d.starts_with(b"\x89PNG") { png_richten(d) } else { d.to_vec() };
        if kolibri::dekoder::masse(&d).is_none_or(|(w, h)| u64::from(w) * u64::from(h) <= 512 * 512) {
            if let Ok((_, b)) = kolibri::dekoder::dekodieren(&d) {
                for b in b {
                    assert_eq!(b.px.len(), b.w as usize * b.h as usize);
                }
            }
        }
    });
}

// ------------------------------------------------ PDF

#[test]
fn pdf() {
    let v = dateien("desktop/tests/pdf", "pdf");
    pruefen("pdf", true, 24 * MB, &v, pdf_lesen);
}

fn pdf_lesen(d: &[u8]) {
    let Ok(p) = desktop::pdf::Pdf::oeffnen(d.to_vec()) else { return };
    for i in 0..p.seiten.len().min(2) {
        let _ = desktop::pdf::seite_masse(&p, i, 1.0);
        let _ = desktop::pdf::seite_zeichnen(&p, i, 0.5, &desktop::pdf::systemschrift);
    }
}

/// Ströme eines PDF: (Anfang des Verzeichnisses, seine Länge, Inhalt ausgepackt,
/// Ende des Stroms).
fn stroeme(d: &[u8]) -> Vec<(usize, usize, Vec<u8>, usize)> {
    let finde = |ab: usize, was: &[u8]| d[ab..].windows(was.len()).position(|w| w == was).map(|i| i + ab);
    let (mut v, mut ab) = (Vec::new(), 0);
    while let Some(s) = finde(ab, b"stream") {
        let Some(ende) = finde(s, b"endstream") else { break };
        let kopf = d[ab..s].windows(2).position(|w| w == b"<<").map_or(s, |i| ab + i);
        let mut inhalt = s + 6;
        while matches!(d[inhalt], b'\r' | b'\n') {
            inhalt += 1;
        }
        let k = &d[kopf..s];
        let hat = |t: &[u8]| k.windows(t.len()).any(|w| w == t);
        if hat(b"/FlateDecode")
            && !hat(b"/Predictor")
            && !hat(b"/XRef")
            && let Ok(e) = kolibri::dekoder::inflate_max(&d[inhalt + 2..ende], ende - inhalt, 4 << 20)
        {
            v.push((kopf, s - kopf, e, ende));
        }
        ab = ende + 9;
    }
    v
}

/// Dasselbe PDF mit ausgepackten Strömen: So trifft der Zufall Seiteninhalt
/// und Schriften statt nur die Prüfsumme davor.
fn ausgepackt(d: &[u8]) -> Vec<u8> {
    let (mut aus, mut ab) = (Vec::new(), 0);
    for (kopf, n, inhalt, ende) in stroeme(d) {
        aus.extend(&d[ab..kopf]);
        let k = String::from_utf8_lossy(&d[kopf..kopf + n]).replace("/FlateDecode", "").replace("/Filter", "/X []").replace("/Length ", &format!("/Length {} /Y ", inhalt.len()));
        aus.extend(k.bytes());
        aus.extend(b"stream\n");
        aus.extend(inhalt);
        aus.push(b'\n');
        ab = ende;
    }
    aus.extend(&d[ab..]);
    aus
}

fn pdf_vorlagen() -> Vec<Vec<u8>> {
    ["bericht", "diagramm", "schrift", "quickstart"].iter().map(|n| datei(&format!("desktop/tests/pdf/{n}.pdf"))).collect()
}

#[test]
fn pdf_ausgepackt() {
    let v: Vec<_> = pdf_vorlagen().iter().map(|d| ausgepackt(d)).filter(|d| desktop::pdf::Pdf::oeffnen(d.clone()).is_ok_and(|p| !p.seiten.is_empty())).collect();
    assert!(v.len() >= 3, "{}", v.len());
    // (ein Bild darf 16 Millionen Punkte haben; am Gerät prüft `speicher_reicht`
    // vorher den freien Speicher, hier gibt es keinen eigenen Heap)
    pruefen("pdf_ausgepackt", true, 100 * MB, &v, pdf_lesen);
}

/// (im Programm nicht öffentlich)
#[path = "../src/pdf_schrift.rs"]
#[allow(dead_code)]
mod schrift;

#[test]
fn pdf_schriften() {
    use schrift::{Format, Programm};
    let mut v: Vec<Vec<u8>> = pdf_vorlagen().iter().flat_map(|d| stroeme(d)).map(|s| s.2).filter(|d| d.starts_with(&[0, 1, 0, 0]) || d.starts_with(b"true") || d.starts_with(&[1, 0, 4]) || d.starts_with(b"%!")).collect();
    v.sort();
    v.dedup();
    let arten = [v.iter().any(|d| d[0] == 0), v.iter().any(|d| d[0] == 1), v.iter().any(|d| d[0] == b'%')];
    eprintln!("Schriften: {} (TrueType, CFF, Type 1: {arten:?})", v.len());
    assert!(!v.is_empty());
    pruefen("pdf_schrift", false, 8 * MB, &v, |d| {
        let klar = d.windows(5).position(|w| w == b"eexec").map_or(d.len(), |i| i + 6);
        let art = match d.first() {
            Some(b'%') => Format::Type1(klar, d.len().saturating_sub(klar)),
            Some(1) => Format::Cff,
            _ => Format::TrueType,
        };
        let Some(p) = Programm::laden(art, d.to_vec()) else { return };
        let _ = (p.nach_name(b"A"), p.nach_zeichen('A'), p.nach_code(65), p.nach_cid(40));
        for g in (0..60).chain([p.anzahl().wrapping_sub(1), 65_535, u32::MAX]) {
            let _ = p.umriss(g);
        }
    });
}

/// (im Programm nicht öffentlich)
#[path = "../src/pdf_ccitt.rs"]
mod ccitt;

#[test]
fn pdf_fax() {
    let v = dateien("desktop/tests/pdf", "bin");
    let mut z = Zufall(77);
    pruefen("pdf_fax", false, 8 * MB, &v, |d| {
        let p = ccitt::Parameter {
            k: [-1, 0, 4][z.bis(3)],
            spalten: [1, 8, 64, 1728, 40_000][z.bis(5)],
            zeilen: [0, 1, 200, 60_000][z.bis(4)],
            byte_ausgerichtet: z.bis(2) == 0,
            schwarz_ist_1: z.bis(2) == 0,
        };
        assert!(ccitt::dekodieren(d, &p, 4 << 20).len() <= 4 << 20);
    });
}

// ------------------------------------------------ Musik

fn auslesen(mut lesen: impl FnMut(&mut [i16]) -> usize) {
    let mut pcm = vec![0i16; nanomp3::MAX_SAMPLES_PER_FRAME.max(4096)];
    // (hört eine kurze Datei nie auf?)
    for i in 0.. {
        assert!(i < 200_000, "endet nicht");
        if lesen(&mut pcm) == 0 {
            break;
        }
    }
}

#[test]
fn musik_mp3() {
    let v = dateien("desktop/tests/daten", "mp3").into_iter().map(|d| d[..d.len().min(60_000)].to_vec()).collect::<Vec<_>>();
    pruefen("mp3", false, 2 * MB, &v, |d| {
        let _ = desktop::musik::laenge_geschaetzt(d, d.len() as u64);
        let k = desktop::spulen::Mp3Karte::neu(d, 0, d.len() as u64);
        if let Ok(mut l) = nanomp3::Reader::<_, i16>::with_options(Cursor::new(d), nanomp3::Options::default().skip_scan(true)) {
            let _ = l.seek_to_byte(k.stelle(0.3));
            auslesen(|p| l.read(p).unwrap_or(0));
        }
    });
}

#[test]
fn musik_wav() {
    let mut w = b"RIFF\x24\x10\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x44\xAC\0\0\x10\xB1\x02\0\x04\0\x10\0LIST\x04\0\0\0abcddata\0\x10\0\0".to_vec();
    w.extend((0..4096).map(|i| i as u8));
    pruefen("wav", false, MB, &[w], |d| {
        if let Ok(mut l) = desktop::musik::WavLeser::neu(Cursor::new(d)) {
            auslesen(|p| l.lesen(p));
        }
        if let Ok(mut l) = desktop::musik::WavLeser::neu(Cursor::new(d)).and_then(|l| l.begrenzen().map_err(|e| e.to_string())) {
            for s in [0, 1, 1000, u32::MAX] {
                l.springen(s);
                auslesen(|p| l.lesen(p));
            }
        }
    });
}

#[test]
fn musik_midi() {
    pruefen("midi", false, 4 * MB, &[datei("desktop/tests/daten/Testmelodie.mid")], |d| {
        if let Ok(mut l) = desktop::midi::MidiLeser::neu(d) {
            let s = l.sekunden();
            let mut pcm = vec![0i16; 4096];
            for i in [0, s / 2, s, u32::MAX] {
                l.springen(i);
                for _ in 0..20 {
                    l.lesen(&mut pcm);
                }
            }
        }
    });
}

#[test]
fn musik_aac() {
    let mut v = dateien("desktop/tests/daten", "aac");
    v.push(datei("desktop/tests/daten/aac_mono.m4a"));
    v.push(datei("desktop/tests/daten/aac_mono.m4a"));
    pruefen("aac", false, 2 * MB, &v, |d| {
        if let Ok(mut l) = desktop::aacdatei::AacLeser::neu(Cursor::new(d), d.len() as u64) {
            for s in [0, l.sekunden / 2, u32::MAX] {
                let _ = l.springen(s);
                let mut n = 0;
                auslesen(|p| {
                    n += 1;
                    if n > 400 { 0 } else { l.lesen(p) }
                });
            }
        }
    });
}

#[test]
fn musik_ogg() {
    let d = datei("desktop/tests/daten/cc0_daring_heart.ogg");
    pruefen("ogg", false, 2 * MB, &[d[..d.len().min(60_000)].to_vec()], |d| {
        let g = d.len() as u64;
        let ende = desktop::spulen::ogg_ende(&mut aus(d), g).unwrap_or(0);
        let null = desktop::spulen::ogg_null(&mut aus(d), g);
        if let Ok(mut l) = desktop::ogg::OggLeser::neu(Cursor::new(d)) {
            auslesen(|p| l.lesen(p));
            let ziel = null + ende / 2;
            let _ = l.springen(desktop::spulen::ogg_stelle(&mut aus(d), g, ziel), ziel);
        }
    });
}

#[test]
fn musik_angaben() {
    // ID3 mit Texten, Bild und den Merkern für „Unsynchronisation“
    let rahmen = |v: u8, id: &[u8], d: &[u8]| -> Vec<u8> {
        let n = d.len() as u32;
        match v {
            2 => [id, &n.to_be_bytes()[1..], d].concat(),
            _ => [id, &n.to_be_bytes(), &[0, 0], d].concat(),
        }
    };
    let bild = datei("kolibri/tests/bilder/jpg_420.jpg");
    let mut v = Vec::new();
    for (version, merker) in [(2, 0), (3, 0), (3, 0x80), (3, 0x40), (4, 0), (4, 0x80), (4, 0x40)] {
        let ids: [&[u8]; 4] = if version == 2 { [b"TT2", b"TP1", b"TAL", b"PIC"] } else { [b"TIT2", b"TPE1", b"TALB", b"APIC"] };
        let vorn: &[u8] = if version == 2 { b"\0JPG\x03x\0" } else { b"\0image/jpeg\0\x03x\0" };
        let mut b = if merker == 0x40 { vec![0, 0, 0, 6, 0, 0, 0, 0, 0, 0] } else { Vec::new() };
        b.extend(rahmen(version, ids[0], b"\x03Titel \xC3\xBC"));
        b.extend(rahmen(version, ids[1], b"\x01\xFF\xFEK\0u\0n\0s\0t\0"));
        b.extend(rahmen(version, ids[2], b"\0Album"));
        b.extend(rahmen(version, ids[3], &[vorn, &bild].concat()));
        b.extend([0; 40]);
        let n = b.len() as u32;
        let sieben = [n >> 21 & 127, n >> 14 & 127, n >> 7 & 127, n & 127].map(|x| x as u8);
        v.push([b"ID3", &[version, 0, merker][..], &sieben, &b, &[0xFF, 0xFB, 0x90, 0, 1, 2, 3]].concat());
    }
    v.push(datei("desktop/tests/daten/cc0_daring_heart.ogg"));
    pruefen("angaben", false, MB, &v, |d| {
        for bild in [false, true] {
            let a = desktop::musikinfo::angaben(&mut aus(d), d.len() as u64, bild);
            assert!(a.titel.len() < 8192);
        }
    });
}

// ------------------------------------------------ Texte aus dem Netz

fn t(d: &[u8]) -> String {
    String::from_utf8_lossy(d).into_owned()
}

#[test]
fn netz_wetter() {
    let v = [
        br#"{"latitude":47.0,"longitude":8.0,"current":{"time":"2026-12-22T10:15","temperature_2m":-3.4,"relative_humidity_2m":80,"weather_code":71,"wind_speed_10m":12.5,"is_day":1},"daily":{"time":["2026-12-22","2026-12-23"],"weather_code":[71,3],"temperature_2m_max":[1.5,2],"temperature_2m_min":[-5,null]},"hourly":{"time":["2026-12-22T00:00","2026-12-22T01:00"],"temperature_2m":[1,2],"weather_code":[1,2],"precipitation_probability":[0,100],"is_day":[0,1]}}"#.to_vec(),
        br#"{"results":[{"id":1,"name":"Bern","latitude":46.9,"longitude":7.4,"admin1":"Bern","country":"Schweiz \u00fc"}]}"#.to_vec(),
    ];
    pruefen("wetter", true, MB, &v, |d| {
        let s = t(d);
        let _ = desktop::wetter::orte_lesen(&s);
        if let Some(w) = desktop::wetter::wetter_lesen(&s) {
            for t in &w.tage {
                let _ = (desktop::wetter::wochentag(&t.datum), desktop::wetter::art_text(t.code));
            }
        }
        if let Some(j) = desktop::wetter::json(&s) {
            desktop::wetter::stunden_aus(&j, "2026-12-22");
        }
    });
}

/// Tief geschachtelt: „nein“ statt eines übergelaufenen Stapels.
#[test]
fn netz_wetter_tief() {
    for s in ["[", "{\"a\":"] {
        assert!(desktop::wetter::json(&s.repeat(200_000)).is_none());
    }
    let s = format!("{}1{}", "[".repeat(20), "]".repeat(20));
    assert!(desktop::wetter::json(&s).is_some());
}

/// Lauter „&“ ohne „;“: nicht für jedes den ganzen Rest durchsuchen.
#[test]
fn netz_rss_viele_und() {
    let t = Instant::now();
    let s = "&".repeat(512 * 1024);
    assert_eq!(desktop::rss::entitaeten(&s), s);
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
}

#[test]
fn netz_rss() {
    let v = [
        "<?xml version=\"1.0\"?><rss><channel><title>Welt &amp; mehr</title><item><title><![CDATA[Preis < 5 &euro;]]></title><link>https://a.example/1</link><description>&lt;p&gt;Text &#8364; &#xe4;&lt;/p&gt;</description><pubDate>Sat, 21 Dec 2026 10:15:00 +0100</pubDate></item><item><title>Zwei</title></item></channel></rss>".as_bytes().to_vec(),
        "<feed><title>Atom</title><entry><title type='html'>Größe</title><link rel=\"alternate\" href=\"https://a.example/2\"/><summary>Kurz…</summary><updated>2026-12-21T10:15:00Z</updated></entry></feed>".as_bytes().to_vec(),
    ];
    pruefen("rss", true, MB, &v, |d| {
        let (_, m) = desktop::rss::lesen(&t(d));
        for m in m {
            desktop::rss::umbrechen(&m.text, 60);
            desktop::rss::adresse(&m.link);
            desktop::rss::name_aus_url(&m.link);
        }
    });
}

#[test]
fn netz_radio() {
    let v = [
        b"ICY 200 OK\r\nicy-name:Sender\r\nicy-br:128, 128\r\nicy-metaint:32\r\nContent-Type: audio/mpeg\r\nTransfer-Encoding: chunked\r\nLocation: ../a/b.mp3?x=1\r\n\r\n40\r\n0123456789abcdef0123456789abcdef\x02StreamTitle='Lied';StreamUrl=''; 0123456789\r\n0\r\n".to_vec(),
        b"HTTP/1.1 302 Found\nLocation: https://sender.example:8443/live\n\n#EXTM3U\nhttp://sender.example/a.mp3\nFile1=http://x.example:99999/\n".to_vec(),
    ];
    pruefen("radio", true, MB, &v, |d| {
        use desktop::radio::*;
        let _ = aus_liste(&t(d));
        for z in t(d).lines() {
            let _ = ziel(z);
        }
        let Some((k, n)) = kopf_lesen(d) else { return };
        if let (Some(o), Ok(z)) = (&k.ort, ziel("http://sender.example/x/y.mp3")) {
            let _ = umleitung(&z, o);
        }
        let (mut f, mut aus) = (Filter::neu(&k), Vec::new());
        for s in d[n..].chunks(7) {
            let _ = f.durch(s, &mut aus);
        }
        assert!(aus.len() <= d.len());
    });
}

#[test]
fn netz_update() {
    let v = [
        br#"{"tag_name":"v1.5.0","assets":[{"browser_download_url":"https://github.example/r/esp32os.bin"},{"browser_download_url":"https://github.example/r/esp32os.bin.sha256"}]}"#.to_vec(),
        b"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  esp32os.bin\n".to_vec(),
    ];
    pruefen("update", true, MB, &v, |d| {
        let s = t(d);
        if let Ok(f) = kern::aktualisierung::freigabe_aus_json(&s) {
            let _ = (kern::aktualisierung::neuer("1.4.2", &f.version), kern::aktualisierung::neuer(&f.version, "1.4.2"));
        }
        let _ = kern::aktualisierung::sha256_fuer(&s, "esp32os.bin");
        let _ = kern::aktualisierung::neuer(&s, "v1");
    });
}

#[test]
fn netz_mesh() {
    use desktop::mesh::*;
    let schluessel = STANDARD_SCHLUESSEL;
    let hash = kanal_hash(KANAL, &schluessel);
    let mut z = Zufall(99);
    let b = Benutzer { lang: "Knoten Eins".into(), kurz: "K1".into(), ..Default::default() }.kodieren();
    let v = [b"Hallo zusammen".to_vec(), b, vec![0x0D, 1, 2, 3, 4, 0x15, 5, 6, 7, 8, 0x18, 0x90, 3]];
    let mut m = Mesh::neu(0x1234_5678, "Ich", "I", 7);
    let mut ms = 0u64;
    pruefen("mesh", false, MB, &v, |d| {
        ms += z.bis(20_000) as u64;
        // roh, und richtig verschlüsselt mit beschädigtem Inhalt
        m.empfangen(ms, 1_800_000_000, d, -100, -5.0);
        let kopf = Kopf { an: if z.bis(2) == 0 { 0x1234_5678 } else { u32::MAX }, von: 1 + z.bis(300) as u32, id: z.roh() as u32, ..Kopf::lesen(&[hash; 16]).unwrap() };
        for port in [1, 3, 4, 5, 67] {
            let mut p = kopf.bytes().to_vec();
            p[13] = hash;
            let mut innen = vec![8, port, 0x12, d.len().min(127) as u8];
            innen.extend(d.iter().take(200));
            verschluesseln(&schluessel, kopf.id, kopf.von, &mut innen);
            p.extend(innen);
            m.empfangen(ms, 1_800_000_000, &p, -100, z.bis(60) as f32 - 40.0);
        }
        for _ in 0..4 {
            if let Some(p) = m.faellig(ms, false) {
                m.gesendet(ms, p.len());
            }
        }
        assert!(m.knoten.len() < 2000 && m.nachrichten.len() < 2000, "{} {}", m.knoten.len(), m.nachrichten.len());
    });
}

#[test]
fn texte_aus_dateien() {
    let v = [
        b"2026-12-24;18:00;15;Essen\n2026-12-25;;-;Weihnachten\n".to_vec(),
        b"Name=http://a.example/x;Zwei=https://b.example/y\n".to_vec(),
        b"/f?p=%2FNotizen%2FEinkauf%20%C3%BC.txt&d=..%2F..&n=a%00b\n".to_vec(),
        b"[system]\r\nwidgets=33\r\nlayout=a@1,2;b@3,4\r\nfolders=1=Name:a,b;2=X:c\r\n".to_vec(),
    ];
    pruefen("texte", true, MB, &v, |d| {
        let s = t(d);
        let v = desktop::termine::lesen_text(&s);
        for m in [i64::MIN / 2, 0, 29_700_000, i64::MAX / 2] {
            if let Some(t) = desktop::termine::naechster(&v, m) {
                desktop::termine::sperrzeile(t, m, false);
            }
        }
        assert_eq!(desktop::termine::lesen_text(&desktop::termine::text(&v)).len(), v.len());
        desktop::radio::sender_lesen(Some(&s));
        desktop::rss::feeds_lesen(Some(&s));
        for z in s.lines() {
            let u = desktop::dateiserver::url_dekodieren(z);
            let _ = desktop::dateiserver::name_sicher(&u);
            if let Some(p) = desktop::dateiserver::pfad_sicher(&u) {
                assert!(!p.split('/').any(|t| t == ".."), "{p}");
            }
        }
    });
}
