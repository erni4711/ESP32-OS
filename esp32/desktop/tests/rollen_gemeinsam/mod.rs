//! H6: Listen rollen im Kern ([`kern::rollflaeche`]) – gemeinsamer Teil der
//! Tests in den drei Massstäben. Gerollt wird wie am Board: Finger und Schwung
//! über die Gesten, Ausgabe in Kacheln auf drei Bildspeicher. Verglichen wird
//! mit dem alten Weg, bei dem das Programm an jeder Lage alles neu zeichnet.
#![allow(dead_code)]

use desktop::gesten::Gesten;
use kern::grafik::{Clip, Puffer};
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::Mass;
use kern::rollflaeche;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

pub const MS: u64 = 16;

/// Drei Bildspeicher im Wechsel, wie am Board (nur nicht gedreht).
pub struct Anzeige {
    schirm: Kachelschirm<3>,
    pub fb: Vec<Puffer>,
    kachel: Puffer,
    pub gezeigt: usize,
    /// Je Bild, was die Kerne am Board rechnen (ohne das Holen und Bringen):
    /// Zeit und Zahl der Stücke
    pub arbeit: Vec<(Duration, usize)>,
}

impl Anzeige {
    pub fn neu() -> Anzeige {
        let bild = || Puffer::fuer_display(640, kern::fenster::hoehe() as usize, 0);
        let (kw, kh) = kachel();
        Anzeige { schirm: Kachelschirm::default(), fb: vec![bild(), bild(), bild()], kachel: Puffer::fuer_display(kw as usize, kh as usize, 0), gezeigt: 0, arbeit: Vec::new() }
    }

    /// Steht ein Teil noch, weil sein Programm gerade ins Fenster zeichnet?
    pub fn wartet(&self) -> bool {
        self.schirm.wartet
    }

    /// Ein Bild ausgeben; false, wenn sich nichts geändert hat.
    pub fn schritt(&mut self) -> bool {
        let ziel = (self.gezeigt + 1) % 3;
        let (kachel, fb, gezeigt) = (&mut self.kachel, &mut self.fb, self.gezeigt);
        let mut arbeit = (Duration::ZERO, 0);
        let neu = self.schirm.aktualisieren(ziel, &mut |a| {
            let m = kachel.mass;
            for r in a.halten {
                let g = m.clip(*r);
                let gw = fb[0].gw();
                for y in g.y0..g.y1 {
                    let (von, bis) = (y as usize * gw + g.x0 as usize, y as usize * gw + g.x1 as usize);
                    let zeile = fb[gezeigt].px[von..bis].to_vec();
                    fb[ziel].px[von..bis].copy_from_slice(&zeile);
                }
            }
            for (i, r) in (0..a.anzahl()).map(|i| (i, a.stueck(i))) {
                kachel.px.fill(0xF81F);
                let g = m.clip(r);
                let (kb, b) = (kachel.gw(), (g.x1 - g.x0) as usize);
                // wie am Board: Was am Stück da ist, kopieren (dort die DMA)
                let holen = |q: kern::fenster::Grund, ziel: &mut [u16], kb: usize| {
                    let ((zx, zy), (b, h)) = (q.nach, q.masse);
                    for y in 0..h {
                        // SAFETY: Das Stück liegt im Bild, das der Auftrag gesperrt hält.
                        let zeile = unsafe { std::slice::from_raw_parts(q.px.add((q.y + y) * q.b + q.x), b) };
                        ziel[(zy + y) * kb + zx..][..b].copy_from_slice(zeile);
                    }
                };
                let grund = a.grund(i);
                if let Some(q) = grund {
                    holen(q, &mut kachel.px, kb);
                }
                let mut zweite = vec![0x07E0; kachel.px.len()];
                let schleier = a.schleier(i).map(|(s, q)| {
                    holen(q, if matches!(s, kern::fenster::Schleier::Direkt(_)) { &mut kachel.px } else { &mut zweite }, s.zeile(&q, kb));
                    (s, &zweite[..s.punkte(&q, kb)])
                });
                let ab = Instant::now();
                a.zeichnen_ueber(i, kachel, grund.is_some(), schleier);
                arbeit = (arbeit.0 + ab.elapsed(), arbeit.1 + 1);
                let gw = fb[ziel].gw();
                for y in 0..(g.y1 - g.y0) as usize {
                    let von = (g.y0 as usize + y) * gw + g.x0 as usize;
                    fb[ziel].px[von..von + b].copy_from_slice(&kachel.px[y * kb..y * kb + b]);
                }
            }
        });
        if neu {
            self.gezeigt = ziel;
            self.arbeit.push(arbeit);
        }
        neu
    }

    pub fn bild(&self) -> &Puffer {
        &self.fb[self.gezeigt]
    }
}

/// Ein Zwischenstand beim Rollen.
pub struct Zwischenbild {
    pub versatz: i32,
    /// nicht über den Rand gezogen
    pub drin: bool,
    /// was verglichen wird: die Sicht und ein schmaler Rand darum, damit auch
    /// die Naht zum übrigen Fenster stimmt
    pub sicht: Clip,
    pub frisch: bool,
    pub px: Vec<u16>,
}

pub struct Geraet {
    pub m: Mass,
    pub a: Anzeige,
    pub g: Gesten,
    pub t: u64,
    pub wurzel: PathBuf,
}

pub fn ausschnitt(p: &Puffer, c: Clip) -> Vec<u16> {
    (c.y0..c.y1).flat_map(|y| p.px[y as usize * p.gw() + c.x0 as usize..y as usize * p.gw() + c.x1 as usize].iter().copied()).collect()
}

/// Grösster Unterschied zweier Punkte in Stufen von 32.
pub fn abstand(a: u16, b: u16) -> u32 {
    let k = |c: u16| [u32::from(c >> 11), u32::from(c >> 6 & 31), u32::from(c & 31)];
    k(a).iter().zip(k(b)).map(|(x, y)| x.abs_diff(y)).max().unwrap_or(0)
}

