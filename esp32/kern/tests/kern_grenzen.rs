//! Z19-Nachweis: Systemfunktionen mit Grenzwerten aus C-Programmen (Review
//! der Kernschicht). Jede Stelle stürzte vorher das System ab, fror es ein
//! oder lieferte Falsches:
//! - 15.2 mit Versatz nahe 0xFFFF_FFFF (32 Bit: Überlauf → Panik im Kern)
//! - 65/73 mit 32767² bzw. 0x7FFF_FFFF² (Schleifen unter der Weltsperre)
//! - 54.2 immer wieder 1 MiB (System-Heap voll)
//! - 8 ohne Ende neue Knöpfe (System-Heap voll)
//! - 37.1 mit Zeiger über dem Fenster (x um 1 zu klein)
//! - 68.20 Verkleinern bei knappem Speicher (null, Zeiger verloren)
//! - 67 mit i32::MAX (Überlauf)
//! - Minimieren-Knopf meldet die Fensterliste sofort

use kern::{Ende, KernAlloc, ProgrammEintrag, sys};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static FEHLER: Mutex<Vec<String>> = Mutex::new(Vec::new());
static VORNE_BEREIT: AtomicBool = AtomicBool::new(false);

fn pruefe(ok: bool, was: &str) {
    if !ok {
        FEHLER.lock().unwrap().push(was.to_string());
    }
}

/// Alle Knöpfe des eigenen Fensters (mit Schliessen und Minimieren).
fn eigene_knoepfe() -> usize {
    let pid = kern::eigene_pid().unwrap();
    kern::fenster::mit_welt(|w| {
        w.slots
            .iter()
            .flatten()
            .filter(|z| z.pid == pid)
            .filter_map(|z| z.fenster.as_ref())
            .map(|f| f.knoepfe.len())
            .sum()
    })
}

fn pruef() {
    sys::fenster(20 << 16 | 299, 40 << 16 | 199, 0x33 << 24 | 0xFFFFFF, 0, Some("Grenzen"));

    // 15.2: Hintergrund 4×4, dann Bildpunkte weit hinter dem Ende
    sys::hintergrund(1, 4, 4, &[]);
    for o in [0xFFFF_FFFD, 0xFFFF_FFFE, 0xFFFF_FFFF, 48, 46] {
        sys::hintergrund(2, o, 0x00FF_FFFF, &[]);
    }
    sys::hintergrund(2, 45, 0x0012_3456, &[]);
    pruefe(sys::hintergrund_lesen(2, 45) & 0xFF_FFFF == 0x12_3456, "15.2 im Bereich schreibt weiter");

    // 65/73: riesige Masse, wenig Daten – schnell und ohne Panik
    let t = Instant::now();
    let q = [0xFFu8; 64];
    sys::blit(0, [0, 0, i32::MAX, i32::MAX, 0, 0, i32::MAX, i32::MAX], &q, 16);
    sys::blit(0, [i32::MAX - 1, i32::MAX - 1, i32::MAX, i32::MAX, i32::MAX - 2, 0, 4, 4], &q, 16);
    sys::palettenbild(&[0xAA; 64], 0x7FFF << 16 | 0x7FFF, 0, 24, &[], 0);
    sys::palettenbild(&[0xAA; 64], 0x7FFF << 16 | 0x7FFF, 0x7FF0 << 16 | 0x7FF0, 8, &[0, 0xFFFFFF], -100);
    pruefe(t.elapsed() < Duration::from_secs(1), &format!("65/73 riesig: {:?}", t.elapsed()));

    // 54.2: 8 × 1 MiB – höchstens 4 MiB bleiben, der neueste ist lesbar
    let mib = vec![7u8; 1 << 20];
    for _ in 0..8 {
        pruefe(sys::ablage(2, 0, &mib) == 0, "54.2 1 MiB");
    }
    let n = sys::ablage(0, 0, &[]);
    pruefe((1..=4).contains(&n), &format!("54: Summe begrenzt, {n} Einträge"));
    sys::ablage_text_setzen("zuletzt");
    pruefe(sys::ablage_text().as_deref() == Some("zuletzt"), "54: neuester Eintrag");
    while sys::ablage(3, 0, &[]) == 0 {}
    drop(mib);

    // 8: 5000 verschiedene Knöpfe ohne Zeichnen – höchstens KNOEPFE_MAX
    for i in 0..5000u32 {
        sys::knopf(10 << 16 | 5, 10 << 16 | 5, 0x4000_0000 | (i + 2), 0);
    }
    let k = eigene_knoepfe();
    pruefe(k == sys::KNOEPFE_MAX, &format!("8: {k} Knöpfe (mit Systemknöpfen)"));
    // Neuzeichnen löscht sie (Funktion 12)
    sys::neuzeichnen(1);
    sys::fenster(20 << 16 | 299, 40 << 16 | 199, 0x33 << 24 | 0xFFFFFF, 0, Some("Grenzen"));
    sys::neuzeichnen(2);

    // 12 ohne Funktion 0 (nur ein Teil neu gemalt): die eigenen Knöpfe gehen,
    // Schliessen und Minimieren bleiben – auch zweimal nacheinander
    let eigene = eigene_knoepfe();
    sys::knopf(10 << 16 | 5, 10 << 16 | 5, 0x4000_0000 | 9, 0);
    sys::neuzeichnen(1);
    sys::neuzeichnen(1);
    sys::neuzeichnen(2);
    let k = eigene_knoepfe();
    pruefe((eigene, k) == (2, 2), &format!("12 ohne 0: {eigene} → {k} Knöpfe"));

    // 37.1: gleiche Spalte, einmal im Fenster, einmal darüber
    sys::eingabe::maus(100, 150, 0);
    std::thread::sleep(Duration::from_millis(20));
    let innen = sys::maus(1);
    sys::eingabe::maus(100, 5, 0);
    std::thread::sleep(Duration::from_millis(20));
    let oben = sys::maus(1);
    pruefe(innen >> 16 == oben >> 16, &format!("37.1 x gleich: {:#x} {:#x}", innen, oben));
    pruefe(((oben & 0xFFFF) as u16 as i16) < 0, &format!("37.1 y negativ: {oben:#x}"));

    // 68.20: Verkleinern, wenn kaum noch Platz ist
    let p = sys::speicher_holen(200 * 1024);
    pruefe(!p.is_null(), "68.12 200 KB");
    // SAFETY: Block aus speicher_holen mit 200 KB.
    let q2 = unsafe { sys::speicher_neu(p, 200 * 1024, 100 * 1024) };
    pruefe(q2 == p, &format!("68.20 verkleinern behält den Block: {p:?} → {q2:?}"));
    // SAFETY: gültiger Block.
    unsafe { sys::speicher_frei(q2) };

    // 67: Werte nahe i32::MAX ohne Überlauf
    sys::fenster_bewegen(i32::MAX, i32::MAX, i32::MAX, i32::MAX);
    sys::fenster_bewegen(20, 40, 299, 199);
    pruefe(sys::fenster_liste().iter().any(|f| f.titel == "Grenzen"), "67: Fenster noch da");
}

