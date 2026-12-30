//! M4/M6: Pool für die Speicherbereiche der Programme. Dauertest M4: Die
//! Bereiche kamen einzeln aus dem PSRAM-Heap des Systems und lagen zwischen
//! dessen Belegungen (Fenster, Abrufe, Bilder) – nach einer Stunde war der
//! grösste freie Block 6 MB, obwohl 10 MB frei waren, und der Browser (10 MB)
//! bzw. der PDF-Betrachter (8 MB) starteten nicht mehr. Der Pool ist ein
//! Block, beim ersten Programmstart einmal reserviert; darin liegen nur
//! Programmbereiche. Kleine Bereiche (< `GRENZE_KLEIN`) kommen vom oberen
//! Ende, grosse vom unteren – so zerstückeln die immer laufenden kleinen
//! Dienste (Taskleiste, Tastatur, Menü) den Platz der grossen nicht. Freie
//! Stücke werden beim Zurückgeben mit den Nachbarn verschmolzen.
//!
//! Z119: Auch grosse Blöcke des Systems (Fensterbilder, Glas) kommen von
//! hier, sobald sein eigener Heap zerstückelt oder knapp ist
//! ([`gross_holen`]). Dauerlauf 23.12.: 2,6 MB frei, grösster Block 488 KB –
//! kein Programm startete mehr, während im Pool 14 MB leer standen.
//!
//! Was ein grosses Programm nicht benutzt, kommt bei Bedarf vom Ende seines
//! Bereichs hierher zurück ([`crate::heap::Heap::abgeben`]). Neues liegt dann
//! möglichst nicht gleich dahinter, damit er wieder wachsen kann.
//!
//! Reine Buchhaltung über Adressen (kein Zugriff auf den Speicher selbst):
//! am PC prüfbar.

use core::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Bereiche darunter gelten als klein (vom oberen Ende): alle, die nicht mit
/// weniger Heap starten können. Mit 2 MB als Grenze lag der Musikplayer unten
/// zwischen den Fensterbildern, und neben ihm war für den Browser kein Platz.
pub const GRENZE_KLEIN: usize = 4 * 1024 * 1024;
/// Ausrichtung der Bereiche.
pub const AUSRICHTUNG: usize = 128;

/// So viel vom freien PSRAM bleibt beim Anlegen des Pools neben ihm, für das
/// System: Fensterbilder, Hintergrund, Glas, Abrufe. Mit 4 MB blieben im
/// Dauertest 0,4–1,3 MB. Reicht es nicht, weichen grosse Blöcke in den Pool
/// aus ([`gross_holen`]) – umgekehrt geht es nicht: Mit 9,5 MB in 1280 × 720
/// passte der Bereich des Browsers (10,9 MB) neben den Diensten nie ganz in
/// den Pool, mit 7,5 MB neben einem Programm auch mit dem kleinsten Heap nicht.
/// (Was nur in den Heap kann, sind Belegungen der Firmware und kleine Blöcke:
/// zusammen keine 2 MB.)
pub fn system_reserve() -> usize {
    9 * 512 * 1024
}

/// So viel lässt ein Programm, dessen Bereich wieder wächst, am Stück übrig:
/// Startmenü und Meldungen sollen auch neben ihm noch Platz finden.
const REST: usize = 512 * 1024;

/// Bis hier ist ein Block des Systems ein Krümel: Er passt auch in dessen Heap,
/// wenn der fast voll ist.
const KRUEMEL: usize = 16 * 1024;

/// Grösse des Pools bei `block` Bytes freiem PSRAM am Stück.
pub fn groesse(block: usize) -> usize {
    // Wo die Bilder klein sind (Guition), hat der Pool reichlich, und dem
    // System blieben beim Laden grosser Webseiten nur 91 KB: Die Puffer der
    // Verbindungen nehmen dort kurz über 400 KB
    let mehr = block.saturating_sub(21 << 20) / 4;
    block.saturating_sub(system_reserve() + mehr) / 1024 * 1024
}