impl Geraet {
    /// `dateien` legt Daten an, bevor etwas startet.
    pub fn neu(name: &str, m: Mass, dateien: impl FnOnce(&std::path::Path)) -> Geraet {
        let wurzel = std::env::temp_dir().join(format!("esp32os_{name}_{}_{}", m.viertel(), std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::fs::create_dir_all(wurzel.join("settings")).unwrap();
        std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nstyle=0\nwidgets=0\n").unwrap();
        dateien(&wurzel);
        kern::init(&kern::PC, desktop::PROGRAMME);
        kern::mass::display_setzen(m);
        kern::fenster::bildschirm(640, if m == Mass::FUENF_VIERTEL { 384 } else { 360 });
        kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
        kern::datei::einhaengen("/sys", &wurzel);
        kern::datei::einhaengen("/rd/1", &wurzel);
        desktop::shell::anwendungen_setzen(&desktop::anwendungen());
        kern::starte_name("@start").unwrap();
        let mut g = Gesten::default();
        g.mit_schwung = true;
        let mut d = Geraet { m, a: Anzeige::neu(), g, t: 1000, wurzel };
        d.ruhe(1500);
        d
    }

    pub fn stil(&mut self, s: u8) {
        let _ = desktop::konfig::stil_setzen(s);
        // (unter Last kommt der neue Hintergrund später: Bis dahin schiene
        // der alte durchs Glas)
        let t = Instant::now();
        while desktop::shell::aussehen_kommt() && t.elapsed() < Duration::from_secs(20) {
            self.ruhe(20);
        }
        sys_neu();
        self.ruhe(700);
    }

    /// Ein Bild weiter, mit dem Finger bei `f`.
    pub fn bild(&mut self, f: Option<(i32, i32)>) -> bool {
        self.t += MS;
        self.g.schritt(self.t, [f, None]);
        self.a.schritt()
    }

    /// Warten, bis sich `ms` lang nichts mehr ändert. Soll das Programm vorn
    /// noch zeichnen, zählt es nicht: Auf einem vollen Rechner kommt es
    /// vielleicht erst später dran, und verglichen würde ein altes Bild.
    pub fn ruhe(&mut self, ms: u64) {
        let (beginn, mut seit) = (Instant::now(), Instant::now());
        while seit.elapsed() < Duration::from_millis(ms) && beginn.elapsed() < Duration::from_secs(20) {
            let offen = kern::fenster::mit_welt(|w| w.aktiv().and_then(|s| w.slots[s].as_ref()).is_some_and(|f| f.redraw || f.neuzeichnen_seit.is_some()));
            if self.bild(None) || offen || rollflaeche::stand().is_some() {
                seit = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    pub fn starten(&mut self, name: &str, parameter: &str) -> u32 {
        let pid = kern::starte_mit(desktop::PROGRAMME.iter().chain([&DATEIDIALOG]).find(|e| e.name == name).expect(name), parameter).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        self.ruhe(900);
        pid
    }

    /// Einen Knopf des Programms antippen. (Zeichnet es gerade neu, oder kam es
    /// auf einem vollen Rechner noch nicht dazu, fehlt er kurz.)
    pub fn druecken(&mut self, name: &str, id: u32) {
        let t = Instant::now();
        let p = loop {
            if let Some(p) = desktop::ui::knopf_mitte(name, id) {
                break p;
            }
            assert!(t.elapsed() < Duration::from_secs(20), "{name}: Knopf {id}");
            self.ruhe(20);
        };
        self.tippen(p);
        self.ruhe(500);
    }

    pub fn beenden(&mut self, pid: u32) {
        kern::beende(pid);
        let t = Instant::now();
        while kern::liste().iter().any(|p| p.pid == pid) && t.elapsed() < Duration::from_secs(5) {
            self.bild(None);
            std::thread::sleep(Duration::from_millis(4));
        }
        self.ruhe(300);
    }

    /// Fenster des aktiven Programms in Gerätepunkten.
    pub fn fenster(&self) -> Clip {
        self.m.clip(kern::fenster::mit_welt(|w| w.aktiv().map(|s| w.fenster_rechteck(s))).expect("Fenster"))
    }

    /// Eine Mitteilung läge über dem Bild: warten, bis keine offen ist.
    pub fn ohne_mitteilung(&mut self) {
        let t = Instant::now();
        while mitteilung_offen() {
            assert!(t.elapsed() < Duration::from_secs(60), "Mitteilungen verschwinden");
            self.ruhe(200);
        }
    }

    /// Der alte Weg: das Programm rollt sich selbst auf `oben` und zeichnet
    /// alles neu; das ganze Bild danach.
    pub fn voll_bei(&mut self, (x, y): (i32, i32), oben: i32) -> Puffer {
        rollflaeche::AUS.store(true, Relaxed);
        kern::sys::eingabe::maus(x, y, 0);
        // (unter Last kommt das Programm erst später dazu, und bekommt dann
        // beide Wege in einem: von vorn)
        for _ in 0..10 {
            for (weg, lage) in [(-100_000, 0), (oben, oben)] {
                kern::sys::eingabe::scroll_px(0, weg, weg < 0);
                self.ruhe(50);
                let t = Instant::now();
                while rollflaeche::gezeichnet(x, y) != Some(lage) && t.elapsed() < Duration::from_secs(1) {
                    self.ruhe(20);
                }
            }
            if rollflaeche::gezeichnet(x, y) == Some(oben) {
                break;
            }
        }
        let mut p = Puffer::fuer_display(640, kern::fenster::hoehe() as usize, 0);
        loop {
            self.ohne_mitteilung();
            sys_neu();
            self.ruhe(100);
            // (das Display wartet, bis ein Fenster fertig gemalt ist, dieses
            // Bild nicht: Unter Last fehlte darin sonst die halbe Liste)
            let halb = malt_gerade();
            kern::sys::komponieren(&mut p, true);
            if !halb && !malt_gerade() && !mitteilung_offen() {
                break;
            }
        }
        rollflaeche::AUS.store(false, Relaxed);
        p
    }

    /// Ein Bild wie [`Geraet::bild`] und, wenn der Ring auf dem Schirm steht,
    /// was in der Sicht zu sehen ist.
    pub fn zwischenbild(&mut self, f: Option<(i32, i32)>, warten: Duration) -> Option<Zwischenbild> {
        self.bild(f);
        // (seit der Ausgabe kann ein Streifen dazugekommen sein: noch einmal,
        // bis Bild und Stand zusammengehören)
        let mut aus = None;
        for _ in 0..20 {
            let vorher = rollflaeche::stand();
            let neu = self.a.schritt();
            let nachher = rollflaeche::stand();
            if !neu && vorher == nachher {
                aus = nachher.filter(|s| s.zeigt);
                break;
            }
        }
        let aus = aus.filter(|_| !mitteilung_offen()).map(|s| {
            let c = s.sicht;
            let sicht = Clip { x0: c.x0 - NAHT, y0: c.y0 - NAHT, x1: c.x1 + NAHT, y1: c.y1 + NAHT }.schnitt(self.fenster());
            Zwischenbild { versatz: s.versatz, drin: (0..=s.ende).contains(&s.versatz), sicht, frisch: s.frisch, px: ausschnitt(self.a.bild(), sicht) }
        });
        std::thread::sleep(warten);
        aus
    }
}

fn mitteilung_offen() -> bool {
    kern::liste().iter().any(|p| p.name == "@notify")
}

/// Malt gerade ein Programm sein Fenster neu?
fn malt_gerade() -> bool {
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.neuzeichnen_seit.is_some())))
}

pub fn sys_neu() {
    kern::sys::alle_neu_zeichnen();
}

pub fn foto(p: &Puffer, name: &str) {
    let aus = std::env::temp_dir().join("rollen_bilder");
    std::fs::create_dir_all(&aus).unwrap();
    let px: Vec<u32> = p.px.iter().map(|&c| kern::grafik::von565(c)).collect();
    desktop::bild_schreiben(&aus.join(format!("{name}.png")), &spatz::image::encode_png(p.gw(), p.gh(), &px));
}

/// Fällt ein Test aus, steht die Meldung danach in
/// `rollen_bilder/ausfaelle.log`: Unter Last lässt er sich oft nicht
/// wiederholen, und die Ausgabe ist dann weg.
pub fn ausfaelle_merken() {
    let vorher = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        use std::io::Write;
        let ordner = std::env::temp_dir().join("rollen_bilder");
        let _ = std::fs::create_dir_all(&ordner);
        if let Ok(mut d) = std::fs::OpenOptions::new().create(true).append(true).open(ordner.join("ausfaelle.log")) {
            let wann = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let wer = std::env::current_exe().ok().and_then(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).unwrap_or_default();
            let faden = std::thread::current().name().unwrap_or("?").to_string();
            let _ = writeln!(d, "== {wann} {wer} ({}), Faden {faden}\n{p}\n", std::process::id());
        }
        vorher(p);
    }));
}

