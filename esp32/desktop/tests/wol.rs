//! Z58-Nachweis (PC, 640×360): Wake-on-LAN per Touch. „Neues Gerät“ →
//! Name und MAC über die Bildschirmtastatur, Gerät steht in der Liste und
//! in der Konfiguration; „Wecken“ schickt das Magic Packet (hier an einen
//! UDP-Empfänger des Tests statt an die Rundsendeadresse); der Papierkorb
//! fragt nach, ein Doppeltipp löscht nichts.

use core::sync::atomic::Ordering::Relaxed;
use desktop::gesten::Gesten;
use desktop::tastatur::{HOEHE, tastenmitte};
use desktop::ui;
use desktop::wol;
use kern::{KernAlloc, sys};
use std::net::UdpSocket;
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; Fenster {:?}", sys::fenster_liste().iter().map(|w| w.titel.clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, p: (i32, i32)) {
        self.halten(p, 80);
    }
    /// Zwei Tipps dicht nacheinander, wie ein Doppeltipp.
    fn doppelt(&mut self, p: (i32, i32)) {
        for finger in [Some(p), Some(p), None, None, Some(p), Some(p), None, None] {
            self.g.schritt(self.t, [finger, None]);
            self.t += 40;
            std::thread::sleep(Duration::from_millis(25));
        }
        self.t += 600;
        std::thread::sleep(Duration::from_millis(400));
    }
    fn halten(&mut self, (x, y): (i32, i32), ms: u64) {
        let mut d = 0;
        while d <= ms {
            self.g.schritt(self.t + d, [Some((x, y)), None]);
            d += 50;
            std::thread::sleep(Duration::from_millis(5));
        }
        self.t += ms + 50;
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(60));
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(150));
    }
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(400));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn offen(titel: &str) -> bool {
    sys::fenster_liste().iter().any(|w| w.titel == titel)
}

/// Oberkante der Bildschirmtastatur, wo sie wirklich steht.
fn tastatur_oben() -> Option<i32> {
    let pid = kern::liste().iter().find(|p| p.name == "@tastatur" && !p.endet)?.pid;
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.slots.iter().flatten().filter(|f| f.pid == pid).find_map(|f| f.fenster.as_ref()).filter(|f| f.h == HOEHE && f.y < 360).map(|f| f.y)))
}

/// Text über die Bildschirmtastatur tippen (Kleinbuchstaben, Ziffern).
fn tippe(f: &mut Finger, text: &str) {
    bis(|| sys::tastatur_soll().0, "Tastatur erscheint");
    std::thread::sleep(Duration::from_millis(300));
    bis(|| tastatur_oben().is_some(), "Tastatur steht");
    let oben = tastatur_oben().expect("Tastatur");
    for c in text.chars() {
        let (ebene, x, y) = tastenmitte(c, 640).unwrap_or_else(|| panic!("keine Taste für {c}"));
        assert_eq!(ebene, "normal", "{c}");
        f.tippen((x, oben + y));
    }
}

/// OK im Eingabedialog (Fenster 20,0; Knopf 380,3 90×42).
const DIALOG_OK: (i32, i32) = (20 + 5 + 380 + 45, 48 + 3 + 21);

const MAC: &str = "MAC address, e.g. AABBCCDDEEFF";

/// Knopf im Fenster von „wol“.
fn knopf(id: u32) -> (i32, i32) {
    ui::knopf_holen("wol", id).unwrap_or_else(|| panic!("kein Knopf {id}"))
}

fn ini(wurzel: &Path) -> String {
    desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default()
}