/// Reservierung nach dem Speicherbedarf der aktivierten Programme begrenzen.
pub fn reservierung(block: usize, reserve: usize, browser_an: bool) -> usize {
    let groesse = block.saturating_sub(reserve) / 1024 * 1024;
    if browser_an { groesse } else { groesse.min(12 * 1024 * 1024) }
}

pub struct Pool {
    anfang: usize,
    ende: usize,
    /// freie Stücke (Anfang, Länge), nach Adresse sortiert, nie benachbart
    frei: Vec<(usize, usize)>,
}

fn aufrunden(n: usize) -> usize {
    n.div_ceil(AUSRICHTUNG) * AUSRICHTUNG
}

impl Pool {
    /// Pool über [anfang, anfang + laenge) (anfang ausgerichtet).
    pub fn neu(anfang: usize, laenge: usize) -> Pool {
        let a = aufrunden(anfang);
        let l = (laenge - (a - anfang)) / AUSRICHTUNG * AUSRICHTUNG;
        // wächst nie: gerufen wird auch aus dem Allokator
        let mut frei = Vec::with_capacity(MAX_STUECKE);
        frei.push((a, l));
        Pool { anfang: a, ende: a + l, frei }
    }

    /// Liegt `p` im Pool?
    pub fn enthaelt(&self, p: usize) -> bool {
        (self.anfang..self.ende).contains(&p)
    }

    /// Bereich der Länge `n` holen (Adresse) oder None.
    pub fn holen(&mut self, n: usize) -> Option<usize> {
        let n = aufrunden(n.max(1));
        if n < GRENZE_KLEIN {
            self.von_oben(n)
        } else {
            // gross: das kleinste passende Stück (bei gleichen das unterste),
            // vom unteren Ende – so bleibt das grösste für das Fenster und
            // das nächste Programm ganz
            let i = (0..self.frei.len()).filter(|&i| self.frei[i].1 >= n).min_by_key(|&i| self.frei[i].1)?;
            Some(self.aus(i, n, false))
        }
    }

    /// `n` Bytes aus dem Stück `i`, vom oberen oder unteren Ende. Hat es ein
    /// Programm abgegeben, immer vom oberen: Es braucht es vielleicht wieder.
    fn aus(&mut self, i: usize, n: usize, oben: bool) -> usize {
        let (a, l) = self.frei[i];
        let oben = oben || crate::alloc::abgegeben(a);
        if l == n {
            self.frei.remove(i);
            return a;
        }
        self.frei[i] = if oben { (a, l - n) } else { (a + n, l - n) };
        if oben { a + l - n } else { a }
    }

    /// Block für das System ([`gross_holen`]). Was oben bleibt, füllt zuerst
    /// das kleinste passende Stück: So schliessen sich Lücken. Was weichen
    /// kann, geht dagegen immer ganz nach unten: In einer Lücke zwischen den
    /// Programmen drängte es das nächste davon ab. Ein Krümel, der lange
    /// bleibt, kommt nicht dorthin, wo ein Programm Platz abgegeben hat: Ist
    /// das zu Ende, teilte er den Pool.
    fn holen_an(&mut self, n: usize, ort: Ort) -> Option<usize> {
        let n = aufrunden(n.max(1));
        if let Ort::Um(p) = ort {
            let i = self.frei.iter().position(|&(a, l)| (a..a + l).contains(&p) && l >= n)?;
            return Some(self.aus(i, n, true));
        }
        let ab = if let Ort::Ueber(p) = ort { self.frei.partition_point(|&(a, _)| a <= p) } else { 0 };
        let mut passend = (ab..self.frei.len()).filter(|&i| self.frei[i].1 >= n);
        let i = if let Ort::Unten | Ort::Unter(_) = ort { passend.next().filter(|&i| if let Ort::Unter(p) = ort { self.frei[i].0 < p } else { true })? } else { passend.rev().filter(|&i| ort != Ort::Oben || n >= KRUEMEL || !crate::alloc::abgegeben(self.frei[i].0)).min_by_key(|&i| self.frei[i].1)? };
        Some(self.aus(i, n, !matches!(ort, Ort::Unten | Ort::Unter(_))))
    }

