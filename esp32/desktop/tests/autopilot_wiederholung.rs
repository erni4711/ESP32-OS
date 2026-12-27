//! Q2.1: Autopilot-Block „a:b:n:7“ – die Einträge von a bis vor b laufen
//! n-mal hintereinander, spätere Einträge rücken nach hinten. So passt ein
//! 10-Minuten-Lauf (Schnelltippen) als kurzes Muster in die Firmware.
use core::sync::atomic::{AtomicU64, Ordering};
use kern::KernAlloc;
use konsole::Spiel;

#[global_allocator]
static A: KernAlloc = KernAlloc;

static UHR_US: AtomicU64 = AtomicU64::new(0);
/// Eigene Uhr je Test (die Tests laufen parallel).
static UHR2_US: AtomicU64 = AtomicU64::new(0);

#[test]
fn block_wird_wiederholt() {
    let mut d = desktop::Desktop::neu(|| UHR_US.load(Ordering::SeqCst));
    // Block 100..200: Finger auf bei 100, weg bei 150; 3 Runden (Periode 100);
    // danach 700/750 → 900/950
    d.autopilot("100:10:10:1,150:0:0:0,100:200:3:7,700:20:20:1,750:0:0:0");
    let mut bei = |ms: u64| {
        UHR_US.store(ms * 1000, Ordering::SeqCst);
        d.fremde_eingabe()
    };
    let erwartet = [
        (99, false),
        (100, true),
        (149, true),
        (150, false),
        (200, true),
        (250, false),
        (300, true),
        (350, false),
        (400, false),
        (700, false),
        (899, false),
        (900, true),
        (950, false),
    ];
    for (ms, soll) in erwartet {
        assert_eq!(bei(ms), soll, "bei {ms} ms");
    }
}

#[test]
fn ohne_block_wie_bisher() {
    let mut d = desktop::Desktop::neu(|| UHR2_US.load(Ordering::SeqCst));
    d.autopilot("100:10:10:1,150:0:0:0");
    UHR2_US.store(100_000, Ordering::SeqCst);
    assert!(d.fremde_eingabe());
    UHR2_US.store(150_000, Ordering::SeqCst);
    assert!(!d.fremde_eingabe());
}

/// Extremtest 6.12. (Board): Fehlt die Ablauf-Datei auf der SD-Karte, ist
/// der Ablauf leer – das darf nicht abstürzen (vorher: `then_some(v[0])`
/// wertete v[0] auch bei leerem `v` aus, Panik bei jedem Start).
#[test]
fn leerer_ablauf_stuerzt_nicht_ab() {
    let mut d = desktop::Desktop::neu(|| 0);
    d.autopilot("");
    assert!(!d.fremde_eingabe());
    d.autopilot(" , ,:");
    assert!(!d.fremde_eingabe());
}

static UHR3_US: AtomicU64 = AtomicU64::new(0);

/// Extremtest 6.12. (Board): Nach dem Neustart aus einem Spiel beginnt die
/// Uhr des Boards bei 0, der Wiederaufsetzpunkt liegt aber bei z. B. 847 s.
/// Vorher wurde `uhr − punkt` mit `saturating_sub` zu 0 – der Ablauf
/// wartete die ganze Zeit seit dem Start nochmals in Echtzeit ab.
#[test]
fn nach_dem_spiel_sofort_weiter() {
    let mut d = desktop::Desktop::neu(|| UHR3_US.load(Ordering::SeqCst));
    d.autopilot("847024:!weiter,848000:10:10:1,848100:0:0:0");
    // Board 3 s nach dem Neustart, Abfahrt ins Spiel war bei 846961 ms
    UHR3_US.store(3_000_000, Ordering::SeqCst);
    d.autopilot_ab(846_961);
    assert_eq!(d.autopilot_ms(), 847_024);
    assert!(!d.fremde_eingabe());
    // knapp 1 s später ist der Finger unten, nicht erst nach 845 s
    UHR3_US.store(3_000_000 + 976_000, Ordering::SeqCst);
    assert!(d.fremde_eingabe());
    UHR3_US.store(3_000_000 + 1_076_000, Ordering::SeqCst);
    assert!(!d.fremde_eingabe());
}

