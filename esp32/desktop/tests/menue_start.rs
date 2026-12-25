//! Nachstellung Board-Ablauf: Startmenü → „Steuerelemente“ (boxlib_demo).
#![cfg(target_pointer_width = "32")]
use desktop::gesten::Gesten;
use kern::{KernAlloc, sys};
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Alles, was im Startmenü steht, gibt es auch in der Programmtabelle des
/// Geräts (32 Bit hat eine eigene; 22.12. fehlten dort zwei).
#[test]
fn jeder_eintrag_hat_sein_programm() {
    let fehlt: Vec<&str> = desktop::anwendungen().iter().map(|a| a.programm).filter(|p| !p.starts_with("@spiel_") && !desktop::PROGRAMME.iter().any(|e| e.name == *p)).collect();
    assert!(fehlt.is_empty(), "nicht startbar: {fehlt:?}");
    let mut namen: Vec<&str> = desktop::PROGRAMME.iter().map(|e| e.name).collect();
    let n = namen.len();
    namen.sort_unstable();
    namen.dedup();
    assert_eq!(namen.len(), n, "doppelte Namen");
}

#[test]
fn menue_startet_programm() {
    // wie am Gerät ohne eigene Wahl; Lagen und Abläufe gelten für diesen Stil
    kern::thema::vorgabe_setzen(kern::thema::OLDSCHOOL);
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let mut g = Gesten::default();
    let mut t = 5000u64;
    let mut tippen = |x: i32, y: i32| {
        g.schritt(t, [Some((x, y)), None]);
        t += 100;
        g.schritt(t, [None, None]);
        for _ in 0..10 {
            t += 20;
            g.schritt(t, [None, None]);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let titel = || sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<String>>();
    // Tipp auf den leeren Desktop (Ebene −1, wird nie aktiv) schliesst das
    // Menü (vorher blieb es offen, bis ein neues Fenster den Fokus nahm)
    tippen(40, 340);
    std::thread::sleep(Duration::from_millis(500));
    assert!(titel().iter().any(|t| t == desktop::shell::name()), "Menü offen: {:?}", titel());
    // über dem Menü: oberer Bildschirmrand (Menü samt Titelleiste beginnt
    // tiefer – erster Eintrag mindestens 60 px unter dem Rand)
    let (_, y0) = desktop::shell::menue_eintrag_mitte("info").expect("Info");
    assert!(y0 > 60, "Platz über dem Menü: {y0}");
    tippen(632, 6);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(titel(), ["@icon", "@taskbar"], "Menü nach Tipp auf den leeren Desktop zu, nichts gestartet");
    // X4 (Extremtest): ein Programm, dessen Fenster erst erscheint, während
    // das Menü offen ist (langsamer Start), schliesst das Menü nicht – es
    // bleibt vorne, und der Tipp auf einen Eintrag startet das Programm
    tippen(40, 340);
    std::thread::sleep(Duration::from_millis(500));
    assert!(titel().iter().any(|t| t == desktop::shell::name()), "Menü offen: {:?}", titel());
    assert!(kern::datei::starten("/sys/kalender", "") > 0);
    std::thread::sleep(Duration::from_millis(800));
    let liste = sys::fenster_liste();
    assert!(liste.iter().any(|f| f.titel.starts_with("Calendar")), "Kalender-Fenster: {:?}", titel());
    assert!(liste.iter().any(|f| f.aktiv && f.titel == desktop::shell::name()), "Menü aktiv und offen: {:?}", titel());
    let (x, y) = desktop::shell::menue_eintrag_mitte("rechner").expect("Rechner");
    tippen(x, y);
    std::thread::sleep(Duration::from_millis(800));
    let t = titel();
    assert!(t.iter().any(|t| t.starts_with("Calculator")) && !t.iter().any(|t| t == desktop::shell::name()), "Rechner gestartet, Menü zu: {t:?}");
    // X4 Lauf 7: ein schon offenes Fenster wird ohne Tipp aktiv (Programm
    // holt sich nach vorn) – Menü bleibt offen und vorn
    tippen(40, 340);
    std::thread::sleep(Duration::from_millis(500));
    let kalender = sys::fenster_liste().into_iter().find(|f| f.titel.starts_with("Calendar")).expect("Kalender").slot;
    sys::eingabe::aktivieren(kalender);
    std::thread::sleep(Duration::from_millis(300));
    assert!(sys::fenster_liste().iter().any(|f| f.aktiv && f.titel == desktop::shell::name()), "Menü bleibt vorn: {:?}", titel());
    // Tipp auf einen Taskleisten-Eintrag (nur die Taskleiste bekommt das
    // Ereignis) aktiviert ein Fenster – das kommt vom Nutzer: Menü zu
    tippen(desktop::shell::fenster_eintrag_mitte(0, 2).0, desktop::shell::fenster_eintrag_mitte(0, 2).1);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!titel().iter().any(|t| t == desktop::shell::name()), "Menü nach Taskleisten-Tipp zu: {:?}", titel());
    // Startmenü → „Mehr Programme...“ → Programm (Lagen aus dem Menü selbst,
    // damit neue Einträge den Test nicht verschieben)
    let mut aus_mehr = |programm: &str, fenster: &str| {
        tippen(40, 340);
        std::thread::sleep(Duration::from_millis(500));
        let (x, y) = desktop::shell::menue_eintrag_mitte("@mehr").expect("Mehr Programme");
        tippen(x, y);
        std::thread::sleep(Duration::from_millis(500));
        let (x, y) = desktop::shell::menue_eintrag_mitte_in("mehr", programm).expect(programm);
        tippen(x, y);
        std::thread::sleep(Duration::from_millis(800));
        assert!(titel().iter().any(|t| t.starts_with(fenster)), "{programm}: {:?}", titel());
    };
    // Z3: die übernommenen KolibriOS-Programme; boxlib_demo zuletzt (sein
    // Textfeld hat den Fokus → Bildschirmtastatur deckt die Taskleiste)
    aus_mehr("passwordgen", "PasswordGen");
    aus_mehr("thashview", "Open file");
    aus_mehr("boxlib_demo", "Boxlib example");
}
