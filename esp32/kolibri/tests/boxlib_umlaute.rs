//! K7: edit_box mit UTF-8-Schrift nimmt Umlaute über die Unicode-Taste
//! (Bildschirmtastatur) an; cp866-Feld nimmt Kyrillisch, lehnt ü ab.

use kern::{KernAlloc, ProgrammEintrag, sys};
use kolibri::boxlib::{EditBox, Progressbar, Scrollbar, edit_box_draw, edit_box_key, edit_box_set_text, progressbar_draw, scrollbar_v_draw, unicode_taste};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static ERGEBNIS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn feld(puffer: &mut [u8], farbe: u32) -> EditBox {
    EditBox {
        width: 300, left: 10, top: 10, color: 0xFFFFFF, shift_color: 0xA0A0FF, focus_border_color: 0, blur_border_color: 0x808080,
        text_color: farbe, max: (puffer.len() - 1) as u32, text: puffer.as_mut_ptr(), mouse_variable: core::ptr::null_mut(),
        flags: 2, size: 0, pos: 0, offset: 0, cl_curs_x: 0, cl_curs_y: 0, shift: 0, shift_old: 0, height: 0, char_width: 0,
    }
}

fn prog() {
    sys::pruefe_ereignis();
    sys::fenster(0 << 16 | 399, 0 << 16 | 199, 0x34_FFFFFF, 0, Some("Umlaute"));
    let mut p1 = [0u8; 64];
    let mut e = feld(&mut p1, 0x3000_0000);
    edit_box_draw(&mut e);
    for c in "Grüezi äöü €".chars() {
        let k = if c.is_ascii() { u32::from(c as u8) << 8 } else { unicode_taste(c) };
        edit_box_key(&mut e, k);
    }
    edit_box_key(&mut e, 8 << 8); // Rücktaste löscht €
    let s1 = String::from_utf8_lossy(&p1[..e.size as usize]).into_owned();
    let mut p2 = [0u8; 64];
    let mut c = feld(&mut p2, 0x1000_0000);
    for ch in ['Ж', 'ü', 'A'] {
        edit_box_key(&mut c, unicode_taste(ch));
    }
    let s2: String = p2[..c.size as usize].iter().map(|&b| char::from_u32(kern::schrift::cp866_zu_uni(b)).unwrap()).collect();
    // Z21: das C-Programm kürzt den Text, Cursor und Auswahl stehen dahinter
    let mut p3 = [0u8; 16];
    let mut k = feld(&mut p3, 0x3000_0000);
    edit_box_set_text(&mut k, b"Hallo");
    k.shift_old = 2;
    k.shift = 5;
    k.size = 0;
    edit_box_key(&mut k, 8 << 8);
    edit_box_key(&mut k, u32::from(b'x') << 8);
    edit_box_draw(&mut k);
    let s3 = String::from_utf8_lossy(&p3[..k.size as usize]).into_owned();
    // Z21: ungültiges UTF-8 im Feld: Rücktaste löscht Byte für Byte richtig,
    // Kürzen auf `max` schneidet nicht am ungültigen Byte ab
    let mut p4 = [0u8; 6];
    let mut u = feld(&mut p4, 0x3000_0000);
    edit_box_set_text(&mut u, b"a\xFFbcdefg");
    let gekuerzt = p4[..u.size as usize].to_vec();
    edit_box_set_text(&mut u, b"ab\xFFc");
    edit_box_key(&mut u, 8 << 8);
    edit_box_key(&mut u, 8 << 8);
    let s4 = format!("{gekuerzt:?} {:?}", &p4[..u.size as usize]);
    // Z21: Fortschrittsbalken mit min > max, Rollbalken mit Bereichen ab 2^31
    // (vorher Panik in `clamp` bzw. Überlauf)
    // SAFETY: beide Strukturen bestehen nur aus Zahlen.
    let mut pb: Progressbar = unsafe { core::mem::zeroed() };
    (pb.left, pb.top, pb.width, pb.height, pb.min, pb.max, pb.value) = (10, 60, 100, 12, 10, 5, 7);
    progressbar_draw(&mut pb);
    // SAFETY: wie oben.
    let mut sb: Scrollbar = unsafe { core::mem::zeroed() };
    (sb.xpos, sb.ypos, sb.xsize, sb.ysize, sb.btn_height) = (350, 10, 16, 150, 16);
    (sb.max_area, sb.cur_area, sb.position) = (0x8000_0000, 0x4000_0000, u32::MAX);
    scrollbar_v_draw(&mut sb);
    *ERGEBNIS.lock().unwrap() = vec![s1, s2, s3, s4];
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "umlaute", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: prog }];

#[test]
fn umlaute_ueber_unicode_taste() {
    kern::init(&kern::PC, P);
    let pid = kern::starte_name("umlaute").unwrap();
    let t = Instant::now();
    while kern::ende_von(pid).is_none() {
        kern::aufraeumen();
        assert!(t.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    let e = ERGEBNIS.lock().unwrap().clone();
    assert_eq!(e, ["Grüezi äöü ", "ЖA", "x", "[97, 255, 98, 99, 100] [97, 98]"]);
}
