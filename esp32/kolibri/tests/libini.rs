//! K7-Nachweis libini (Rust-Schnittstelle; C-Exporte rufen dieselben Funktionen).

use kern::KernAlloc;
use kolibri::libini as ini;

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[test]
fn lesen_schreiben_aufzaehlen() {
    let dir = std::env::temp_dir().join(format!("esp32os_ini_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.ini"), "; Kommentar\r\n[Anzeige]\r\nHelligkeit=7\r\n\r\n[WLAN]\r\nSSID = Heim\r\n").unwrap();
    kern::init(&kern::PC, &[]);
    kern::datei::einhaengen("/sys", &dir);
    let f = "/sys/t.ini";
    assert_eq!(ini::zahl(f, "anzeige", "HELLIGKEIT", 0), 7);
    assert_eq!(ini::lesen(f, "WLAN", "ssid").as_deref(), Some("Heim"));
    assert!(ini::zahl_setzen(f, "Anzeige", "Helligkeit", 9));
    assert!(ini::schreiben(f, "Anzeige", "Modus", "dunkel"));
    assert!(ini::farbe_setzen(f, "Farben", "Hintergrund", 0x3A6EA5));
    assert_eq!(ini::farbe(f, "Farben", "Hintergrund", 0), 0x3A6EA5);
    assert_eq!(ini::zahl(f, "Anzeige", "Helligkeit", 0), 9);
    assert_eq!(ini::sektionen(f), ["Anzeige", "WLAN", "Farben"]);
    assert_eq!(ini::eintraege(f, "Anzeige"), [("Helligkeit".into(), "9".into()), ("Modus".into(), "dunkel".into())]);
    let text = std::fs::read_to_string(dir.join("t.ini")).unwrap();
    assert!(text.starts_with("; Kommentar"), "Kommentar bleibt: {text}");
    assert!(ini::sektion_loeschen(f, "WLAN"));
    assert_eq!(ini::lesen(f, "WLAN", "SSID"), None);
    assert_eq!(ini::zahl(f, "Fehlt", "x", -3), -3);
    let protected = "/sys/pin.ini";
    assert_eq!(ini::lesen_geprueft(protected, "system", "pin"), Ok(None));
    assert!(ini::schreiben(protected, "system", "pin", "off"));
    assert!(ini::schreiben(protected, "system", "pin", "0123"));
    assert_eq!(ini::lesen_geprueft(protected, "system", "pin").unwrap().as_deref(), Some("0123"));
    std::fs::write(dir.join("pin.ini"), "[system]\npin=0123\n; esp32os-pruefsumme=00000000 5\n").unwrap();
    assert_eq!(ini::lesen(protected, "system", "pin").as_deref(), Some("off"));
    assert!(ini::lesen_geprueft(protected, "system", "pin").is_err());
    std::fs::remove_file(dir.join("pin.ini")).unwrap();
    assert!(ini::lesen_geprueft(protected, "system", "pin").is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// V2 (Auftrag 13.7): Stromausfall an jeder Stelle des Speicherns
/// nachgestellt (der Prüf-Haken bricht per Panik ab, so wie ein Neustart den
/// Ablauf abbricht). Danach sind alle alten Werte da, der neue Wert ist ganz
/// oder gar nicht da, und das nächste Speichern verliert nichts. Dazu:
/// beschädigte Datei → Sicherungskopie gilt; nur Beschädigtes → nichts wird
/// überschrieben; vier Schreiber gleichzeitig → kein Wert geht verloren.
#[test]
fn absturzsicher_speichern() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static ZIEL: AtomicUsize = AtomicUsize::new(0);
    thread_local! {
        // nur dieser Testfaden (der Haken ist global, andere Tests laufen parallel)
        static AKTIV: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    fn haken(n: usize) {
        if AKTIV.with(|a| a.get()) && n == ZIEL.load(Ordering::SeqCst) {
            panic!("Stromausfall nach Schritt {n}");
        }
    }
    let dir = std::env::temp_dir().join(format!("esp32os_ini_strom_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    kern::init(&kern::PC, &[]);
    kern::datei::einhaengen("/strom", &dir);
    ini::stromausfall_haken(haken);
    AKTIV.with(|a| a.set(true));
    let f = "/strom/e.ini";
    let neu_anfangen = || {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            std::fs::remove_file(e.path()).unwrap();
        }
        assert!(ini::schreiben(f, "system", "language", "de"));
        assert!(ini::schreiben(f, "system", "brightness", "10"));
    };
    for k in 1..=ini::SCHRITTE {
        neu_anfangen();
        ZIEL.store(k, Ordering::SeqCst);
        let r = std::panic::catch_unwind(|| ini::schreiben(f, "system", "volume", "6"));
        ZIEL.store(0, Ordering::SeqCst);
        assert!(r.is_err(), "Schritt {k}: abgebrochen");
        assert_eq!(ini::lesen(f, "system", "language").as_deref(), Some("de"), "Schritt {k}");
        assert_eq!(ini::zahl(f, "system", "brightness", 0), 10, "Schritt {k}");
        let vol = ini::lesen(f, "system", "volume");
        // bis Schritt 4 gilt die alte Datei, ab 5 die fertige neue
        assert_eq!(vol.as_deref(), if k >= 5 { Some("6") } else { None }, "Schritt {k}");
        assert!(ini::schreiben(f, "system", "touchpad", "0"), "Schritt {k}: weiter speichern");
        assert_eq!(ini::lesen(f, "system", "language").as_deref(), Some("de"), "Schritt {k} danach");
        assert_eq!(ini::zahl(f, "system", "brightness", 0), 10, "Schritt {k} danach");
        assert_eq!(ini::zahl(f, "system", "touchpad", 9), 0, "Schritt {k} danach");
        assert_eq!(ini::lesen(f, "system", "volume"), vol, "Schritt {k}: nichts verloren");
        assert!(!dir.join("e.ini.neu").exists(), "Schritt {k}: aufgeräumt");
        assert!(dir.join("e.ini.bak").exists(), "Schritt {k}: Sicherungskopie");
    }
    // beschädigte Datei (ein Byte verändert) → Sicherungskopie gilt
    neu_anfangen();
    assert!(ini::schreiben(f, "system", "volume", "6"));
    let mut b = std::fs::read(dir.join("e.ini")).unwrap();
    let i = b.iter().position(|&c| c == b'd').unwrap();
    b[i] = b'x';
    std::fs::write(dir.join("e.ini"), &b).unwrap();
    assert_eq!(ini::lesen(f, "system", "language").as_deref(), Some("de"), "aus .bak");
    assert_eq!(ini::lesen(f, "system", "volume"), None, ".bak ist die Fassung davor");
    assert!(ini::schreiben(f, "system", "volume", "7"));
    assert_eq!(ini::lesen(f, "system", "language").as_deref(), Some("de"));
    assert_eq!(ini::zahl(f, "system", "volume", 0), 7);
    // nur Beschädigtes: nicht überschreiben
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        std::fs::remove_file(e.path()).unwrap();
    }
    std::fs::write(dir.join("e.ini"), "[system]\r\nlanguage=de\r\n; esp32os-pruefsumme=00000000 5\r\n").unwrap();
    assert!(!ini::schreiben(f, "system", "volume", "1"), "Beschädigtes nicht überschreiben");
    assert!(std::fs::read_to_string(dir.join("e.ini")).unwrap().contains("language=de"));
    // ältere Datei ohne Prüfsumme gilt und bekommt beim Speichern eine
    std::fs::write(dir.join("e.ini"), "[system]\r\nlanguage=de\r\n").unwrap();
    assert!(ini::schreiben(f, "system", "volume", "1"));
    assert!(std::fs::read_to_string(dir.join("e.ini")).unwrap().contains("esp32os-pruefsumme="));
    assert_eq!(ini::lesen(f, "system", "language").as_deref(), Some("de"));
    // vier Schreiber gleichzeitig (Einstellungen + Uhr-Sicherung …)
    let faeden: Vec<_> = (0..4)
        .map(|t| {
            std::thread::spawn(move || {
                for n in 0..40 {
                    assert!(ini::zahl_setzen(f, "parallel", &format!("t{t}"), n));
                }
            })
        })
        .collect();
    for h in faeden {
        h.join().unwrap();
    }
    for t in 0..4 {
        assert_eq!(ini::zahl(f, "parallel", &format!("t{t}"), -1), 39, "Schreiber {t}");
    }
    assert_eq!(ini::lesen(f, "system", "language").as_deref(), Some("de"), "nichts verloren");
}

/// Z21: halb geschriebene `.neu` (ohne Prüfzeile) gilt nicht, wenn die
/// Hauptdatei fehlt – die Sicherung gilt; eine zu grosse oder unlesbare
/// Datei wird nicht aus leerem Inhalt neu gebaut.
#[test]
fn halbe_neue_fassung_und_unlesbare_datei() {
    let dir = std::env::temp_dir().join(format!("esp32os_ini_z21_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    kern::init(&kern::PC, &[]);
    kern::datei::einhaengen("/z21", &dir);
    // gültige Sicherung über `schreiben` erzeugen, dann Hauptdatei → .bak
    assert!(ini::schreiben("/z21/a.ini", "S", "x", "2"));
    std::fs::rename(dir.join("a.ini"), dir.join("a.ini.bak")).unwrap();
    std::fs::write(dir.join("a.ini.neu"), "[S]\r\nx=1\r\n[S").unwrap();
    assert_eq!(ini::lesen("/z21/a.ini", "S", "x").as_deref(), Some("2"), "Sicherung statt halber .neu");
    // Z77: Abbruch zwischen den Umbenennungen – die neueste Fassung liegt in
    // `.neu`; das nächste Speichern hebt sie auf (als `.bak`), statt sie zu
    // überschreiben
    assert!(ini::schreiben("/z21/e.ini", "S", "x", "1"));
    assert!(ini::schreiben("/z21/e.ini", "S", "x", "2"));
    std::fs::rename(dir.join("e.ini"), dir.join("e.ini.neu")).unwrap();
    assert_eq!(ini::lesen("/z21/e.ini", "S", "x").as_deref(), Some("2"));
    assert!(ini::schreiben("/z21/e.ini", "S", "x", "3"));
    assert_eq!(ini::lesen("/z21/e.ini", "S", "x").as_deref(), Some("3"));
    assert!(std::fs::read_to_string(dir.join("e.ini.bak")).unwrap().contains("x=2"), "vorige Fassung aufgehoben");
    // Z78: gelöschter Flash (0xFF) verdeckt die heile `.bak` nicht, auch nicht
    // nach einem heilen Anfang ohne Prüfzeile
    for kaputt in [vec![0xFF; 600], vec![0; 600], [&b"[S]\r\nx=9\r\n"[..], &[0xFF; 300]].concat()] {
        std::fs::write(dir.join("e.ini"), &kaputt).unwrap();
        assert_eq!(ini::lesen("/z21/e.ini", "S", "x").as_deref(), Some("2"), "Sicherung statt gelöschter Datei");
    }
    // ohne Sicherung: Lesbares zählt, sonst ist die Datei neu – speichern geht
    // immer
    for (kaputt, x) in [(vec![0xFF; 600], None), ([&b"[S]\r\nx=9\r\n"[..], &[0xFF; 300]].concat(), Some("9"))] {
        std::fs::write(dir.join("f.ini"), &kaputt).unwrap();
        let _ = std::fs::remove_file(dir.join("f.ini.bak"));
        assert_eq!(ini::lesen("/z21/f.ini", "S", "x").as_deref(), x);
        assert!(ini::schreiben("/z21/f.ini", "S", "y", "1"));
        assert_eq!((ini::lesen("/z21/f.ini", "S", "x").as_deref(), ini::lesen("/z21/f.ini", "S", "y").as_deref()), (x, Some("1")));
    }
    // Zurückholen einer Sicherung ersetzt auch eine beschädigte Datei; die
    // bleibt daneben liegen
    std::fs::write(dir.join("g.ini"), "[S]\r\nx=1\r\n; esp32os-pruefsumme=00000000 9\r\n").unwrap();
    assert!(!ini::schreiben("/z21/g.ini", "S", "x", "2"), "beschädigt: nicht überschreiben");
    assert!(ini::ersetzen("/z21/g.ini", |alt| (alt.is_empty()).then(|| "[S]\r\nx=3\r\n".to_string())));
    assert_eq!(ini::lesen("/z21/g.ini", "S", "x").as_deref(), Some("3"));
    assert!(dir.join("g.ini.kaputt").exists());
    // grösser als 256 KB: beschädigt – Schreiben baut nichts aus leerem Inhalt
    let gross = format!("[S]\r\nx=3\r\n;{}\r\n", "#".repeat(300 * 1024));
    std::fs::write(dir.join("b.ini"), &gross).unwrap();
    assert!(!ini::schreiben("/z21/b.ini", "S", "y", "4"), "nicht schreiben");
    assert_eq!(std::fs::read_to_string(dir.join("b.ini")).unwrap(), gross, "Datei unberührt");
    // unlesbar (ein Ordner mit dem Namen der Datei): ebenso
    std::fs::create_dir_all(dir.join("c.ini")).unwrap();
    assert!(!ini::schreiben("/z21/c.ini", "S", "z", "5"));
    // Schlüssel, die sich nie wiederfinden liessen, und Zeilenumbrüche im Wert
    for k in ["a=b", ";k", "#k", "[k", "k\r\nx=1", " k", ""] {
        assert!(!ini::schreiben("/z21/d.ini", "S", k, "1"), "Schlüssel {k:?} abgelehnt");
    }
    assert!(!ini::schreiben("/z21/d.ini", "S]x", "k", "1"), "Sektion mit ]");
    assert!(ini::schreiben("/z21/d.ini", "S", "k", "1\r\n[Fremd]\r\nx=2"));
    assert_eq!(ini::lesen("/z21/d.ini", "S", "k").as_deref(), Some("1  [Fremd]  x=2"));
    assert_eq!(ini::sektionen("/z21/d.ini"), ["S"], "keine eingeschleuste Sektion");
    let _ = std::fs::remove_dir_all(&dir);
}
