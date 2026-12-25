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
    fn tippen(&mut self, (x, y): (i32, i32)) {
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

    // Startmenü → Mehr Programme → Netzwerk... → Wake-on-LAN
    let menue_offen = || kern::liste().iter().filter(|p| p.name == "@menu" && !p.endet).count() > 0;
    f.tippen((40, 340));
    bis(menue_offen, "Menü");
    std::thread::sleep(Duration::from_millis(400));
    f.tippen(desktop::shell::menue_eintrag_mitte("@mehr").expect("Mehr"));
    std::thread::sleep(Duration::from_millis(600));
    assert!(desktop::shell::menue_eintrag_mitte_in("mehr", "wol").is_none(), "nicht direkt in Mehr");
    f.tippen(desktop::shell::menue_eintrag_mitte_in("mehr", "@netz").expect("Netzwerk-Ordner"));
    std::thread::sleep(Duration::from_millis(600));
    foto("z58_menue");
    f.tippen(desktop::shell::menue_eintrag_mitte_in("netz", "wol").expect("wol im Ordner"));
    bis(|| offen("Wake-on-LAN"), "Fenster");
    foto("z58_leer");

    // Neues Gerät: Name „pc“, MAC ohne Trenner
    f.tippen(knopf(wol::K_NEU));
    bis(|| offen("Device name"), "Dialog Name");
    tippe(&mut f, "pc");
    f.tippen(DIALOG_OK);
    bis(|| offen("MAC address (AA:BB:CC:DD:EE:FF)"), "Dialog MAC");
    tippe(&mut f, "001a2b3c4d5e");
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

    // falsche MAC: Meldung, nichts gespeichert
    f.tippen(knopf(wol::K_NEU));
    bis(|| offen("Device name"), "Dialog Name 2");
    tippe(&mut f, "nas");
    f.tippen(DIALOG_OK);
    bis(|| offen("MAC address (AA:BB:CC:DD:EE:FF)"), "Dialog MAC 2");
    tippe(&mut f, "123");
    f.tippen(DIALOG_OK);
    bis(|| !offen("MAC address (AA:BB:CC:DD:EE:FF)"), "Dialog zu");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!ini(&wurzel).contains("nas="), "ungültige MAC nicht gespeichert");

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
