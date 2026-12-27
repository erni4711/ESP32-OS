//! Zwei Fenster desselben Programms (langer Druck in der Taskleiste, „Neues
//! Fenster“) mit einem gemeinsamen Datenbestand: Was das eine speichert, darf
//! das andere mit seinem älteren Stand nicht überschreiben. Je Programm:
//! Fenster A und B laden dieselbe Liste, B ändert und schliesst, danach
//! ändert A – beide Änderungen bleiben.

use desktop::gesten::Gesten;
use desktop::{konfig, radio, rss, ui, wlankarte, wlananalyse, wol};
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Kein Netz.
struct Ohne;

impl kern::abruf::Abrufer for Ohne {
    fn text(&self, _: &str) -> Result<(i32, String), String> {
        Err("ohne Netz".into())
    }
}

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was}");
        warten(10);
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn schritte(&mut self, s: &[(u64, Option<(i32, i32)>)]) {
        for &(d, p) in s {
            self.t += d;
            self.g.schritt(self.t, [p, None]);
            warten(20);
        }
        self.t += 700;
        self.g.schritt(self.t, [None, None]);
        warten(400);
    }
    fn tippen(&mut self, p: (i32, i32)) {
        self.schritte(&[(0, Some(p)), (60, Some(p)), (60, None)]);
    }
    fn knopf(&mut self, programm: &str, id: u32) {
        let p = ui::knopf_holen(programm, id).unwrap_or_else(|| panic!("{programm}: Knopf {id}"));
        self.tippen(p);
    }
    /// Eintrag `i` des Kontextmenüs (eigenes Fenster ohne Titel).
    fn menue(&mut self, programm: &str, i: u32) {
        let mut ort = None;
        bis(
            || {
                ort = kern::kern_abschnitt(|| {
                    kern::fenster::mit_welt(|w| {
                        let f = w.slots.iter().flatten().filter(|z| z.name == programm).filter_map(|z| z.fenster.as_ref()).find(|f| f.titel.is_empty())?;
                        f.knoepfe.iter().find(|k| k.id == 10 + i && !k.system).map(|k| (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))
                    })
                });
                ort.is_some()
            },
            "Kontextmenü",
        );
        self.tippen(ort.unwrap());
    }
}

/// Fenster A und B öffnen, `erst` in B, B schliessen, `dann` in A.
fn beide(f: &mut Finger, programm: &str, mut erst: impl FnMut(&mut Finger), mut dann: impl FnMut(&mut Finger)) {
    let da = |pid: u32| sys::fenster_liste().iter().any(|w| w.pid == pid);
    let a = kern::starte_name(programm).unwrap();
    bis(|| da(a), "Fenster A");
    warten(900);
    let b = kern::starte_name(programm).unwrap();
    bis(|| da(b), "Fenster B");
    warten(900);
    erst(f);
    kern::zwangsbeenden(b, 2000);
    bis(|| !da(b), "B zu");
    warten(500);
    dann(f);
    kern::zwangsbeenden(a, 2000);
    bis(|| !da(a), "A zu");
}

#[test]
fn zweites_fenster_verliert_nichts() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_zwei_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=0\n").unwrap();
    assert!(kern::abruf::abrufer_setzen(Box::new(Ohne)));
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    warten(2500);
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Wake-on-LAN: B löscht das erste Gerät, A das zweite
    konfig::wol_setzen("PC=00:11:22:33:44:01;NAS=00:11:22:33:44:02;TV=00:11:22:33:44:03");
    let weg = |i: u32| {
        move |f: &mut Finger| {
            f.knopf("wol", wol::K_LOESCHEN + i);
            f.knopf("wol", wol::K_LOESCHEN + i);
        }
    };
    beide(&mut f, "wol", weg(0), weg(1));
    assert_eq!(konfig::wol(), "TV=00:11:22:33:44:03");

    // Nachrichten: B entfernt den ersten Feed, A den zweiten
    konfig::rss_setzen("Eins=https://a.example/1;Zwei=https://a.example/2;Drei=https://a.example/3");
    let weg = |i: u32| {
        move |f: &mut Finger| {
            if i > 0 {
                f.knopf("rss", rss::K_REITER + i);
            }
            f.knopf("rss", rss::K_MEHR);
            f.menue("rss", 1);
        }
    };
    beide(&mut f, "rss", weg(0), weg(1));
    assert_eq!(konfig::rss().as_deref(), Some("Drei=https://a.example/3"));

    // Radio: ebenso (an den Adressen antwortet niemand)
    konfig::radio_setzen("Eins=http://127.0.0.1:9/1;Zwei=http://127.0.0.1:9/2;Drei=http://127.0.0.1:9/3");
    let weg = |i: u32| {
        move |f: &mut Finger| {
            f.knopf("radio", radio::K_SENDER + i);
            warten(2500);
            f.knopf("radio", radio::K_ENTFERNEN);
            f.menue("radio", 0);
        }
    };
    beide(&mut f, "radio", weg(0), weg(1));
    assert_eq!(konfig::radio().as_deref(), Some("Drei=http://127.0.0.1:9/3"));

    // WLAN-Karte: B zeichnet eine Wand, A eine andere; „Zurück“ in A nimmt
    // nur die eigene weg
    let karte = |x: i32, y: i32| (desktop::breites_fenster().0 + 5 + wlankarte::flaeche().0 + x, wlananalyse::FY + 48 + wlankarte::flaeche().1 + y);
    let wand = |f: &mut Finger, y: i32| f.schritte(&[(0, Some(karte(60, y))), (60, Some(karte(120, y))), (60, Some(karte(220, y))), (60, Some(karte(300, y))), (60, None)]);
    let datei = wurzel.join("settings/wlankarte.txt");
    let waende = || std::fs::read_to_string(&datei).unwrap_or_default().lines().filter(|z| z.starts_with('w')).count();
    // Reiter „Karte“ in beiden Fenstern vor der ersten Änderung öffnen
    let da = |pid: u32| sys::fenster_liste().iter().any(|w| w.pid == pid);
    let mut offen = Vec::new();
    for _ in 0..2 {
        let pid = kern::starte_name("wlananalyse").unwrap();
        bis(|| da(pid), "WLAN-Analyse");
        warten(900);
        f.knopf("wlananalyse", wlananalyse::K_REITER + 3);
        offen.push(pid);
    }
    wand(&mut f, 40);
    bis(|| waende() == 1, "Wand aus B");
    kern::zwangsbeenden(offen[1], 2000);
    bis(|| !da(offen[1]), "B zu");
    warten(500);
    wand(&mut f, 100);
    bis(|| waende() == 2, "beide Wände in der Datei");
    f.knopf("wlananalyse", wlankarte::K_ZURUECK);
    bis(|| waende() == 1, "nur die eigene weg");
    kern::zwangsbeenden(offen[0], 2000);
    let _ = std::fs::remove_dir_all(&wurzel);
}
