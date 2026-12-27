//! Z47-Nachweis (PC, 640×360): Meshtastic (Beta) per Touch gegen die
//! SX1262-Nachbildung. Start → Mehr → Netzwerk → Meshtastic; ohne Modul
//! sagt die App, was fehlt; „Erneut prüfen“ findet das Modul; die erste
//! Sendung ist die eigene Knoteninfo mit den LongFast-Einstellungen (Frequenz,
//! SF/BW/CR, Sync-Wort, Präambel, Leistung); ein echtes LongFast-Paket und
//! Pakete anderer Knoten erscheinen im Chat und in der Knotenliste; eine
//! Nachricht über die Bildschirmtastatur geht verschlüsselt hinaus und wird
//! „weitergeleitet“, sobald ein anderer Knoten sie weitergibt; fremde
//! Pakete werden weitergeleitet. Beim Schliessen schläft der Chip und der
//! Bus ist zu.

use desktop::gesten::Gesten;
use desktop::mesh::{self, Benutzer, Data, Kopf, STANDARD_SCHLUESSEL};
use desktop::meshtastic::{self, K_NAME, K_NEU_VERSUCHEN, K_REITER, K_SCHREIBEN};
use desktop::sx1262::{self, nachbildung};
use desktop::tastatur::tastenmitte;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; {}", meshtastic::stand());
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