static UHR4_US: AtomicU64 = AtomicU64::new(0);

/// Extremtest 6.12. (Board, Lauf 2): Das Spiel startete 0,4 s nach dem
/// `!weiter`-Punkt (Abfahrt 383724, Punkt 383300). Vorher ging es am
/// nächsten Punkt (651482) weiter – sieben Szenarien fielen weg.
#[test]
fn abfahrt_knapp_nach_dem_punkt() {
    let ablauf = "383300:!weiter,384000:10:10:1,384100:0:0:0,651482:!weiter";
    let mut d = desktop::Desktop::neu(|| UHR4_US.load(Ordering::SeqCst));
    d.autopilot(ablauf);
    UHR4_US.store(3_000_000, Ordering::SeqCst);
    d.autopilot_ab(383_724);
    assert_eq!(d.autopilot_ms(), 383_300);
    // knapp davor (Lauf 1: Abfahrt 383230) – derselbe Punkt
    let mut d = desktop::Desktop::neu(|| UHR4_US.load(Ordering::SeqCst));
    d.autopilot(ablauf);
    d.autopilot_ab(383_230);
    assert_eq!(d.autopilot_ms(), 383_300);
    // weit weg von jedem Punkt (versehentlich gestartet): der nächste danach
    let mut d = desktop::Desktop::neu(|| UHR4_US.load(Ordering::SeqCst));
    d.autopilot(ablauf);
    d.autopilot_ab(500_000);
    assert_eq!(d.autopilot_ms(), 651_482);
}

static UHR_ZUG_US: AtomicU64 = AtomicU64::new(0);

/// H2: `!zug` bewegt den Finger in jedem Durchgang der Schleife weiter (nicht
/// in Stufen) und lässt ihn am Ende los; jede neue Lage zählt als Berührung.
#[test]
fn zug_bewegt_den_finger_in_jedem_durchgang() {
    use desktop::konfig::{AP_BEWEGT, MESS_WUNSCH};
    kern::init(&kern::PC, desktop::PROGRAMME);
    let mut d = desktop::Desktop::neu(|| UHR_ZUG_US.load(Ordering::SeqCst));
    d.autopilot("100:!mess Probe scrollen,110:!zug 400 300 400 100 200");
    let mut lagen = 0;
    for ms in (90..400).step_by(10) {
        UHR_ZUG_US.store(ms * 1000, Ordering::SeqCst);
        let vorher = AP_BEWEGT.load(Ordering::SeqCst);
        d.fremde_eingabe();
        lagen += u32::from(AP_BEWEGT.load(Ordering::SeqCst) != vorher);
        d.update(&pudding_core::input::Input::default(), 0.01);
    }
    // 200 ms in Schritten von 10 ms und einmal loslassen
    assert!((19..=22).contains(&lagen), "{lagen} Lagen");
    assert!(!d.fremde_eingabe());
    assert_eq!(MESS_WUNSCH.lock().unwrap().as_deref(), Some("Probe scrollen"));
}

static UHR_RUNDEN_US: AtomicU64 = AtomicU64::new(0);

/// `!runden anfang n`: die Befehle davor laufen noch n-mal, im selben Abstand.
#[test]
fn befehle_laufen_in_runden() {
    kern::init(&kern::PC, desktop::PROGRAMME);
    let mut d = desktop::Desktop::neu(|| UHR_RUNDEN_US.load(Ordering::SeqCst));
    d.autopilot("50:!log davor,100:!zug 10 10 90 10 20,150:!log b,200:!runden 100 3,900:!log danach");
    let (mut liegt, mut ab) = (false, Vec::new());
    for ms in 0..1000 {
        UHR_RUNDEN_US.store(ms * 1000, Ordering::SeqCst);
        let jetzt = d.fremde_eingabe();
        if jetzt && !liegt {
            ab.push(ms);
        }
        liegt = jetzt;
        d.update(&pudding_core::input::Input::default(), 0.001);
    }
    assert_eq!(ab, [101, 201, 301, 401]);
}
