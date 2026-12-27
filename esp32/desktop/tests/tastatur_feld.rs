//! Das Feld, in das getippt wird, bleibt über der Bildschirmtastatur ganz zu
//! sehen, auch in der Mitte und ganz unten: Das Fenster steht solange höher
//! und danach wieder, wo es war. Und die Tastatur ist schon gezeichnet, bevor
//! sie jemand braucht.

use desktop::gesten::Gesten;
use desktop::tastatur::sondertaste;
use kern::{KernAlloc, ProgrammEintrag, sys};
use kolibri::boxlib::{EditBox, edit_box_draw, edit_box_mouse};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Oberkanten der drei Felder im Arbeitsbereich.
const FELDER: [u32; 3] = [6, 100, 222];
/// So lange braucht das Formular zum Zeichnen (ms).
static BREMSE: AtomicU64 = AtomicU64::new(0);
/// Das Feld hat den Fokus (box_lib).
const ED_FOCUS: u32 = 2;
/// Lage des Fensters.
const FENSTER: (i32, i32, i32, i32) = (40, 20, 500, 290);

fn formular() {
    let mut puffer = vec![[0u8; 32]; 3];
    let mut felder: Vec<EditBox> = puffer
        .iter_mut()
        .zip(FELDER)
        .map(|(p, top)| EditBox {
            width: 300, left: 10, top, color: 0xFFFFFF, shift_color: 0x94AECE, focus_border_color: 0x3A7AC0,
            blur_border_color: 0x8A8A8A, text_color: 0, max: 31, text: p.as_mut_ptr(),
            mouse_variable: core::ptr::null_mut(), flags: 0, size: 0, pos: 0, offset: 0, cl_curs_x: 0, cl_curs_y: 0,
            shift: 0, shift_old: 0, height: 0, char_width: 0,
        })
        .collect();
    sys::maske(0x27);
    loop {
        match sys::warte_ereignis() {
            1 => {
                sys::neuzeichnen(1);
                sys::fenster((FENSTER.0 as u32) << 16 | (FENSTER.2 - 1) as u32, (FENSTER.1 as u32) << 16 | (FENSTER.3 - 1) as u32, 0x33 << 24 | 0xF0F0F0, 0, Some("Formular"));
                felder.iter_mut().for_each(edit_box_draw);
                sys::neuzeichnen(2);
                std::thread::sleep(Duration::from_millis(BREMSE.load(Relaxed)));
            }
            6 => {
                let vorher: Vec<bool> = felder.iter().map(|f| f.flags & ED_FOCUS != 0).collect();
                felder.iter_mut().for_each(edit_box_mouse);
                // Wechsel von Feld zu Feld: Das alte meldet sich nach dem
                // neuen ab, darum meldet sich dieses noch einmal
                felder.iter_mut().zip(vorher).filter(|(f, v)| f.flags & ED_FOCUS != 0 && !v).for_each(|(f, _)| edit_box_draw(f));
            }
            3 if sys::knopf_id() >> 8 == 1 => return,
            _ => {}
        }
    }
}

/// Ein gewöhnliches Fenster ohne Textfeld.
fn daneben() {
    sys::maske(0x05);
    loop {
        if sys::warte_ereignis() == 1 {
            sys::neuzeichnen(1);
            sys::fenster(500 << 16 | 120, 40 << 16 | 80, 0x33 << 24 | 0xF0F0F0, 0, Some("Daneben"));
            sys::neuzeichnen(2);
        }
    }
}

static P: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "daneben", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: daneben },
    ProgrammEintrag { name: "formular", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: formular },
    ProgrammEintrag { name: "@tastatur", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: desktop::tastatur::dienst },
    ProgrammEintrag { name: "@taskbar", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: desktop::leiste::taskbar },
];

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, (x, y): (i32, i32)) {
        self.schritt(Some((x, y)));
        self.t += 60;
        // (wie am Gerät geht es ohne Finger weiter, bis der Klick losgelassen ist)
        for i in 0.. {
            self.schritt(None);
            let mut unten = false;
            kern::fenster::mit_welt(|w| unten = w.maus.tasten != 0);
            if i > 5 && !unten {
                break;
            }
        }
    }
    fn schritt(&mut self, p: Option<(i32, i32)>) {
        self.g.schritt(self.t, [p, None]);
        self.t += 20;
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[track_caller]
fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was}; Feld {:?}, Fenster {:?}", sys::tastatur_soll(), fenster_y());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Oberkante des Formulars.
fn fenster_y() -> Option<i32> {
    let mut y = None;
    kern::fenster::mit_welt(|w| y = w.slots.iter().flatten().find(|f| f.name == "formular").and_then(|f| f.fenster.as_ref()).map(|f| f.y));
    y
}

