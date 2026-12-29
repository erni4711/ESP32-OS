//! Ein Heap gibt an seinem Ende Platz an den Pool ab und nimmt ihn wieder,
//! wenn er noch frei ist (`Heap::abgeben`, Waveshare 25.12.). Zufällige Folgen
//! aus Belegen, Freigeben, Abgeben und Wachsen, daneben fremde Blöcke im
//! selben Pool: Kein Inhalt darf sich ändern, am Ende ist alles wieder da.
use kern::bereichspool as pool;
use kern::heap::{Heap, abgelehnte_freigaben};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, Once};

const KB: usize = 1024;
const MB: usize = 1024 * KB;
const POOL: usize = 32 * MB;

/// Beide Tests teilen den Pool und prüfen, dass er danach ganz ist.
fn pool_leer() -> std::sync::MutexGuard<'static, ()> {
    static SERIELL: Mutex<()> = Mutex::new(());
    static EINMAL: Once = Once::new();
    let g = SERIELL.lock().unwrap_or_else(|e| e.into_inner());
    EINMAL.call_once(|| pool::anlegen(Vec::leak(vec![0u64; (POOL + 64) / 8]).as_ptr() as usize, POOL + 64));
    let s = pool::stand().unwrap();
    assert_eq!((s.0, s.2), (s.1, 0), "der Pool ist ein einziges freies Stück");
    g
}

struct Zufall(u32);

impl Zufall {
    fn n(&mut self, bis: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as usize % bis
    }

    /// Grösse wie im Browser: meist klein, manchmal ein Bild.
    fn groesse(&mut self) -> usize {
        match self.n(40) {
            0 => 64 * KB + self.n(900 * KB),
            1..=6 => KB + self.n(30 * KB),
            _ => 1 + self.n(600),
        }
    }
}

/// Ein Block, gefüllt mit seinem Muster.
struct Block(usize, usize, u8);

impl Block {
    fn neu(p: *mut u8, n: usize, muster: u8) -> Block {
        // SAFETY: frischer Block dieser Grösse.
        unsafe { p.write_bytes(muster, n) };
        Block(p as usize, n, muster)
    }

    fn pruefen(&self) {
        // SAFETY: belegt, `1` Byte lang.
        let b = unsafe { std::slice::from_raw_parts(self.0 as *const u8, self.1) };
        assert!(b.iter().all(|&x| x == self.2), "Inhalt bei {:#x} ({} Byte) verändert", self.0, self.1);
    }
}

struct Programm {
    basis: usize,
    h: &'static Heap,
    voll: usize,
    da: Vec<Block>,
}

impl Programm {
    fn neu(laenge: usize) -> Programm {
        let basis = pool::bereich_holen(laenge).expect("Platz im Pool");
        // SAFETY: frischer Bereich; er bleibt, bis `ende` ihn zurückgibt.
        let h = unsafe { &*Heap::anlegen(basis as *mut u8, laenge) };
        Programm { basis, h, voll: h.groesse(), da: Vec::new() }
    }

    fn schritt(&mut self, z: &mut Zufall, hoechstens: usize) {
        if z.n(100) < 52 && self.h.belegt() < hoechstens {
            let (n, a) = (z.groesse(), 1 << z.n(9));
            let vorher = self.h.groesse() - self.h.belegt();
            let p = self.h.alloc(n, a);
            if p.is_null() {
                assert!(n + a > 64 * KB || vorher < 2 * MB, "{n} Byte scheitern bei {vorher} freien");
                return;
            }
            assert!(p as usize % a == 0 && self.h.enthaelt(p) && self.h.enthaelt(unsafe { p.add(n - 1) }));
            self.da.push(Block::neu(p, n, z.n(256) as u8));
        } else if !self.da.is_empty() {
            let b = self.da.swap_remove(z.n(self.da.len()));
            b.pruefen();
            // SAFETY: aus diesem Heap, noch belegt.
            assert!(unsafe { self.h.free(b.0 as *mut u8) }, "Freigabe abgelehnt");
        }
    }

    fn laenge(&self) -> usize {
        self.h.ende() - self.basis
    }

    fn ende(self) {
        for b in &self.da {
            b.pruefen();
            // SAFETY: wie oben.
            assert!(unsafe { self.h.free(b.0 as *mut u8) });
        }
        assert_eq!((self.h.belegt(), self.h.freie_bloecke()), (0, 1), "der Heap ist ein einziges freies Stück");
        assert!(pool::bereich_frei(self.basis, self.laenge()));
    }
}