/// So viele Stufen darf Punkt `i` eines Fensters (`b` breit, `n` Punkte in
/// allem) nach dem Neuzeichnen anders sein: In den runden Ecken ändert jedes
/// Neuzeichnen den Rand noch ein wenig, bis er steht. Mit dem Rollen hat das
/// nichts zu tun, und zu sehen ist es nicht.
pub fn darf_im_fenster(m: Mass, i: usize, b: usize, n: usize) -> u32 {
    let ecke = m.kante(24) as usize;
    let hoch = n / b;
    if (i % b < ecke || i % b >= b - ecke) && (i / b < ecke || i / b >= hoch - ecke) { 3 } else { 0 }
}

/// So viele Gerätepunkte rund um die Sicht werden mitverglichen.
const NAHT: i32 = 2;
/// So weit reicht eine runde Ecke in die Sicht (logische Punkte).
const ECKE: i32 = 18;

/// Was mitten im Rollen von einem frisch gezeichneten Bild abweichen darf; in
/// der Ruhe immer nichts.
///
/// Der Ring merkt sich je Punkt nur eine Farbe. Was durchscheint (Auswahl,
/// Knöpfe, geglättete Kanten), liegt darin schon über dem Grund der Reihe, in
/// der sein Streifen entstand. Wo der Grund überall gleich ist, macht das
/// nichts aus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Erlaubt {
    /// Nur in den vier Eckfeldern eine Stufe: Dort liegen die runden Ecken
    /// des Fensters oder einer Karte.
    Ecken,
    /// So viele Stufen in den Ecken und auf dem feinen Rand der Karte
    /// (Knöpfe decken ihn stärker als eine Auswahl).
    Karte(u32),
    /// Wie `Ecken`, und über der Sicht darf eine Linie fehlen: Das Programm
    /// zeichnet sie erst in der Ruhe.
    Linie,
    /// Glas ist überall ein wenig anders: sechs Stufen, an einer scharfen
    /// Kante im Hintergrund bei höchstens acht Punkten zwei mehr.
    Glas,
}

/// Ergebnis eines Laufs.
#[derive(Default, Debug)]
pub struct Ergebnis {
    pub bilder: usize,
    /// So viele Streifen hat das Programm dafür gezeichnet
    pub streifen: u32,
    pub verglichen: usize,
    /// Bilder, in denen etwas Sichtbares noch aus dem Fensterbild stammte
    pub unfrisch: usize,
    /// Bilder, in denen der Inhalt dem Finger nicht folgte
    pub zurueck: usize,
    pub schlimmstes: u32,
}