/// Zweites Fenster mit Minimieren-Knopf; wartet, bis der Test es minimiert.
fn vorne() {
    sys::fenster(60 << 16 | 299, 60 << 16 | 199, 0x33 << 24 | 0xFFFFFF, 0, Some("Vorne"));
    VORNE_BEREIT.store(true, Ordering::SeqCst);
    loop {
        match sys::warte_ereignis() {
            1 => sys::fenster(60 << 16 | 299, 60 << 16 | 199, 0x33 << 24 | 0xFFFFFF, 0, Some("Vorne")),
            3 if sys::knopf_id() >> 8 == 1 => return,
            _ => {}
        }
    }
}

fn hinten() {
    sys::fenster(20 << 16 | 299, 20 << 16 | 199, 0x33 << 24 | 0xFFFFFF, 0, Some("Hinten"));
    loop {
        match sys::warte_ereignis() {
            1 => sys::fenster(20 << 16 | 299, 20 << 16 | 199, 0x33 << 24 | 0xFFFFFF, 0, Some("Hinten")),
            3 if sys::knopf_id() >> 8 == 1 => return,
            _ => {}
        }
    }
}

static PROGRAMME: [ProgrammEintrag; 3] = [
    ProgrammEintrag { name: "pruef", heap_kb: 6 * 1024, bild_kb: 0, stapel_kb: 256, start: pruef },
    ProgrammEintrag { name: "hinten", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: hinten },
    ProgrammEintrag { name: "vorne", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: vorne },
];

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "Zeitüberschreitung: {was}");
        kern::aufraeumen();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn systemfunktionen_mit_grenzwerten() {
    kern::init(&kern::PC, &PROGRAMME);
    kern::fenster::bildschirm(640, 360);

    let pid = kern::starte_name("pruef").unwrap();
    let mut ende = None;
    bis(
        || {
            ende = kern::ende_von(pid);
            ende.is_some()
        },
        "Prüfprogramm",
    );
    assert_eq!(ende, Some(Ende::Normal), "Prüfprogramm ohne Panik");
    let f = FEHLER.lock().unwrap().clone();
    assert!(f.is_empty(), "Fehlgeschlagen: {f:#?}");

    // Minimieren-Knopf: Taskleiste sofort benachrichtigt, Kopf des
    // dahinterliegenden Fensters neu
    kern::starte_name("hinten").unwrap();
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "Hinten"), "Hinten");
    kern::starte_name("vorne").unwrap();
    bis(|| VORNE_BEREIT.load(Ordering::SeqCst), "Vorne");
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "Vorne"), "Vorne in der Liste");
    let knopf = kern::fenster::mit_welt(|w| {
        w.slots
            .iter()
            .flatten()
            .filter_map(|z| z.fenster.as_ref())
            .find(|f| f.titel == "Vorne")
            .and_then(|f| f.knoepfe.iter().find(|k| k.system && k.id == 0xFFFF).map(|k| (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2)))
    })
    .expect("Minimieren-Knopf");
    std::thread::sleep(Duration::from_millis(50));
    sys::eingabe::maus(knopf.0, knopf.1, 1);
    std::thread::sleep(Duration::from_millis(30));
    kern::fenster::LISTE_GEAENDERT_MS.store(0, Ordering::SeqCst);
    sys::eingabe::maus(knopf.0, knopf.1, 0);
    bis(|| sys::fenster_liste().iter().any(|f| f.titel == "Vorne" && f.minimiert), "Vorne minimiert");
    assert_ne!(kern::fenster::LISTE_GEAENDERT_MS.load(Ordering::SeqCst), 0, "Minimieren meldet die Fensterliste");
}