#[test]
fn zufaellige_folgen() {
    let _g = pool_leer();
    let leer = pool::stand().unwrap();
    let abgelehnt = abgelehnte_freigaben();
    let (mut kleiner, mut gewachsen) = (0, 0);
    for saat in 1..=6u32 {
        let mut z = Zufall(saat.wrapping_mul(0x9E37_79B9));
        let mut p: Vec<Programm> = [9 * MB, 5 * MB, 8 * MB + pool::AUSRICHTUNG].into_iter().map(Programm::neu).collect();
        // (ein kleiner gibt nie etwas ab)
        p.push(Programm::neu(3 * MB));
        let mut fremd: Vec<Block> = Vec::new();
        for i in 0..40_000usize {
            let k = z.n(p.len());
            let vorher = p[k].h.groesse();
            // mal leerer, mal voller
            let hoechstens = if i / 5000 % 2 == 0 { 2 * MB } else { p[k].voll };
            p[k].schritt(&mut z, hoechstens);
            gewachsen += usize::from(p[k].h.groesse() > vorher);
            assert!(p[k].h.groesse() >= vorher && p[k].h.groesse() <= p[k].voll);
            if z.n(60) == 0 {
                let k = z.n(p.len());
                let (h, vorher) = (p[k].h, p[k].h.groesse());
                let (kann, n) = (h.entbehrlich(), z.n(2 * MB));
                let weg = h.abgeben(n);
                assert_eq!(weg, (n.div_ceil(64 * KB) * 64 * KB).min(kann), "gibt {n} von {kann} ab");
                assert_eq!(h.groesse(), vorher - weg);
                if weg > 0 {
                    kleiner += 1;
                    assert!(k != 3 && h.groesster_freier_block() + 64 >= 1536 * KB && h.groesse() - h.belegt() >= 2560 * KB, "behält eine Reserve");
                }
            }
            // jemand anderes nimmt und gibt
            if z.n(40) == 0 {
                if z.n(2) == 0 {
                    let n = 40 * KB + z.n(2 * MB);
                    if let Some(a) = pool::bereich_holen(n) {
                        fremd.push(Block::neu(a as *mut u8, n, z.n(256) as u8));
                    }
                } else if !fremd.is_empty() {
                    let b = fremd.swap_remove(z.n(fremd.len()));
                    b.pruefen();
                    assert!(pool::bereich_frei(b.0, b.1));
                }
            }
            if i % 500 == 0 {
                let belegt: usize = p.iter().map(Programm::laenge).chain(fremd.iter().map(|b| b.1)).map(|n| n.next_multiple_of(pool::AUSRICHTUNG)).sum();
                assert_eq!(pool::stand().unwrap().0 + belegt, leer.0, "nichts geht verloren");
            }
        }
        for b in fremd {
            b.pruefen();
            assert!(pool::bereich_frei(b.0, b.1));
        }
        p.into_iter().for_each(Programm::ende);
        assert_eq!(pool::stand().unwrap(), leer, "Saat {saat}: der Pool ist wie am Anfang");
    }
    println!("{kleiner}-mal abgegeben, {gewachsen}-mal gewachsen");
    assert!(kleiner > 100 && gewachsen > 100, "{kleiner} {gewachsen}");
    assert_eq!(abgelehnte_freigaben(), abgelehnt);
}

/// Was ein Heap als grössten Block nennt, lässt sich belegen, auch wenn er
/// dafür erst wieder wachsen muss; etwas mehr nicht.
#[test]
fn nennt_was_er_wieder_bekommt() {
    let _g = pool_leer();
    let p = Programm::neu(9 * MB);
    let voll = p.h.groesse();
    assert_eq!(p.h.abgeben(usize::MAX), 6 * MB + 448 * KB);
    assert!((2560 * KB..2624 * KB).contains(&p.h.groesse()), "{}", p.h.groesse());
    let (frei, block) = (p.h.frei(), p.h.groesster_freier_block());
    assert!(frei == voll && block + 64 >= voll, "{frei} {block} {voll}");
    assert!(p.h.alloc(block + 64, 16).is_null());
    let a = p.h.alloc(block, 16);
    assert!(!a.is_null() && p.h.groesse() == voll);
    // SAFETY: eben belegt.
    assert!(unsafe { p.h.free(a) });
    // dahinter liegt jemand: So weit wächst er, nicht weiter
    p.h.abgeben(4 * MB);
    let fremd = p.h.ende() + MB;
    let davor = p.h.ende();
    let luecke = pool::bereich_holen(4 * MB).unwrap();
    assert_eq!(luecke, davor, "ein Bereich ab 4 MB liegt unten");
    assert!(p.h.frei() < voll - 4 * MB + 1 && p.h.alloc(6 * MB, 16).is_null() && p.h.ende() < fremd);
    assert!(pool::bereich_frei(luecke, 4 * MB));
    let a = p.h.alloc(6 * MB, 16);
    assert!(!a.is_null() && p.h.ende() > fremd);
    // SAFETY: eben belegt.
    assert!(unsafe { p.h.free(a) });
    p.ende();
}

