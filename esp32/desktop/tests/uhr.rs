//! A3-Nachweis (PC): Uhr per Touch aus dem Startmenü – Uhrzeit, Wecker
//! stellen (gespeichert), Timer 10 s ablaufen lassen (klingelt, Signalton,
//! „Stopp“), Wecker klingelt bei geschlossener Uhr (die Taskleiste startet
//! sie).

use core::sync::atomic::Ordering::Relaxed;
use desktop::gesten::Gesten;
use desktop::uhr::{self, FX, FY, anzeige_zuletzt, knopf_mitte};
use kern::{KernAlloc, sys};
use konsole::Spiel;
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(sekunden: u64, mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(sekunden), "Zeitüberschreitung: {was}; Anzeige {:?}", anzeige_zuletzt());
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, x: i32, y: i32) {
        let mut d = 0;
        while d <= 80 {
            self.g.schritt(self.t + d, [Some((x, y)), None]);
            d += 50;
            std::thread::sleep(Duration::from_millis(5));
        }
        self.t += 130;
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(60));
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(150));
    }

    /// Vom Punkt (Arbeitsbereich) aus um (dx, dy) wischen.
    fn wischen(&mut self, (x, y): (i32, i32), dx: i32, dy: i32) {
        let (x, y) = (FX + 5 + x, FY + 48 + y);
        for i in 0..=10 {
            self.g.schritt(self.t, [Some((x + dx * i / 10, y + dy * i / 10)), None]);
            self.t += 25;
            std::thread::sleep(Duration::from_millis(20));
        }
        // stehen bleiben: kein Schwung
        for _ in 0..8 {
            self.g.schritt(self.t, [Some((x + dx, y + dy)), None]);
            self.t += 25;
            std::thread::sleep(Duration::from_millis(20));
        }
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(150));
    }

    /// Knopf der Uhr (Arbeitsbereich: Rand 5, Kopf 48).
    fn knopf(&mut self, k: u32) {
        let (x, y) = knopf_mitte(k);
        self.tippen(FX + 5 + x, FY + 48 + y);
    }
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn uhr_laeuft() -> bool {
    kern::liste().iter().any(|p| p.name == "uhr")
}

/// Uhr auf die lokale Zeit `h:m:s` am 23.11.2026 (Montag) stellen.
fn uhr_stellen(h: i64, m: i64, s: i64) {
    uhr_stellen_am(23, h, m, s);
}

/// … an einem anderen Tag im November.
fn uhr_stellen_am(t: u32, h: i64, m: i64, s: i64) {
    let tag = kern::zeit::tage_aus_datum(2026, 11, t) * 86_400;
    let versatz = kern::zeit::lokal(tag) - tag;
    kern::zeit::unix_setzen(tag + h * 3600 + m * 60 + s - versatz);
}