    /// Vom oberen Ende des höchsten passenden Stücks.
    fn von_oben(&mut self, n: usize) -> Option<usize> {
        let n = aufrunden(n.max(1));
        let i = self.frei.iter().rposition(|&(_, l)| l >= n)?;
        Some(self.aus(i, n, true))
    }

    /// Bereich zurückgeben (mit den Nachbarn verschmelzen).
    pub fn frei(&mut self, p: usize, n: usize) {
        let n = aufrunden(n.max(1));
        let i = self.frei.partition_point(|&(a, _)| a < p);
        self.frei.insert(i, (p, n));
        // mit dem rechten Nachbarn
        if i + 1 < self.frei.len() && self.frei[i].0 + self.frei[i].1 == self.frei[i + 1].0 {
            self.frei[i].1 += self.frei[i + 1].1;
            self.frei.remove(i + 1);
        }
        // mit dem linken Nachbarn
        if i > 0 && self.frei[i - 1].0 + self.frei[i - 1].1 == self.frei[i].0 {
            self.frei[i - 1].1 += self.frei[i].1;
            self.frei.remove(i);
        }
    }

    /// Freies Stück, das bei `ende` beginnt, und wie viel davon ein Programm
    /// nehmen darf, dessen Bereich dort endet ([`REST`]).
    fn dahinter(&self, ende: usize) -> (usize, usize) {
        let l = self.frei.iter().find(|f| f.0 == ende).map_or(0, |f| f.1);
        let genug = self.frei.iter().any(|f| f.0 != ende && f.1 >= REST);
        (l, if genug { l } else { l.saturating_sub(REST) })
    }

    /// Hängt an einen Bereich, der bei `ende` aufhört, mindestens `min` und
    /// höchstens `max` Byte an (Vielfache der Ausrichtung); so viele waren es,
    /// 0: kein Platz.
    fn anhaengen(&mut self, ende: usize, min: usize, max: usize) -> usize {
        let n = self.dahinter(ende).1.min(max / AUSRICHTUNG * AUSRICHTUNG);
        if n == 0 || n < min {
            return 0;
        }
        self.frei.retain_mut(|f| {
            if f.0 == ende {
                *f = (ende + n, f.1 - n);
            }
            f.1 > 0
        });
        n
    }

    /// Freie Bytes und grösstes freies Stück.
    pub fn stand(&self) -> (usize, usize) {
        (self.frei.iter().map(|&(_, l)| l).sum(), self.frei.iter().map(|&(_, l)| l).max().unwrap_or(0))
    }
}

/// So viele Blöcke des Systems liegen höchstens im Pool.
const MAX_GROSS: usize = 256;
/// Freie Stücke: höchstens eines mehr als Belegungen (Programme und System).
const MAX_STUECKE: usize = MAX_GROSS + 128;

struct Gemeinsam {
    pool: Pool,
    /// Blöcke des Systems (Adresse, Länge): nur sie nimmt [`gross_frei`]
    gross: Vec<(usize, usize)>,
}

/// So gross muss eine Lücke sein, damit sich der Umweg lohnt.
const UMWEG: usize = 256 * 1024;

impl Gemeinsam {
    /// Gleich über dem Block des Systems bei `p` ist eine Lücke, kleiner als er
    /// selbst: Hinauf kommt er dann nur, wenn er zuerst nach unten weicht. Ist
    /// dort Platz?
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn umweg(&self, p: usize) -> bool {
        self.gross.iter().find(|b| b.0 == p).is_some_and(|&(_, n)| {
            let n = aufrunden(n);
            self.pool.dahinter(p + n).0 >= UMWEG && self.pool.frei.iter().any(|f| f.0 < p && f.1 >= n)
        })
    }

