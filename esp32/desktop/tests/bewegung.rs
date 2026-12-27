//! Bewegung im Takt des Displays: Was Programme selbst bewegen, kommt in jedem
//! ausgegebenen Bild ein Stück weiter – kein Bild ohne Bewegung, keines
//! doppelt gezeichnet, und die Schritte sind gleich lang.
//!
//! Die Zeit stellt der Test selbst weiter ([`handuhr`]), von Bild zu Bild: So
//! kommt auf einem vollen Rechner dasselbe heraus wie auf einem leeren.
//!
//! `BEWEGUNG_ZEITEN=1` zeigt, was die Bilder kosten (`--nocapture`, µs am PC;
//! am Board 25- bis 40-mal so viel), `BEWEGUNG_NUR=Regen,Musik` nur einen Teil.
use kern::grafik::Puffer;
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::Mass;
use kern::{KernAlloc, handuhr, sys};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Ein Bildwechsel (60 Hz).
const TAKT: Duration = Duration::from_micros(16_640);

/// Das Display: gibt alle [`TAKT`] ein Bild aus, wenn es etwas Neues gibt.
struct Schirm {
    kacheln: Kachelschirm<1>,
    kachel: Puffer,
    fb: Puffer,
    /// Finger und seine Zeit (ms)
    g: desktop::gesten::Gesten,
    t: u64,
    /// Wann der Tonausgang das nächste Mal Frames abholt (ns), wenn er läuft
    ton: Option<u64>,
}

/// Ausschnitt eines Bilds in Gerätepunkten.
type Teil = Vec<u16>;

impl Schirm {
    fn neu() -> Schirm {
        let (kw, kh) = kachel();
        Schirm { kacheln: Kachelschirm::default(), kachel: Puffer::fuer_display(kw as usize, kh as usize, 0), fb: Puffer::fuer_display(640, kern::fenster::hoehe() as usize, 0), g: Default::default(), t: 1000, ton: None }
    }

    /// Die Zeit um `d` weiter, samt Tonausgang: Der holt alle 11,6 ms 256
    /// Frames ab, wie die Firmware.
    fn weiter(&mut self, d: Duration) {
        handuhr::weiter(d);
        while let Some(t) = self.ton.filter(|&t| t <= kern::zeit::nanos()) {
            kern::ton::dazumischen(&mut [0i16; 512]);
            self.ton = Some(t + 256 * 1_000_000_000 / u64::from(kern::ton::RATE));
        }
    }

    fn bild(&mut self) -> bool {
        let (kachel, fb) = (&mut self.kachel, &mut self.fb);
        self.kacheln.aktualisieren(0, &mut |a| {
            for i in 0..a.anzahl() {
                let g = kachel.mass.clip(a.stueck(i));
                a.zeichnen(i, kachel);
                let (gw, kw, b) = (fb.gw(), kachel.gw(), (g.x1 - g.x0) as usize);
                for y in 0..(g.y1 - g.y0) as usize {
                    let von = (g.y0 as usize + y) * gw + g.x0 as usize;
                    fb.px[von..von + b].copy_from_slice(&kachel.px[y * kw..y * kw + b]);
                }
            }
        })
    }

    /// `ms` lang ausgeben; liefert je Bildwechsel den Ausschnitt `l` (logische
    /// Punkte) des Schirms.
    fn laufen(&mut self, ms: u64, l: (i32, i32, i32, i32)) -> Vec<Teil> {
        let mut teile = Vec::new();
        let g = self.fb.mass.clip(kern::grafik::Clip { x0: l.0, y0: l.1, x1: l.0 + l.2, y1: l.1 + l.3 });
        for _ in 0..Duration::from_millis(ms).div_duration_f32(TAKT) as u32 {
            self.bild();
            let gw = self.fb.gw();
            teile.push((g.y0..g.y1).flat_map(|y| self.fb.px[y as usize * gw + g.x0 as usize..y as usize * gw + g.x1 as usize].iter().copied()).collect());
            // Wer auf dieses Bild wartete, zeichnet gleich, die übrigen, wenn
            // ihre Zeit kommt
            for d in [Duration::ZERO, TAKT / 2, TAKT / 2] {
                self.weiter(d);
            }
        }
        teile
    }

    /// Kurz auf (`x`, `y`) tippen; danach ist der Finger eben erst weg.
    fn tippen(&mut self, x: i32, y: i32) {
        let t = self.t;
        self.t += 1000;
        for (d, p) in [(0, Some((x, y))), (50, Some((x, y))), (130, None)] {
            self.g.schritt(t + d, [p, None]);
            self.laufen(if d == 130 { 0 } else { 17 }, (0, 0, 1, 1));
        }
    }

    /// Von `von` nach `nach` ziehen, in jedem Bild ein Stück; liefert je Bild
    /// den Ausschnitt `l`. Der Finger liegt danach noch.
    fn ziehen(&mut self, von: (i32, i32), nach: (i32, i32), bilder: i32, l: (i32, i32, i32, i32)) -> Vec<Teil> {
        self.t += 1000;
        let bei = |i: i32| (von.0 + (nach.0 - von.0) * i / bilder, von.1 + (nach.1 - von.1) * i / bilder);
        let schritt = |i: i32| {
            self.g.schritt(self.t, [Some(bei(i)), None]);
            self.t += 17;
            // (der Finger meldet sich zwischen zwei Bildern)
            self.weiter(Duration::from_millis(5));
            self.laufen(17, l).remove(0)
        };
        (0..=bilder).map(schritt).collect()
    }

    fn loslassen(&mut self) {
        self.g.schritt(self.t, [None, None]);
        self.t += 1000;
    }

    /// Der ganze Schirm als Bild (`BEWEGUNG_BILD` = Ordner), zum Ansehen.
    fn foto(&self, name: &str) {
        if let Some(ziel) = std::env::var_os("BEWEGUNG_BILD") {
            let px: Vec<u32> = self.fb.px.iter().map(|&c| kern::grafik::von565(c)).collect();
            std::fs::write(std::path::Path::new(&ziel).join(format!("{name}.png")), spatz::image::encode_png(self.fb.gw(), self.fb.gh(), &px)).unwrap();
        }
    }