#[test]
fn uhr_wecker_und_timer() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_a3_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    uhr_stellen(6, 30, 0);
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));

    // Uhr über das Startmenü
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    f.tippen(40, 340);
    bis(10, || sys::fenster_liste().iter().any(|w| w.titel == "ESP32-OS"), "Startmenü");
    let (x, y) = desktop::shell::menue_eintrag_mitte("uhr").unwrap();
    f.tippen(x, y);
    bis(10, || anzeige_zuletzt().starts_with("06:30:"), "Uhrzeit 06:30");
    foto("a3_uhr");

    // Wecker: Stunde +/−, Minute +/−, an (gespeichert)
    f.knopf(uhr::K_REITER + 1);
    bis(10, || anzeige_zuletzt() == "07:00", "Wecker-Reiter");
    f.knopf(uhr::K_STUNDE_PLUS);
    bis(10, || anzeige_zuletzt() == "08:00", "Stunde +");
    f.knopf(uhr::K_STUNDE_MINUS);
    f.knopf(uhr::K_MINUTE_MINUS);
    bis(10, || anzeige_zuletzt() == "07:59", "Stunde −, Minute −");
    f.knopf(uhr::K_MINUTE_PLUS);
    bis(10, || desktop::konfig::WECKER.load(Relaxed) == 7 * 60 | 1 << 16, "wer stellt, will geweckt werden");
    f.knopf(uhr::K_WECKER_SCHALTER);
    bis(10, || desktop::konfig::WECKER.load(Relaxed) == 7 * 60, "Schalter aus");
    f.knopf(uhr::K_WECKER_SCHALTER);
    bis(10, || desktop::konfig::WECKER.load(Relaxed) == 7 * 60 | 1 << 16, "Wecker 07:00 an");
    // (der Wert gilt schon, bevor er in der Datei steht)
    let ini = || desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default();
    bis(10, || ini().contains("alarm=07:00") && ini().contains("alarm_on=1"), "gespeichert");
    assert_eq!(anzeige_zuletzt(), "07:00");
    foto("a3_wecker");
    // Unter dem Finger bekommt der Schalter keinen Kasten
    let (x, y) = knopf_mitte(uhr::K_WECKER_SCHALTER);
    let still = sys::foto().2;
    sys::eingabe::leuchten(Some((FX + 5 + x, FY + 48 + y)));
    assert!(sys::foto().2 == still, "ein Kasten um den Schalter");
    sys::eingabe::leuchten(None);
    // Z133: ohne Samstag und Sonntag (gespeichert)
    f.knopf(uhr::K_TAG + 5);
    f.knopf(uhr::K_TAG + 6);
    bis(10, || desktop::konfig::WECKER_TAGE.load(Relaxed) == 31 && ini().contains("alarm_days=12345"), "Montag bis Freitag");
    foto("z133_wochentage");

    // Timer: 5 min → −1 min ×5 → +10 s → Start → klingelt nach 10 s
    // (auf der Oberkante der Schiene, neben dem sichtbaren Feld)
    let (x, _) = knopf_mitte(uhr::K_REITER + 2);
    f.tippen(FX + 5 + x, FY + 48 + 1);
    bis(10, || anzeige_zuletzt() == "05:00", "Timer-Reiter");
    for _ in 0..5 {
        f.knopf(uhr::K_T_MIN_MINUS);
    }
    // bei null gibt es nichts zu starten, und zurückzusetzen auch nicht
    bis(10, || anzeige_zuletzt() == "00:00", "Timer auf null");
    let da = |k: u32| desktop::ui::knopf_mitte("uhr", k).is_some();
    bis(10, || !da(uhr::K_T_START) && !da(uhr::K_T_ZURUECK), "Start und Zurücksetzen blass");
    foto("a3_timer_null");
    f.knopf(uhr::K_T_SEK_PLUS);
    bis(10, || da(uhr::K_T_START), "Start wieder da");
    bis(10, || anzeige_zuletzt() == "00:10", "Timer 00:10");
    desktop::konfig::SIGNAL.store(0, Relaxed);
    let start = Instant::now();
    f.knopf(uhr::K_T_START);
    bis(10, || anzeige_zuletzt() == "00:05", "Timer läuft");
    foto("a3_timer_laeuft");
    bis(15, || uhr::KLINGELN.load(Relaxed) == 2, "Timer abgelaufen");
    let dauer = start.elapsed();
    assert!(dauer >= Duration::from_millis(9_500) && dauer < Duration::from_millis(11_500), "Timer 10 s: {dauer:?}");
    bis(10, || anzeige_zuletzt() == "Timer done", "Anzeige klingelt");
    bis(10, || desktop::konfig::SIGNAL.load(Relaxed) >= 2, "Signalton jede Sekunde");
    foto("a3_timer_klingelt");
    // Z132: „Nochmal“ beginnt von vorn
    f.knopf(uhr::K_T_NOCHMAL);
    bis(10, || uhr::KLINGELN.load(Relaxed) == 0 && anzeige_zuletzt() == "00:08", "nochmal");
    // Steht das Programm kurz, springt das Ende des Rings über 3 Uhr: Dort
    // bleibt nichts vom alten Bogen stehen
    kern::kern_abschnitt(|| std::thread::sleep(Duration::from_millis(1100)));
    std::thread::sleep(Duration::from_millis(150));
    let (w, _, px) = sys::foto();
    let (cx, cy, r, dicke) = uhr::RING;
    let rechts = (FX + 5 + cx + r - dicke / 2..FX + 5 + cx + r + dicke).flat_map(|x| (-8..0).map(move |y| (x, FY + 48 + cy + y)));
    let blau = rechts.filter(|&(x, y)| px[(y * w as i32 + x) as usize] >> 16 & 255 < 90).count();
    assert!(anzeige_zuletzt().as_str() >= "00:06" && blau == 0, "Rest des Rings: {blau} Punkte bei {}", anzeige_zuletzt());
    bis(15, || uhr::KLINGELN.load(Relaxed) == 2, "wieder abgelaufen");
    std::thread::sleep(Duration::from_millis(300));
    f.knopf(uhr::K_STOPP);
    bis(10, || uhr::KLINGELN.load(Relaxed) == 0 && anzeige_zuletzt() == "00:10", "Stopp → Timer wieder auf 00:10");
    // Z16: angehalten, dann +1 min – der Rest wächst um 1 min (vorher
    // sprang er auf die neue ganze Dauer 01:10)
    f.knopf(uhr::K_T_START);
    bis(10, || anzeige_zuletzt() == "00:07", "Timer läuft (2)");
    f.knopf(uhr::K_T_START);
    std::thread::sleep(Duration::from_millis(300));
    let stand = anzeige_zuletzt();
    assert!(stand.as_str() <= "00:07" && stand.as_str() >= "00:05", "angehalten bei {stand}");
    f.knopf(uhr::K_T_PLUS);
    let soll = format!("01:{}", &stand[3..]);
    bis(10, || anzeige_zuletzt() == soll, "angehalten +1 min");
    foto("z132_angehalten");
    f.knopf(uhr::K_T_MINUS);
    bis(10, || anzeige_zuletzt() == stand, "angehalten −1 min");
    // die letzte Minute lässt sich nicht wegnehmen
    f.knopf(uhr::K_T_MINUS);
    assert_eq!(anzeige_zuletzt(), stand);
    f.knopf(uhr::K_T_PLUS);
    f.knopf(uhr::K_T_ZURUECK);
    bis(10, || anzeige_zuletzt() == "01:10", "Zurücksetzen → ganze Dauer");
    // Schnellwahl, dann im Lauf eine Minute mehr
    f.knopf(uhr::K_T_WAHL + 1);
    bis(10, || anzeige_zuletzt() == "03:00", "3 min gewählt");
    foto("z132_wahl");
    f.knopf(uhr::K_T_START);
    bis(10, || anzeige_zuletzt() == "02:58", "läuft");
    f.knopf(uhr::K_T_PLUS);
    bis(10, || anzeige_zuletzt().starts_with("03:5"), "im Lauf +1 min");
    foto("z132_laeuft");
    f.knopf(uhr::K_T_ZURUECK);
    bis(10, || anzeige_zuletzt() == "04:00", "zurückgesetzt");

    // Z6 Stoppuhr: Start, Runde, Stopp (Zeit steht), Weiter/Zurück
    f.knopf(uhr::K_REITER + 3);
    bis(10, || anzeige_zuletzt() == "00:00.0", "Stoppuhr-Reiter");
    f.knopf(uhr::K_S_START);
    bis(10, || anzeige_zuletzt().as_str() >= "00:01.0", "Stoppuhr läuft");
    f.knopf(uhr::K_S_RUNDE);
    std::thread::sleep(Duration::from_millis(500));
    f.knopf(uhr::K_S_START);
    std::thread::sleep(Duration::from_millis(300));
    let stand = anzeige_zuletzt();
    assert!(stand.as_str() >= "00:01.5", "Stand {stand}");
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(anzeige_zuletzt(), stand, "angehalten");
    foto("z6_stoppuhr");
    // mehr als sechs Runden: ältere kommen mit dem Finger, eine neue holt die
    // Liste zurück
    f.knopf(uhr::K_S_START);
    for _ in 0..9 {
        f.knopf(uhr::K_S_RUNDE);
    }
    f.knopf(uhr::K_S_START);
    std::thread::sleep(Duration::from_millis(400));
    let neueste = sys::foto();
    f.wischen((60, 230), 0, -120);
    foto("z_stoppuhr_runden");
    assert!(sys::foto() != neueste, "ältere Runden");
    f.wischen((60, 130), 0, 120);
    std::thread::sleep(Duration::from_millis(300));
    assert!(sys::foto() == neueste, "zurück bei den neuesten");
    f.knopf(uhr::K_S_RUNDE);
    bis(10, || anzeige_zuletzt() == "00:00.0", "Zurück auf null");

    // Wecker bei geschlossener Uhr: Fenster schliessen (Knopf 1)
    let schliessen = kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let s = w.fenster_liste().into_iter().find(|f| f.titel == "Clock").unwrap().slot;
            let fe = w.slots[s].as_ref().unwrap().fenster.as_ref().unwrap();
            let k = fe.knoepfe.iter().find(|k| k.id == 1).unwrap();
            (fe.x + k.x + k.w / 2, fe.y + k.y + k.h / 2)
        })
    });
    f.tippen(schliessen.0, schliessen.1);
    bis(10, || !uhr_laeuft(), "Uhr geschlossen");
    // Offene Schnelleinstellungen machen dem Wecker Platz (sie blieben hinter
    // ihm stehen)
    let schnell = || kern::liste().iter().any(|p| p.name == "@schnell" && !p.endet);
    kern::starte_name("@schnell").unwrap();
    bis(10, schnell, "Schnelleinstellungen");
    uhr_stellen(6, 59, 58);
    bis(10, uhr_laeuft, "Taskleiste startet die Uhr zum Wecken");
    bis(10, || uhr::KLINGELN.load(Relaxed) == 1 && anzeige_zuletzt() == "Alarm 07:00", "Wecker klingelt");
    bis(10, || !schnell(), "Schnelleinstellungen zu");
    foto("a3_wecker_klingelt");
    // klingelt: die Firmware hält den Bildschirm an (weckt aus Schoner/Ruhe)
    let mut d = desktop::Desktop::neu(|| 0);
    assert!(d.wach_halten(), "Bildschirm an, solange es klingelt");
    f.knopf(uhr::K_STOPP);
    bis(10, || uhr::KLINGELN.load(Relaxed) == 0 && anzeige_zuletzt() == "07:00", "Stopp → Wecker-Reiter");
    assert!(!d.wach_halten(), "nach Stopp darf der Bildschirm wieder aus");
    // klingelt in derselben Minute nicht noch einmal
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(uhr::KLINGELN.load(Relaxed), 0);

    // A-Review: Klingeln ohne laufende Uhr (z. B. zwangsweise beendet) hält
    // den Bildschirm nicht für immer an – die Taskleiste setzt es zurück
    let schliessen = kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let s = w.fenster_liste().into_iter().find(|f| f.titel == "Clock").unwrap().slot;
            let fe = w.slots[s].as_ref().unwrap().fenster.as_ref().unwrap();
            let k = fe.knoepfe.iter().find(|k| k.id == 1).unwrap();
            (fe.x + k.x + k.w / 2, fe.y + k.y + k.h / 2)
        })
    });
    f.tippen(schliessen.0, schliessen.1);
    bis(10, || !uhr_laeuft(), "Uhr geschlossen");
    uhr::KLINGELN.store(1, Relaxed);
    assert!(d.wach_halten());
    bis(10, || uhr::KLINGELN.load(Relaxed) == 0, "verwaistes Klingeln zurückgesetzt");
    assert!(!d.wach_halten());

    // Z133: am Sonntag klingelt der Wecker von Montag bis Freitag nicht, am
    // Montag wieder; „einmal“ geht danach aus
    uhr_stellen_am(29, 6, 59, 58);
    std::thread::sleep(Duration::from_millis(4000));
    assert_eq!(uhr::KLINGELN.load(Relaxed), 0, "Sonntag");
    desktop::konfig::wecker_tage_setzen(0);
    uhr_stellen_am(29, 6, 59, 58);
    bis(10, || uhr::KLINGELN.load(Relaxed) == 1 && uhr_laeuft(), "einmal, am Sonntag");
    bis(10, || desktop::konfig::WECKER.load(Relaxed) == 7 * 60, "danach aus");
    std::thread::sleep(Duration::from_millis(500));
    f.knopf(uhr::K_STOPP);
    bis(10, || uhr::KLINGELN.load(Relaxed) == 0, "gestoppt");
    foto("z133_einmal");
    f.knopf(uhr::K_WECKER_SCHALTER);
    bis(10, || desktop::konfig::WECKER.load(Relaxed) == 7 * 60 | 1 << 16, "wieder an");
    desktop::konfig::wecker_tage_setzen(127);
    f.tippen(schliessen.0, schliessen.1);
    bis(10, || !uhr_laeuft(), "Uhr geschlossen (2)");

    // Startmenü und Übersicht machen dem Wecker Platz: „Stopp“ geht mit dem
    // ersten Tipp
    let laeuft = |n: &str| kern::liste().iter().any(|p| p.name == n && !p.endet);
    let info = kern::starte_name("info").unwrap();
    for (tag, davor) in [(30, "@menu"), (31, "@uebersicht")] {
        std::thread::sleep(Duration::from_millis(1000));
        kern::starte_name(davor).unwrap();
        std::thread::sleep(Duration::from_millis(1000));
        assert!(laeuft(davor));
        uhr_stellen_am(tag, 6, 59, 58);
        bis(10, || uhr::KLINGELN.load(Relaxed) == 1 && uhr_laeuft(), "klingelt darunter");
        bis(10, || !laeuft(davor), davor);
        std::thread::sleep(Duration::from_millis(500));
        f.knopf(uhr::K_STOPP);
        bis(10, || uhr::KLINGELN.load(Relaxed) == 0, "gestoppt mit einem Tipp");
        f.tippen(schliessen.0, schliessen.1);
        bis(10, || !uhr_laeuft(), "Uhr geschlossen (3)");
    }
    kern::beende(info);

    // War das Gerät zur Weckzeit aus oder ging die Uhr nach, klingelt er bis
    // 15 min danach noch; von Hand vorgestellt nicht
    uhr_stellen(6, 58, 0);
    bis(10, uhr::test_geprueft, "Wecker sieht 6:58");
    uhr_stellen(7, 9, 0);
    bis(10, || uhr::KLINGELN.load(Relaxed) == 1 && uhr_laeuft(), "Wecker nachgeholt");
    std::thread::sleep(Duration::from_millis(500));
    f.knopf(uhr::K_STOPP);
    bis(10, || uhr::KLINGELN.load(Relaxed) == 0, "gestoppt (2)");
    uhr_stellen(6, 58, 0);
    bis(10, uhr::test_geprueft, "Wecker sieht 6:58");
    uhr_stellen(7, 20, 0);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(uhr::KLINGELN.load(Relaxed), 0, "nach 22 min nicht mehr");
    uhr_stellen(6, 58, 0);
    bis(10, uhr::test_geprueft, "Wecker sieht 6:58");
    let utc = kern::zeit::unix();
    desktop::konfig::uhr_setzen(utc + 5 * 60);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(uhr::KLINGELN.load(Relaxed), 0, "von Hand vorgestellt");
    // Schliessen bei laufendem Timer: Er läuft in der Leiste weiter
    f.knopf(uhr::K_REITER + 2);
    f.knopf(uhr::K_T_WAHL + 1);
    f.knopf(uhr::K_T_START);
    bis(10, || uhr::timer_stand().is_some_and(|t| t.2), "Timer läuft");
    f.tippen(schliessen.0, schliessen.1);
    let klein = || kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.fenster_liste().iter().any(|f| f.titel == "Clock" && f.minimiert)));
    bis(10, klein, "Uhr in der Leiste");
    std::thread::sleep(Duration::from_millis(1200));
    assert!(uhr_laeuft() && uhr::timer_stand().is_some_and(|t| t.2), "Timer läuft weiter");
    desktop::shell::starten("uhr");
    bis(10, || !klein(), "Uhr wieder offen");
    f.knopf(uhr::K_T_ZURUECK);
    bis(10, || uhr::timer_stand().is_none_or(|t| !t.2), "Timer zurückgesetzt");
    f.tippen(schliessen.0, schliessen.1);
    bis(10, || !uhr_laeuft(), "Uhr geschlossen (3)");

    // Z16: Wecker an, Minute über die aktuelle Uhrzeit (07:05) stellen –
    // klingelt nicht sofort (vorher, sobald die Taskleiste prüfte)
    uhr_stellen(7, 5, 5);
    kern::starte_name("uhr").unwrap();
    bis(10, || anzeige_zuletzt().starts_with("07:05:"), "Uhr wieder offen");
    f.knopf(uhr::K_REITER + 1);
    bis(10, || anzeige_zuletzt() == "07:00", "Wecker-Reiter (2)");
    for i in 1..=6 {
        f.knopf(uhr::K_MINUTE_PLUS);
        let soll = format!("07:{i:02}");
        bis(10, || anzeige_zuletzt() == soll, "Minute +");
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(uhr::KLINGELN.load(Relaxed), 0, "klingelt beim Stellen auf {soll}");
    }
    f.knopf(uhr::K_MINUTE_MINUS);
    bis(10, || anzeige_zuletzt() == "07:05", "zurück auf 07:05");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(uhr::KLINGELN.load(Relaxed), 0, "gestellt auf die laufende Minute: klingelt erst morgen");

    // Niemand stoppt: Der Wecker schlummert dreimal von selbst, dann bleibt
    // eine Meldung stehen
    uhr::KLINGELDAUER.store(1, Relaxed);
    uhr_stellen_am(24, 7, 4, 58);
    for i in 1..=3 {
        bis(10, || uhr::KLINGELN.load(Relaxed) == 1, "klingelt");
        bis(10, || uhr::KLINGELN.load(Relaxed) == 0 && uhr::SCHLUMMER.load(Relaxed) != 0, "schlummert von selbst");
        assert!(uhr::knopf_mitte(uhr::K_WECKER_SCHALTER).0 > 0 && desktop::konfig::WECKER.load(Relaxed) >> 16 == 1);
        uhr_stellen_am(24, 7, 4 + i * 10, 58);
        std::thread::sleep(Duration::from_millis(700));
        uhr_stellen_am(24, 7, 5 + i * 10, 1);
    }
    bis(10, || uhr::KLINGELN.load(Relaxed) == 1, "klingelt ein viertes Mal");
    bis(10, || uhr::KLINGELN.load(Relaxed) == 0, "ausgeklingelt");
    assert_eq!(uhr::SCHLUMMER.load(Relaxed), 0, "kein weiteres Mal");
    bis(10, || kern::liste().iter().any(|p| p.name == "@notify" && !p.endet), "Meldung");
    std::thread::sleep(Duration::from_millis(600));
    foto("z_ausgeklingelt");

    // Schlummern steht da, und der Schalter macht auch damit Schluss
    uhr::KLINGELDAUER.store(180, Relaxed);
    bis(10, || !kern::liste().iter().any(|p| p.name == "@notify" && !p.endet), "Meldung weg");
    uhr_stellen_am(25, 7, 4, 58);
    bis(10, || uhr::KLINGELN.load(Relaxed) == 1, "klingelt am nächsten Tag");
    std::thread::sleep(Duration::from_millis(500));
    f.knopf(uhr::K_SCHLUMMERN);
    bis(10, || uhr::SCHLUMMER.load(Relaxed) != 0, "schlummert");
    std::thread::sleep(Duration::from_millis(500));
    foto("z_schlummert");
    f.knopf(uhr::K_WECKER_SCHALTER);
    bis(10, || uhr::SCHLUMMER.load(Relaxed) == 0 && desktop::konfig::WECKER.load(Relaxed) >> 16 == 0, "aus, auch das Schlummern");
    uhr_stellen_am(25, 7, 15, 5);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(uhr::KLINGELN.load(Relaxed), 0, "ausgeschaltet bleibt aus");

    // Wischen über die Ziffern dreht sie wie ein Rad und schaltet ihn ein
    let vorher = desktop::konfig::WECKER.load(Relaxed) & 0xFFFF;
    let (x, y) = uhr::knopf_mitte(uhr::K_MINUTE_PLUS);
    f.wischen((x, y + 60), 0, -40);
    let nachher = || desktop::konfig::WECKER.load(Relaxed);
    bis(10, || nachher() & 0xFFFF != vorher && nachher() >> 16 == 1, "gedreht und an");
    std::thread::sleep(Duration::from_millis(800));
    foto("z_wecker_gedreht");
    assert_eq!((nachher() & 0xFFFF) / 60, vorher / 60, "nur die Minute");

    // Klingelt es, während der Timer läuft, hält das X nur das Klingeln an
    f.knopf(uhr::K_REITER + 2);
    f.knopf(uhr::K_T_WAHL + 1);
    f.knopf(uhr::K_T_START);
    bis(10, || uhr::timer_stand().is_some_and(|t| t.2), "Timer läuft (3)");
    uhr::KLINGELN.store(1, Relaxed);
    std::thread::sleep(Duration::from_millis(600));
    f.tippen(schliessen.0, schliessen.1);
    bis(10, || uhr::KLINGELN.load(Relaxed) == 0, "still");
    std::thread::sleep(Duration::from_millis(600));
    assert!(uhr_laeuft() && uhr::timer_stand().is_some_and(|t| t.2), "Timer läuft nach dem Klingeln weiter");
}