#[test]
fn wake_on_lan_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z58_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=0\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    // Empfänger statt Rundsendung
    let empfaenger = UdpSocket::bind("127.0.0.1:0").unwrap();
    empfaenger.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    wol::TEST_ZIEL_IP.store(u32::from(std::net::Ipv4Addr::LOCALHOST), Relaxed);
    wol::TEST_ZIEL_PORT.store(empfaenger.local_addr().unwrap().port(), Relaxed);
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Startmenü → Netzwerk → Wake-on-LAN
    let menue_offen = || kern::liste().iter().filter(|p| p.name == "@menu" && !p.endet).count() > 0;
    f.tippen((40, 340));
    bis(menue_offen, "Menü");
    std::thread::sleep(Duration::from_millis(400));
    assert!(desktop::shell::menue_eintrag_mitte_in("mehr", "wol").is_none(), "nicht direkt in Mehr");
    // Ohne die C-Programme (64 Bit, am Board im App-Store entfernt) läge in
    // „Mehr“ sonst nichts: Der Ordner steht gleich im Hauptmenü, und sein
    // Pfeil führt dorthin zurück
    if cfg!(target_pointer_width = "64") {
        assert!(desktop::shell::menue_eintrag_mitte("@mehr").is_none(), "kein „Mehr“ mit nur einem Ordner");
        foto("z58_hauptmenue");
        f.tippen(desktop::shell::menue_eintrag_mitte("@netz").expect("Netzwerk im Hauptmenü"));
        std::thread::sleep(Duration::from_millis(600));
        f.tippen((36, 35));
        std::thread::sleep(Duration::from_millis(600));
    }
    for (ordner, eintrag) in desktop::shell::ordner_weg("netz") {
        f.tippen(desktop::shell::menue_eintrag_mitte_in(ordner, eintrag).expect(eintrag));
        std::thread::sleep(Duration::from_millis(600));
    }
    foto("z58_menue");
    f.tippen(desktop::shell::menue_eintrag_mitte_in("netz", "wol").expect("wol im Ordner"));
    bis(|| offen("Wake-on-LAN"), "Fenster");
    foto("z58_leer");

    // Neues Gerät: Name „pc“, MAC ohne Trenner
    f.tippen(knopf(wol::K_NEU));
    bis(|| offen("Device name"), "Dialog Name");
    tippe(&mut f, "pc");
    f.tippen(DIALOG_OK);
    bis(|| offen(MAC), "Dialog MAC");
    // aus dem Browser kopiert: langer Druck ins Feld, „Einfügen“
    std::thread::sleep(Duration::from_millis(500));
    sys::ablage_text_setzen("00-1a-2b-3c-4d-5e");
    let feld = (150, 72);
    f.halten(feld, 700);
    let namen = ["Cut", "Copy", "Paste", "Select all"];
    f.tippen(kolibri::dialog::kontextmenue_mitte(feld.0, feld.1, &namen, 2));
    std::thread::sleep(Duration::from_millis(300));
    foto("wol_eingefuegt");
    f.tippen(DIALOG_OK);
    bis(|| ini(&wurzel).contains("wol=pc=00:1A:2B:3C:4D:5E"), "Gerät gespeichert");
    bis(|| !sys::tastatur_soll().0, "Tastatur weg");
    std::thread::sleep(Duration::from_millis(300));

    // Wecken → Magic Packet beim Empfänger
    f.tippen(knopf(wol::K_WECKEN));
    let mut p = [0u8; 200];
    let (n, _) = empfaenger.recv_from(&mut p).expect("Magic Packet");
    assert_eq!(&p[..n], wol::paket(&[0x00, 0x1A, 0x2B, 0x3C, 0x4D, 0x5E]).as_slice());
    foto("z58_gesendet");

    // falsche MAC: Das Getippte bleibt stehen und lässt sich ergänzen
    f.tippen(knopf(wol::K_NEU));
    bis(|| offen("Device name"), "Dialog Name 2");
    tippe(&mut f, "nas");
    f.tippen(DIALOG_OK);
    bis(|| offen(MAC), "Dialog MAC 2");
    tippe(&mut f, "123");
    f.tippen(DIALOG_OK);
    const NOCHMAL: &str = "MAC address: 12 characters, 0-9 and A-F";
    bis(|| offen(NOCHMAL), "der Titel sagt, was fehlt");
    std::thread::sleep(Duration::from_millis(500));
    foto("wol_nochmal");
    assert!(!ini(&wurzel).contains("nas="), "ungültige MAC nicht gespeichert");
    tippe(&mut f, "456789abc");
    f.tippen(DIALOG_OK);
    bis(|| ini(&wurzel).contains("nas=12:34:56:78:9A:BC"), "ergänzt");
    bis(|| !offen(NOCHMAL), "Dialog zu");
    // abbrechen speichert nichts
    f.tippen(knopf(wol::K_NEU));
    bis(|| offen("Device name"), "Dialog Name 3");
    tippe(&mut f, "tv");
    f.tippen(DIALOG_OK);
    bis(|| offen(MAC), "Dialog MAC 3");
    std::thread::sleep(Duration::from_millis(300));
    f.tippen((DIALOG_OK.0 + 105, DIALOG_OK.1));
    bis(|| !offen(MAC), "abgebrochen");
    assert!(!ini(&wurzel).contains("tv="));
    // „pc“ mit einem Doppeltipp auf „Löschen“: Unter dem Finger liegt danach
    // „Wecken“ von „nas“, und das darf der zweite Tipp nicht auslösen
    empfaenger.set_read_timeout(Some(Duration::from_millis(700))).unwrap();
    f.tippen(knopf(wol::K_LOESCHEN));
    std::thread::sleep(Duration::from_millis(500));
    let rot = knopf(wol::K_LOESCHEN);
    f.doppelt(rot);
    bis(|| !ini(&wurzel).contains("pc="), "pc gelöscht");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(knopf(wol::K_WECKEN), rot, "„nas“ ist nachgerückt");
    assert!(empfaenger.recv_from(&mut p).is_err(), "„nas“ geweckt");
    assert!(ini(&wurzel).contains("nas=12:34:56:78:9A:BC"), "„nas“ bleibt");
    f.tippen(rot);
    empfaenger.recv_from(&mut p).expect("danach geht „Wecken“ wieder");
    // (wieder beide; das Programm liest die Liste mit „Neues Gerät“)
    assert!(desktop::konfig::wol_setzen("pc=00:1A:2B:3C:4D:5E;nas=12:34:56:78:9A:BC"));
    f.tippen(knopf(wol::K_NEU));
    bis(|| offen("Device name"), "Dialog Name 4");
    std::thread::sleep(Duration::from_millis(300));
    f.tippen((DIALOG_OK.0 + 105, DIALOG_OK.1));
    bis(|| !offen("Device name") && ui::knopf_mitte("wol", wol::K_WECKEN + 1).is_some(), "wieder beide da");
    std::thread::sleep(Duration::from_millis(300));
    // „nas“ wieder weg: Unten geht es mit einem Gerät weiter
    f.tippen(knopf(wol::K_LOESCHEN + 1));
    std::thread::sleep(Duration::from_millis(300));
    f.tippen(knopf(wol::K_LOESCHEN + 1));
    bis(|| !ini(&wurzel).contains("nas="), "nas gelöscht");

    // Löschen: erster Tipp fragt; ein zweiter an derselben Stelle bricht ab
    // (Doppeltipp), erst „Löschen“ löscht
    let korb = knopf(wol::K_LOESCHEN);
    f.tippen(korb);
    std::thread::sleep(Duration::from_millis(300));
    assert!(ini(&wurzel).contains("wol=pc="), "erster Tipp löscht nicht");
    assert_eq!(ui::knopf_mitte("wol", wol::K_ABBRECHEN), Some(korb), "unter dem Finger liegt „Abbrechen“");
    foto("z58_loeschen");
    f.tippen(korb);
    std::thread::sleep(Duration::from_millis(300));
    assert!(ini(&wurzel).contains("wol=pc="), "abgebrochen");
    assert_eq!(knopf(wol::K_LOESCHEN), korb, "wieder der Papierkorb");
    f.tippen(korb);
    std::thread::sleep(Duration::from_millis(300));
    f.tippen(knopf(wol::K_LOESCHEN));
    bis(|| ini(&wurzel).contains("wol=\n") || ini(&wurzel).contains("wol=\r\n"), "gelöscht");
    foto("z58_geloescht");
}