impl Geraet {
    /// Im aktiven Fenster bei `p` rollen: langsam ziehen, mit Schwung
    /// loslassen, auffangen, zurück, über den Rand. Jedes Bild muss aussehen,
    /// als hätte das Programm es an dieser Lage ganz gezeichnet.
    pub fn pruefe(&mut self, name: &str, p: (i32, i32), erlaubt: Erlaubt) -> Ergebnis {
        self.ohne_mitteilung();
        let mut e = Ergebnis::default();
        let streifen = rollflaeche::STREIFEN_ZAHL.load(Relaxed);
        let mut bilder: Vec<Zwischenbild> = Vec::new();
        let warten = Duration::from_millis(6);
        let (x, y) = p;
        // langsam nach oben, mit Halt
        let mut wege: Vec<Option<i32>> = (0..5).map(|_| Some(0)).collect();
        wege.extend((1..=24).map(|i| Some(-4 * i)));
        wege.extend((0..8).map(|_| Some(-96)));
        wege.extend([None; 30]);
        // mit Schwung
        wege.extend((0..8).map(|i| Some(-12 * i)));
        wege.extend([None; 14]);
        // auffangen und weiterziehen
        wege.extend((0..14).map(|i| Some(6 * i.min(8))));
        wege.extend([None; 30]);
        // zurück bis über den Anfang
        for _ in 0..3 {
            wege.extend((0..8).map(|i| Some(-60 + 16 * i)));
            wege.extend([None; 12]);
        }
        wege.extend([None; 40]);
        for w in wege {
            let f = w.map(|w| (x, (y + w).clamp(2, kern::fenster::hoehe() - 60)));
            if let Some(b) = self.zwischenbild(f, warten) {
                bilder.push(b);
            }
        }
        self.ruhe(200);
        e.streifen = rollflaeche::STREIFEN_ZAHL.load(Relaxed) - streifen;
        assert!(rollflaeche::stand().is_none(), "{name}: der Ring ist wieder frei");
        assert!(bilder.len() > 60, "{name}: nur {} Bilder aus dem Ring", bilder.len());
        // (0: Es lag schon alles bereit)
        assert!(e.streifen < 120, "{name}: {} Streifen gezeichnet", e.streifen);
        e.bilder = bilder.len();
        e.unfrisch = bilder.iter().filter(|b| !b.frisch).count();
        bilder.retain(|b| b.frisch && b.drin);
        // je Lage einmal das Soll
        let v = self.m.viertel();
        let raster = if v == 5 { 5 } else { v / 4 };
        bilder.retain(|b| b.versatz % raster == 0);
        bilder.sort_by_key(|b| b.versatz);
        let mut soll: Option<(i32, Puffer)> = None;
        // höchstens 24 Lagen, gleichmässig verteilt
        let mut lagen: Vec<i32> = bilder.iter().map(|b| b.versatz).collect();
        lagen.dedup();
        let jede = lagen.len().div_ceil(24).max(1);
        let lagen: Vec<i32> = lagen.into_iter().step_by(jede).collect();
        for b in bilder.iter().filter(|b| lagen.contains(&b.versatz)) {
            if soll.as_ref().is_none_or(|s| s.0 != b.versatz) {
                soll = Some((b.versatz, self.voll_bei(p, b.versatz * 4 / v)));
            }
            let Some((_, s)) = &soll else { continue };
            let q = ausschnitt(s, b.sicht);
            let w = (b.sicht.x1 - b.sicht.x0) as usize;
            let abstaende: Vec<u32> = q.iter().zip(&b.px).map(|(&a, &b)| abstand(a, b)).collect();
            let (i, d) = abstaende.iter().copied().enumerate().max_by_key(|d| d.1).unwrap_or_default();
            e.verglichen += 1;
            e.schlimmstes = e.schlimmstes.max(d);
            let h = q.len() / w;
            let am_rand = |i: usize, n: i32| ((i % w).min(w - 1 - i % w) < self.m.kante(n) as usize + NAHT as usize, (i / w).min(h - 1 - i / w) < self.m.kante(n) as usize + NAHT as usize);
            let darf = |i: usize| match erlaubt {
                Erlaubt::Glas => 6,
                Erlaubt::Linie if i / w < NAHT as usize => 31,
                Erlaubt::Karte(n) if am_rand(i, ECKE) == (true, true) || am_rand(i, 1) != (false, false) => n,
                _ if am_rand(i, ECKE) == (true, true) => 1,
                _ => 0,
            };
            let glas = erlaubt == Erlaubt::Glas;
            let zu_viel: Vec<usize> = (0..q.len()).filter(|&i| abstaende[i] > darf(i)).collect();
            let n = zu_viel.len();
            // (zum Suchen: alle Lagen ansehen, nicht bei der ersten scheitern)
            if std::env::var_os("ROLL_ZEIG").is_some() {
                let f = |c: u16| (c >> 11, c >> 5 & 63, c & 31);
                println!("Versatz {}: {d} Stufen, {n} Punkte, {:?}", b.versatz, zu_viel.iter().take(6).map(|&i| (i % w, i / w, f(q[i]), f(b.px[i]))).collect::<Vec<_>>());
                continue;
            }
            if if glas { n > 8 || d > 8 } else { n > 0 } {
                let i = if glas { i } else { zu_viel[0] };
                let d = abstaende[i];
                foto(s, &format!("{name}_{v}_soll"));
                let mut ist = Puffer { w: s.w, h: s.h, px: s.px.clone(), mass: s.mass };
                for (z, zeile) in (b.sicht.y0 as usize..).zip(b.px.chunks(w)) {
                    let ab = z * ist.gw() + b.sicht.x0 as usize;
                    ist.px[ab..ab + w].copy_from_slice(zeile);
                }
                foto(&ist, &format!("{name}_{v}_ist"));
                panic!("{name}, Massstab {v}/4, Versatz {}: Punkt ({}, {}) der Sicht weicht um {d} Stufen ab, {n} Punkte zu viel ({erlaubt:?})", b.versatz, i % w, i / w);
            }
        }
        e
    }

    /// Nach der Ruhe: genau dasselbe Bild wie ganz neu gezeichnet.
    pub fn pruefe_ruhelage(&mut self, name: &str, (x, y): (i32, i32)) {
        for (nr, weg) in [-70, -110, 48, -130].into_iter().enumerate() {
            let mut zeigte = false;
            for i in 0..=8 {
                zeigte |= self.zwischenbild(Some((x, y + weg * i / 8)), Duration::from_millis(5)).is_some();
            }
            // (auf einem vollen Rechner kommt das Programm erst später dazu:
            // So lange bleibt der Finger liegen)
            let t = Instant::now();
            while !zeigte && t.elapsed() < Duration::from_secs(10) {
                zeigte = self.zwischenbild(Some((x, y + weg)), Duration::from_millis(5)).is_some();
            }
            for _ in 0..400 {
                zeigte |= self.zwischenbild(None, Duration::from_millis(3)).is_some();
                if rollflaeche::stand().is_none() {
                    break;
                }
            }
            assert!(zeigte, "{name}: rollte im Ring");
            self.ruhe(150);
            let (c, ist) = (self.fenster(), ausschnitt(self.a.bild(), self.fenster()));
            sys_neu();
            self.ruhe(250);
            let soll = ausschnitt(self.a.bild(), c);
            let w = (c.x1 - c.x0) as usize;
            let falsch = |i: usize| ist[i] != soll[i] && (abstand(ist[i], soll[i]) > darf_im_fenster(self.m, i, w, ist.len()) || darf_im_fenster(self.m, i, w, ist.len()) == 0);
            if let Some(i) = (0..ist.len()).find(|&i| falsch(i)) {
                let n = ist.iter().zip(&soll).filter(|(a, b)| a != b).count();
                let p = self.a.bild();
                foto(p, &format!("{name}_{}_ruhe_soll", self.m.viertel()));
                let mut q = Puffer { w: p.w, h: p.h, px: p.px.clone(), mass: p.mass };
                for (y, zeile) in (c.y0 as usize..).zip(ist.chunks(w)) {
                    let ab = y * q.gw() + c.x0 as usize;
                    q.px[ab..ab + w].copy_from_slice(zeile);
                }
                foto(&q, &format!("{name}_{}_ruhe_ist", self.m.viertel()));
                // (war das frische Bild selbst noch nicht fertig?)
                sys_neu();
                self.ruhe(500);
                let danach = ausschnitt(self.a.bild(), c);
                panic!("{name}, Wisch {nr}: nach der Ruhe anders bei ({}, {}), {n} Punkte, {:04x} statt {:04x}, danach {:04x}", i % w, i / w, ist[i], soll[i], danach[i]);
            }
        }
    }
}

/// Wie gut der Inhalt am Finger hängt, wenn das Programm für jeden Streifen
/// `bremse` µs braucht: (Bilder, davon mit Bewegung, grösster Rückstand in
/// Gerätepunkten, längster Stillstand in Bildern).
#[derive(Debug, Default, Clone, Copy)]
pub struct Folgt {
    pub bilder: u32,
    pub bewegt: u32,
    pub rueckstand: i32,
    pub stillstand: u32,
}

impl Geraet {
    /// Versatz des Rings, logisch.
    pub fn versatz_logisch(&self) -> Option<i32> {
        rollflaeche::stand().filter(|s| s.zeigt).map(|s| self.m.logisch(s.versatz))
    }

