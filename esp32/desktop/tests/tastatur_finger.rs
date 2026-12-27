//! Z129: Bildschirmtastatur mit zwei Daumen und mit gehaltenem Finger – der
//! nächste Finger setzt auf, bevor der vorige weg ist, „Löschen“ wiederholt
//! sich, langes Drücken zeigt Akzente, auf der Leertaste wischen bewegt die
//! Schreibmarke, zweimal Umschalt stellt fest.

use desktop::gesten::Gesten;
use desktop::tastatur::{sondertaste, tastenmitte, variante_mitte};
use kern::{KernAlloc, ProgrammEintrag, sys};
use kolibri::boxlib::{EditBox, edit_box_draw, edit_box_key, edit_box_mouse};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static TEXT: Mutex<String> = Mutex::new(String::new());

fn editor() {
    let mut puffer = vec![0u8; 256];
    let mut ed = EditBox {
        width: 400, left: 10, top: 10, color: 0xFFFFFF, shift_color: 0x94AECE, focus_border_color: 0x3A7AC0,
        blur_border_color: 0x8A8A8A, text_color: 0x3000_0000, max: 200, text: puffer.as_mut_ptr(),
        mouse_variable: core::ptr::null_mut(), flags: 0, size: 0, pos: 0, offset: 0, cl_curs_x: 0, cl_curs_y: 0,
        shift: 0, shift_old: 0, height: 0, char_width: 0,
    };
    sys::maske(0x27);
    loop {
        match sys::warte_ereignis() {
            1 => {
                sys::neuzeichnen(1);
                sys::fenster(20 << 16 | 599, 10 << 16 | 99, 0x33 << 24 | 0xF0F0F0, 0, Some("Notiz"));
                edit_box_draw(&mut ed);
                sys::neuzeichnen(2);
            }
            2 => edit_box_key(&mut ed, sys::taste()),
            6 => edit_box_mouse(&mut ed),
            _ => {}
        }
        *TEXT.lock().unwrap() = String::from_utf8_lossy(&puffer[..ed.size as usize]).into_owned();
    }
}

static P: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "editor", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: editor },
    ProgrammEintrag { name: "@tastatur", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: desktop::tastatur::dienst },
    ProgrammEintrag { name: "@taskbar", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: desktop::leiste::taskbar },
];

type P2 = (i32, i32);

struct Finger {
    g: Gesten,
    t: u64,
    oben: i32,
}

impl Finger {
    /// Lage der Finger melden und `ms` warten.
    fn lage(&mut self, p: [Option<P2>; 2], ms: u64) {
        self.g.schritt(self.t, p);
        self.t += ms;
        std::thread::sleep(Duration::from_millis(ms));
    }
    fn tippen(&mut self, p: P2) {
        self.lage([Some(p), None], 60);
        self.lage([None, None], 60);
        self.lage([None, None], 60);
    }
    fn taste(&self, c: char) -> P2 {
        let (_, x, y) = tastenmitte(c, 640).unwrap_or_else(|| panic!("keine Taste für {c}"));
        (x, self.oben + y)
    }
    fn sonder(&self, name: &str) -> P2 {
        let (x, y) = sondertaste(name, 640);
        (x, self.oben + y)
    }
}

/// Touch-Chip und Firmware: Berichte mit Kennungen, je Bild einer oder mehr.
#[derive(Default)]
struct Chip {
    ids: [Option<u8>; 2],
    stand: pudding_core::input::Fingerstand,
}