    fn bis(&mut self, was: &str, f: impl Fn() -> bool) {
        for _ in 0..200 {
            if f() {
                return;
            }
            self.laufen(50, (0, 0, 1, 1));
        }
        panic!("Zeitüberschreitung: {was}");
    }
}

/// Wie viele Bilder in der Sekunde hat die Bewegung? Dazu, was sie kosten.
fn bilder_je_sekunde(was: &str, teile: &[Teil]) -> f32 {
    let neu = teile.windows(2).filter(|w| w[0] != w[1]).count();
    let rate = neu as f32 / ((teile.len() - 1) as f32 * TAKT.as_secs_f32());
    if std::env::var_os("BEWEGUNG_ZEITEN").is_some() {
        println!("== {was}: {rate:.1} Bilder/s");
        sys::profil_nehmen().iter().for_each(|z| println!("   {z}"));
    }
    rate
}

/// Wie [`bilder_je_sekunde`] für eine kurze Bewegung: Zahl der verschiedenen
/// Bilder am Stück.
fn wechsel(was: &str, teile: &[Teil]) -> usize {
    let n = teile.chunk_by(|a, b| a != b).map(|c| c.len() - 1).max().unwrap_or(0);
    if std::env::var_os("BEWEGUNG_ZEITEN").is_some() {
        println!("== {was}: {n} Bilder am Stück");
        sys::profil_nehmen().iter().for_each(|z| println!("   {z}"));
    }
    n
}