    pub fn folgt(&mut self, (x, y): (i32, i32), tempo: i32, bremse: u32) -> Folgt {
        kern::rollflaeche::BREMSE_US.store(bremse, Relaxed);
        let mut e = Folgt::default();
        let mut still = 0;
        let mut letzter = 0;
        let mut takt = Instant::now();
        let mut bild = |d: &mut Geraet, f| {
            let neu = d.bild(f);
            takt += Duration::from_millis(MS);
            std::thread::sleep(takt.saturating_duration_since(Instant::now()));
            neu
        };
        // der Finger liegt erst 3 Bilder still, dann zieht er 30 Bilder lang
        for i in 0..33 {
            let weg = (i - 2).max(0) * tempo;
            bild(self, Some((x, y - weg)));
            if i > 2 {
                let v = rollflaeche::stand().filter(|s| s.zeigt).map_or(0, |s| s.versatz);
                e.bilder += 1;
                still = if v == letzter { still + 1 } else { 0 };
                e.bewegt += u32::from(v != letzter);
                e.stillstand = e.stillstand.max(still);
                letzter = v;
                e.rueckstand = e.rueckstand.max((self.m.kante(weg) - v).abs());
            }
        }
        for _ in 0..200 {
            bild(self, None);
        }
        kern::rollflaeche::BREMSE_US.store(0, Relaxed);
        self.ruhe(100);
        e
    }

    /// Was das Programm fürs Rollen malt: 40 Bilder am Finger, dann 60 Bilder
    /// Schwung im Takt des Displays. (Punkte je gezeigtem Bild, Zeit fürs
    /// Zeichnen je Bild in µs, gezeigte Bilder)
    pub fn aufwand(&mut self, (x, y): (i32, i32), neu: bool) -> (u32, u32, u32) {
        rollflaeche::AUS.store(!neu, Relaxed);
        self.an_den_anfang((x, y));
        kern::fenster::MESSEN.store(true, Relaxed);
        self.bild(Some((x, y)));
        let _ = (kern::sys::gemalte_punkte_nehmen(), kern::sys::zeichnen_messung_nehmen());
        let mut takt = Instant::now();
        let mut bilder = 0;
        for i in 0..100 {
            bilder += u32::from(self.bild((i < 40).then_some((x, y - 4 * i))));
            takt += Duration::from_millis(MS);
            std::thread::sleep(takt.saturating_duration_since(Instant::now()));
        }
        let (punkte, zeit) = (kern::sys::gemalte_punkte_nehmen(), kern::sys::zeichnen_messung_nehmen().1);
        kern::fenster::MESSEN.store(false, Relaxed);
        self.ruhe(200);
        rollflaeche::AUS.store(false, Relaxed);
        (punkte / bilder.max(1), zeit / bilder.max(1), bilder)
    }

    /// Kurz tippen.
    pub fn tippen(&mut self, p: (i32, i32)) {
        for _ in 0..3 {
            self.bild(Some(p));
            std::thread::sleep(Duration::from_millis(4));
        }
        self.bild(None);
    }

    /// An den Anfang der Liste (alter Weg).
    pub fn an_den_anfang(&mut self, (x, y): (i32, i32)) {
        kern::sys::eingabe::maus(x, y, 0);
        kern::sys::eingabe::scroll(0, -1000);
        self.ruhe(120);
    }
}

/// Ein Programm und wo darin gewischt wird; je Stil, was abweichen darf.
struct Fall {
    name: &'static str,
    parameter: &'static str,
    p: (i32, i32),
    stile: &'static [(u8, Erlaubt)],
    /// was nach dem Start noch zu tun ist (Reiter wählen, Daten schicken)
    vor: fn(&mut Geraet),
}

const fn fall(name: &'static str, parameter: &'static str, p: (i32, i32), vor: fn(&mut Geraet)) -> Fall {
    Fall { name, parameter, p, stile: ALLE, vor }
}

const ALLE: &[(u8, Erlaubt)] = &[(0, Erlaubt::Glas), (1, Erlaubt::Ecken), (2, Erlaubt::Ecken)];
const LINIE: &[(u8, Erlaubt)] = &[(0, Erlaubt::Glas), (1, Erlaubt::Ecken), (2, Erlaubt::Linie)];
const KARTE: &[(u8, Erlaubt)] = &[(0, Erlaubt::Glas), (1, Erlaubt::Karte(1))];
const KARTE_ALT: &[(u8, Erlaubt)] = &[(0, Erlaubt::Glas), (1, Erlaubt::Karte(3)), (2, Erlaubt::Ecken)];
/// (im Stil „KolibriOS“ zeilenweise, mit Knöpfen oder anders)
const OHNE_ALT: &[(u8, Erlaubt)] = &[(0, Erlaubt::Glas), (1, Erlaubt::Ecken)];

fn nichts(_: &mut Geraet) {}

const FAELLE: &[Fall] = &[
    fall("appstore", "", (250, 240), nichts),
    fall("einstellungen", "style", (400, 200), nichts),
    fall("dateimanager", "/sys/viele", (400, 200), nichts),
    // Seitenleiste
    Fall { stile: KARTE, ..fall("einstellungen", "time", (90, 200), nichts) },
    Fall { stile: LINIE, ..fall("rss", "", (300, 210), nichts) },
    Fall { stile: LINIE, ..fall("rss", "", (300, 210), |d| d.druecken("rss", desktop::rss::K_MELDUNG + 1)) },
    fall("musik", "", (130, 180), nichts),
    fall("radio", "", (130, 160), nichts),
    Fall { stile: KARTE_ALT, ..fall("wol", "", (300, 210), nichts) },
    Fall { stile: OHNE_ALT, ..fall("taskmanager", "", (300, 200), nichts) },
    Fall { stile: OHNE_ALT, ..fall("bildbetrachter", "", (300, 200), galerie_laden) },
    fall("wlananalyse", "", (300, 210), |d| d.druecken("wlananalyse", desktop::wlananalyse::K_REITER + 1)),
    Fall { stile: KARTE_ALT, ..fall("netzwerk", "", (300, 210), |d| {
        d.druecken("netzwerk", desktop::netzwerk::K_REITER + 2);
        d.druecken("netzwerk", desktop::netzwerk::K_START);
        d.ruhe(1500);
    }) },
    fall("meshtastic", "", (300, 180), funk),
    fall("meshtastic", "", (300, 180), |d| {
        funk(d);
        d.druecken("meshtastic", desktop::meshtastic::K_REITER + 1);
    }),
    // Text, und die Liste daneben
    fall("notizen", "", (400, 200), |d| d.druecken("notizen", desktop::notizen::K_EINTRAG)),
    Fall { stile: OHNE_ALT, ..fall("notizen", "", (90, 200), notizen_laden) },
    // (im Stil „KolibriOS“ ein Menü ohne Bildlauf)
    Fall { stile: OHNE_ALT, ..fall("@menu", "mehr", (300, 200), nichts) },
    Fall { stile: KARTE_ALT, ..fall("@schnell", "", (150, 230), nichts) },
    Fall { stile: OHNE_ALT, ..fall("dateidialog", "", (200, 200), nichts) },
];

