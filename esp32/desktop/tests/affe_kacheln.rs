//! Dauertest der Bildausgabe: Ein Affe bedient das System wie in `affe.rs`,
//! dabei läuft die Ausgabe wie am Board in einem eigenen Faden – Finger lesen,
//! Gesten, dann Kacheln auf drei Bildspeicher, gezeichnet von zwei Fäden
//! zugleich. Programme enden ohne Abwickeln und liegen mit den grossen Blöcken
//! des Systems in einem Pool.
//!
//! Der Affe startet, zieht, vergrössert und beendet Programme, auch mitten im
//! Rollen und in Übergängen, wechselt Stil und Design, sperrt den Bildschirm
//! und macht den Speicher knapp. Immer wieder kommt Ruhe, dann gilt:
//!
//! - jedes Programm malt auf Wunsch neu, keines hängt;
//! - alle drei Bildspeicher zeigen, was frisch zusammengesetzt herauskommt,
//!   und kein Fenster zeigt einen Stand, den Neuzeichnen ändert;
//! - alle Programme lassen sich beenden, und was sie belegten, ist wieder frei.
//!
//! `AFFE_SAAT` (Vorgabe 1), `AFFE_SEKUNDEN` (Vorgabe 60), `KACHEL_MASS`
//! (8 = Waveshare, 5 = Guition, 4), `AFFE_BILDER=<Ordner>` für Bilder zu einem
//! Fehler, `AFFE_NUR=notizen,uhr` startet nur diese Programme,
//! `AFFE_WECHSEL` (Vorgabe 6): so viele von hundert Schritten wechseln Fenster
//! dicht hintereinander. Die Saat bestimmt, was der Affe tut, nicht den Ablauf
//! der Fäden.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use desktop::gesten::Gesten;
use kern::fenster::{Grund, Schleier};
use kern::grafik::{Puffer, TEST_BEREICH_MAX, TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::kacheln::{Auftrag, Kachelschirm, SCHLEIER_AB, kachel};
use kern::mass::Mass;
use kern::{Ende, KernAlloc, Plattform, bereichspool as pool, sys};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

type P2 = (i32, i32);

/// Greifen am PC ins Heimnetz, öffnen einen Port oder stürzen gewollt ab.
const OHNE: &[&str] = &["netzwerk", "wol", "fern", "dateiserver", "meshtastic", "http_tcp_demo", "netz_laden", "absturz_test", "endlostest", "browser"];
const MB: usize = 1024 * 1024;

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

struct Zufall(u64);

impl Zufall {
    fn n(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n.max(1)
    }
    fn ort(&mut self) -> P2 {
        (self.n(640) as i32, self.n(kern::fenster::hoehe() as usize) as i32)
    }
}

// ---------------------------------------------------------------- Ausgabe

/// Bildspeicher, in den beide Zeichner schreiben (jeder an seine Stücke).
struct Ziel(*mut u16, usize);
// SAFETY: Die Stücke eines Bilds überlappen nicht.
unsafe impl Sync for Ziel {}

/// Auftrag für den zweiten Zeichner.
struct Zuzweit<'a>(&'a Auftrag<'a>);
// SAFETY: wie `Arbeit` in der Firmware: Er liest nur, solange der erste wartet.
unsafe impl Send for Zuzweit<'_> {}

impl<'a> Zuzweit<'a> {
    fn auftrag(self) -> &'a Auftrag<'a> {
        self.0
    }
}

struct Anzeige {
    schirm: Kachelschirm<3>,
    fb: [Puffer; 3],
    gezeigt: usize,
    /// zwei Zeichner: je eine Kachel, eine fürs zweite Bild, eine zum Prüfen
    ein: [[Puffer; 3]; 2],
}
// SAFETY: Zeiger auf Fensterbilder gelten nur innerhalb eines Auftrags.
unsafe impl Send for Anzeige {}

/// Was die Ausgabe an Fehlern fand (höchstens die ersten).
static FEHLER: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn fehler(text: String) {
    let mut f = FEHLER.lock().unwrap_or_else(|e| e.into_inner());
    if f.len() < 5 {
        eprintln!("FEHLER: {text}");
        // (was kurz davor geschah)
        eprintln!("{}", VERLAUF.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().take(8).cloned().collect::<Vec<_>>().join(" | "));
        f.push(text);
    }
}

fn holen(q: Grund, ziel: &mut [u16], kb: usize) {
    let ((zx, zy), (b, h)) = (q.nach, q.masse);
    assert!(q.x + b <= q.b && q.y + h <= q.h, "{q:?}");
    for y in 0..h {
        // SAFETY: Das Stück liegt im Bild, das der Auftrag gesperrt hält.
        let zeile = unsafe { std::slice::from_raw_parts(q.px.add(q.reihe(y) * q.b + q.x), b) };
        ziel[(zy + y) * kb + zx..][..b].copy_from_slice(zeile);
    }
}

/// Stücke zeichnen, bis keine mehr da sind.
fn zeichner(a: &Auftrag<'_>, naechstes: &AtomicUsize, ein: &mut [Puffer; 3], fb: &Ziel, pruefen: bool) {
    let [kachel, zweite, probe] = ein;
    let m = kachel.mass;
    loop {
        let i = naechstes.fetch_add(1, Relaxed);
        while a.gibt_es(i).is_none() {
            std::hint::spin_loop();
        }
        if a.gibt_es(i) != Some(true) {
            return;
        }
        let g = m.clip(a.stueck(i));
        let (kb, b) = (kachel.gw(), (g.x1 - g.x0) as usize);
        kachel.px.fill(0xF81F);
        let grund = a.grund(i);
        if let Some(q) = grund {
            holen(q, &mut kachel.px, kb);
        }
        let schleier = a.schleier(i).filter(|(s, q)| matches!(s, Schleier::Direkt(_)) || q.masse.0 * q.masse.1 >= SCHLEIER_AB).map(|(s, q)| {
            holen(q, if matches!(s, Schleier::Direkt(_)) { &mut kachel.px } else { &mut zweite.px }, s.zeile(&q, kb));
            (s, &zweite.px[..s.punkte(&q, kb)])
        });
        a.zeichnen_ueber(i, kachel, grund.is_some(), schleier);
        if pruefen && i % 4 == 0 {
            // derselbe Fleck ohne Vorholen: Schreibt jemand in ein Bild, das
            // der Auftrag gesperrt glaubt, sind sie verschieden
            probe.px.fill(0xF81F);
            a.zeichnen(i, probe);
            let anders: Vec<_> = (0..(g.y1 - g.y0) as usize * b).map(|n| (n % b, n / b, kachel.px[n / b * kb + n % b], probe.px[n / b * kb + n % b])).filter(|p| p.2 != p.3).collect();
            if !anders.is_empty() {
                let erste: Vec<String> = anders.iter().take(12).map(|p| format!("({}, {}) {:04X} statt {:04X}", p.0, p.1, p.2, p.3)).collect();
                fehler(format!("Stück {:?}: {} Punkte anders als ohne Vorholen, Grund {}, zweites {:?}: {erste:?}\n{}", a.stueck(i), anders.len(), grund.is_some(), schleier.map(|s| s.0), a.beschreibung(i)));
            }
        }
        for y in 0..(g.y1 - g.y0) as usize {
            // SAFETY: Das Stück liegt im Bildspeicher und gehört uns.
            unsafe { std::ptr::copy_nonoverlapping(kachel.px.as_ptr().add(y * kb), fb.0.add((g.y0 as usize + y) * fb.1 + g.x0 as usize), b) };
        }
    }
}

impl Anzeige {
    fn neu() -> Anzeige {
        let (kw, kh) = kachel();
        let bild = |_| Puffer::fuer_display(640, kern::fenster::hoehe() as usize, 0);
        let klein = |_| Puffer::fuer_display(kw as usize, kh as usize, 0);
        Anzeige { schirm: Kachelschirm::default(), fb: [0, 1, 2].map(bild), gezeigt: 0, ein: [0, 1].map(|_| [0, 1, 2].map(klein)) }
    }

    fn hinueber(fb: &mut [Puffer; 3], von: usize, nach: usize, r: kern::grafik::Clip) {
        let g = fb[von].mass.clip(r);
        let gw = fb[von].gw();
        let [q, z] = fb.get_disjoint_mut([von, nach]).expect("zwei Bildspeicher");
        for y in g.y0 as usize..g.y1 as usize {
            let zeile = y * gw + g.x0 as usize..y * gw + g.x1 as usize;
            z.px[zeile.clone()].copy_from_slice(&q.px[zeile]);
        }
    }

    /// Ein Bild; false, wenn es nichts Neues gab.
    fn bild(&mut self, pruefen: bool) -> bool {
        let ziel = (self.gezeigt + 1) % 3;
        let (fb, gezeigt, [ein, ein2]) = (&mut self.fb, self.gezeigt, &mut self.ein);
        let neu = self.schirm.aktualisieren_nebenher(ziel, gezeigt, &mut |a| {
            a.halten.iter().for_each(|r| Self::hinueber(fb, gezeigt, ziel, *r));
            let gw = fb[ziel].gw();
            let (z, naechstes) = (Ziel(fb[ziel].px.as_mut_ptr(), gw), AtomicUsize::new(0));
            std::thread::scope(|s| {
                if a.viel() {
                    let (zweiter, naechstes, ein2, z) = (Zuzweit(a), &naechstes, &mut *ein2, &z);
                    s.spawn(move || zeichner(zweiter.auftrag(), naechstes, ein2, z, pruefen));
                }
                a.planen(|_| (), |_| ());
                zeichner(a, &naechstes, ein, &z, pruefen);
            });
        });
        if neu {
            self.gezeigt = ziel;
        }
        neu
    }

    /// Leerlauf: einen der beiden anderen Bildspeicher nachziehen.
    fn nachziehen(&mut self) -> bool {
        (1..3).any(|n| {
            let (von, ziel) = (self.gezeigt, (self.gezeigt + n) % 3);
            let stuecke = self.schirm.nachziehen(ziel, von, 40_000).to_vec();
            stuecke.iter().for_each(|r| Self::hinueber(&mut self.fb, von, ziel, *r));
            !stuecke.is_empty()
        })
    }
}

/// Finger, wie der Treiber sie meldet.
static FINGER: Mutex<[Option<P2>; 2]> = Mutex::new([None; 2]);
/// Zählt jeden Durchgang der Ausgabe und jedes Bild.
static HERZ: AtomicU32 = AtomicU32::new(0);
static BILDER: AtomicU32 = AtomicU32::new(0);
/// Durchgänge ohne Neues, in denen auch nichts nachzuziehen war.
static RUHIG: AtomicU32 = AtomicU32::new(0);
static ENDE: AtomicBool = AtomicBool::new(false);
static SCHIRM: Mutex<Option<Anzeige>> = Mutex::new(None);

fn schirm<R>(f: impl FnOnce(&mut Anzeige) -> R) -> R {
    f(SCHIRM.lock().unwrap_or_else(|e| e.into_inner()).as_mut().expect("Anzeige"))
}

/// Die Hauptschleife des Boards.
fn schleife() {
    let mut g = Gesten::default();
    g.mit_schwung = true;
    let beginn = Instant::now();
    let mut n = 0u32;
    while !ENDE.load(Relaxed) {
        n = n.wrapping_add(1);
        let finger = *FINGER.lock().unwrap();
        g.schritt(1000 + beginn.elapsed().as_millis() as u64, finger);
        let t0 = Instant::now();
        let neu = schirm(|a| a.bild(n % 3 == 0));
        HERZ.fetch_add(1, Relaxed);
        if neu {
            BILDER.fetch_add(1, Relaxed);
            RUHIG.store(0, Relaxed);
            if t0.elapsed() > Duration::from_millis(16) {
                kern::fenster::vortritt(true, false);
            }
            // (nicht im Takt des Displays: mal gleich, mal später)
            warten(u64::from(n % 5) * 3);
        } else {
            if !schirm(Anzeige::nachziehen) {
                RUHIG.fetch_add(1, Relaxed);
            }
            warten(4);
        }
    }
}

// ------------------------------------------------------------------- Affe

fn finger(p: [Option<P2>; 2], ms: u64) {
    *FINGER.lock().unwrap() = p;
    warten(ms);
}

fn los() {
    finger([None, None], 40);
}

fn tippen(p: P2) {
    finger([Some(p), None], 50);
    los();
}

fn ziehen(a: P2, b: P2, schritte: i32, ms: u64) {
    for i in 0..=schritte {
        finger([Some((a.0 + (b.0 - a.0) * i / schritte, a.1 + (b.1 - a.1) * i / schritte)), None], ms);
    }
}

fn welt<R>(f: impl FnOnce(&mut kern::fenster::Welt) -> R) -> R {
    kern::kern_abschnitt(|| kern::fenster::mit_welt(f))
}

/// Mitten aller Knöpfe auf dem Bildschirm mit Programm und Kennung.
fn knoepfe() -> Vec<(u32, u32, bool, P2)> {
    welt(|w| {
        let mut v = Vec::new();
        for s in w.slots.iter().flatten() {
            for f in s.fenster.iter().filter(|f| !f.minimiert) {
                v.extend(f.knoepfe.iter().map(|k| (s.pid, k.id, k.system, (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))));
            }
        }
        v
    })
}

/// Programmfenster auf dem Schirm: (Programm, x, y, Breite, Höhe).
fn fenster() -> Vec<(u32, i32, i32, i32, i32)> {
    welt(|w| w.slots.iter().flatten().filter_map(|s| s.fenster.as_ref().filter(|f| !f.minimiert && f.ebene == 0 && matches!(f.stil, 3 | 4)).map(|f| (s.pid, f.x, f.y, f.w, f.h))).collect())
}

fn offen() -> Vec<(u32, &'static str)> {
    kern::liste().iter().filter(|p| !p.name.starts_with('@') && !p.endet).map(|p| (p.pid, p.name)).collect()
}

/// Dienste, die immer laufen.
fn dienst(name: &str) -> bool {
    matches!(name, "@start" | "@icon" | "@taskbar" | "@tastatur" | "@insel")
}

struct Affe {
    z: Zufall,
    namen: Vec<&'static str>,
    benutzt: BTreeMap<&'static str, u32>,
    knapp: bool,
    /// So viele von hundert Schritten wechseln nur die Fenster.
    wechsel: usize,
}

/// Die letzten Schritte, für die Meldung.
static VERLAUF: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

fn verlauf() -> String {
    format!("{:#?}", VERLAUF.lock().unwrap_or_else(|e| e.into_inner()))
}

fn merken(was: String) {
    let mut v = VERLAUF.lock().unwrap_or_else(|e| e.into_inner());
    v.push_back(was);
    if v.len() > 30 {
        v.pop_front();
    }
}

impl Affe {
    fn starten(&mut self) -> String {
        let n = self.namen[self.z.n(self.namen.len())];
        *self.benutzt.entry(n).or_default() += 1;
        desktop::shell::starten(n);
        if self.z.n(3) != 0 {
            warten(self.z.n(350) as u64);
        }
        format!("starten {n}")
    }

    /// Irgendwie beenden, auch mitten in allem.
    fn beenden(&mut self) -> String {
        let o = offen();
        if self.z.n(3) == 0 {
            let k: Vec<_> = knoepfe().into_iter().filter(|k| k.2 && k.1 == 1).collect();
            let Some(k) = k.get(self.z.n(k.len())) else { return "nichts zu schliessen".into() };
            tippen(k.3);
            return format!("Kreuz {k:?}");
        }
        let Some(&(pid, n)) = o.get(self.z.n(o.len())) else { return "nichts zu beenden".into() };
        kern::beende(pid);
        format!("beenden {n}")
    }

    /// Eine Liste rollen; mitten darin oder im Auslaufen etwas anderes tun.
    fn rollen(&mut self) -> String {
        let f = fenster();
        let Some(&(pid, x, y, b, h)) = f.get(self.z.n(f.len())) else { return "nichts zu rollen".into() };
        let sx = x + 20 + self.z.n((b - 60).max(1) as usize) as i32;
        let (oben, unten) = (y + 50, y + h - 20);
        let (a, e) = if self.z.n(2) == 0 { ((sx, unten), (sx, oben)) } else { ((sx, oben), (sx, unten)) };
        let n = 2 + self.z.n(14) as i32;
        ziehen(a, e, n, 8 + self.z.n(12) as u64);
        let dazu = match self.z.n(8) {
            0 => {
                kern::beende(pid);
                "beendet unter dem Finger".into()
            }
            1 => {
                los();
                kern::beende(pid);
                "beendet im Auslaufen".into()
            }
            2 => self.starten(),
            3 => {
                los();
                self.aussehen()
            }
            4 => {
                los();
                ziehen(e, a, 5, 10);
                "gleich zurück".into()
            }
            _ => String::new(),
        };
        los();
        format!("rollen {pid} {a:?} {e:?} in {n} {dazu}")
    }

    /// Seiten zur Seite schieben, oft schneller, als sie gezeichnet werden.
    fn blaettern(&mut self) -> String {
        let da: Vec<(u32, P2, i32)> = welt(|w| {
            let mit = w.slots.iter().flatten().filter(|s| s.blatt.is_some());
            mit.filter_map(|s| s.fenster.as_ref().filter(|f| !f.minimiert).map(|f| (s.pid, (f.x + f.w / 2, f.y + f.h / 2), f.w / 3))).collect()
        });
        let Some(&(pid, (x, y), weit)) = da.get(self.z.n(da.len())) else {
            desktop::shell::starten("kalender");
            return "starten kalender zum Blättern".into();
        };
        let (n, hin) = (1 + self.z.n(6), if self.z.n(2) == 0 { weit } else { -weit });
        for _ in 0..n {
            // (manchmal gleich wieder zurück)
            let hin = if self.z.n(4) == 0 { -hin } else { hin };
            ziehen((x + hin / 2, y), (x - hin / 2, y), 2 + self.z.n(4) as i32, 8);
            if self.z.n(12) == 0 {
                kern::beende(pid);
            }
            finger([None, None], 10 + self.z.n(60) as u64);
        }
        los();
        format!("blättern {pid} {n}-mal {hin}")
    }

    /// Ein Fenster am Kopf ziehen; auch dabei endet manches.
    fn kopf(&mut self) -> String {
        let f = fenster();
        let Some(&(pid, x, y, b, _)) = f.get(self.z.n(f.len())) else { return "nichts zu ziehen".into() };
        let von = (x + b / 3, y + 10);
        if self.z.n(4) == 0 {
            // zweimal: gross und wieder klein
            tippen(von);
            tippen(von);
            return format!("Doppeltipp auf den Kopf von {pid}");
        }
        let nach = self.z.ort();
        ziehen(von, nach, 4 + self.z.n(20) as i32, 6 + self.z.n(14) as u64);
        let dazu = match self.z.n(6) {
            0 => {
                kern::beende(pid);
                "und beendet"
            }
            1 => {
                finger([Some(nach), None], 1200);
                "und gehalten"
            }
            _ => "",
        };
        los();
        format!("ziehen {pid} {von:?} {nach:?} {dazu}")
    }

    /// Fenster dicht hintereinander nach vorn holen, verkleinern und gross
    /// machen wie die Taskleiste, oft schneller, als ein Rahmen gezeichnet ist.
    fn wechseln(&mut self) -> String {
        let (n, pause) = (2 + self.z.n(24), self.z.n(40));
        let mut was = String::new();
        for _ in 0..n {
            let da: Vec<(usize, u32)> = welt(|w| w.slots.iter().enumerate().filter_map(|(i, s)| s.as_ref().filter(|s| s.fenster.as_ref().is_some_and(|f| f.ebene == 0 && matches!(f.stil, 3 | 4))).map(|s| (i, s.pid))).collect());
            let Some(&(slot, pid)) = da.get(self.z.n(da.len())).filter(|_| da.len() > 1) else {
                was += &self.starten();
                warten(300);
                continue;
            };
            was += &match self.z.n(20) {
                0..=10 => {
                    sys::minimieren(2, slot as u32);
                    format!(" vor {slot}")
                }
                11..=14 => {
                    sys::minimieren(0, slot as u32);
                    format!(" klein {slot}")
                }
                15..=17 => {
                    welt(|w| w.maximieren_umschalten(slot));
                    format!(" gross {slot}")
                }
                18 => {
                    kern::beende(pid);
                    format!(" beendet {slot}")
                }
                _ => format!(" {}", self.speicher()),
            };
            warten(self.z.n(pause + 1) as u64);
        }
        format!("wechseln{was}")
    }

    /// Stil, Design, Hintergrund … im laufenden Betrieb.
    fn aussehen(&mut self) -> String {
        use desktop::konfig as k;
        match self.z.n(6) {
            0 | 1 => {
                let s = self.z.n(3) as u8;
                let _ = k::stil_setzen(s);
                format!("Stil {s}")
            }
            2 | 3 => {
                let d = self.z.n(2) == 0;
                let _ = k::design_setzen(if d { k::Design::Dunkel } else { k::Design::Hell });
                format!("dunkel {d}")
            }
            4 => {
                let s = self.z.n(3) as u8;
                let _ = k::klarheit_setzen(s);
                format!("Klarheit {s}")
            }
            _ => {
                let i = self.z.n(4);
                let _ = k::hintergrund_setzen(if i == 3 { k::Hintergrund::Verlauf(1) } else { k::Hintergrund::Motiv(i) });
                format!("Hintergrund {i}")
            }
        }
    }

    /// Wenig Speicher, oder wieder genug.
    fn speicher(&mut self) -> String {
        self.knapp = !self.knapp;
        if !self.knapp {
            speicher_genug();
            return "Speicher wieder da".into();
        }
        let (block, gesamt) = (200 + self.z.n(1800), 600 + self.z.n(4000));
        TEST_SYSTEM_FREI.store(block * 1024, Relaxed);
        TEST_SYSTEM_GESAMT.store(gesamt.max(block) * 1024, Relaxed);
        TEST_BEREICH_MAX.store((1 + self.z.n(8)) * MB, Relaxed);
        format!("Speicher knapp: Block {block} KB, gesamt {gesamt} KB")
    }

    fn schritt(&mut self) -> String {
        if self.z.n(100) < self.wechsel {
            return self.wechseln();
        }
        match self.z.n(100) {
            0..=13 if offen().len() < 6 => self.starten(),
            0..=21 => self.beenden(),
            22..=43 => {
                let k = knoepfe();
                let Some(&(pid, id, _, o)) = k.get(self.z.n(k.len())) else { return "kein Knopf".into() };
                tippen(o);
                let n = kern::liste().iter().find(|p| p.pid == pid).map_or("?", |p| p.name);
                format!("Knopf {n} {id:#x} {o:?}")
            }
            44..=51 => {
                let o = self.z.ort();
                tippen(o);
                format!("tippen {o:?}")
            }
            52..=69 => self.rollen(),
            70..=79 => self.kopf(),
            80..=82 => self.blaettern(),
            83..=85 => {
                let (a, b, n) = (self.z.ort(), self.z.ort(), 2 + self.z.n(12) as i32);
                ziehen(a, b, n, 16);
                los();
                format!("wischen {a:?} {b:?} in {n}")
            }
            86..=88 => {
                let o = self.z.ort();
                finger([Some(o), None], 750);
                los();
                format!("halten {o:?}")
            }
            89..=90 => {
                let (a, b) = (self.z.ort(), self.z.ort());
                finger([Some(a), None], 30);
                finger([Some(a), Some(b)], 60);
                finger([None, Some(b)], 30);
                los();
                format!("zwei Finger {a:?} {b:?}")
            }
            91..=92 => {
                // Menü oder Tastatur
                let menue = self.z.n(2) == 0;
                if menue {
                    let _ = kern::starte_name("@menu");
                } else {
                    let an = self.z.n(3) != 0;
                    welt(|w| w.tastatur_manuell = Some(an));
                    kern::fenster::wecken();
                }
                (if menue { "Menü" } else { "Tastatur" }).into()
            }
            93..=95 => self.aussehen(),
            96 => {
                desktop::sperre::sperren();
                warten(300);
                "sperren".into()
            }
            97 => {
                // jemand sieht zu (Fernbedienung, Bildschirmfoto)
                let (w, h, _) = sys::foto();
                format!("Foto {w} × {h}")
            }
            _ => self.speicher(),
        }
    }
}

fn speicher_genug() {
    TEST_SYSTEM_FREI.store(usize::MAX, Relaxed);
    TEST_SYSTEM_GESAMT.store(usize::MAX, Relaxed);
    TEST_BEREICH_MAX.store(usize::MAX, Relaxed);
}

/// Abstürze seit dem letzten Mal; „Speicher voll“ nur, wenn er knapp war.
fn abstuerze(knapp: bool) -> Vec<String> {
    let mut v = Vec::new();
    for (n, e) in kern::neue_abstuerze() {
        match e {
            Ende::SpeicherVoll if knapp => {}
            Ende::Absturz(_) | Ende::SpeicherVoll => v.push(format!("{n}: {e:?}")),
            _ => continue,
        }
        // wie der Wächter der Shell
        if desktop::shell::DIENSTE.contains(&n.as_str()) {
            let _ = kern::starte_name(&n);
        }
    }
    v
}

/// Warten, bis der Schirm stillsteht (höchstens `ms`).
fn stille(ms: u64) -> bool {
    RUHIG.store(0, Relaxed);
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(ms) {
        if RUHIG.load(Relaxed) > 60 {
            return true;
        }
        warten(10);
    }
    false
}

fn bild_ablegen(name: &str, p: &Puffer) {
    if let Ok(o) = std::env::var("AFFE_BILDER") {
        let px: Vec<u32> = p.px.iter().map(|&c| kern::grafik::von565(c)).collect();
        desktop::bild_schreiben(&Path::new(&o).join(format!("{name}.png")), &spatz::image::encode_png(p.gw(), p.gh(), &px));
    }
}

/// Kasten um alle Punkte, für die `f` gilt, und ihre Zahl.
fn kasten(b: usize, n: usize, f: impl Fn(usize) -> bool) -> Option<(usize, [usize; 4])> {
    let mut k: Option<(usize, [usize; 4])> = None;
    for i in (0..n).filter(|&i| f(i)) {
        let (x, y) = (i % b, i / b);
        let e = k.get_or_insert((0, [x, y, x, y]));
        *e = (e.0 + 1, [e.1[0].min(x), e.1[1].min(y), e.1[2].max(x), e.1[3].max(y)]);
    }
    k
}

/// Grösster Unterschied zweier Punkte in Stufen von 32.
fn abstand(a: u16, b: u16) -> u32 {
    let k = |c: u16| [u32::from(c >> 11), u32::from(c >> 6 & 31), u32::from(c & 31)];
    k(a).iter().zip(k(b)).map(|(x, y)| x.abs_diff(y)).max().unwrap_or(0)
}

/// Es ist Ruhe: Prüfen, was dann gelten muss.
fn ruhe(runde: u32, saat: usize) {
    los();
    let namen = || sys::fenster_liste().iter().map(|f| format!("{} {:?}{}", f.titel, welt(|w| w.fenster_rechteck(f.slot)), if f.aktiv { " aktiv" } else { "" })).collect::<Vec<_>>();
    let ort = || format!("Runde {runde}, Saat {saat}: Fenster {:#?}\n{}", namen(), verlauf());
    warten(400);
    // (1) Jedes Programm holt sein Neuzeichnen ab und wird damit fertig.
    let neu_malen = || {
        kern::liste().iter().filter(|p| !p.endet).for_each(|p| kern::fenster::neu_zeichnen(p.pid));
        kern::fenster::wecken();
        Instant::now()
    };
    // (meldet ein Programm dabei sein Textfeld, hebt die Tastatur danach sein
    // Fenster: Das Glas gehört dann noch zur alten Lage, also noch einmal)
    let lagen = || welt(|w| w.slots.iter().flatten().filter_map(|s| s.fenster.as_ref().map(|f| (s.tid, f.x, f.y))).collect::<Vec<_>>());
    let (mut t, mut vorher) = (neu_malen(), lagen());
    let still = loop {
        let haengt: Vec<String> = welt(|w| {
            let jetzt = kern::zeit::nanos();
            let sichtbar = |f: &kern::fenster::FadenZ| f.fenster.as_ref().is_some_and(|f| !f.minimiert);
            // (wer eine Frage offen hat, wartet auf die Antwort; im Stil
            // „KolibriOS“ liegt sie vielleicht in der Leiste)
            let fragt = |f: &kern::fenster::FadenZ| w.slots.iter().flatten().any(|g| g.pid == f.pid && g.tid != f.tid && (sichtbar(g) || g.rueckfrage && g.fenster.is_some()));
            // Wer ständig malt, malt auch gerade: Dann genügt, dass er abholt
            let malt = |f: &kern::fenster::FadenZ| t.elapsed() < Duration::from_secs(2) && f.neuzeichnen_seit.is_some_and(|t| jetzt.saturating_sub(t) < 5_000_000_000);
            w.slots.iter().flatten().filter(|f| sichtbar(f) && !fragt(f) && (f.redraw || malt(f))).map(|f| f.name.clone()).collect()
        });
        if haengt.is_empty() {
            let (still, davor) = (stille(1500), core::mem::replace(&mut vorher, lagen()));
            if !still || davor == vorher {
                break still;
            }
            t = neu_malen();
        }
        assert!(t.elapsed() < Duration::from_secs(15), "{haengt:?} malt seit 15 s nicht neu. {}", ort());
        warten(20);
    };
    if !still {
        // (ein Programm mit Bewegung lässt keinen Vergleich zu)
        return;
    }
    // (2) Kein Fenster wartet noch auf seinen Rahmen. (Ist das Bild gepackt,
    // zeichnet ihn das Programm, sobald das Fenster zu sehen ist.)
    let ohne: Vec<String> = welt(|w| w.slots.iter().flatten().filter(|s| s.fenster.as_ref().is_some_and(|f| f.rahmen_offen && !f.minimiert && !f.abgelegt())).map(|s| s.name.clone()).collect());
    assert!(ohne.is_empty(), "Rahmen steht noch aus: {ohne:?}. {}", ort());
    // (3) Alle drei Bildspeicher zeigen das ganze Bild.
    let mut voll = Puffer::fuer_display(640, kern::fenster::hoehe() as usize, 0);
    let vergleichen = |voll: &mut Puffer| {
        // (Ein gepacktes Programm darf eine Stufe daneben liegen. Zu sehen ist
        // es an den runden Ecken dessen, was davor liegt, und dafür zeichnet
        // niemand neu. Auch nicht, wenn es inzwischen ausgepackt ist: Dann
        // sind es aber nur noch diese paar Punkte.)
        static WAR: AtomicBool = AtomicBool::new(false);
        let gepackt = welt(|w| w.slots.iter().flatten().any(|s| s.name != "@icon" && s.fenster.as_ref().is_some_and(|f| f.abgelegt())));
        let war = WAR.fetch_or(gepackt, Relaxed);
        let ecken = |f: &Puffer, voll: &Puffer| f.px.iter().zip(&voll.px).filter(|(a, b)| a != b).count() < 200;
        schirm(|a| {
            if a.bild(false) || a.nachziehen() || sys::mitlesen(voll, None) != Some(a.schirm.stand) {
                return None;
            }
            Some((0..3).find_map(|i| {
                let stufen = u32::from(gepackt || war && ecken(&a.fb[i], voll));
                kasten(voll.gw(), voll.px.len(), |n| abstand(a.fb[i].px[n], voll.px[n]) > stufen || stufen == 0 && a.fb[i].px[n] != voll.px[n]).map(|k| (i, k))
            }).map(|(i, k)| {
                bild_ablegen(&format!("ist_{saat}_{runde}"), &a.fb[i]);
                bild_ablegen(&format!("soll_{saat}_{runde}"), voll);
                format!("Bildspeicher {i} (gezeigt {}) anders: {k:?}", a.gezeigt)
            }))
        })
    };
    for _ in 0..50 {
        match vergleichen(&mut voll) {
            Some(None) => break,
            Some(Some(f)) => {
                // (wer ausserhalb von 12.1/12.2 malt, meldet es bis 60 ms später)
                warten(120);
                if vergleichen(&mut voll).flatten().is_some() {
                    panic!("{f}. {}", ort());
                }
            }
            None => warten(20),
        }
    }
    if kern::liste().iter().any(|p| matches!(p.name, "@uebersicht" | "info")) {
        // (die eine zeigt, was beim Öffnen da war, die andere zählt mit)
        return;
    }
    // (4) Frisch gezeichnet sieht es genauso aus. Dreimal: Was sich von
    // selbst ändert (Uhr), ist auch zwischen dem zweiten und dritten anders.
    let frisch = || {
        welt(|w| w.alle_neu_zeichnen());
        kern::fenster::wecken();
        let still = stille(3000);
        (still, schirm(|a| a.fb[a.gezeigt].px.clone()))
    };
    // (eine Mitteilung geht von selbst, vielleicht mittendrin)
    for _ in 0..60 {
        if !kern::liste().iter().any(|p| p.name == "@notify") {
            break;
        }
        warten(200);
    }
    stille(1000);
    let vorher = schirm(|a| a.fb[a.gezeigt].px.clone());
    // (die Leiste sieht alle halbe Sekunde nach der Uhr: Das erste Bild zeigt
    // kurz nach dem Wechsel noch die alte Minute)
    let minute = (kern::zeit::unix() - 3) / 60;
    let ((s1, eins), (s2, zwei)) = (frisch(), frisch());
    if s1 && s2 && kern::zeit::unix() / 60 == minute
        && let Some(k) = kasten(voll.gw(), voll.px.len(), |n| abstand(vorher[n], eins[n]) > 2 && eins[n] == zwei[n])
    {
        // (eine Stoppuhr ging gerade weiter: Sie tut es gleich wieder)
        let [x0, y0, x1, y1] = k.1;
        let b = voll.gw();
        for _ in 0..12 {
            warten(250);
            let px = schirm(|a| a.fb[a.gezeigt].px.clone());
            if (y0..=y1).any(|y| px[y * b + x0..=y * b + x1] != zwei[y * b + x0..=y * b + x1]) {
                return;
            }
        }
        for (n, px) in [("vorher", vorher), ("frisch", eins)] {
            bild_ablegen(&format!("{n}_{saat}_{runde}"), &Puffer { px, ..Puffer::fuer_display(640, kern::fenster::hoehe() as usize, 0) });
        }
        fehler(format!("Frisch gezeichnet anders: {k:?}. {}", ort()));
    }
}

/// Alles beenden, was kein Dienst ist, und den belegten Speicher zählen.
fn leeren(runde: u32, saat: usize) -> (isize, Option<(usize, usize, usize)>) {
    los();
    desktop::sperre::PIN.store(0, Relaxed);
    let t = Instant::now();
    loop {
        let da: Vec<(u32, &str)> = kern::liste().iter().filter(|p| !dienst(p.name)).map(|p| (p.pid, p.name)).collect();
        if da.is_empty() {
            break;
        }
        da.iter().for_each(|p| {
            kern::beende(p.0);
        });
        assert!(t.elapsed() < Duration::from_secs(20), "Runde {runde}, Saat {saat}: {da:?} lässt sich seit 20 s nicht beenden\n{}", verlauf());
        warten(50);
    }
    desktop::sperre::GESPERRT.store(false, Relaxed);
    welt(|w| w.tastatur_manuell = None);
    // immer dasselbe Aussehen, damit auch die Zwischenspeicher gleich sind
    let _ = desktop::konfig::klarheit_setzen(1);
    let _ = desktop::konfig::design_setzen(desktop::konfig::Design::Hell);
    let _ = desktop::konfig::hintergrund_setzen(desktop::konfig::Hintergrund::Motiv(0));
    let _ = desktop::konfig::stil_setzen(0);
    desktop::notify::verlauf_leeren();
    warten(500);
    stille(3000);
    for _ in 0..4 {
        kern::aufraeumen();
        warten(60);
    }
    (kern::system_belegt() - kern::pc_plattform_belegt(), pool::stand())
}

static BOARD: Plattform = Plattform {
    bereich_holen: |n| if n > TEST_BEREICH_MAX.load(Relaxed) { core::ptr::null_mut() } else { pool::bereich_holen(n).map_or(core::ptr::null_mut(), |a| a as *mut u8) },
    bereich_frei: |p, n| assert!(pool::bereich_frei(p as usize, n), "Bereich nicht aus dem Pool"),
    // Panik oder voller Heap: Das Programm endet auf der Stelle
    panik_beendet_task: true,
    ..kern::PC
};

fn einrichten(saat: usize) -> (PathBuf, Vec<&'static str>) {
    let m = match std::env::var("KACHEL_MASS").as_deref() {
        Ok("8") => Mass::ZWEI,
        Ok("4") => Mass::EINS,
        _ => Mass::FUENF_VIERTEL,
    };
    let wurzel = std::env::temp_dir().join(format!("esp32os_affe_kacheln_{}_{saat}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    for o in ["sys/settings", "sys/Notizen", "karte/Bilder"] {
        std::fs::create_dir_all(wurzel.join(o)).unwrap();
    }
    std::fs::write(wurzel.join("sys/settings/esp32os.ini"), format!("[system]\nsetup=1\nstyle=0\nlanguage={}\nwidgets=2047\nmotion=1\n", if saat % 2 == 0 { "de" } else { "en" })).unwrap();
    std::fs::write(wurzel.join("sys/Notizen/Einkauf.txt"), "Milch\nBrot\nÄpfel\n".repeat(40)).unwrap();
    // eigene Kopie: Der Affe darf löschen und überschreiben
    for e in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bilder")).unwrap().flatten().filter(|e| e.path().is_file()) {
        std::fs::copy(e.path(), wurzel.join("karte/Bilder").join(e.file_name())).unwrap();
    }
    for i in 0..60 {
        std::fs::write(wurzel.join(format!("karte/Datei {i:02}.txt")), "x".repeat(i * 100)).unwrap();
    }
    kern::init(&BOARD, desktop::PROGRAMME);
    kern::TEST_OHNE_ABWICKELN.store(true, Relaxed);
    let speicher = Vec::leak(vec![0u64; if cfg!(target_pointer_width = "64") { 64 } else { 32 } * MB / 8]);
    pool::anlegen(speicher.as_ptr() as usize, speicher.len() * 8);
    kern::mass::display_setzen(m);
    kern::fenster::bildschirm(640, if m == Mass::FUENF_VIERTEL { 384 } else { 360 });
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel.join("sys"));
    kern::datei::einhaengen("/rd/1", &wurzel.join("sys"));
    kern::datei::einhaengen("/sd0/1", &wurzel.join("karte"));
    kern::datei::speicher_info_setzen(|_| Some((30_000 << 20, 14_800 << 20)));
    let mut programme: Vec<_> = desktop::anwendungen().into_iter().filter(|a| !OHNE.contains(&a.programm)).collect();
    if let Ok(nur) = std::env::var("AFFE_NUR") {
        programme.retain(|a| nur.split(',').any(|n| n == a.programm));
    }
    desktop::shell::anwendungen_setzen(&programme);
    kern::zeit::unix_setzen(kern::zeit::tage_aus_datum(2026, 12, 22) * 86_400 + 13 * 3600);
    desktop::widgets::wetter_setzen_test(5.0, 61);
    kern::starte_name("@start").unwrap();
    warten(1500);
    let _ = desktop::konfig::stil_setzen(0);
    let _ = desktop::konfig::bewegung_setzen(true);
    println!("Saat {saat}, Massstab {m:?}, {} Programme", programme.len());
    (wurzel, programme.iter().map(|a| a.programm).collect())
}