    /// Ein kleiner Bereich von `n` Byte gehört ganz nach oben zu den anderen.
    /// Der oberste Block des Systems, der da noch liegt (0: Es ist Platz, oder
    /// er entstünde auch so nicht). Blöcke in `fest` rücken nicht.
    ///
    /// Von oben her: Stücke aus Freiem und Blöcken, die rücken können, von
    /// Bereichen begrenzt; das erste, das lang genug ist, wird oben frei.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn im_weg(&self, n: usize, fest: &[usize]) -> usize {
        let n = aufrunden(n.max(1));
        let (mut ende, mut ab, mut block) = (0, 0, 0);
        while ende - ab < n {
            // das nächste Stück darunter
            let bloecke = self.gross.iter().filter(|b| !fest.contains(&b.0)).map(|&(a, l)| (a, a + aufrunden(l), a));
            let unter = if ende == 0 { usize::MAX } else { ab };
            let Some((a, e, b)) = bloecke.chain(self.pool.frei.iter().map(|&(a, l)| (a, a + l, 0))).filter(|s| s.1 <= unter).max() else { return 0 };
            if e != ab {
                (ende, block) = (e, 0);
            }
            ab = a;
            if block == 0 {
                block = b;
            }
        }
        block
    }
}

/// Der Pool des Boards; am PC nur in Tests angelegt. Die Sperre ist ein
/// Blatt: Unter ihr wird nichts belegt und keine andere genommen.
static POOL: Mutex<Option<Gemeinsam>> = Mutex::new(None);
/// Grenzen des Pools für die Prüfung ohne Sperre (0, 0 = keiner).
static VON: AtomicUsize = AtomicUsize::new(0);
static BIS: AtomicUsize = AtomicUsize::new(0);

fn pool() -> MutexGuard<'static, Option<Gemeinsam>> {
    POOL.lock().unwrap_or_else(|e| e.into_inner())
}

/// Den Pool anlegen (einmal; der Speicher gehört ihm für immer).
pub fn anlegen(anfang: usize, laenge: usize) {
    crate::kern_abschnitt(|| {
        let neu = Gemeinsam { pool: Pool::neu(anfang, laenge), gross: Vec::with_capacity(MAX_GROSS) };
        let mut g = pool();
        if g.is_none() {
            VON.store(neu.pool.anfang, Ordering::Release);
            BIS.store(neu.pool.ende, Ordering::Release);
            *g = Some(neu);
        }
    });
}

pub fn angelegt() -> bool {
    BIS.load(Ordering::Acquire) != 0
}

/// Gesamte reservierte Poolgrösse in Byte.
pub fn gesamt() -> Option<usize> {
    let start = VON.load(Ordering::Acquire);
    let end = BIS.load(Ordering::Acquire);
    (end > start).then_some(end - start)
}

/// Hat der Pool mehr, als ein grosses Programm und die Bilder brauchen?
/// (Guition 18,1 MB, Waveshare 15,4 MB)
pub(crate) fn reichlich() -> bool {
    BIS.load(Ordering::Acquire) - VON.load(Ordering::Acquire) > 17 << 20
}

/// Bereich für ein Programm; None: kein Pool oder kein Platz.
pub fn bereich_holen(n: usize) -> Option<usize> {
    crate::kern_abschnitt(|| pool().as_mut()?.pool.holen(n))
}

/// Bereich zurückgeben; false: er stammt nicht aus dem Pool.
pub fn bereich_frei(p: usize, n: usize) -> bool {
    crate::kern_abschnitt(|| match pool().as_mut() {
        Some(g) if g.pool.enthaelt(p) => {
            g.pool.frei(p, n);
            true
        }
        _ => false,
    })
}

/// Wie [`Pool::dahinter`].
pub(crate) fn dahinter(ende: usize) -> (usize, usize) {
    crate::kern_abschnitt(|| pool().as_ref().map_or((0, 0), |g| g.pool.dahinter(ende)))
}