impl Chip {
    fn bild(&mut self, berichte: &[&[(u8, P2)]]) -> [Option<P2>; 2] {
        for b in berichte {
            let punkte: Vec<_> = b.iter().map(|&(id, (x, y))| (id, (x as u16, y as u16))).collect();
            let (p, ids) = pudding_core::input::finger_zuordnen(self.ids, &punkte);
            self.stand.melden(p, ids);
            self.ids = ids;
        }
        self.stand.holen().map(|p| p.map(|(x, y)| (i32::from(x), i32::from(y))))
    }
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung: {was}; Text {:?}", TEXT.lock().unwrap());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn text() -> String {
    std::thread::sleep(Duration::from_millis(150));
    TEXT.lock().unwrap().clone()
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

#[test]
fn zwei_daumen_und_gehaltene_tasten() {
    kern::init(&kern::PC, P);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    for p in ["@taskbar", "@tastatur", "editor"] {
        kern::starte_name(p).unwrap();
    }
    std::thread::sleep(Duration::from_millis(400));
    let mut f = Finger { g: Gesten::default(), t: 1000, oben: 0 };
    f.tippen((85, 78));
    bis(|| sys::tastatur_soll().0, "Tastatur erscheint");
    std::thread::sleep(Duration::from_millis(300));
    f.oben = desktop::tastatur::oben();

    // zwei Daumen im Wechsel: der nächste setzt 30 ms früher auf
    let soll = "das ist schnell getippt";
    let mut alt: Option<(usize, P2)> = None;
    for (i, c) in soll.chars().enumerate() {
        let (neu, p) = (i % 2, f.taste(c));
        let mut l = [None, None];
        if let Some((n, q)) = alt {
            l[n] = Some(q);
        }
        l[neu] = Some(p);
        f.lage(l, 30);
        l[1 - neu] = None;
        f.lage(l, 50);
        alt = Some((neu, p));
    }
    f.lage([None, None], 100);
    assert_eq!(text(), soll, "beide Daumen zählen");

    // „Löschen“ halten: es geht von selbst weiter, immer schneller
    let rueck = f.sonder("rueck");
    f.lage([Some(rueck), None], 20);
    let t = Instant::now();
    bis(|| TEXT.lock().unwrap().is_empty(), "alles gelöscht, solange der Finger liegt");
    assert!(t.elapsed() > Duration::from_millis(600), "nicht alles auf einmal: {:?}", t.elapsed());
    f.lage([None, None], 100);

    // langer Druck auf „e“: Akzente; loslassen nimmt den ersten, hinschieben
    // einen anderen, weit nach unten ziehen keinen
    let e = f.taste('e');
    let bei = |f: &Finger, c, v| variante_mitte(c, v, 640).map(|(x, y)| (x, f.oben + y)).unwrap();
    f.lage([Some(e), None], 600);
    foto("z129_akzente");
    f.lage([None, None], 100);
    assert_eq!(text(), "é");
    f.lage([Some(e), None], 600);
    f.lage([Some(bei(&f, 'e', 'ê')), None], 100);
    foto("z129_gewaehlt");
    f.lage([None, None], 100);
    assert_eq!(text(), "éê");
    f.lage([Some(e), None], 600);
    f.lage([Some((e.0, e.1 + 110)), None], 100);
    f.lage([None, None], 100);
    assert_eq!(text(), "éê", "abgebrochen");
    // rechts ist kein Platz: die Blase geht nach links
    let o = f.taste('o');
    f.lage([Some(o), None], 600);
    assert!(bei(&f, 'o', 'ø').0 < o.0);
    f.lage([Some(bei(&f, 'o', 'ø')), None], 100);
    f.lage([None, None], 100);
    assert_eq!(text(), "éêø");

    // auf der Leertaste nach links wischen, dann tippen: in der Mitte
    let leer = f.taste(' ');
    for i in 0..=8 {
        f.lage([Some((leer.0 - i * 4, leer.1)), None], 16);
    }
    f.lage([None, None], 100);
    f.tippen(f.taste('x'));
    assert_eq!(text(), "éxêø", "Schreibmarke zwei Zeichen zurück, kein Leerzeichen");

    // zweimal kurz Umschalt stellt fest, noch einmal löst
    let shift = f.sonder("shift");
    f.tippen(shift);
    f.tippen(shift);
    f.tippen(f.taste('a'));
    foto("z129_festgestellt");
    f.tippen(f.taste('b'));
    f.tippen(shift);
    f.tippen(f.taste('c'));
    assert_eq!(text(), "éxABcêø");
    // Umschalt halten und mit dem anderen Daumen tippen
    f.lage([Some(shift), None], 80);
    for c in ['d', 'e'] {
        f.lage([Some(shift), Some(f.taste(c))], 60);
        f.lage([Some(shift), None], 60);
    }
    f.lage([None, None], 60);
    f.tippen(f.taste('f'));
    assert_eq!(text(), "éxABcDEfêø");
    // einmal Umschalt gilt für ein Zeichen
    std::thread::sleep(Duration::from_millis(500));
    f.tippen(shift);
    f.tippen(f.taste('g'));
    f.tippen(f.taste('h'));
    assert_eq!(text(), "éxABcDEfGhêø");
    // Umschalt macht aus ü ein Ü; langer Druck darauf gibt das È
    for (c, soll) in [('ü', 'Ü'), ('ö', 'Ö'), ('ä', 'Ä')] {
        let p = f.taste(c);
        std::thread::sleep(Duration::from_millis(500));
        f.tippen(shift);
        assert_eq!(f.taste(soll), p, "gleiche Taste");
        if c == 'ü' {
            foto("tastatur_gross_umlaute");
        }
        f.tippen(p);
        assert!(text().contains(soll), "{} ohne {soll}", text());
    }
    std::thread::sleep(Duration::from_millis(500));
    f.tippen(shift);
    f.lage([Some(f.taste('Ü')), None], 600);
    f.lage([None, None], 100);
    assert_eq!(text(), "éxABcDEfGhÜÖÄÈêø");

    // Der ganze Weg am Gerät: Der Touch-Chip meldet Kennungen, das Bild holt
    // sie ab. Der erste Finger hebt ab, während der zweite liegt; der dritte
    // nimmt den freien Platz, und einer wechselt zwischen zwei Bildern.
    f.lage([Some(rueck), None], 3000);
    f.lage([None, None], 100);
    // Schreibmarke ganz nach rechts, auch den Rest löschen
    for _ in 0..3 {
        f.lage([Some(leer), None], 16);
        f.lage([Some((leer.0 + 100, leer.1)), None], 16);
        f.lage([None, None], 40);
    }
    f.lage([Some(rueck), None], 2500);
    f.lage([None, None], 100);
    assert_eq!(text(), "", "leer für den nächsten Teil");
    // Zahlen gelten nur für dieses Feld: Weg und wieder da, stehen die
    // Buchstaben da
    f.tippen(f.sonder("123"));
    f.tippen(f.sonder("weg"));
    bis(|| !sys::tastatur_soll().0, "Tastatur weg");
    std::thread::sleep(Duration::from_millis(300));
    f.tippen((85, 78));
    bis(|| sys::tastatur_soll().0, "Tastatur wieder da");
    std::thread::sleep(Duration::from_millis(400));
    f.tippen(f.taste('q'));
    assert_eq!(text(), "q");
    f.tippen(rueck);
    assert_eq!(text(), "");
    let mut chip = Chip::default();
    let oben = f.oben;
    let p = |c: char| tastenmitte(c, 640).map(|(_, x, y)| (x, oben + y)).unwrap();
    let folge: Vec<Vec<(u8, P2)>> = vec![
        vec![(0, p('a'))],
        vec![(0, p('a')), (1, p('b'))],
        vec![(1, p('b'))],
        vec![(1, p('b')), (2, p('c'))],
        vec![(2, p('c'))],
        vec![(2, p('c')), (0, p('d'))],
        vec![(0, p('d'))],
        vec![],
    ];
    for b in folge {
        let l = chip.bild(&[&b]);
        f.lage(l, 40);
    }
    // zwischen zwei Bildern: „e“ los, „m“ auf – auf demselben Platz
    for berichte in [vec![vec![(0, p('e'))]], vec![vec![], vec![(0, p('m'))]], vec![vec![(0, p('m'))]], vec![vec![]], vec![vec![]]] {
        let l = chip.bild(&berichte.iter().map(Vec::as_slice).collect::<Vec<_>>());
        f.lage(l, 40);
    }
    assert_eq!(text(), "abcdem");

    // Tipp ins Textfeld, während der vorige Finger noch auf „x“ liegt: erst
    // der Buchstabe, dann der Klick (Schreibmarke an den Anfang)
    let x = f.taste('x');
    f.lage([Some(x), None], 60);
    f.lage([Some(x), Some((37, 78))], 60);
    f.lage([Some(x), None], 60);
    f.lage([None, None], 200);
    f.lage([None, None], 100);
    f.tippen(f.taste('y'));
    assert_eq!(text(), "yabcdemx");

    // „Löschen“ knapp lang genug für die Wiederholung: genau ein Zeichen
    f.lage([Some(rueck), None], 435);
    f.lage([None, None], 100);
    assert_eq!(text(), "abcdemx");

    // Das Touchpad übernimmt mitten im Halten (Fernbedienung hält, dann
    // tippt jemand am Gerät): Es hört auf zu löschen
    for c in "viel text zum halten ".chars() {
        f.tippen(f.taste(c));
    }
    sys::eingabe::touchpad_setzen(true);
    f.g.direkt = true;
    f.lage([Some(rueck), None], 700);
    f.g.direkt = false;
    f.lage([Some((300, 200)), None], 60);
    f.lage([None, None], 100);
    let stand = text();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(text(), stand, "löscht nicht weiter");
    assert!(stand.len() > "abcdemx".len(), "{stand}");
    sys::eingabe::touchpad_setzen(false);
    assert!(kern::neue_abstuerze().is_empty());
}