#[test]
fn affe_mit_kacheln() {
    #[cfg(windows)]
    absturz::merken();
    let zahl = |n: &str, v: usize| std::env::var(n).ok().and_then(|s| s.parse().ok()).unwrap_or(v);
    let (saat, sekunden) = (zahl("AFFE_SAAT", 1), zahl("AFFE_SEKUNDEN", 60));
    let (wurzel, namen) = einrichten(saat);
    // Eine Panik im Kern-Abschnitt endet am Board im Neustart, egal ob das
    // Programm gerade ohnehin zu Ende ging
    let bisher = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| {
        if std::thread::current().name() != Some("affe_mit_kacheln") {
            kern::kern_abschnitt(|| fehler(format!("Panik: {i}")));
        }
        bisher(i);
    }));
    *SCHIRM.lock().unwrap() = Some(Anzeige::neu());
    let ausgabe = std::thread::Builder::new().name("anzeige".into()).spawn(schleife).unwrap();
    static SCHRITT: AtomicU32 = AtomicU32::new(0);
    // Wächter: Die Ausgabe steht nie länger als ein paar Sekunden, ein
    // Schritt des Affen nie eine halbe Minute
    std::thread::spawn(move || {
        let (mut herz, mut schritt) = ((0, Instant::now()), (0, Instant::now()));
        while !ENDE.load(Relaxed) {
            warten(250);
            for (alt, jetzt, grenze, wer) in [(&mut herz, HERZ.load(Relaxed), 10, "Die Ausgabe"), (&mut schritt, SCHRITT.load(Relaxed), 60, "Der Affe")] {
                if alt.0 != jetzt {
                    *alt = (jetzt, Instant::now());
                } else if alt.1.elapsed() > Duration::from_secs(grenze) {
                    eprintln!("{wer} STEHT seit {grenze} s (Schritt {}, Saat {saat}): {}", SCHRITT.load(Relaxed), verlauf());
                    std::process::exit(3);
                }
            }
        }
    });
    let mut affe = Affe { z: Zufall(0x9E37_79B9_7F4A_7C15 ^ (saat as u64).wrapping_mul(0xD134_2543_DE82_EF95)), namen, benutzt: BTreeMap::new(), knapp: false, wechsel: zahl("AFFE_WECHSEL", 6) };
    let beginn = Instant::now();
    let (mut runde, mut i, mut gesperrt) = (0, 0, 0);
    let mut staende: Vec<(isize, usize)> = Vec::new();
    while beginn.elapsed() < Duration::from_secs(sekunden as u64) {
        runde += 1;
        for _ in 0..60 {
            i += 1;
            let was = affe.schritt();
            warten(affe.z.n(90) as u64);
            SCHRITT.store(i, Relaxed);
            merken(format!("{i}: {was}"));
            // hinter einer zufällig gesetzten PIN käme er nicht mehr hervor
            gesperrt = if desktop::sperre::GESPERRT.load(Relaxed) { gesperrt + 1 } else { 0 };
            if gesperrt > 15 {
                desktop::sperre::PIN.store(0, Relaxed);
                kern::liste().iter().filter(|p| p.name == "@sperre").for_each(|p| {
                    kern::beende(p.pid);
                });
                desktop::sperre::GESPERRT.store(false, Relaxed);
            }
            let a = abstuerze(affe.knapp);
            assert!(a.is_empty(), "Schritt {i}, Saat {saat}: Abstürze {a:?}\n{}", verlauf());
        }
        speicher_genug();
        affe.knapp = false;
        warten(100);
        // (was noch vom knappen Speicher kommt)
        let a = abstuerze(true);
        assert!(a.is_empty(), "Runde {runde}, Saat {saat}: Abstürze {a:?}\n{}", verlauf());
        ruhe(runde, saat);
        i += 1;
        SCHRITT.store(i, Relaxed);
        let (belegt, stand) = leeren(runde, saat);
        i += 1;
        SCHRITT.store(i, Relaxed);
        // (was das System nach einer Speichernot im Pool behält, das Bild des
        // Desktops etwa, steckt schon in `belegt`)
        staende.push((belegt, stand.map_or(0, |s| s.0 + s.2)));
        println!("Runde {runde} nach {} s: {i} Schritte, {} Bilder, System {} KB, Pool {:?} KB", beginn.elapsed().as_secs(), BILDER.load(Relaxed), belegt / 1024, stand.map(|(f, b, s)| (f / 1024, b / 1024, s / 1024)));
        let f = FEHLER.lock().unwrap_or_else(|e| e.into_inner());
        assert!(f.is_empty(), "{f:#?}");
    }
    // Nichts wird Runde für Runde mehr: In der zweiten Hälfte war mindestens
    // einmal wieder so viel frei wie in der ersten (Zwischenspeicher füllen
    // und leeren sich, darum nicht jede Runde einzeln; in den ersten Runden
    // gibt es manche noch gar nicht)
    let eingespielt = &staende[staende.len().min(3)..];
    let (frueh, spaet) = eingespielt.split_at(eingespielt.len() / 2);
    if frueh.len() >= 3 {
        let heap = |s: &[(isize, usize)]| s.iter().map(|s| s.0).min().unwrap();
        let pool = |s: &[(isize, usize)]| s.iter().map(|s| s.1).max().unwrap();
        assert!(heap(spaet) < heap(frueh) + MB as isize, "System-Heap wächst, Saat {saat}: {staende:?}");
        assert!(pool(spaet) + MB > pool(frueh), "Bereichspool schrumpft, Saat {saat}: {staende:?}");
    }
    println!("Gestartet: {:?}", affe.benutzt);
    ENDE.store(true, Relaxed);
    ausgabe.join().unwrap();
    let _ = std::fs::remove_dir_all(&wurzel);
}