impl Finger {
    fn knopf(&mut self, id: u32) {
        self.tippen(desktop::ui::knopf_holen("meshtastic", id).expect("Knopf"));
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

fn tippe(f: &mut Finger, text: &str) {
    bis(|| sys::tastatur_soll().0, "Tastatur erscheint");
    std::thread::sleep(Duration::from_millis(300));
    let oben = desktop::tastatur::oben();
    for c in text.chars() {
        let (ebene, x, y) = tastenmitte(c, 640).unwrap_or_else(|| panic!("keine Taste für {c}"));
        assert_eq!(ebene, "normal", "{c}");
        f.tippen((x, oben + y));
    }
}

const DIALOG_OK: (i32, i32) = (20 + 5 + 380 + 45, 48 + 3 + 21);

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn paket(von: u32, id: u32, an: u32, hop_limit: u8, data: &Data) -> Vec<u8> {
    let k = Kopf { an, von, id, hop_limit, want_ack: false, via_mqtt: false, hop_start: 3, kanal: 8, next_hop: 0, relay: von as u8 };
    mesh::paket_bauen(&STANDARD_SCHLUESSEL, &k, data)
}

#[test]
fn meshtastic_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z47_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    // fester Knoten (sonst aus der MAC)
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=0\nmesh=a0123456;ESP32-OS Test;E32\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    kern::zeit::unix_setzen(1_798_800_000 + 14 * 3600);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));

    // Board ohne Anschluss (Guition): weder Eingabefeld noch „Erneut prüfen“
    let pid = kern::starte_name("meshtastic").unwrap();
    bis(|| meshtastic::stand().contains("Chat KeinBus"), "ohne Anschluss");
    foto("mesh_kein_bus");
    for id in [K_SCHREIBEN, K_NEU_VERSUCHEN] {
        assert!(desktop::ui::knopf_mitte("meshtastic", id).is_none(), "Knopf {id} führt ins Leere");
    }
    kern::zwangsbeenden(pid, 2000);
    std::thread::sleep(Duration::from_millis(300));
    let aether = nachbildung::anmelden();
    aether.lock().unwrap().ohne_modul = true;
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Start → Netzwerk → Meshtastic
    f.tippen((40, 340));
    std::thread::sleep(Duration::from_millis(500));
    for (ordner, eintrag) in desktop::shell::ordner_weg("netz") {
        f.tippen(desktop::shell::menue_eintrag_mitte_in(ordner, eintrag).expect(eintrag));
        std::thread::sleep(Duration::from_millis(600));
    }
    f.tippen(desktop::shell::menue_eintrag_mitte_in("netz", "meshtastic").expect("meshtastic"));
    bis(|| meshtastic::stand().contains("Chat KeinModul"), "ohne Modul");
    assert!(!aether.lock().unwrap().offen, "Bus nach dem Fehlschlag wieder zu");
    foto("z47_kein_modul");
    // Schreiben ohne Modul: Hinweis statt Dialog
    f.knopf(K_SCHREIBEN);
    bis(|| meshtastic::meldung().contains("No LoRa module found"), "Hinweis");

    // Modul „angesteckt“: erneut prüfen
    aether.lock().unwrap().ohne_modul = false;
    f.knopf(K_NEU_VERSUCHEN);
    bis(|| meshtastic::stand().contains(" an "), "Funk an");
    // erste Sendung: eigene Knoteninfo, mit LongFast EU 868
    bis(|| !aether.lock().unwrap().gesendet.is_empty(), "Knoteninfo gesendet");
    let g = aether.lock().unwrap().gesendet[0].clone();
    assert_eq!(g.frequenz_wort, sx1262::frequenz_wort(869_525_000));
    assert_eq!(g.modulation, [11, 0x05, 0x01, 0x00], "SF11, 250 kHz, 4/5, ohne LDRO");
    assert_eq!(g.paket, [0x00, 16, 0x00, g.daten.len() as u8, 0x01, 0x00], "Präambel 16, expliziter Kopf, CRC");
    assert_eq!(g.sync, [0x24, 0xB4], "Sync-Wort 0x2B");
    assert_eq!(g.leistung, 22);
    let (k, d) = mesh::paket_lesen(&STANDARD_SCHLUESSEL, 8, &g.daten).unwrap();
    assert_eq!((k.an, k.von, k.hop_limit, k.hop_start, k.relay), (mesh::RUNDRUF, 0xA012_3456, 3, 3, 0x56));
    let d = d.unwrap();
    assert_eq!(d.portnum, mesh::PORT_KNOTENINFO);
    let u = Benutzer::lesen(&d.payload).unwrap();
    assert_eq!((u.id.as_str(), u.lang.as_str(), u.kurz.as_str(), u.hw_model), ("!a0123456", "ESP32-OS Test", "E32", 255));

    // Andere Knoten: echtes LongFast-Paket, Knoteninfo und Text
    let basis = Benutzer { id: "!0000beef".into(), lang: "Basis Bern".into(), kurz: "BRN".into(), hw_model: 43, rolle: 0 };
    let ki = Data { portnum: mesh::PORT_KNOTENINFO, payload: basis.kodieren(), ..Default::default() };
    let text = Data { portnum: mesh::PORT_TEXT, payload: "Grüezi aus Bern!".as_bytes().to_vec(), ..Default::default() };
    {
        let mut a = aether.lock().unwrap();
        a.eingang.push_back((hex("ffffffffb45463dab971aa8c6308000078aacf76587a5a4cf4a20e2c1d0349ab3f72"), -104, -6.5));
        a.eingang.push_back((paket(0xBEEF, 10, mesh::RUNDRUF, 3, &ki), -71, 9.25));
        a.eingang.push_back((paket(0xBEEF, 11, mesh::RUNDRUF, 2, &text), -72, 9.0));
    }
    bis(|| meshtastic::stand().contains("N2 K2"), "zwei Nachrichten, zwei Knoten");
    foto("z47_chat");

    // fremde Pakete werden weitergeleitet (hop_limit − 1, relay = 0x56)
    bis(|| aether.lock().unwrap().gesendet.len() >= 4, "drei Weiterleitungen");
    {
        let a = aether.lock().unwrap();
        let weiter: Vec<Kopf> = a.gesendet[1..].iter().map(|g| Kopf::lesen(&g.daten).unwrap()).collect();
        let mut ids: Vec<u32> = weiter.iter().map(|k| k.id).collect();
        ids.sort();
        assert_eq!(ids, vec![10, 11, 0x8caa_71b9]);
        for k in &weiter {
            assert_eq!(k.relay, 0x56);
            assert_eq!(k.hop_limit, if k.id == 11 { 1 } else { 2 });
        }
        assert!(a.fehler.is_empty(), "{:?}", a.fehler);
    }

    // Nachricht schreiben (Bildschirmtastatur)
    // zu lang: Der Text bleibt stehen, der Titel sagt, wie viel weg muss
    f.knopf(K_SCHREIBEN);
    bis(|| offen("Message to everyone (public channel)"), "Dialog");
    std::thread::sleep(Duration::from_millis(400));
    // (in Stücken: Der Tastenpuffer fasst nicht alles)
    let tasten = |v: &[u8]| {
        for teil in v.chunks(40) {
            teil.iter().for_each(|&c| sys::eingabe::taste(u32::from(c) << 8));
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    tasten(b"hallo mesh");
    tasten(&[b'x'; 193]);
    f.tippen(DIALOG_OK);
    bis(|| offen("Too long: remove 3 more characters"), "zu lang");
    std::thread::sleep(Duration::from_millis(400));
    foto("mesh_zu_lang");
    assert_eq!(aether.lock().unwrap().gesendet.len(), 4, "nichts gesendet");
    tasten(&[8; 193]);
    f.tippen(DIALOG_OK);
    bis(|| aether.lock().unwrap().gesendet.len() >= 5, "Text gesendet");
    let eigen = aether.lock().unwrap().gesendet[4].daten.clone();
    let (k, d) = mesh::paket_lesen(&STANDARD_SCHLUESSEL, 8, &eigen).unwrap();
    let d = d.unwrap();
    assert_eq!((k.an, k.von, d.portnum, d.payload.as_slice()), (mesh::RUNDRUF, 0xA012_3456, 1, &b"hallo mesh"[..]));
    bis(|| meshtastic::stand().contains("N3 "), "eigene Nachricht im Chat");
    // ein anderer Knoten leitet sie weiter: „weitergeleitet“
    let mut echo = eigen.clone();
    echo[12] = (echo[12] & !7) | 2;
    echo[15] = 0xEF;
    aether.lock().unwrap().eingang.push_back((echo, -75, 8.0));
    bis(|| meshtastic::stand().ends_with("R1"), "weitergeleitet");
    foto("z47_gesendet");

    // Knoten und Info
    f.knopf(K_REITER + 1);
    bis(|| meshtastic::stand().starts_with("Knoten"), "Knoten");
    foto("z47_knoten");
    f.knopf(K_REITER + 2);
    bis(|| meshtastic::stand().starts_with("Info"), "Info");
    foto("z47_info");

    // Name ändern: neue Knoteninfo, gespeichert
    let vorher = aether.lock().unwrap().gesendet.len();
    f.knopf(K_NAME);
    bis(|| offen("Long name of this node"), "Dialog Name");
    // Vorgabe ist markiert: Tippen ersetzt sie
    tippe(&mut f, "zuerich");
    f.tippen(DIALOG_OK);
    bis(|| offen("Short name (max. 4 characters)"), "Dialog Kurzname");
    f.tippen(DIALOG_OK);
    bis(|| desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap().contains("mesh=a0123456;zuerich;zuer"), "gespeichert");
    bis(|| aether.lock().unwrap().gesendet.len() > vorher, "neue Knoteninfo");
    let neu = aether.lock().unwrap().gesendet.last().unwrap().daten.clone();
    let (_, d) = mesh::paket_lesen(&STANDARD_SCHLUESSEL, 8, &neu).unwrap();
    assert_eq!(Benutzer::lesen(&d.unwrap().payload).unwrap().lang, "zuerich");
    assert!(aether.lock().unwrap().fehler.is_empty(), "{:?}", aether.lock().unwrap().fehler);

    // Schliessen: Chip schläft, Bus zu
    sys::fenster_liste().iter().find(|w| w.titel == "Meshtastic (Beta)").expect("Fenster");
    let (x, y) = kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let fe = w
                .fenster_liste()
                .into_iter()
                .filter_map(|f| w.slots[f.slot].as_ref().and_then(|z| z.fenster.as_ref()))
                .find(|fe| fe.titel == "Meshtastic (Beta)")
                .expect("Fenster");
            let k = fe.knoepfe.iter().find(|k| k.id == 1).expect("Schliessen");
            (fe.x + k.x + k.w / 2, fe.y + k.y + k.h / 2)
        })
    });
    f.tippen((x, y));
    bis(|| !offen("Meshtastic (Beta)"), "geschlossen");
    bis(|| !aether.lock().unwrap().offen, "Bus zu");
    assert_eq!(aether.lock().unwrap().befehle.last(), Some(&sx1262::SET_SLEEP));
}