/// Bildschirmlage des Felds `i`, wie das Fenster gerade steht.
fn feld(i: usize) -> (i32, i32) {
    let mut p = (0, 0);
    kern::fenster::mit_welt(|w| {
        let skin = w.skin.clone();
        if let Some(f) = w.slots.iter().flatten().find(|f| f.name == "formular").and_then(|f| f.fenster.as_ref()) {
            let (x, y) = f.ursprung(&skin);
            p = (f.x + x + 100, f.y + y + FELDER[i] as i32 + 10);
        }
    });
    p
}

/// Das Fenster der Tastatur ist zu sehen (ihr Dienst hinkt einen Takt nach).
fn tastatur_da() -> bool {
    let pid = kern::liste().iter().find(|p| p.name == "@tastatur").map(|p| p.pid);
    sys::fenster_liste().iter().any(|f| Some(f.pid) == pid && !f.minimiert)
}

/// Das Fenster der Tastatur gibt es schon, aber minimiert.
fn tastatur_bereit() -> bool {
    let mut da = false;
    kern::fenster::mit_welt(|w| da = w.slots.iter().flatten().any(|f| f.name == "@tastatur" && f.neuzeichnen_seit.is_none() && f.fenster.as_ref().is_some_and(|f| f.minimiert)));
    da
}

/// Der Schirm von der Zeile `ab` bis `bis` (logisch).
fn schirm(ab: i32, bis: i32) -> Vec<u32> {
    let (w, h, px) = sys::foto();
    let zeile = px.len() / h as usize;
    let _ = w;
    px[ab as usize * h as usize / 360 * zeile..bis as usize * h as usize / 360 * zeile].to_vec()
}

/// Das Feld mit dem Fokus steht ganz über der Tastatur und auf dem Schirm.
fn frei() -> bool {
    let (soll, lage) = sys::tastatur_soll();
    soll && tastatur_da() && lage.is_some_and(|l| l.y0 >= 0 && l.y1 <= desktop::tastatur::oben())
}

fn foto(name: &str) {
    if let Some(o) = std::env::var_os("ANSICHT") {
        std::thread::sleep(Duration::from_millis(400));
        let (w, h, px) = sys::foto();
        std::fs::write(std::path::Path::new(&o).join(format!("{name}.png")), spatz::image::encode_png(w, h, &px)).unwrap();
    }
}