/// Nennt bei einem Zugriffsfehler die Aufrufer (Abstand vom Anfang des
/// Programms), bevor Windows es beendet.
#[cfg(windows)]
mod absturz {
    #[repr(C)]
    struct Eintrag {
        code: u32,
        flags: u32,
        naechster: usize,
        adresse: usize,
        anzahl: u32,
        angaben: [usize; 15],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AddVectoredExceptionHandler(first: u32, f: unsafe extern "system" fn(*mut *mut Eintrag) -> i32) -> usize;
        fn RtlCaptureStackBackTrace(skip: u32, n: u32, aus: *mut usize, hash: *mut u32) -> u16;
        fn GetModuleHandleW(name: *const u16) -> usize;
    }
    unsafe extern "system" fn fang(p: *mut *mut Eintrag) -> i32 {
        // SAFETY: Windows gibt einen gültigen Eintrag.
        let e = unsafe { &**p };
        if e.code == 0xC000_0005 {
            let mut a = [0usize; 40];
            // SAFETY: So viele Plätze hat `a`.
            let (n, ab) = unsafe { (RtlCaptureStackBackTrace(0, 40, a.as_mut_ptr(), core::ptr::null_mut()), GetModuleHandleW(core::ptr::null())) };
            eprintln!("ZUGRIFF {:x} auf {:x} Art {} | {:x?}", e.adresse.wrapping_sub(ab), e.angaben[1], e.angaben[0], a[..n as usize].iter().map(|x| x.wrapping_sub(ab)).collect::<Vec<_>>());
        }
        0
    }
    pub fn merken() {
        // SAFETY: `fang` bleibt bis zum Ende.
        unsafe { AddVectoredExceptionHandler(1, fang) };
    }
}