/// Ein Programm, das nur „Datei öffnen“ zeigt.
static DATEIDIALOG: kern::ProgrammEintrag = kern::ProgrammEintrag { name: "dateidialog", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: dateidialog };

fn dateidialog() {
    let _ = kolibri::dialog::datei_dialog(kolibri::dialog::Modus::Oeffnen, "/sys/viele", "", (420, 330), (10, 10));
}

/// Einmal durch die ganze Galerie: Danach sind alle Bilder geladen.
fn galerie_laden(d: &mut Geraet) {
    rollflaeche::AUS.store(true, Relaxed);
    kern::sys::eingabe::maus(300, 200, 0);
    for _ in 0..8 {
        kern::sys::eingabe::scroll_px(0, 150, true);
        d.ruhe(400);
    }
    kern::sys::eingabe::scroll_px(0, -100_000, true);
    d.ruhe(400);
    rollflaeche::AUS.store(false, Relaxed);
}

/// Einmal ans Ende der Notizen und zurück: Danach steht unter jeder ihre erste
/// Zeile. Das Programm liest sie erst, wenn sie bald zu sehen ist, und auf
/// einem vollen Rechner fehlte sie sonst noch in den ersten Bildern.
fn notizen_laden(d: &mut Geraet) {
    let (x, y) = (90, 200);
    rollflaeche::AUS.store(true, Relaxed);
    kern::sys::eingabe::maus(x, y, 0);
    for (weg, am_anfang) in [(100_000, false), (-100_000, true)] {
        kern::sys::eingabe::scroll_px(0, weg, true);
        // (es wartet erst, wenn es alle gelesen hat)
        let fertig = || rollflaeche::gezeichnet(x, y).is_some_and(|l| (l == 0) == am_anfang) && kern::fenster::mit_welt(|w| w.aktiv().and_then(|s| w.slots[s].as_ref()).is_some_and(|f| f.wartet));
        let t = Instant::now();
        while !fertig() {
            assert!(t.elapsed() < Duration::from_secs(60), "Notizen: liest noch");
            d.ruhe(20);
        }
    }
    d.ruhe(400);
    rollflaeche::AUS.store(false, Relaxed);
}

/// Vierzehn Knoten schreiben je eine Nachricht.
fn funk(d: &mut Geraet) {
    use desktop::mesh::{self, Benutzer, Data, Kopf, STANDARD_SCHLUESSEL};
    static NR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    let aether = AETHER.get().expect("Funk");
    for i in 0..14u32 {
        let b = Benutzer { id: format!("!0000be{i:02x}"), lang: format!("Knoten {i}"), kurz: format!("K{i}"), hw_model: 43, rolle: 0 };
        let text = format!("Nachricht {i}: {}", "ein paar Worte mehr ".repeat(i as usize % 5));
        for (portnum, payload) in [(mesh::PORT_KNOTENINFO, b.kodieren()), (mesh::PORT_TEXT, text.into_bytes())] {
            let k = Kopf { an: mesh::RUNDRUF, von: 0xBE00 + i, id: NR.fetch_add(1, Relaxed), hop_limit: 0, want_ack: false, via_mqtt: false, hop_start: 3, kanal: 8, next_hop: 0, relay: i as u8 };
            let p = mesh::paket_bauen(&STANDARD_SCHLUESSEL, &k, &Data { portnum, payload, ..Default::default() });
            aether.lock().unwrap().eingang.push_back((p, -70, 9.0));
        }
    }
    d.ruhe(1500);
}

static AETHER: std::sync::OnceLock<std::sync::Arc<std::sync::Mutex<desktop::sx1262::nachbildung::Aether>>> = std::sync::OnceLock::new();

