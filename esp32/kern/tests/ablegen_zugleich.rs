//! Fehlt Speicher, packt oder verschiebt der Kern die Bilder der Fenster,
//! ohne die Welt zu sperren. Was derweil geschieht, darf nicht verloren gehen:
//! Ein zweiter, dem auch Speicher fehlt, findet noch etwas (sonst endet sein
//! Programm mit „Speicher voll“), und ein Fenster, das gerade aktiv oder
//! inaktiv wird, bekommt seinen Rahmen.
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use kern::grafik::{TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::mass::{self, Mass};
use kern::{KernAlloc, Plattform, ProgrammEintrag, ablegen, bereichspool as pool, fenster, sys};
use std::sync::Barrier;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const KB: usize = 1024;
/// So oft hat ein Programm gezeichnet (nach seiner Nummer).
static GEZEICHNET: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];

/// Hat ein Programm so oft gezeichnet, rechnet es an etwas, statt auf ein
/// Ereignis zu warten.
static DARF: AtomicU32 = AtomicU32::new(u32::MAX);

fn gezeichnet(pid: u32) -> &'static AtomicU32 {
    &GEZEICHNET[pid as usize % GEZEICHNET.len()]
}

fn laufen(x: u32, titel: &str, malen: impl Fn(&mut kern::grafik::Zeichner<'_>)) {
    loop {
        if sys::warte_ereignis() == 1 {
            sys::neuzeichnen(1);
            sys::fenster(x << 16 | 299, 20 << 16 | 299, 0x33_DDEEFF, 0, Some(titel));
            sys::malen(&malen);
            sys::neuzeichnen(2);
            let n = gezeichnet(kern::prozess::eigene_pid().unwrap()).fetch_add(1, Relaxed) + 1;
            while n >= DARF.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

fn links() {
    laufen(10, "Links", |z| z.rechteck(20, 20, 100, 50, 0x336699));
}

fn rechts() {
    laufen(320, "Rechts", |z| z.rechteck(30, 40, 80, 90, 0x993366));
}

/// Wie ein Foto: Es lässt sich nicht packen.
fn foto() {
    laufen(320, "Foto", |z| {
        let mut c = 1u32;
        for p in z.p.px.iter_mut() {
            c = c.wrapping_mul(1_103_515_245).wrapping_add(12345);
            *p = (c >> 16) as u16;
        }
    });
}

const fn eintrag(name: &'static str, start: fn()) -> ProgrammEintrag {
    ProgrammEintrag { name, heap_kb: 256, bild_kb: 0, stapel_kb: 128, start }
}
static P: &[ProgrammEintrag] = &[eintrag("links", links), eintrag("rechts", rechts), eintrag("foto", foto)];

static BOARD: Plattform = Plattform {
    bereich_holen: |n| pool::bereich_holen(n).map_or(core::ptr::null_mut(), |a| a as *mut u8),
    bereich_frei: |p, n| assert!(pool::bereich_frei(p as usize, n)),
    ..kern::PC
};

fn warten(was: &str, da: impl Fn() -> bool) {
    let t = Instant::now();
    while !da() {
        assert!(t.elapsed() < Duration::from_secs(20), "{was}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Das Programm zeichnet sein Fenster neu.
fn frisch(pid: u32) {
    warten("kein Fenster", || gezeichnet(pid).load(Relaxed) > 0);
    let vorher = gezeichnet(pid).load(Relaxed);
    fenster::neu_zeichnen(pid);
    if DARF.load(Relaxed) != u32::MAX {
        DARF.store(vorher + 1, Relaxed);
    }
    warten("zeichnet nicht", || gezeichnet(pid).load(Relaxed) > vorher);
    assert!(fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.pid == pid && f.fenster.as_ref().is_some_and(|f| !f.abgelegt()))));
}

/// Wessen Rahmen neu soll, sobald der Kern sein Bild in der Hand hat (0:
/// niemandes), und so oft war es so weit.
static SOLL: AtomicU32 = AtomicU32::new(0);
static GETROFFEN: AtomicU32 = AtomicU32::new(0);

fn slot(w: &fenster::Welt, pid: u32) -> Option<usize> {
    w.slots.iter().position(|f| f.as_ref().is_some_and(|f| f.pid == pid))
}

/// Läuft in dem Faden, der das Bild in der Hand hat. (Er wartet auf den
/// anderen: Auf einem vollen Rechner träfen sich die beiden sonst selten.)
fn im_griff() {
    let neu = || {
        fenster::mit_welt(|w| {
            let pid = SOLL.load(Relaxed);
            let Some(s) = slot(w, pid) else { return };
            // (der Kern hält vielleicht das Bild eines anderen)
            if w.slots[s].as_ref().unwrap().fenster.as_ref().unwrap().buf.try_lock().is_err() {
                SOLL.store(0, Relaxed);
                w.rahmen_neu(s);
                GETROFFEN.fetch_add(1, Relaxed);
            }
        });
    };
    std::thread::scope(|s| _ = s.spawn(neu));
}

fn rahmen_offen(pid: u32) -> bool {
    fenster::mit_welt(|w| {
        let f = w.slots.iter().flatten().find(|f| f.pid == pid).and_then(|f| f.fenster.as_ref()).unwrap();
        assert!(!f.abgelegt());
        f.rahmen_offen
    })
}

/// Während `arbeit` das Bild des Fensters von `pid` in der Hand hat, soll sein
/// Rahmen neu. Rechnet das Programm an etwas ([`DARF`]), hat es ihn gleich
/// danach, denn es selbst zeichnet ihn nicht. Sonst zeichnet es ihn bald.
fn rahmen_dazwischen(was: &str, pid: u32, arbeit: impl Fn()) {
    *fenster::TEST_IM_GRIFF.lock().unwrap() = Some(im_griff);
    let bis = GETROFFEN.load(Relaxed) + 5;
    let t = Instant::now();
    while GETROFFEN.load(Relaxed) < bis {
        assert!(t.elapsed() < Duration::from_secs(60), "{was}: nie das Bild in der Hand");
        frisch(pid);
        let vorher = GETROFFEN.load(Relaxed);
        SOLL.store(pid, Relaxed);
        arbeit();
        // (hält sein Programm das Bild noch, kommt `arbeit` nicht daran)
        if GETROFFEN.load(Relaxed) > vorher {
            if DARF.load(Relaxed) == u32::MAX {
                warten(was, || !rahmen_offen(pid));
            }
            assert!(!rahmen_offen(pid), "{was}");
        }
        SOLL.store(0, Relaxed);
    }
    *fenster::TEST_IM_GRIFF.lock().unwrap() = None;
}

#[test]
fn nichts_geht_verloren() {
    kern::init(&BOARD, P);
    let speicher = Vec::leak(vec![0u8; 16_000 * KB]);
    pool::anlegen(speicher.as_ptr() as usize, speicher.len());
    mass::display_setzen(Mass::ZWEI);
    fenster::bildschirm(640, 360);

    // Zwei brauchen zugleich Platz, zwei Bilder können weichen
    let p = ["links", "rechts"].map(|n| kern::starte_name(n).unwrap());
    let mut leer = 0;
    for _ in 0..10 {
        p.iter().for_each(|&p| frisch(p));
        let start = Barrier::new(2);
        let da = std::thread::scope(|s| {
            let einer = || {
                start.wait();
                ablegen::ablegen(true)
            };
            [s.spawn(einer), s.spawn(einer)].map(|f| f.join().unwrap())
        });
        leer += da.iter().filter(|&&da| !da).count();
    }
    assert_eq!(leer, 0, "fand nichts, obwohl etwas da war");

    // Liest derweil jemand ohne Pause den Bildschirm mit (Fernbedienung), kommt
    // der Kern trotzdem dazwischen (Waveshare 28.12.: Das Startmenü endete
    // neben dem Browser mit „Speicher voll“)
    let ende = AtomicBool::new(false);
    let leer = std::thread::scope(|s| {
        s.spawn(|| {
            let mut ganz = kern::grafik::Puffer::fuer_display(640, 360, 0);
            while !ende.load(Relaxed) {
                if sys::mitlesen(&mut ganz, 0, None).is_none() {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        });
        let leer = (0..10).filter(|_| {
            p.iter().for_each(|&p| frisch(p));
            !ablegen::platz_schaffen_test(KB)
        });
        let leer = leer.count();
        ende.store(true, Relaxed);
        leer
    });
    assert_eq!(leer, 0, "kam neben dem Mitlesen nicht dazwischen");

    // Das Programm zeichnet seinen Rahmen selbst, weil es aktiv wurde
    rahmen_dazwischen("sein Programm zeichnet ihn", p[0], || {
        let vorher = GETROFFEN.load(Relaxed);
        p.iter().rev().for_each(|&p| fenster::mit_welt(|w| w.aktivieren(slot(w, p).unwrap())));
        let t = Instant::now();
        while GETROFFEN.load(Relaxed) == vorher && t.elapsed() < Duration::from_millis(500) {
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    p.iter().for_each(|&p| {
        kern::beende(p);
        warten("endet nicht", || kern::ende_von(p).is_some());
    });

    // Der Speicher des Systems ist voll: Bilder liegen im Pool
    TEST_SYSTEM_FREI.store(300 * KB, Relaxed);
    TEST_SYSTEM_GESAMT.store(2000 * KB, Relaxed);
    let unten = pool::bereich_holen(2000 * KB).unwrap();
    DARF.store(1, Relaxed);
    let p = kern::starte_name("foto").unwrap();
    rahmen_dazwischen("beim Packen", p, || _ = ablegen::ablegen(true));
    // … und machen einem grossen Programm Platz
    assert!(pool::bereich_frei(unten, 2000 * KB));
    rahmen_dazwischen("beim Verschieben", p, || _ = ablegen::ruecken());
    assert_eq!(kern::neue_abstuerze(), []);
}
