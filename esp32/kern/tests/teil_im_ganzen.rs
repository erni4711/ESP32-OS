//! Zeichnet ein Programm mitten in seinem ganzen Fenster (12.1 … 12.2) einen
//! Teil mit derselben Funktion, die ihn sonst allein erneuert (12.3 … 12.2),
//! ist das Fenster damit noch nicht fertig: Rechner, Uhr und Notizen
//! erschienen sonst halb gemalt, ihre Tasten danach auf einmal.
use kern::{KernAlloc, ProgrammEintrag, sys};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Das Programm meldet, wo es ist, und wartet, bis es weiter darf.
static KANAL: OnceLock<(Sender<u32>, Mutex<Receiver<()>>)> = OnceLock::new();

fn stelle(n: u32) {
    let (melden, weiter) = KANAL.get().unwrap();
    melden.send(n).unwrap();
    weiter.lock().unwrap().recv().unwrap();
}

fn teil() {
    sys::neuzeichnen(3);
    sys::rechteck(200 << 16 | 50, 10 << 16 | 20, 0xFF_0000);
    sys::neuzeichnen(2);
}

fn prog() {
    sys::warte_ereignis();
    sys::neuzeichnen(1);
    sys::fenster(30 << 16 | 299, 20 << 16 | 199, 0x33FF_FFFF, 0, Some("Teil"));
    teil();
    stelle(1);
    sys::neuzeichnen(2);
    stelle(2);
    // allein ist er fertig wie bisher
    sys::neuzeichnen(3);
    stelle(3);
    sys::neuzeichnen(2);
    stelle(4);
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "teil", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: prog }];

#[test]
fn teil_macht_das_ganze_nicht_fertig() {
    let ((melden, gemeldet), (weiter, darf)) = (channel(), channel());
    KANAL.set((melden, Mutex::new(darf))).ok().unwrap();
    kern::init(&kern::PC, P);
    let pid = kern::starte_name("teil").unwrap();
    for (n, zeichnet) in [(1, true), (2, false), (3, true), (4, false)] {
        assert_eq!(gemeldet.recv_timeout(Duration::from_secs(10)), Ok(n));
        let ist = kern::fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.pid == pid && f.neuzeichnen_seit.is_some()));
        assert_eq!(ist, zeichnet, "Stelle {n}");
        weiter.send(()).unwrap();
    }
}