/// Antwortet auf jede Adresse mit denselben 24 Meldungen.
struct Fest;
impl kern::abruf::Abrufer for Fest {
    fn text(&self, _: &str) -> Result<(i32, String), String> {
        let mut s = String::from(r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Probe</title>"#);
        for i in 0..24 {
            let text = (0..40).map(|k| format!("Satz {k} der langen Meldung mit etwas mehr Text.")).collect::<Vec<_>>().join(" ");
            s += &format!("<item><title>Meldung {i}: Neues aus aller Welt</title><link>https://example.org/{i}</link><description>{text}</description><pubDate>Mon, 21 Dec 2026 {:02}:30:00 +0100</pubDate></item>", i % 24);
        }
        Ok((200, s + "</channel></rss>"))
    }
}

/// Was nicht aus Dateien kommt: Netz, Funk, laufende Programme.
fn umgebung() {
    use kern::wlan::{Netz, Sicherheit, Simulation};
    kern::abruf::abrufer_setzen(Box::new(Fest));
    let netze = (0..14).map(|i| Netz { ssid: format!("Netz {i}"), rssi: -45 - 3 * i, kanal: 1 + i as u8 % 13, sicherheit: if i % 4 == 3 { Sicherheit::Offen } else { Sicherheit::Wpa2 }, ax: i % 2 == 0 });
    assert!(kern::wlan::treiber_setzen(Box::new(Simulation::neu(netze.map(|n| (n, "geheim12".into())).collect()))));
    kern::wlan::verbinden("Netz 0", "geheim12", false).unwrap();
    for ms in 0..60 {
        let _ = kern::wlan::wache(ms * 100);
    }
    let dienst = Box::leak(Box::new(std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap()));
    let port = dienst.local_addr().unwrap().port();
    desktop::netzwerk::PRUEF_PORT.store(port, Relaxed);
    desktop::netzwerk::test_bereich_setzen([127, 0, 0, 1], 12);
    // genug Programme, dass „Mehr“ im Startmenü rollt
    let mut alle = desktop::anwendungen();
    let mehr: Vec<_> = alle.iter().filter(|a| !a.auf_desktop).copied().collect();
    alle.extend(mehr.iter().cycle().take(130));
    desktop::shell::anwendungen_setzen(&alle);
    let _ = AETHER.set(desktop::sx1262::nachbildung::anmelden());
    let zeile = |i: usize| {
        let mut p = kern::ProzessInfo::neu(900 + i as u32, desktop::PROGRAMME[i + 6].name);
        p.faeden = 1;
        p.heap_belegt = 70_000 * i;
        p.heap_spitze = 90_000 * i;
        p.heap_groesse = 1 << 20;
        p
    };
    *desktop::taskmanager::TEST_LISTE.lock().unwrap() = (0..16).map(zeile).collect();
}

/// Zehn Mitteilungen für die Liste neben den Schnelleinstellungen.
fn mitteilungen(d: &mut Geraet) {
    for i in 0..10 {
        kern::datei::starten("/sys/@notify", &format!("\"Nummer {i}\\nText dazu\" -tI"));
    }
    d.ruhe(1000);
    d.ohne_mitteilung();
}

/// Daten für die Programme.
fn daten(wurzel: &std::path::Path) {
    let viele = wurzel.join("viele");
    std::fs::create_dir_all(&viele).unwrap();
    for i in 0..40 {
        if i % 5 == 0 {
            std::fs::create_dir_all(viele.join(format!("Ordner {i:02}"))).unwrap();
        } else {
            std::fs::write(viele.join(format!("Datei {i:02}.{}", ["txt", "mp3", "pdf", "bin"][i % 4])), vec![b'x'; i * 700]).unwrap();
        }
    }
    for i in 0..6u32 {
        let px: Vec<u32> = (0..64 * 48).map(|p| p * 1000 * (i + 1) & 0xFF_FFFF).collect();
        std::fs::write(viele.join(format!("Foto {i}.png")), spatz::image::encode_png(64, 48, &px)).unwrap();
    }
    let (musik, fotos) = (wurzel.join("Musik"), wurzel.join("Fotos"));
    std::fs::create_dir_all(&musik).unwrap();
    std::fs::create_dir_all(&fotos).unwrap();
    let ton = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/daten/Testton 1.mp3");
    for i in 0..26u32 {
        std::fs::copy(&ton, musik.join(format!("Lied {i:02}.mp3"))).unwrap();
    }
    for i in 0..48u32 {
        let px: Vec<u32> = (0..80 * 60).map(|p| p * 700 * (i + 1) & 0xFF_FFFF).collect();
        std::fs::write(fotos.join(format!("Bild {i:02}.png")), spatz::image::encode_png(80, 60, &px)).unwrap();
    }
    let notizen = wurzel.join("Notizen");
    std::fs::create_dir_all(&notizen).unwrap();
    for i in 0..14 {
        let text = (0..if i == 0 { 60 } else { 2 }).map(|k| format!("Zeile {k} der Notiz {i} mit etwas Text, der auch einmal umbricht")).collect::<Vec<_>>().join("\n");
        std::fs::write(notizen.join(format!("Notiz {i:02}.txt")), text).unwrap();
    }
    use std::io::Write;
    let mut ini = std::fs::OpenOptions::new().append(true).open(wurzel.join("settings/esp32os.ini")).unwrap();
    let sender: String = (0..24).map(|i| format!("Sender {i}=http://127.0.0.1:1/{i};")).collect();
    let geraete: String = (0..16).map(|i| format!("Rechner {i}=02:00:00:00:00:{i:02X};")).collect();
    writeln!(ini, "radio={sender}\nwol={geraete}\nrss=Probe=https://example.org/feed;\nmesh=a0123456;ESP32-OS Test;E32").unwrap();
}

/// Jede Liste jedes Programms, dazu am App-Store alles, was nicht vom Programm
/// abhängt: Treffer nach dem Rollen, Tippen beim Ausrollen, Ende mitten im
/// Lauf. `ROLL_NUR` (Name oder „kern“) beschränkt es; mit `ROLL_MESSEN` wird
/// statt verglichen gezählt, was die Programme je Bild malen.
pub fn alles(m: Mass) {
    ausfaelle_merken();
    let nur = std::env::var("ROLL_NUR").unwrap_or_default();
    let messen = std::env::var_os("ROLL_MESSEN").is_some();
    let mut d = Geraet::neu("rollen", m, daten);
    umgebung();
    if nur.is_empty() || nur == "@schnell" {
        mitteilungen(&mut d);
    }
    // (erst am Ende scheitern: Jeder Fall steht für sich)
    let mut fehler = Vec::new();
    for (nr, f) in FAELLE.iter().enumerate().filter(|f| nur.is_empty() || nur == f.1.name) {
        for &(stil, erlaubt) in f.stile {
            d.stil(stil);
            let name = format!("{}{nr}_{stil}", f.name);
            let pid = d.starten(f.name, f.parameter);
            let e = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                (f.vor)(&mut d);
                // (unter Last kommen die Daten später)
                let t = Instant::now();
                while !rollflaeche::zu_rollen() && t.elapsed() < Duration::from_secs(10) {
                    d.ruhe(100);
                }
                if messen {
                    let (alt, neu) = (d.aufwand(f.p, false), d.aufwand(f.p, true));
                    return println!("{name}: je Bild alt {} Punkte, {} µs ({} Bilder), neu {} Punkte, {} µs ({} Bilder)", alt.0, alt.1, alt.2, neu.0, neu.1, neu.2);
                }
                let e = d.pruefe(&name, f.p, erlaubt);
                println!("{name}: {e:?}");
                d.pruefe_ruhelage(&name, f.p);
            }));
            if e.is_err() {
                fehler.push(name);
            }
            rollflaeche::AUS.store(false, Relaxed);
            d.beenden(pid);
        }
    }
    assert!(fehler.is_empty(), "{fehler:?}");
    d.stil(0);
    if messen || !nur.is_empty() && nur != "kern" {
        return;
    }
    let p = (250, 240);
    if nur.is_empty() {
        treffer(&mut d);
    }
    ende(&mut d);
    leck(&mut d);
    let pid = d.starten("appstore", "");
    for (tempo, bremse) in [(3, 0), (3, 15_000), (6, 15_000), (12, 15_000), (6, 30_000)] {
        d.an_den_anfang(p);
        let f = d.folgt(p, tempo, bremse);
        println!("{tempo} Punkte je Bild, {} ms je Streifen: {f:?}", bremse / 1000);
        if bremse * tempo as u32 <= 90_000 {
            assert!(f.stillstand <= 2 && f.bewegt >= f.bilder - 2, "hängt am Finger: {f:?}");
        }
    }
    d.beenden(pid);
}

/// Nach dem Rollen und nach dem Ende des Programms bleibt im System-Heap
/// nichts liegen (Ring, Grund und Streifenpuffer gehören dorthin).
fn leck(d: &mut Geraet) {
    for (name, p) in [("appstore", (250, 240)), ("notizen", (90, 200))] {
        let mut belegt = Vec::new();
        for runde in 0..5 {
            let pid = d.starten(name, "");
            for i in 0..=10 {
                d.bild(Some((p.0, p.1 - 10 * i)));
                std::thread::sleep(Duration::from_millis(8));
            }
            if runde % 2 == 0 {
                d.ruhe(300);
            }
            d.beenden(pid);
            for _ in 0..4 {
                kern::aufraeumen();
                std::thread::sleep(Duration::from_millis(60));
            }
            belegt.push(kern::system_belegt() - kern::pc_plattform_belegt());
        }
        println!("{name}: im System-Heap {belegt:?}");
        // (die erste Runde füllt Zwischenspeicher)
        assert!(belegt[4] - belegt[1] < 3 * 1024, "{name}: {belegt:?}");
    }
}