#[test]
fn feld_bleibt_ueber_der_tastatur() {
    kern::init(&kern::PC, P);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::startmenue::VORZEICHNEN.store(true, std::sync::atomic::Ordering::Relaxed);
    for p in ["@taskbar", "@tastatur", "formular"] {
        kern::starte_name(p).unwrap();
    }
    bis(|| fenster_y() == Some(FENSTER.1), "Formular offen");
    std::thread::sleep(Duration::from_millis(400));
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // in Ruhe vorgezeichnet, zu sehen ist davon nichts
    let vorher = schirm(0, 310);
    bis(tastatur_bereit, "Tastatur liegt bereit");
    assert!(!tastatur_da());
    std::thread::sleep(Duration::from_millis(200));
    assert!(vorher == schirm(0, 310), "beim Vorzeichnen flackert der Schirm");

    // oben: Platz genug, das Fenster bleibt stehen
    f.tippen(feld(0));
    bis(frei, "oberes Feld frei");
    // … und sie sieht aus wie eben erst gezeichnet
    std::thread::sleep(Duration::from_millis(400));
    let ab = desktop::tastatur::oben();
    let bereit = schirm(ab, ab + desktop::tastatur::HOEHE);
    let pid = kern::liste().iter().find(|p| p.name == "@tastatur").map(|p| p.pid).unwrap();
    kern::fenster::neu_zeichnen(pid);
    kern::fenster::wecken();
    std::thread::sleep(Duration::from_millis(1200));
    assert!(bereit == schirm(ab, ab + desktop::tastatur::HOEHE), "vorgezeichnet sieht sie anders aus");
    assert_eq!(fenster_y(), Some(FENSTER.1), "nichts zu heben");

    // Mitte: Taste „Weg“, dann antippen
    let weg = |f: &mut Finger| {
        let (x, y) = sondertaste("weg", 640);
        f.tippen((x, desktop::tastatur::oben() + y));
        bis(|| !tastatur_da() && fenster_y() == Some(FENSTER.1), "Tastatur zu, Fenster wieder an seinem Platz");
    };
    weg(&mut f);
    f.tippen(feld(1));
    bis(|| frei() && fenster_y() < Some(FENSTER.1), "mittleres Feld frei");
    assert_eq!(desktop::tastatur::oben(), 360 - desktop::tastatur::HOEHE, "Tastatur ganz unten");
    foto("mitte");
    f.tippen(feld(1));
    std::thread::sleep(Duration::from_millis(200));
    assert!(frei(), "ein Tipp ins gehobene Feld trifft es");
    let mitte = fenster_y();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(fenster_y(), mitte, "das Fenster steht ruhig");
    weg(&mut f);

    // ganz unten: dort lag die Tastatur früher oben im Bild
    f.tippen(feld(2));
    bis(|| frei() && fenster_y() < mitte, "unteres Feld frei");
    assert_eq!(desktop::tastatur::oben(), 360 - desktop::tastatur::HOEHE);
    foto("unten");
    weg(&mut f);
    foto("danach");

    // Zeichnet das Programm gerade, wenn der Finger tippt (und schon wieder
    // weg ist, wenn es fertig wird), kommt die Tastatur trotzdem
    let formular = kern::liste().iter().find(|p| p.name == "formular").map(|p| p.pid).unwrap();
    BREMSE.store(400, Relaxed);
    kern::fenster::neu_zeichnen(formular);
    kern::fenster::wecken();
    std::thread::sleep(Duration::from_millis(100));
    f.tippen(feld(1));
    BREMSE.store(0, Relaxed);
    bis(|| frei() && fenster_y() < Some(FENSTER.1), "beschäftigt angetippt");
    weg(&mut f);

    // Kommt ein anderes Fenster nach vorn, geht die Tastatur weg; schliesst
    // es sich, ist sie mit dem Feld wieder da
    f.tippen(feld(1));
    bis(|| frei() && fenster_y() < Some(FENSTER.1), "mittleres Feld frei");
    let pid = kern::starte_name("daneben").unwrap();
    bis(|| !tastatur_da() && fenster_y() == Some(FENSTER.1), "Tastatur zu, solange ein anderes Fenster vorn ist");
    kern::zwangsbeenden(pid, 2000);
    bis(|| frei() && fenster_y() < Some(FENSTER.1), "Tastatur mit dem Fenster wieder da");
    weg(&mut f);

    // Bewegt jemand das Fenster unterdessen, bleibt es, wo es dann ist
    f.tippen(feld(1));
    bis(|| frei() && fenster_y() < Some(FENSTER.1), "mittleres Feld frei");
    kern::fenster::mit_welt(|w| {
        if let Some(f) = w.slots.iter_mut().flatten().find(|f| f.name == "formular").and_then(|f| f.fenster.as_mut()) {
            f.y = 5;
        }
    });
    let (x, y) = sondertaste("weg", 640);
    f.tippen((x, desktop::tastatur::oben() + y));
    bis(|| !tastatur_da(), "Tastatur zu");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(fenster_y(), Some(5), "nicht zurückgestellt");

    // Endet das Programm mit gehobenem Fenster, geht die Tastatur mit
    f.tippen(feld(1));
    bis(frei, "mittleres Feld frei");
    let pid = kern::liste().iter().find(|p| p.name == "formular").map(|p| p.pid).unwrap();
    kern::zwangsbeenden(pid, 2000);
    bis(|| !sys::tastatur_soll().0 && fenster_y().is_none(), "Tastatur mit dem Programm zu");
}