/// Wie [`Pool::anhaengen`].
pub(crate) fn anhaengen(ende: usize, min: usize, max: usize) -> usize {
    crate::kern_abschnitt(|| pool().as_mut().map_or(0, |g| g.pool.anhaengen(ende, min, max)))
}

/// Freie Bytes, grösstes freies Stück und Bytes in Blöcken des Systems.
pub fn stand() -> Option<(usize, usize, usize)> {
    if !angelegt() {
        return None;
    }
    crate::kern_abschnitt(|| pool().as_ref().map(|g| (g.pool.stand().0, g.pool.stand().1, g.gross.iter().map(|&(_, l)| l).sum())))
}

/// Der Pool der Reihe nach (für Tests): Abstand vom Anfang und Länge in KB,
/// `S` ein Block des Systems, `-` frei; was fehlt, gehört Programmen.
#[cfg(not(target_os = "espidf"))]
pub fn karte() -> String {
    crate::kern_abschnitt(|| {
        let g = pool();
        let Some(g) = g.as_ref() else { return String::new() };
        let mut v: Vec<(usize, usize, char)> = g.gross.iter().map(|&(a, l)| (a, l, 'S')).chain(g.pool.frei.iter().map(|&(a, l)| (a, l, '-'))).collect();
        crate::ordnen::Ordnen::ordnen_je(&mut v[..], |b| b.0);
        v.iter().map(|&(a, l, c)| format!("{}{c}{} ", (a - g.pool.anfang) / 1024, l / 1024)).collect()
    })
}

/// Schon im Pool, aber in `alloc` noch nicht mitgezählt. Am PC rechnen Tests
/// den freien Heap des Systems aus beidem aus; dazwischen schien er um ein
/// ganzes Bild grösser, und ein anderer Faden belegte zu viel.
#[cfg(not(target_os = "espidf"))]
pub(crate) static UNGEZAEHLT: AtomicUsize = AtomicUsize::new(0);

/// Was das System in seinem eigenen Heap belegt, ohne die Blöcke im Pool (für
/// Tests).
#[cfg(not(target_os = "espidf"))]
pub fn system_ausserhalb() -> usize {
    loop {
        let im_pool = || (stand().map_or(0, |s| s.2), UNGEZAEHLT.load(Ordering::SeqCst));
        let vorher = im_pool();
        let belegt = crate::system_belegt().max(0) as usize;
        if vorher == im_pool() {
            return (belegt + vorher.1).saturating_sub(vorher.0);
        }
        std::thread::yield_now();
    }
}

/// Das oberste freie Stück gleich über einem Block des Systems (für Tests).
#[cfg(not(target_os = "espidf"))]
pub(crate) fn test_luecke() -> Option<(usize, usize)> {
    crate::kern_abschnitt(|| {
        let g = pool();
        let g = g.as_ref()?;
        g.pool.frei.iter().rev().find(|f| g.gross.iter().any(|b| b.0 + aufrunden(b.1) == f.0)).copied()
    })
}

/// Das grösste freie Stück (für Tests).
#[cfg(not(target_os = "espidf"))]
pub(crate) fn test_groesste_luecke() -> Option<(usize, usize)> {
    crate::kern_abschnitt(|| pool().as_ref()?.pool.frei.iter().max_by_key(|f| f.1).copied())
}

/// Wo im Pool ein Block des Systems liegen soll.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ort {
    /// Bei den kleinen Programmen: was vielleicht lange bleibt.
    Oben,
    /// Wo sonst grosse Programme liegen: Fensterbilder und Zwischenspeicher.
    /// Braucht eines den Platz, weichen sie ([`crate::ablegen`]); bei den
    /// kleinen Programmen hinterliessen sie Lücken, die niemand mehr
    /// schliessen kann.
    Unten,
    /// Wie `Oben`, aber nur über dieser Adresse.
    Ueber(usize),
    /// Wie `Unten`, aber nur unter dieser Adresse.
    Unter(usize),
    /// Am oberen Ende des freien Stücks, in dem diese Adresse liegt.
    Um(usize),
}

