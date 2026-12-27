//! Vor einem Spiel startet das Gerät neu. Vorher schliesst es alle Programme
//! und wartet, bis jedes gesichert hat: auch die in der Leiste, und auch
//! eines, dessen Fenster schon weg ist. Die Frage nach dem Wecker kommt
//! davor; der Tipp danach überspringt nur sie.

use desktop::{konfig, shell};
use kern::{KernAlloc, ProgrammEintrag, sys};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static GESICHERT: AtomicU32 = AtomicU32::new(0);
/// So viele Programme hatten gesichert, als das Spiel startete (+ 1).
static GESTARTET: AtomicU32 = AtomicU32::new(0);
static UHR_LEBT: AtomicBool = AtomicBool::new(false);
static UHR_X: AtomicU32 = AtomicU32::new(0);

/// Wartet auf das X; `zu` sichert.
fn fenster(titel: &str, mut zu: impl FnMut() -> bool) {
    loop {
        match sys::warte_ereignis() {
            1 => {
                sys::neuzeichnen(1);
                sys::fenster(20 << 16 | 299, 40 << 16 | 199, 0x33_F0F0F0, 0, Some(titel));
                sys::neuzeichnen(2);
            }
            3 if sys::knopf_id() >> 8 == 1 && zu() => return,
            _ => {}
        }
    }
}

fn sichern(ms: u64) -> bool {
    std::thread::sleep(Duration::from_millis(ms));
    GESICHERT.fetch_add(1, SeqCst);
    true
}

/// Wie der Browser: Das Fenster geht gleich weg, gesichert wird danach.
fn surfen() {
    fenster("Surfen", || {
        sys::fenster_entfernen();
        sichern(1500)
    });
}

fn bild() {
    fenster("Bild", || sichern(800));
}

/// Wie die Uhr mit laufendem Timer: Beim X geht sie in die Leiste.
fn wecker() {
    UHR_LEBT.store(true, SeqCst);
    let pid = kern::eigene_pid().unwrap();
    fenster("Timer", || {
        UHR_X.fetch_add(1, SeqCst);
        sys::minimieren(1, pid);
        false
    });
}

const fn eintrag(name: &'static str, start: fn()) -> ProgrammEintrag {
    ProgrammEintrag { name, heap_kb: 128, bild_kb: 0, stapel_kb: 128, start }
}
static P: &[ProgrammEintrag] = &[eintrag("surfen", surfen), eintrag("bild", bild), eintrag("uhr", wecker)];

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "{was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn laeuft(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name && !p.endet)
}

fn offen(name: &str, titel: &str) -> u32 {
    let pid = kern::starte_name(name).unwrap();
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == titel), titel);
    pid
}

#[test]
fn erst_sichern_dann_neu_starten() {
    kern::init(&kern::PC, P);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    shell::haken_setzen(shell::Haken { neustart: || {}, werkszustand: || {}, spiel: |_| GESTARTET.store(1 + GESICHERT.load(SeqCst), SeqCst) });
    let spiel = || {
        GESICHERT.store(0, SeqCst);
        GESTARTET.store(0, SeqCst);
        shell::starten("@spiel_wuerfelwelt");
        GESTARTET.load(SeqCst)
    };

    // Ein Fenster, das gleich verschwindet, und eines, das in die Leiste geht
    offen("surfen", "Surfen");
    offen("uhr", "Timer");
    bis(|| UHR_LEBT.load(SeqCst), "Uhr läuft");
    assert_eq!(spiel(), 2, "wartet, bis der Browser gesichert hat");
    assert!(laeuft("uhr") && !laeuft("surfen"), "die Uhr hält nichts auf");
    // Sie bekommt kein zweites X: Das beendete sie samt dem Timer
    let vorher = UHR_X.load(SeqCst);
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "Timer" && f.minimiert), "in der Leiste");
    assert_eq!(spiel(), 1, "startet gleich");
    assert_eq!(UHR_X.load(SeqCst), vorher, "kein zweites X");
    kern::liste().iter().for_each(|p| _ = kern::beende(p.pid));
    bis(|| !laeuft("uhr"), "beendet");

    // Eines, das schon in der Leiste liegt
    let pid = offen("bild", "Bild");
    sys::minimieren(1, pid);
    bis(|| sys::fenster_liste().iter().any(|f| f.pid == pid && f.minimiert), "in der Leiste");
    assert_eq!(spiel(), 2, "auch das aus der Leiste hat gesichert");

    // Bald klingelt der Wecker: erst fragen, da ist noch alles offen
    let jetzt = kern::zeit::lokal(kern::zeit::unix()).div_euclid(60);
    assert!(jetzt > 0, "die Uhr geht");
    konfig::WECKER_TAGE.store(0, SeqCst);
    konfig::WECKER.store((jetzt + 30).rem_euclid(1440) as u32 | 1 << 16, SeqCst);
    offen("bild", "Bild");
    assert_eq!(spiel(), 0, "fragt nach");
    assert!(laeuft("bild"), "noch nichts geschlossen");
    assert_eq!(spiel(), 0, "ein Doppeltipp ist keine Antwort");
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(spiel(), 2, "der zweite Tipp schliesst und sichert erst");

    // Kehrt das Spiel zum Klingeln zurück, fragt nichts
    let t = desktop::uhr::naechstes_klingeln().expect("Wecker");
    assert_eq!(kern::zeit::lokal(t).rem_euclid(86_400), (jetzt + 30).rem_euclid(1440) * 60, "auf die Minute");
    desktop::uhr::SPIEL_KLINGELT.store(1 << konsole::SpielId::Wuerfelwelt.als_u8(), SeqCst);
    assert_eq!(spiel(), 1, "startet gleich");

    // In der Nacht beginnt oder endet die Sommerzeit: auch dann auf die Minute
    kern::zeit::zone_setzen(3600, true);
    konfig::WECKER.store(7 * 60 | 1 << 16, SeqCst);
    for (monat, tag) in [(3, 28), (10, 31)] {
        let sieben = kern::zeit::tage_aus_datum(2027, monat, tag) * 86_400 + 7 * 3600;
        kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(sieben - 10 * 3600));
        let t = desktop::uhr::naechstes_klingeln().expect("Wecker");
        assert_eq!(kern::zeit::lokal(t), sieben, "{tag}.{monat}.");
    }
}