/// Gleich nach dem Rollen (auch bevor das Programm das Fensterbild neu
/// gezeichnet hat) trifft ein Tipp die Zeile, die dort zu sehen ist; ein Tipp
/// beim Ausrollen hält nur an.
fn treffer(d: &mut Geraet) {
    use desktop::appstore::{K_ZEILE, KATALOG, sichtbar};
    let p = (250, 240);
    let pid = d.starten("appstore", "");
    // Programme ohne eigenes Abbild: Ein Tipp entfernt sie sofort
    let einfach: Vec<usize> = (0..KATALOG.len()).filter(|&i| KATALOG[i].abbild.is_none()).collect();
    kern::rollflaeche::BREMSE_US.store(8_000, Relaxed);
    let mut getroffen = 0;
    for warten in [0, 1, 3, 40] {
        d.an_den_anfang(p);
        for i in 0..=10 {
            d.bild(Some((p.0, p.1 - 12 * i)));
            std::thread::sleep(Duration::from_millis(8));
        }
        // ohne Schwung loslassen
        for _ in 0..8 {
            d.bild(Some((p.0, p.1 - 120)));
            std::thread::sleep(Duration::from_millis(8));
        }
        for _ in 0..=warten {
            d.bild(None);
            std::thread::sleep(Duration::from_millis(2));
        }
        // Knopf einer Zeile in der Mitte: aus der Lage berechnet
        let oben = d.versatz_logisch().unwrap_or(120);
        assert_eq!(oben, 120, "gerollt wie gewischt");
        let (zeile, ziel) = einfach
            .iter()
            .filter_map(|&i| Some((i, kern::fenster::knopf_mitte("appstore", K_ZEILE + i as u32)?)))
            .find(|z| rollflaeche::stand().is_none() && (120..230).contains(&z.1.1))
            .unwrap_or_else(|| {
                // (das Fenster kennt die neue Lage noch nicht: rechnen)
                let i = einfach.iter().copied().find(|&i| (3..5).contains(&i)).unwrap();
                (i, desktop::appstore::knopf_bei_versatz(i, 120))
            });
        let vorher: Vec<bool> = KATALOG.iter().map(|e| sichtbar(e.programm)).collect();
        d.tippen(ziel);
        let t = Instant::now();
        while sichtbar(KATALOG[zeile].programm) == vorher[zeile] {
            assert!(t.elapsed() < Duration::from_secs(5), "Tipp auf Zeile {zeile} bei {ziel:?} ({warten} Bilder nach dem Rollen)");
            d.bild(None);
            std::thread::sleep(Duration::from_millis(4));
        }
        let anders: Vec<usize> = (0..KATALOG.len()).filter(|&i| sichtbar(KATALOG[i].programm) != vorher[i]).collect();
        assert_eq!(anders, [zeile], "genau die getippte Zeile");
        getroffen += 1;
        d.ruhe(200);
    }
    assert_eq!(getroffen, 4);
    // Ausrollen: Der Tipp hält an und drückt nichts
    d.an_den_anfang(p);
    let vorher: Vec<bool> = KATALOG.iter().map(|e| sichtbar(e.programm)).collect();
    for i in 0..=6 {
        d.bild(Some((p.0, p.1 - 14 * i)));
        std::thread::sleep(Duration::from_millis(12));
    }
    for _ in 0..4 {
        d.bild(None);
        std::thread::sleep(Duration::from_millis(12));
    }
    assert!(rollflaeche::stand().is_some_and(|s| !s.ruht), "rollt aus");
    d.tippen((560, 180));
    let halt = rollflaeche::stand().map(|s| s.versatz);
    d.ruhe(200);
    assert!(halt.is_none_or(|h| h < d.m.kante(400)));
    assert_eq!(vorher, KATALOG.iter().map(|e| sichtbar(e.programm)).collect::<Vec<_>>(), "nichts gedrückt");
    kern::rollflaeche::BREMSE_US.store(0, Relaxed);
    d.beenden(pid);
}

/// Ein Programm endet mitten im Schwung, schliesst oder wird verschoben: Der
/// Ring ist weg, und das nächste rollt wieder.
fn ende(d: &mut Geraet) {
    let p = (250, 240);
    for art in ["beendet", "abgeräumt", "minimiert", "verschoben"] {
        let pid = d.starten("appstore", "");
        // (ist der PC gerade langsam, war der Wisch zu langsam für Schwung)
        let schwung = (0..5).any(|_| {
            for i in 0..=6 {
                d.bild(Some((p.0, p.1 - 14 * i)));
                std::thread::sleep(Duration::from_millis(8));
            }
            for _ in 0..3 {
                d.bild(None);
                std::thread::sleep(Duration::from_millis(4));
            }
            let da = rollflaeche::stand().is_some_and(|s| s.zeigt && !s.ruht);
            if !da {
                d.ruhe(200);
            }
            da
        });
        assert!(schwung, "{art}: rollt aus");
        let slot = kern::fenster::mit_welt(|w| w.aktiv()).unwrap();
        let (sicht, vorher) = (rollflaeche::stand().unwrap().sicht, d.fenster());
        match art {
            "beendet" => drop(kern::beende(pid)),
            "abgeräumt" => drop(kern::zwangsbeenden(pid, 2000)),
            "minimiert" => drop(kern::sys::minimieren(slot as u32, 0)),
            _ => kern::sys::eingabe::verschieben(slot, 6, 5),
        }
        d.ruhe(400);
        assert!(rollflaeche::stand().is_none(), "{art}: kein Ring mehr");
        // das Bild ist das ganz gezeichnete
        let mut voll = Puffer::fuer_display(640, kern::fenster::hoehe() as usize, 0);
        kern::sys::komponieren(&mut voll, true);
        if art == "verschoben" {
            // (das Fenster behält sein Glas, auch unter der Liste, bis das
            // Programm es neu zeichnet: verglichen wird am alten Ort)
            let neu = d.fenster();
            let ist = ausschnitt(&voll, sicht.verschoben(neu.x0 - vorher.x0, neu.y0 - vorher.y0));
            kern::sys::eingabe::verschieben(slot, -6, -5);
            kern::sys::eingabe::verschieben_ende();
            assert_eq!(d.fenster(), vorher, "{art}: wieder zurück");
            sys_neu();
            d.ruhe(600);
            assert!(ist == ausschnitt(d.a.bild(), sicht), "{art}: ganz gezeichnet");
        }
        if kern::liste().iter().any(|q| q.pid == pid) {
            d.beenden(pid);
        }
    }
}