/// Wie [`Gemeinsam::umweg`].
pub(crate) fn umweg(p: usize) -> bool {
    crate::kern_abschnitt(|| pool().as_ref().is_some_and(|g| g.umweg(p)))
}

/// Wie [`Gemeinsam::im_weg`].
pub(crate) fn im_weg(n: usize, fest: &[usize]) -> usize {
    crate::kern_abschnitt(|| pool().as_ref().map_or(0, |g| g.im_weg(n, fest)))
}

/// Block für das System; null: kein Pool oder kein Platz.
pub(crate) fn gross_holen(n: usize, ort: Ort) -> *mut u8 {
    if !angelegt() {
        return core::ptr::null_mut();
    }
    let p = crate::kern_abschnitt(|| {
        let mut g = pool();
        let g = g.as_mut().filter(|g| g.gross.len() < MAX_GROSS)?;
        let p = g.pool.holen_an(n, ort)?;
        g.gross.push((p, n));
        #[cfg(not(target_os = "espidf"))]
        UNGEZAEHLT.fetch_add(n, Ordering::SeqCst);
        Some(p)
    });
    p.map_or(core::ptr::null_mut(), |p| p as *mut u8)
}

/// Liegt die Adresse im Pool?
pub(crate) fn enthaelt(p: usize) -> bool {
    (VON.load(Ordering::Acquire)..BIS.load(Ordering::Acquire)).contains(&p)
}