/// Nach einer grossen Seite aus lauter kleinen Blöcken: Sind sie wieder frei,
/// gibt der Heap den Platz ab.
#[test]
fn kleine_bloecke_am_ende() {
    let _g = pool_leer();
    let mut p = Programm::neu(9 * MB);
    loop {
        let a = p.h.alloc(200, 16);
        if a.is_null() {
            break;
        }
        p.da.push(Block::neu(a, 200, 7));
    }
    assert_eq!(p.h.entbehrlich(), 0);
    for b in p.da.split_off(1000) {
        b.pruefen();
        // SAFETY: aus diesem Heap, noch belegt.
        assert!(unsafe { p.h.free(b.0 as *mut u8) });
    }
    assert!(p.h.entbehrlich() > 6 * MB, "{} KB", p.h.entbehrlich() / KB);
    assert!(p.h.abgeben(5 * MB) == 5 * MB);
    p.ende();
}

/// Mehrere Programme rechnen, andere nehmen ihnen Platz weg.
#[test]
fn mehrere_faeden() {
    let _g = pool_leer();
    let leer = pool::stand().unwrap();
    let abgelehnt = abgelehnte_freigaben();
    let programme: Vec<Programm> = [9 * MB, 8 * MB, 6 * MB].into_iter().map(Programm::neu).collect();
    let heaps: Vec<&'static Heap> = programme.iter().map(|p| p.h).collect();
    let fertig = AtomicBool::new(false);
    std::thread::scope(|s| {
        let rechnen: Vec<_> = programme
            .into_iter()
            .enumerate()
            .map(|(i, mut p)| {
                s.spawn(move || {
                    let mut z = Zufall(77 + i as u32);
                    for k in 0..60_000usize {
                        let hoechstens = if k / 6000 % 2 == 0 { MB } else { p.voll };
                        p.schritt(&mut z, hoechstens);
                    }
                    p
                })
            })
            .collect();
        let stoeren: Vec<_> = (0..2u32).map(|i| {
            let (heaps, fertig) = (&heaps, &fertig);
            s.spawn(move || {
                let mut z = Zufall(1234 + i);
                let mut da: Vec<Block> = Vec::new();
                while !fertig.load(Relaxed) {
                    heaps[z.n(3)].abgeben(z.n(3 * MB));
                    let n = 40 * KB + z.n(3 * MB);
                    if let Some(a) = pool::bereich_holen(n) {
                        da.push(Block::neu(a as *mut u8, n, z.n(256) as u8));
                    }
                    if da.len() > z.n(4) {
                        let b = da.swap_remove(z.n(da.len()));
                        b.pruefen();
                        assert!(pool::bereich_frei(b.0, b.1));
                    }
                    std::thread::yield_now();
                }
                for b in da {
                    b.pruefen();
                    assert!(pool::bereich_frei(b.0, b.1));
                }
            })
        }).collect();
        let programme: Vec<Programm> = rechnen.into_iter().map(|t| t.join()).collect::<Result<_, _>>().unwrap_or_else(|e| {
            fertig.store(true, Relaxed);
            std::panic::resume_unwind(e)
        });
        fertig.store(true, Relaxed);
        // Wie im Kern: Wessen Bereich frei wird, dem nimmt niemand mehr etwas
        // weg (`aufraeumen` trägt ein Programm vorher aus)
        stoeren.into_iter().for_each(|t| t.join().unwrap());
        programme.into_iter().for_each(Programm::ende);
    });
    assert_eq!(pool::stand().unwrap(), leer);
    assert_eq!(abgelehnte_freigaben(), abgelehnt);
}