fn wetter_antwort(code: u32) -> String {
    format!(r#"{{"current":{{"time":"2026-11-25T14:30","temperature_2m":4.6,"relative_humidity_2m":81,"weather_code":{code},"is_day":1,"wind_speed_10m":12.3}},"daily":{{"time":["2026-11-25","2026-11-26","2026-11-27","2026-11-28","2026-11-29"],"weather_code":[61,3,0,71,95],"temperature_2m_max":[6.1,5.0,7.9,1.0,9.4],"temperature_2m_min":[1.2,-0.4,-2.0,-3.5,4.0]}}}}"#)
}

/// Wettercode der nächsten Antwort.
static CODE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(61);

struct Fest;
impl kern::abruf::Abrufer for Fest {
    fn text(&self, url: &str) -> Result<(i32, String), String> {
        if url.contains("/v1/forecast") { Ok((200, wetter_antwort(CODE.load(Relaxed)))) } else { Ok((404, String::new())) }
    }
}

/// Lage des grossen Wettersymbols auf dem Schirm (logisch).
fn symbol() -> (i32, i32, i32, i32) {
    // (vom Knopf „Neu laden“ aus gerechnet)
    let (x, y) = desktop::ui::knopf_mitte("wetter", desktop::wetter::K_NEU).expect("Knopf");
    (x - (desktop::breites_fenster().1 - 10 - 31) + 27, y - 23 + 44, 84, 84)
}

/// Weg des Tropfens in der linken Spalte je Bild, in Punkten des Symbols (64
/// hoch) – nur Bilder, in denen er ganz unter der Wolke steht.
fn tropfen(teile: &[Teil], seite: usize) -> Vec<f32> {
    let e = seite as f32 / 64.0;
    // Punkte der Spalte: schräg wie der Tropfen, zwischen Wolke und Boden
    let punkte: Vec<(usize, f32)> = (0..seite * seite)
        .filter_map(|i| {
            let (x, y) = (((i % seite) as f32 + 0.5) / e, ((i / seite) as f32 + 0.5) / e);
            ((42.0..60.0).contains(&y) && (x + (y - 38.0) / 3.0 - 21.0).abs() < 2.6).then_some((i, y))
        })
        .collect();
    let hell = |c: u16| i32::from(c >> 5 & 63) * 2 + i32::from(c >> 11) * 2 + i32::from(c & 31);
    // der Grund: was dort meistens steht
    let grund: Vec<i32> = punkte
        .iter()
        .map(|p| {
            let mut v: Vec<i32> = teile.iter().map(|t| hell(t[p.0])).collect();
            v.sort_unstable();
            v[v.len() * 3 / 4]
        })
        .collect();
    let lage = |t: &Teil| -> (f32, f32) { punkte.iter().zip(&grund).map(|(p, g)| ((g - hell(t[p.0])).abs() as f32, p.1)).filter(|w| w.0 > 6.0).fold((0.0, 0.0), |(m, s), (w, y)| (m + w, s + w * y)) };
    let lagen: Vec<(f32, f32)> = teile.iter().map(lage).collect();
    let voll = lagen.iter().fold(0.0f32, |a, l| a.max(l.0));
    lagen.windows(2).filter(|w| w.iter().all(|l| l.0 > 0.93 * voll)).map(|w| w[1].1 / w[1].0 - w[0].1 / w[0].0).collect()
}

fn wetter(s: &mut Schirm, code: u32) -> Vec<Teil> {
    CODE.store(code, Relaxed);
    let pid = kern::datei::starten("/sys/wetter", "zeigen:47.3667:8.55:Test");
    assert!(pid > 0);
    s.bis("Wetter da", || desktop::ui::knopf_mitte("wetter", desktop::wetter::K_NEU).is_some());
    s.laufen(1500, (0, 0, 1, 1));
    let _ = sys::profil_nehmen();
    let teile = s.laufen(3000, symbol());
    if code == 61 {
        // in der Taskleiste zeichnet es nicht weiter
        let slot = sys::fenster_liste().iter().find(|f| f.pid == pid as u32).expect("Fenster").slot as u32;
        sys::minimieren(0, slot);
        s.laufen(700, (0, 0, 1, 1));
        let _ = sys::profil_nehmen();
        s.laufen(800, (0, 0, 1, 1));
        let gemalt = sys::profil_us();
        assert!(!gemalt.iter().any(|z| z.0.starts_with("wetter")), "minimiert und zeichnet: {gemalt:?}");
        sys::minimieren(2, slot);
        s.laufen(700, (0, 0, 1, 1));
        // … und nicht, wenn das Hintergrundlicht aus ist
        desktop::sperre::SCHONER.store(true, Relaxed);
        s.laufen(200, (0, 0, 1, 1));
        let _ = sys::profil_nehmen();
        s.laufen(600, (0, 0, 1, 1));
        let gemalt = sys::profil_us();
        assert!(!gemalt.iter().any(|z| z.0.starts_with("wetter")), "Schirm aus und zeichnet: {gemalt:?}");
        desktop::sperre::SCHONER.store(false, Relaxed);
    }
    s.foto(&format!("wetter_{code}"));
    kern::zwangsbeenden(pid as u32, 2000);
    s.laufen(400, (0, 0, 1, 1));
    teile
}

/// Drei Töne, die verschieden schnell an- und abschwellen.
fn lied(sekunden: u32) -> Vec<u8> {
    let rate = kern::ton::RATE;
    let ton = |i: u32, hz: f32, takt: f32| {
        let t = i as f32 / rate as f32;
        (t * hz * std::f32::consts::TAU).sin() * (0.5 + 0.5 * (t * takt * std::f32::consts::TAU).sin())
    };
    let pcm: Vec<u8> = (0..sekunden * rate).flat_map(|i| (((ton(i, 110.0, 1.7) + ton(i, 700.0, 2.3) + ton(i, 3000.0, 3.1)) * 9000.0) as i16).to_le_bytes()).collect();
    let mut w = b"RIFF".to_vec();
    w.extend((36 + pcm.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    for (v, n) in [(16, 4), (1, 2), (1, 2), (rate, 4), (rate * 2, 4), (2, 2), (16, 2)] {
        w.extend(&v.to_le_bytes()[..n]);
    }
    w.extend(b"data");
    w.extend((pcm.len() as u32).to_le_bytes());
    w.extend(pcm);
    w
}

#[test]
fn im_takt_des_displays() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_bewegung_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nwidgets=0\nstyle=glass\nmotion=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::mass::display_setzen(Mass::ZWEI);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    for p in ["/sys", "/rd/1", "/sd0/1"] {
        kern::datei::einhaengen(p, &wurzel);
    }
    assert!(kern::abruf::abrufer_setzen(Box::new(Fest)));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::fenster::MESSEN.store(true, Relaxed);
    handuhr::anhalten();
    kern::starte_name("@start").unwrap();
    let mut s = Schirm::neu();
    s.laufen(2500, (0, 0, 1, 1));
    kern::fenster::BEWEGUNG.store(true, Relaxed);

    let nur = std::env::var("BEWEGUNG_NUR").ok();
    let dran = |name: &str| nur.as_ref().is_none_or(|n| n.split(',').any(|n| n == name));
    for (code, name) in [(61, "Regen"), (0, "Sonne"), (2, "wolkig"), (3, "bedeckt"), (45, "Nebel"), (71, "Schnee"), (95, "Gewitter")] {
        if !dran(name) {
            continue;
        }
        let teile = wetter(&mut s, code);
        let rate = bilder_je_sekunde(name, &teile);
        if code == 61 {
            let wege = tropfen(&teile, 168);
            // 27 Punkte in 0,85 s
            let soll = 27.0 / 0.85 * TAKT.as_secs_f32();
            let gut = wege.iter().filter(|w| (soll * 0.6..soll * 1.4).contains(*w)).count();
            assert!(rate >= 55.0, "{name}: {rate:.1} Bilder/s");
            assert!(wege.len() > 8 && gut * 10 >= wege.len() * 9, "Tropfen fallen ungleichmässig (soll {soll:.2}): {wege:?}");
        }
    }

    if dran("Musik") {
        klangbild(&mut s, &wurzel);
    }
    if dran("Uhr") {
        uhr(&mut s);
    }
    if dran("Solitaer") {
        use desktop::solitaer::{FX, FY, stapel_mitte};
        let (x, y) = stapel_mitte();
        let pid = spiel(&mut s, "solitaer", || !desktop::solitaer::zuletzt().is_empty());
        zug(&mut s, "Solitaer", (FX + 5 + x, FY + 48 + y), (FX + 5, FY + 48, 540, 250), 170);
        kern::zwangsbeenden(pid, 2000);
    }
    if dran("Paare") {
        use desktop::paare::{FX, FY, KW, karte_mitte, kh};
        let pid = spiel(&mut s, "paare", || !desktop::paare::zuletzt().is_empty());
        let (x, y) = karte_mitte(8);
        let (x, y) = (FX + 5 + x, FY + 48 + y);
        zug(&mut s, "Paare", (x, y), (x - KW / 2 - 4, y - kh() / 2 - 4, KW + 8, kh() + 8), 220);
        kern::zwangsbeenden(pid, 2000);
    }
    if dran("Vier") {
        use desktop::vier::{BX, BY, FX, FY, REIHEN, zelle, feld_mitte};
        let pid = spiel(&mut s, "vier", || !desktop::vier::zuletzt().is_empty());
        let (x, y) = feld_mitte(3, 2);
        // (fällt über sechs Felder und springt einmal)
        zug(&mut s, "Vier", (FX + 5 + x, FY + 48 + y), (FX + 5 + BX + 3 * zelle(), FY + 48 + BY, zelle(), REIHEN as i32 * zelle()), 450);
        kern::zwangsbeenden(pid, 2000);
    }
    if dran("Schach") {
        use desktop::schach::{BX, BY, FX, FY, feld_mitte, zelle};
        let pid = spiel(&mut s, "schach", || !desktop::schach::zuletzt().is_empty());
        let [von, nach] = ["b1", "c3"].map(|f| feld_mitte(f, true)).map(|(x, y)| (FX + 5 + x, FY + 48 + y));
        s.tippen(von.0, von.1);
        s.laufen(300, (0, 0, 1, 1));
        zug(&mut s, "Schach", nach, (FX + 5 + BX, FY + 48 + BY + 5 * zelle(), 4 * zelle(), 3 * zelle()), 180);
        kern::zwangsbeenden(pid, 2000);
    }
    if dran("Schieber") {
        use desktop::zahlenschieber::{BRETT, BX, BY, FX, FY, START};
        // je Reihe andere Wege, einmal wird verschmolzen
        START[0].store(0x1120_3000, Relaxed);
        START[1].store(0x2100_1000, Relaxed);
        let pid = spiel(&mut s, "zahlenschieber", || !desktop::zahlenschieber::zuletzt().is_empty());
        zug_nach(&mut s, "Schieber", |_| sys::eingabe::taste(0xB300), (FX + 5 + BX, FY + 48 + BY, BRETT, BRETT), 240);
        kern::zwangsbeenden(pid, 2000);
    }
    if dran("Schlange") {
        use desktop::schlange::{BX, by, FX, FY, SAAT, SPALTEN, ZELLE, feld_mitte};
        SAAT.store(7, Relaxed);
        let pid = spiel(&mut s, "schlange", || !desktop::schlange::zuletzt().is_empty());
        // ein Tipp vor den Kopf: geradeaus los, von Feld zu Feld ohne Halt
        let (x, y) = feld_mitte(16, 6);
        s.tippen(FX + 5 + x, FY + 48 + y);
        s.laufen(250, (0, 0, 1, 1));
        let _ = sys::profil_nehmen();
        let teile = s.laufen(2000, (FX + 5 + BX, FY + 48 + by() + 6 * ZELLE, SPALTEN * ZELLE, ZELLE));
        let rate = bilder_je_sekunde("Schlange", &teile);
        s.foto("schlange");
        assert!(rate >= 55.0, "Schlange: {rate:.1} Bilder/s, {}", desktop::schlange::zuletzt());
        kern::zwangsbeenden(pid, 2000);
    }
    if dran("Reiter") {
        reiter(&mut s);
    }
    if dran("Uebersicht") {
        uebersicht(&mut s);
    }
    if dran("WlanKarte") {
        wlan_karte(&mut s, &wurzel);
    }
    if dran("Regler") {
        regler(&mut s, &wurzel);
    }
    if dran("Widgets") {
        widgets(&mut s);
    }
    if dran("Meldung") {
        meldung(&mut s);
    }
    if dran("Galerie") {
        galerie(&mut s, &wurzel);
    }
    if dran("Foto") {
        foto(&mut s, &wurzel);
    }
    if dran("Speicher") {
        CODE.store(61, Relaxed);
        std::fs::write(wurzel.join("Lied.wav"), lied(10)).unwrap();
        s.ton = Some(kern::zeit::nanos());
        for (programm, arg) in [("wetter", "zeigen:47.3667:8.55:Test"), ("musik", "/sd0/1/Lied.wav")] {
            speicher(&mut s, programm, arg);
        }
    }
    let _ = std::fs::remove_dir_all(&wurzel);
}

fn spiel(s: &mut Schirm, name: &str, offen: impl Fn() -> bool) -> u32 {
    let pid = kern::starte_name(name).unwrap();
    s.bis(name, offen);
    s.laufen(800, (0, 0, 1, 1));
    pid
}

/// Ein Tipp löst eine Bewegung von `ms` aus: Bis auf zwei bringt sie jedes
/// Bild weiter (am Anfang und am Ende ist es weniger als ein Punkt).
fn zug(s: &mut Schirm, was: &str, (x, y): (i32, i32), l: (i32, i32, i32, i32), ms: u64) {
    zug_nach(s, was, |s| s.tippen(x, y), l, ms);
}

/// Wie [`zug`], ausgelöst von `los`.
fn zug_nach(s: &mut Schirm, was: &str, los: impl FnOnce(&mut Schirm), l: (i32, i32, i32, i32), ms: u64) {
    let _ = sys::profil_nehmen();
    los(s);
    let teile = s.laufen(ms + 300, l);
    let n = wechsel(was, &teile);
    if let Some(ziel) = std::env::var_os("BEWEGUNG_BILD") {
        // drei Bilder von unterwegs übereinander
        let breit = kern::mass::display().laenge(l.2) as usize;
        let ab = teile.windows(2).position(|w| w[0] != w[1]).unwrap_or(0);
        let px: Vec<u32> = [1, 2, 3].iter().flat_map(|i| &teile[(ab + n * i / 4).min(teile.len() - 1)]).map(|&c| kern::grafik::von565(c)).collect();
        std::fs::write(std::path::Path::new(&ziel).join(format!("{was}.png")), spatz::image::encode_png(breit, px.len() / breit, &px)).unwrap();
    }
    let soll = Duration::from_millis(ms).div_duration_f32(TAKT) as usize;
    assert!(n + 2 >= soll, "{was}: {n} Bilder in {ms} ms, soll {soll}");
}

/// Die Auswahl der Reiter gleitet in jedem Programm, und unter ihr klingt
/// nicht noch der angetippte Knopf grau aus.
fn reiter(s: &mut Schirm) {
    use desktop::{minenfeld, rss, uhr, vier, wlananalyse};
    for (programm, id) in [("uhr", uhr::K_REITER + 2), ("minenfeld", minenfeld::K_OEFFNEN + 1), ("vier", vier::K_STUFE + 2), ("rss", rss::K_REITER + 2), ("wlananalyse", wlananalyse::K_REITER + 3)] {
        let pid = spiel(s, programm, || desktop::ui::knopf_mitte(programm, id).is_some());
        // (das Feld selbst; die Schiene darum trägt dieselbe Nummer)
        let l = kern::fenster::mit_welt(|w| {
            let f = w.slots.iter().flatten().find(|f| f.pid == pid)?.fenster.as_ref()?;
            f.knoepfe.iter().rev().find(|k| k.id == id && !k.kein_rahmen).map(|k| (f.x + k.x, f.y + k.y, k.w, k.h))
        });
        let l @ (x, y, b, h) = l.unwrap();
        let ruhig = s.laufen(17, l).remove(0);
        s.tippen(x + b / 2, y + h / 2);
        let teile = s.laufen(400, l);
        let n = wechsel(programm, &teile);
        assert!(n >= 4, "{programm}: Die Auswahl gleitet in {n} Bildern");
        // Bevor sie ankommt, sieht das rechte Viertel wieder aus wie vorher
        let breit = kern::mass::display().laenge(b) as usize;
        let rechts = |t: &Teil| -> Teil { t.chunks(breit).flat_map(|z| &z[breit * 3 / 4..]).copied().collect() };
        assert!(teile.iter().any(|t| rechts(t) == rechts(&ruhig)), "{programm}: ein grauer Kasten unter der Auswahl");
        kern::zwangsbeenden(pid, 2000);
        s.laufen(400, (0, 0, 1, 1));
    }
}

/// Die Fenster fahren in die Übersicht und zurück, eine Karte hängt am
/// Finger.
fn uebersicht(s: &mut Schirm) {
    use desktop::uebersicht::karte_mitte;
    let offen = |name: &str| sys::fenster_liste().iter().any(|f| f.titel == name);
    let ganz = (0, 0, 640, 312);
    let pids = ["kalender", "uhr", "rechner", "umrechner", "einstellungen"].map(|p| {
        let pid = kern::datei::starten(&format!("/sys/{p}"), "");
        assert!(pid > 0);
        s.laufen(1200, (0, 0, 1, 1));
        pid as u32
    });
    let auf = |s: &mut Schirm| {
        kern::starte_name("@uebersicht").unwrap();
        s.bis("Übersicht offen", || offen("@uebersicht"));
    };
    zug_nach(s, "Uebersicht", auf, ganz, 240);
    s.laufen(500, (0, 0, 1, 1));
    s.foto("uebersicht_ruht");
    // eine Karte der unteren Reihe über die obere ziehen
    let ziehen = |s: &mut Schirm, karte: usize, weg: i32, bild: &str| {
        let ruhe = s.fb.px.clone();
        let (x, y) = karte_mitte(karte).expect("Karte");
        let _ = sys::profil_nehmen();
        let teile = s.ziehen((x, y), (x, y - weg), 30, ganz);
        let n = wechsel(bild, &teile);
        s.foto(bild);
        assert!(n >= 24, "Karte am Finger: {n} Bilder am Stück von 30");
        // … und wieder zurück: nicht geschlossen, alles wie vorher
        let _ = s.ziehen((x, y - weg), (x, y - 20), 20, (0, 0, 1, 1));
        s.loslassen();
        s.laufen(300, (0, 0, 1, 1));
        let anders = s.fb.px.iter().zip(&ruhe).take(1280 * 624).filter(|(a, b)| a != b).count();
        assert_eq!(anders, 0, "{bild}: abgelegt sieht es anders aus");
    };
    ziehen(s, 4, 100, "uebersicht_zieht");
    zug_nach(s, "Uebersicht_zu", |s| s.tippen(320, 4), ganz, 200);
    s.bis("Übersicht zu", || !offen("@uebersicht"));
    // ein Fenster allein ist die grösste Karte
    for &p in &pids[..4] {
        kern::zwangsbeenden(p, 2000);
    }
    s.laufen(400, (0, 0, 1, 1));
    auf(s);
    s.laufen(800, (0, 0, 1, 1));
    ziehen(s, 0, 60, "uebersicht_zieht_allein");
    s.tippen(320, 4);
    s.bis("Übersicht zu", || !offen("@uebersicht"));
    kern::zwangsbeenden(pids[4], 2000);
    s.laufen(400, (0, 0, 1, 1));
}

/// Auf der WLAN-Karte zieht der Finger eine Wand.
fn wlan_karte(s: &mut Schirm, wurzel: &std::path::Path) {
    use desktop::wlankarte::{flaeche, gezeichnet};
    std::fs::write(wurzel.join("settings/wlankarte.txt"), "p 80 60 -42\np 260 50 -61\np 430 120 -79\nw 20 21 540 21\n").unwrap();
    let pid = kern::datei::starten("/sys/wlananalyse", "") as u32;
    s.laufen(1500, (0, 0, 1, 1));
    let (x, y) = desktop::ui::knopf_holen("wlananalyse", desktop::wlananalyse::K_REITER + 3).expect("Reiter");
    s.tippen(x, y);
    s.bis("Karte", || gezeichnet() == (3, 1));
    s.laufen(500, (0, 0, 1, 1));
    let (kx, ky) = (desktop::breites_fenster().0 + 5 + flaeche().0, desktop::wlananalyse::FY + 48 + flaeche().1);
    let karte = (kx, ky, flaeche().2, flaeche().3);
    let _ = sys::profil_nehmen();
    // (ab dem vierten Bild ist es eine Wand)
    let teile = s.ziehen((kx + 290, ky + 90), (kx + 380, ky + 150), 30, karte);
    let n = wechsel("Wand ziehen", &teile);
    s.foto("wlankarte_zieht");
    assert!(n >= 24, "Wand am Finger: {n} Bilder am Stück von 27");
    // Stück für Stück gezeichnet ist sie dieselbe wie auf einmal
    kern::fenster::neu_zeichnen(pid);
    let neu = s.laufen(500, karte).pop().unwrap();
    bilder_je_sekunde("Karte neu", &teile);
    assert!(teile.last() == Some(&neu), "die Wand am Finger sieht anders aus");
    s.loslassen();
    s.bis("Wand", || gezeichnet() == (3, 2));
    let teil = s.laufen(300, karte).pop().unwrap();
    bilder_je_sekunde("Wand fertig", &teile);
    s.foto("wlankarte");
    kern::fenster::neu_zeichnen(pid);
    assert!(s.laufen(500, karte).last() == Some(&teil), "die fertige Wand sieht anders aus");
    kern::zwangsbeenden(pid, 2000);
    s.laufen(400, (0, 0, 1, 1));
}

/// Regler folgen dem Finger, nicht nur von Stufe zu Stufe.
fn regler(s: &mut Schirm, wurzel: &std::path::Path) {
    use desktop::konfig::{HELLIGKEIT, LAUTSTAERKE};
    let alt = [&HELLIGKEIT, &LAUTSTAERKE].map(|w| w.load(Relaxed));
    let pid = kern::starte_name("@schnell").unwrap();
    s.bis("Schnelleinstellungen", || sys::fenster_liste().iter().any(|f| f.titel == "@schnell"));
    s.laufen(500, (0, 0, 1, 1));
    let (x, y) = desktop::schnell::mitte("hell").unwrap();
    let _ = sys::profil_nehmen();
    let teile = s.ziehen((x, y + 50), (x, y - 40), 30, (x - 24, y - 76, 48, 152));
    let n = wechsel("Regler", &teile);
    s.foto("regler_zieht");
    assert!(n >= 24, "Regler am Finger: {n} Bilder am Stück von 30");
    s.loslassen();
    s.laufen(400, (0, 0, 1, 1));
    s.foto("regler_ruht");
    // auf der Stufe eingerastet, wie frisch gezeichnet
    let platte = (430, 120, 210, 190);
    let ruht = s.laufen(100, platte).pop();
    kern::fenster::neu_zeichnen(pid);
    assert!(s.laufen(500, platte).pop() == ruht, "der Regler ruht anders, als er gezeichnet wird");
    assert_eq!(HELLIGKEIT.load(Relaxed), 8);
    kern::zwangsbeenden(pid, 2000);
    s.laufen(300, (0, 0, 1, 1));
    // dasselbe quer: Einstellungen und Musik
    use desktop::einstellungen::{regler_lage, regler_x};
    use desktop::musik::regler_punkt;
    std::fs::write(wurzel.join("Lied.wav"), lied(20)).unwrap();
    let (von, nach) = ((regler_x(2, 0, 10), regler_lage().1), (regler_x(7, 0, 10), regler_lage().1));
    for (programm, arg, von, nach) in [("einstellungen", "sound", von, nach), ("musik", "/sd0/1", regler_punkt(2), regler_punkt(7))] {
        LAUTSTAERKE.store(2, Relaxed);
        let pid = kern::datei::starten(&format!("/sys/{programm}"), arg) as u32;
        s.laufen(1500, (0, 0, 1, 1));
        let zeile = (von.0 - 60, von.1 - 24, nach.0 - von.0 + 120, 48);
        let _ = sys::profil_nehmen();
        let teile = s.ziehen(von, (nach.0 + 6, nach.1), 30, zeile);
        let n = wechsel(programm, &teile);
        s.foto(&format!("regler_{programm}"));
        assert!(n >= 24, "{programm}: Regler am Finger: {n} Bilder am Stück von 30");
        s.loslassen();
        s.laufen(400, (0, 0, 1, 1));
        assert_eq!(LAUTSTAERKE.load(Relaxed), 7, "{programm}");
        let ruht = s.laufen(100, zeile).pop();
        kern::fenster::neu_zeichnen(pid);
        assert!(s.laufen(500, zeile).pop() == ruht, "{programm}: der Regler ruht anders, als er gezeichnet wird");
        kern::zwangsbeenden(pid, 2000);
        s.laufen(300, (0, 0, 1, 1));
    }
    // Spulen: der Knopf auf dem Balken, auch zwischen zwei Sekunden
    let pid = kern::datei::starten("/sys/musik", "/sd0/1/Lied.wav") as u32;
    s.bis("Lied läuft", || desktop::musik::gesamt() > 1 && desktop::musik::zustand().1);
    s.laufen(1200, (0, 0, 1, 1));
    let (von, nach) = (desktop::musik::balken_punkt(200), desktop::musik::balken_punkt(700));
    let zeile = (von.0 - 20, von.1 - 11, nach.0 - von.0 + 40, 22);
    let _ = sys::profil_nehmen();
    let teile = s.ziehen(von, nach, 30, zeile);
    let n = wechsel("spulen", &teile);
    s.foto("regler_spulen");
    assert!(n >= 24, "Spulen: {n} Bilder am Stück von 30");
    s.loslassen();
    kern::zwangsbeenden(pid, 2000);
    s.laufen(300, (0, 0, 1, 1));
    // die Länge eines Passworts: 30 Bilder am Stück, auch zwischen zwei Längen
    let (rx, ry, rw, rh) = desktop::passwort::regler_lage();
    let pid = kern::datei::starten("/sys/passwordgen", "") as u32;
    s.laufen(1200, (0, 0, 1, 1));
    // (Knopf „Neu erzeugen“: Mitte bei 155, 218 im Fenster)
    let (kx, ky) = desktop::ui::knopf_mitte("passwordgen", desktop::passwort::K_NEU).expect("Knopf");
    let bei = |t: i32| (kx - 155 + rx + 19 + (rw - 38) * t / 10, ky - 218 - desktop::hoeher(20) + ry + rh / 2);
    let zeile = (bei(4).0 - 60, bei(4).1 - 24, bei(6).0 - bei(4).0 + 120, 48);
    let _ = sys::profil_nehmen();
    let teile = s.ziehen(bei(4), bei(6), 30, zeile);
    let n = wechsel("passwordgen", &teile);
    s.foto("regler_passwort");
    assert!(n >= 24, "Passwort: Regler am Finger: {n} Bilder am Stück von 30");
    s.loslassen();
    s.laufen(400, (0, 0, 1, 1));
    kern::zwangsbeenden(pid, 2000);
    s.laufen(300, (0, 0, 1, 1));
    for (w, v) in [&HELLIGKEIT, &LAUTSTAERKE].into_iter().zip(alt) {
        w.store(v, Relaxed);
    }
}

/// Ein Wisch blättert zum Widget, das hinter der Uhr liegt.
fn widgets(s: &mut Schirm) {
    use desktop::{shell::widget_mitte, widgets::{ALLE, Kachel::{Uhr, Wetter}}};
    desktop::konfig::widgets_setzen(ALLE.iter().fold(0, |b, k| b | k.bit()));
    s.bis("Widgets", || widget_mitte(Uhr).is_some());
    s.laufen(800, (0, 0, 1, 1));
    let (x, y) = widget_mitte(Uhr).unwrap();
    let l = (x - 110, y - 40, 220, 80);
    let wisch = |s: &mut Schirm| {
        let _ = s.ziehen((x, y + 20), (x, y - 20), 4, (0, 0, 1, 1));
        s.loslassen();
    };
    s.foto("widgets_vorher");
    zug_nach(s, "Widgets", wisch, l, 240);
    s.bis("geblättert", || widget_mitte(Wetter).is_some());
    s.laufen(300, l);
    s.foto("widgets_ruht");
    desktop::konfig::widgets_setzen(0);
    s.bis("ohne Widgets", || widget_mitte(Wetter).is_none());
    s.laufen(500, (0, 0, 1, 1));
}

/// Eine Meldung wächst aus ihrem Zeichen und geht wieder dorthin zurück.
fn meldung(s: &mut Schirm) {
    let offen = || sys::fenster_liste().iter().any(|f| f.titel.starts_with("@notify"));
    let ecke = (332, 0, 308, 100);
    let auf = |s: &mut Schirm| {
        assert!(kern::datei::starten("/sys/@notify", "'Bildschirmfoto\\nIm Ordner „Screenshots“ gespeichert' -tqO") > 0);
        s.bis("Meldung", offen);
    };
    zug_nach(s, "Meldung", auf, ecke, 200);
    s.laufen(300, (0, 0, 1, 1));
    s.foto("meldung_ruht");
    zug_nach(s, "Meldung_zu", |s| s.tippen(500, 30), ecke, 200);
    s.bis("Meldung weg", || !offen());
    s.laufen(400, (0, 0, 1, 1));
}

/// Die Galerie rollt mit dem Finger, auch während sie noch Bilder lädt.
fn galerie(s: &mut Schirm, wurzel: &std::path::Path) {
    let ordner = wurzel.join("Fotos");
    std::fs::create_dir_all(&ordner).unwrap();
    let (b, h) = (800u32, 540u32);
    for n in 0..60u32 {
        let px: Vec<u32> = (0..b * h).map(|i| 0xFF00_0000 | (n * 4) << 16 | ((i % b) * 255 / b) << 8 | ((i / b) * 255 / h)).collect();
        std::fs::write(ordner.join(format!("Bild{n:02}.png")), spatz::image::encode_png(b as usize, h as usize, &px)).unwrap();
    }
    let pid = kern::datei::starten("/sys/bildbetrachter", "") as u32;
    s.bis("Galerie", || desktop::ui::knopf_mitte("bildbetrachter", desktop::galerie::K_BILD).is_some());
    let sicht = (5, 60, 600, 240);
    for (name, von, nach) in [("Galerie lädt", 280, 80), ("Galerie rollt", 290, 70), ("Galerie zurück", 90, 260)] {
        let _ = sys::profil_nehmen();
        let teile = s.ziehen((300, von), (300, nach), 30, sicht);
        let n = wechsel(name, &teile);
        s.foto(&name.replace(' ', "_"));
        assert!(n >= 24, "{name}: {n} Bilder am Stück von 30");
        s.loslassen();
        s.laufen(300, (0, 0, 1, 1));
    }
    kern::zwangsbeenden(pid, 2000);
    std::fs::remove_dir_all(&ordner).unwrap();
    s.laufen(400, (0, 0, 1, 1));
}

/// Ein vergrössertes Foto hängt am Finger.
fn foto(s: &mut Schirm, wurzel: &std::path::Path) {
    use desktop::bildbetrachter::{K_FIT, SPALTE, stand};
    // weiche Farben mit einem Raster: Jeder Punkt Weg ist zu sehen
    let (b, h) = (1500u32, 1000u32);
    let px: Vec<u32> = (0..b * h)
        .map(|i| {
            let (x, y) = (i % b, i / b);
            let linie = if x % 50 < 2 || y % 50 < 2 { 60 } else { 0 };
            0xFF00_0000 | (x * 180 / b + linie) << 16 | (y * 180 / h + linie) << 8 | (255 - (x + y) * 180 / (b + h))
        })
        .collect();
    std::fs::write(wurzel.join("Foto.png"), spatz::image::encode_png(b as usize, h as usize, &px)).unwrap();
    let pid = kern::datei::starten("/sys/bildbetrachter", "/sd0/1/Foto.png") as u32;
    s.bis("Foto", || stand().contains("Foto.png"));
    s.laufen(500, (0, 0, 1, 1));
    let (x, y) = desktop::ui::knopf_holen("bildbetrachter", K_FIT).expect("Knopf");
    s.tippen(x, y);
    s.bis("1:1", || stand().contains("100%"));
    s.laufen(500, (0, 0, 1, 1));
    let bild = (5, 48, 640 - 10 - SPALTE, 312 - 48 - 5);
    // schräg, über die Knöpfe auf dem Bild hinweg
    for (name, von, nach) in [("Foto ziehen", (400, 250), (310, 160)), ("Foto zurück", (300, 120), (420, 210))] {
        let _ = sys::profil_nehmen();
        let teile = s.ziehen(von, nach, 30, bild);
        let n = wechsel(name, &teile);
        s.foto(&name.replace(' ', "_"));
        assert!(n >= 24, "{name}: {n} Bilder am Stück von 30");
        // Verschoben sieht es aus wie ganz neu gerechnet
        kern::fenster::neu_zeichnen(pid);
        assert!(s.laufen(400, bild).last() == teile.last(), "{name}: verschoben sieht es anders aus");
        s.loslassen();
        s.laufen(500, (0, 0, 1, 1));
    }
    // verkleinert, und mit einem schnellen Wisch bis an den Rand: Ruht der
    // Finger, ist alles fein und genau gerechnet
    let (x, y) = desktop::ui::knopf_holen("bildbetrachter", K_FIT).expect("Knopf");
    s.tippen(x, y);
    s.laufen(500, (0, 0, 1, 1));
    for i in 0..=10 {
        let d = 60 + i * 5;
        s.g.schritt(s.t, [Some((280 - d, 180)), Some((280 + d, 180))]);
        s.t += 17;
        s.laufen(17, (0, 0, 1, 1));
    }
    s.loslassen();
    s.laufen(500, (0, 0, 1, 1));
    assert!(!stand().contains("100%") && !stand().contains("58%"), "nicht gezoomt: {}", stand());
    for (name, nach, bilder) in [("Foto klein", (330, 200), 30), ("Foto Rand", (540, 290), 6)] {
        let _ = sys::profil_nehmen();
        let teile = s.ziehen((300, 180), nach, bilder, bild);
        wechsel(name, &teile);
        s.foto(&name.replace(' ', "_"));
        let ruht = s.laufen(500, bild).pop().unwrap();
        kern::fenster::neu_zeichnen(pid);
        let neu = s.laufen(400, bild).pop().unwrap();
        let anders = ruht.iter().zip(&neu).filter(|(a, b)| a != b).count();
        assert!(anders * 1000 < neu.len(), "{name}: {anders} Punkte anders als neu gerechnet");
        s.loslassen();
        s.laufen(500, (0, 0, 1, 1));
    }
    kern::zwangsbeenden(pid, 2000);
    s.laufen(400, (0, 0, 1, 1));
}

/// Am Board endet ein Programm, ohne aufzuräumen: Was es im Speicher des
/// Systems gemerkt hat, läge dort für immer.
fn speicher(s: &mut Schirm, programm: &str, arg: &str) {
    kern::TEST_OHNE_ABWICKELN.store(true, Relaxed);
    let belegt: Vec<isize> = (0..4)
        .map(|_| {
            let pid = kern::datei::starten(&format!("/sys/{programm}"), arg);
            assert!(pid > 0);
            s.laufen(2500, (0, 0, 1, 1));
            assert!(sys::profil_us().iter().any(|z| z.0.starts_with(programm)), "{programm} bewegt nichts");
            kern::zwangsbeenden(pid as u32, 2000);
            for _ in 0..4 {
                s.laufen(100, (0, 0, 1, 1));
                kern::aufraeumen();
            }
            kern::system_belegt() - kern::pc_plattform_belegt()
        })
        .collect();
    kern::TEST_OHNE_ABWICKELN.store(false, Relaxed);
    // (der erste Durchgang füllt, was sich das System gewollt merkt)
    let mehr = (belegt[3] - belegt[1]) / 2;
    assert!(mehr < 4096, "{programm}: je Start bleiben {mehr} Bytes liegen ({belegt:?})");
}

/// Die Zehntel der Stoppuhr stehen gleich lang, der Ring des Timers läuft
/// leer, ohne zu springen.
fn uhr(s: &mut Schirm) {
    use desktop::uhr::{FX, FY, K_REITER, K_S_START, K_T_START, K_T_WAHL, knopf_mitte};
    let pid = kern::datei::starten("/sys/uhr", "");
    assert!(pid > 0);
    s.bis("Uhr offen", || !desktop::uhr::anzeige_zuletzt().is_empty());
    s.laufen(500, (0, 0, 1, 1));
    let tippen = |s: &mut Schirm, k: u32| {
        let (x, y) = knopf_mitte(k);
        s.tippen(FX + 5 + x, FY + 48 + y);
        s.laufen(300, (0, 0, 1, 1));
    };
    tippen(s, K_REITER + 3);
    tippen(s, K_S_START);
    let _ = sys::profil_nehmen();
    let teile = s.laufen(3000, (FX + 5, FY + 48 + 50, 390, 78));
    let rate = bilder_je_sekunde("Stoppuhr", &teile);
    s.foto("stoppuhr");
    // (bei 60 Hz abwechselnd sechs und sechs Bilder, selten sieben)
    let steht: Vec<usize> = teile.chunk_by(|a, b| a == b).map(|c| c.len()).collect();
    let mitte = &steht[1..steht.len() - 1];
    let daneben = mitte.iter().filter(|n| !(5..=7).contains(*n)).count();
    assert!((9.0..11.0).contains(&rate) && daneben == 0, "Stoppuhr: {rate:.1} Zehntel/s, Bilder je Zehntel {steht:?}");
    tippen(s, K_REITER + 2);
    tippen(s, K_T_WAHL);
    tippen(s, K_T_START);
    let _ = sys::profil_nehmen();
    let teile = s.laufen(3000, (FX + 5 + 100, FY + 48 + 44, 190, 156));
    let rate = bilder_je_sekunde("Timer", &teile);
    s.foto("timer");
    assert!(rate >= 45.0, "Ring des Timers: {rate:.1} Bilder/s");
    kern::zwangsbeenden(pid as u32, 2000);
    s.laufen(400, (0, 0, 1, 1));
}

/// Hinter den Tasten der Musik, dann in der Insel.
fn klangbild(s: &mut Schirm, wurzel: &std::path::Path) {
    std::fs::write(wurzel.join("Lied.wav"), lied(30)).unwrap();
    s.ton = Some(kern::zeit::nanos());
    let pid = kern::datei::starten("/sys/musik", "/sd0/1/Lied.wav");
    assert!(pid > 0);
    s.bis("Musik spielt", || desktop::musik::zustand().1);
    s.laufen(1500, (0, 0, 1, 1));
    let _ = sys::profil_nehmen();
    let (x, y) = desktop::ui::knopf_mitte("musik", desktop::musik::K_SPIELEN).expect("Taste");
    let teile = s.laufen(3000, (x - 170, y - 38, 340, 76));
    let rate = bilder_je_sekunde("Klangbild", &teile);
    s.foto("musik");
    assert!(rate >= 55.0, "Klangbild: {rate:.1} Bilder/s");
    let slot = sys::fenster_liste().iter().find(|f| f.pid == pid as u32).expect("Fenster").slot as u32;
    sys::minimieren(0, slot);
    s.laufen(2500, (0, 0, 1, 1));
    let _ = sys::profil_nehmen();
    let teile = s.laufen(3000, (200, 312, 240, 48));
    let rate = bilder_je_sekunde("Insel", &teile);
    s.foto("insel");
    // (die Balken sind klein: Oft ist keiner um einen ganzen Punkt weiter)
    assert!(rate >= 35.0, "Insel: {rate:.1} Bilder/s");
    // Die Pille wächst zur Karte: jedes Bild eine andere Form
    let _ = sys::profil_nehmen();
    s.tippen(320, 336);
    let teile = s.laufen(500, (100, 100, 440, 220));
    let formen = wechsel("Karte", &teile);
    s.foto("karte");
    assert!(formen >= 9, "Karte der Insel wächst in {formen} Bildern");
    kern::zwangsbeenden(pid as u32, 2000);
    s.laufen(400, (0, 0, 1, 1));
}