/// Block des Systems zurückgeben; None: Die Adresse liegt nicht im Pool.
/// Some(false): Sie liegt darin, ist aber kein Block des Systems (doppelt
/// freigegeben, oder das Programm, dem er gehörte, ist beendet).
pub(crate) fn gross_frei(p: usize) -> Option<bool> {
    if !enthaelt(p) {
        return None;
    }
    crate::kern_abschnitt(|| {
        let mut g = pool();
        let g = g.as_mut()?;
        let Some(i) = g.gross.iter().position(|&(a, _)| a == p) else { return Some(false) };
        let (a, l) = g.gross.swap_remove(i);
        g.pool.frei(a, l);
        Some(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const MB: usize = 1024 * 1024;

    #[test]
    fn reservierung_ohne_browser_ist_begrenzt() {
        assert_eq!(reservierung(21 * MB, 6 * MB, true), 15 * MB);
        assert_eq!(reservierung(21 * MB, 6 * MB, false), 12 * MB);
        assert_eq!(reservierung(16 * MB, 6 * MB, false), 10 * MB);
        assert_eq!(reservierung(4 * MB, 6 * MB, false), 0);
    }

    #[test]
    fn klein_oben_gross_unten_und_verschmelzen() {
        let mut p = Pool::neu(0x1000_0000, 16 * MB);
        let taskleiste = p.holen(560 * 1024).unwrap();
        let tastatur = p.holen(560 * 1024).unwrap();
        let icon = p.holen(4 * MB).unwrap();
        // klein oben, gross unten
        assert!(taskleiste > icon && tastatur > icon);
        assert_eq!(icon, 0x1000_0000);
        // Browser (10,4 MB) passt neben den Diensten
        let browser = p.holen(10 * MB + 400 * 1024).unwrap();
        p.frei(browser, 10 * MB + 400 * 1024);
        // Menü auf/zu, Musik auf/zu, viele Runden: der grosse Block bleibt
        for _ in 0..200 {
            let menue = p.holen(1076 * 1024).unwrap();
            let musik = p.holen(2308 * 1024).unwrap();
            p.frei(menue, 1076 * 1024);
            p.frei(musik, 2308 * 1024);
            let pdf = p.holen(8 * MB + 300 * 1024).unwrap();
            p.frei(pdf, 8 * MB + 300 * 1024);
        }
        let (frei, block) = p.stand();
        assert_eq!(frei, 16 * MB - 4 * MB - 2 * aufrunden(560 * 1024));
        assert_eq!(block, frei, "nach allen Runden ein einziges freies Stück");
        // alles zurück: wieder ganz
        p.frei(icon, 4 * MB);
        p.frei(tastatur, 560 * 1024);
        p.frei(taskleiste, 560 * 1024);
        assert_eq!(p.stand(), (16 * MB, 16 * MB));
    }

    /// Blöcke des Systems: Fensterbilder unten, anderes oben und zuerst in
    /// Lücken; ein Bild rückt nur nach oben.
    #[test]
    fn bloecke_des_systems() {
        const A: usize = 0x1000_0000;
        let mut p = Pool::neu(A, 16 * MB);
        let dienst = p.holen(MB).unwrap();
        let bild = p.holen_an(2 * MB, Ort::Unten).unwrap();
        let zweites = p.holen_an(2 * MB, Ort::Unten).unwrap();
        assert_eq!((bild, zweites), (A, A + 2 * MB));
        assert_eq!(p.holen_an(MB, Ort::Oben), Some(dienst - MB));
        p.frei(bild, 2 * MB);
        // die Lücke, auch für das, was sonst oben läge
        assert_eq!(p.holen_an(MB, Ort::Unten), Some(A));
        assert_eq!(p.holen_an(MB / 2, Ort::Oben), Some(A + 3 * MB / 2));
        // nach oben, nicht in die Lücke darunter
        assert_eq!(p.holen_an(MB / 2, Ort::Ueber(zweites)), Some(dienst - 3 * MB / 2));
        assert!(p.holen_an(16 * MB, Ort::Unten).is_none() && p.holen_an(1, Ort::Ueber(dienst)).is_none());
        // nach unten, nicht in die Lücke darüber
        assert!(p.holen_an(3 * MB, Ort::Unter(zweites)).is_none() && p.holen_an(MB / 4, Ort::Unter(zweites)) == Some(A + MB));
    }

    /// Ein kleines Programm soll bei den anderen liegen. Was dort im Weg
    /// steht, nennt der Pool, und wäre es fort, läge es dort.
    /// Beide Boards: Waveshare wie bisher, Guition mit etwa einem halben MB
    /// mehr fürs System.
    #[test]
    fn groesse_des_pools() {
        assert_eq!(groesse(20924 << 10), 16316 << 10);
        assert!((500 << 10..600 << 10).contains(&((19117 << 10) - groesse(23725 << 10))));
        assert_eq!(groesse(1 << 20), 0);
    }

    #[test]
    fn was_im_weg_steht() {
        const A: usize = 0x1000_0000;
        let mut g = Gemeinsam { pool: Pool::neu(A, 16 * MB), gross: Vec::new() };
        let dienst = g.pool.holen(MB).unwrap();
        let mut belegen = |g: &mut Gemeinsam, n, ort| {
            let p = g.pool.holen_an(n, ort).unwrap();
            g.gross.push((p, n));
            p
        };
        let unten = belegen(&mut g, 2 * MB, Ort::Unten);
        assert_eq!(g.im_weg(MB, &[]), 0, "oben ist frei");
        // gleich unter dem Dienst ein Bild, darüber nur ein kleiner Rest
        let rest = g.pool.holen(MB / 2).unwrap();
        let bild = belegen(&mut g, 2 * MB, Ort::Oben);
        g.pool.frei(rest, MB / 2);
        assert_eq!(g.im_weg(MB, &[]), bild);
        assert_eq!(g.im_weg(MB, &[bild]), 0, "es rückt nicht, darunter ist Platz");
        assert_eq!(g.im_weg(MB / 2, &[]), 0, "der Rest genügt");
        assert_eq!(g.im_weg(16 * MB, &[]), 0, "dafür reicht es auch so nicht");
        // Es weicht nach unten, und das Programm liegt beim Dienst
        let neu = belegen(&mut g, 2 * MB, Ort::Unter(bild));
        g.gross.retain(|b| b.0 != bild);
        g.pool.frei(bild, 2 * MB);
        assert_eq!((neu, g.im_weg(MB, &[]), g.pool.holen(MB)), (unten + 2 * MB, 0, Some(dienst - MB)));
    }

    /// Die Karte vom Waveshare (28.12., KB), als „Dateien“ aus dem Startmenü
    /// startete: Zwei Bilder liegen im Weg, das oberste zuerst.
    #[test]
    fn mehrere_bilder_im_weg() {
        const KB: usize = 1024;
        const A: usize = 0x1000_0000;
        let mut g = Gemeinsam { pool: Pool::neu(A, 15_804 * KB), gross: Vec::new() };
        g.pool.frei = [(1170, 195), (4095, 53), (10_651, 81)].map(|(a, l)| (A + a * KB, l * KB)).to_vec();
        g.gross = [(0, 1170), (1365, 1365), (2730, 1365), (4148, 1823), (5971, 1560), (7531, 1560), (9091, 1560), (13_439, 1800)].map(|(a, l)| (A + a * KB, l * KB)).to_vec();
        let desktop = A + 13_439 * KB;
        assert_eq!(g.im_weg(1756 * KB, &[desktop]), A + 9091 * KB);
        // Das oberste ist hinab: Nun liegt noch das zweite im Weg
        g.gross.retain(|b| b.0 != A + 9091 * KB && b.0 != A);
        g.pool.frei = [(0, 1365), (4095, 53), (9091, 1641)].map(|(a, l)| (A + a * KB, l * KB)).to_vec();
        assert_eq!(g.im_weg(1756 * KB, &[desktop]), A + 7531 * KB);
        assert_eq!(g.im_weg(1641 * KB, &[desktop]), 0, "dafür reicht es schon");
        // Rückt es nicht, gilt der Platz darunter
        assert_eq!(g.im_weg(1756 * KB, &[desktop, A + 7531 * KB]), A + 5971 * KB);
    }

    /// Über einem Bild ist eine Lücke, kleiner als es selbst: Es kommt über
    /// einen Umweg hinauf. (Der Browser startete neben drei Programmen mit 8,1
    /// statt 9,3 MB: 1,8 MB lagen unter einer Lücke von 1,1.)
    #[test]
    fn hinauf_ueber_einen_umweg() {
        const A: usize = 0x1000_0000;
        let mut g = Gemeinsam { pool: Pool::neu(A, 16 * MB), gross: Vec::new() };
        let dienst = g.pool.holen(MB).unwrap();
        let luecke = g.pool.holen(MB).unwrap();
        let bild = g.pool.holen_an(2 * MB, Ort::Oben).unwrap();
        g.gross.push((bild, 2 * MB));
        assert!(!g.umweg(bild), "darüber ist nichts frei");
        g.pool.frei(luecke, MB);
        assert!(g.umweg(bild) && g.pool.holen_an(2 * MB, Ort::Ueber(bild)).is_none());
        let unten = g.pool.holen_an(2 * MB, Ort::Unter(bild)).unwrap();
        g.pool.frei(bild, 2 * MB);
        let oben = g.pool.holen_an(2 * MB, Ort::Um(bild)).unwrap();
        g.pool.frei(unten, 2 * MB);
        assert_eq!((oben, g.pool.stand()), (dienst - 2 * MB, (13 * MB, 13 * MB)));
        g.gross[0].0 = oben;
        assert!(!g.umweg(oben), "jetzt liegt es ganz oben");
    }

    #[test]
    fn zu_gross_gibt_none() {
        let mut p = Pool::neu(0x1000_0000, 4 * MB);
        assert!(p.holen(5 * MB).is_none());
        assert!(p.enthaelt(0x1000_0000) && !p.enthaelt(0x1000_0000 + 4 * MB));
    }
}
