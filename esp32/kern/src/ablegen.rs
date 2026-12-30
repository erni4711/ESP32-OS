//! ESP32-OS: Fehlt Speicher, machen die Bilder der Fenster Platz. Eines, in
//! das gerade niemand zeichnet, lässt sich ablegen ([`Gepackt`]): Zu sehen
//! bleibt alles, denn der Compositor zeichnet auch daraus. Zeichnet sein
//! Programm wieder, packt es sich sein Bild vorher aus ([`eigenes_holen`]).
//! Ist dafür kein Platz oder das Fenster verdeckt, bleibt das alte stehen, und
//! das Programm malt später ([`Fenster::nachmalen`]).
//!
//! Was bleibt, rückt beiseite, damit ein grosser Bereich am Stück frei wird
//! ([`ruecken`]). Erst wenn auch das nicht reicht, geht das Bild eines
//! verdeckten Fensters ganz ([`wegwerfen`]).

use crate::fenster::{self, Bild, FadenZ, Fenster, Welt, bild_aus, mit_welt, wenn_frei};
use crate::gepackt::Gepackt;
use crate::grafik::Puffer;
use crate::mass::Mass;
use crate::{glas, kern_abschnitt, prozess};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};

/// Kleinere Bilder bleiben, wie sie sind.
const AB: usize = 256 * 1024;

/// Wer Platz schafft, hält dafür alle Bilder, die in Frage kommen, und nur
/// eines, das sonst niemand hält, kann weichen. Zwei zugleich nähmen sich die
/// Bilder also gegenseitig weg: Einer fände nichts mehr, und sein Programm
/// startete nicht oder endete mit „Speicher voll“.
/// (Vor der Welt und den Bildern zu nehmen, im Kern-Abschnitt.)
static REIHE: Mutex<()> = Mutex::new(());

fn der_reihe_nach() -> MutexGuard<'static, ()> {
    REIHE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Räumt gerade niemand? (Der Finger wartet nicht darauf.)
pub(crate) fn reihe_frei() -> bool {
    crate::kern_abschnitt(|| REIHE.try_lock().is_ok())
}

/// Ein Bild wäre gewichen, aber eben zeichnete jemand hinein oder daraus.
static BESETZT: AtomicBool = AtomicBool::new(false);
/// So oft wartet ein Start darauf noch.
static GEDULD: AtomicU32 = AtomicU32::new(0);

/// So viele suchen Platz für ein Fenster oder haben ein gepacktes Bild in der
/// Hand und brauchen dafür kurz die Welt ([`Eilig`]).
static EILIG: AtomicU32 = AtomicU32::new(0);

struct Eilig;

impl Eilig {
    fn neu() -> Eilig {
        EILIG.fetch_add(1, Relaxed);
        Eilig
    }
}

impl Drop for Eilig {
    fn drop(&mut self) {
        EILIG.fetch_sub(1, Relaxed);
    }
}

/// Wer den Bildschirm nur mitliest ([`crate::sys::mitlesen`]), lässt den
/// anderen den Vortritt: Die Fernbedienung hielt die Welt am Waveshare fast
/// ohne Pause, jedes gepackte Bild (0,2 s Rechenzeit) wurde verworfen, und dem
/// Startmenü fehlte der Platz (28.12.).
pub(crate) fn eilig() -> bool {
    EILIG.load(Relaxed) > 0
}

/// Ein Programm startet und braucht Platz: bis 0,5 s Geduld mit Bildern, die
/// gerade jemand in der Hand hat (am Waveshare zeichnet ein grosses Fenster 230
/// ms, unter Last länger).
pub(crate) fn geduld_haben() {
    BESETZT.store(false, Relaxed);
    GEDULD.store(125, Relaxed);
}

/// War seit dem letzten Mal ein Bild besetzt, kurz warten: Es ist gleich
/// wieder frei. false: Es war keines, oder die Geduld ist zu Ende. (Ohne das
/// startete der Browser, während ein Fenster dahinter zeichnete, mit 6,4 statt
/// 9 MB.)
pub(crate) fn gleich_frei() -> bool {
    let noch = GEDULD.load(Relaxed);
    if !BESETZT.swap(false, Relaxed) || noch == 0 {
        return false;
    }
    GEDULD.store(noch - 1, Relaxed);
    std::thread::sleep(std::time::Duration::from_millis(4));
    true
}

/// `None` merken: Das Bild ist besetzt.
fn frei_oder_besetzt(b: &Bild) -> Option<MutexGuard<'_, Puffer>> {
    let q = wenn_frei(b);
    BESETZT.fetch_or(q.is_none(), Relaxed);
    q
}

fn leeres_bild() -> Bild {
    bild_aus(Puffer { w: 0, h: 0, px: Vec::new(), mass: Mass::EINS })
}

/// Platz für ein Bild von `n` Byte: zuerst, was grosse Programme nicht
/// benutzen ([`prozess::heap_abgeben`]), dann Zwischenspeicher räumen
/// ([`glas::speicher_schaffen`]), dann Bilder zusammenrücken, dann
/// Fensterbilder ablegen; false, wenn nichts mehr zu holen ist. War nur gerade
/// eines besetzt, bis 200 ms darauf warten: Bei false endet das Programm.
pub(crate) fn platz_schaffen(n: usize) -> bool {
    let _eilig = Eilig::neu();
    BESETZT.store(false, Relaxed);
    for _ in 0..50 {
        if platz_ohne_verlust(n) || ablegen(true) || wegwerfen() {
            return true;
        }
        if !BESETZT.swap(false, Relaxed) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    false
}

/// Wie wenn einem Fenster `n` Byte fehlen (Tests).
#[cfg(not(target_os = "espidf"))]
pub fn platz_schaffen_test(n: usize) -> bool {
    platz_schaffen(n)
}

/// Dasselbe, ohne dass ein Programm sein Fenster später neu holen muss: für
/// Bilder, auf die sich verzichten lässt.
pub(crate) fn platz_ohne_verlust(n: usize) -> bool {
    prozess::heap_abgeben(n) || glas::speicher_schaffen() || zusammenruecken(n)
}

/// Es ist genug frei für `n` Byte, nur nicht am Stück: ein Bild, das mitten im
/// Pool liegt, nach oben rücken. (Waveshare 25.12., neben Uhr, Wetter, Notizen
/// und Browser: 3 MB frei, der grösste Block hatte 1,2, und „Malen“ endete,
/// kaum gestartet.)
pub(crate) fn zusammenruecken(n: usize) -> bool {
    crate::bereichspool::stand().is_some_and(|s| s.0 >= n && s.1 < n) && beiseite()
}

/// Punkte der Arbeitsfläche in Byte: So gross ist das Bild fast jedes Fensters.
fn ganzes_bild() -> usize {
    let (l, o, r, u) = mit_welt(|w| w.arbeitsflaeche);
    2 * crate::mass::display().anzahl((r - l + 1) as usize, (u - o + 1) as usize).unwrap_or(0)
}

/// Neben diesem Fenster vorn und so vielen anderen musste das zweite weichen
/// ([`platz_fuer_vorn`]): Es bleibt gepackt, bis sich daran etwas ändert.
static ENG: AtomicU32 = AtomicU32::new(0);

fn vorn_und_wie_viele() -> u32 {
    mit_welt(|w| {
        let offen = w.slots.iter().flatten().filter(|f| f.fenster.is_some() && !f.name.starts_with('@')).count();
        w.aktiv().and_then(|s| w.slots[s].as_ref()).map_or(0, |f| f.tid << 8 | offen as u32)
    })
}

/// In Ruhe: Findet das Fenster vorn keinen Platz zum Rollen oder Blättern, die Bilder derer
/// packen, von denen nichts zu sehen ist. Das zweite von vorn bleibt, wie es
/// ist: Es kommt beim Verschieben zum Vorschein ([`hervorholen`]). (Waveshare
/// 28.12., Einstellungen über Uhr, Wetter und Notizen: 14 statt 80 Bilder in
/// 1,3 s, und zwei verdeckte Fenster hielten je 1,5 MB.)
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn platz_fuer_vorn() {
    let genug = 2 * ganzes_bild() + 1024 * 1024;
    let ab = |bleiben: usize| {
        move |w: &Welt, s: usize| {
            let zu_sehen = |&&t: &&usize| w.slots[t].as_ref().is_some_and(|f| !f.name.starts_with('@') && f.fenster.as_ref().is_some_and(|f| !f.minimiert));
            w.verdeckt(s) && !w.stapel.iter().rev().filter(zu_sehen).take(bleiben).any(|&t| t == s)
        }
    };
    let fehlt = || if crate::rollflaeche::ohne_ring() || crate::blaettern::steht_an() { Some(genug) } else { crate::rollflaeche::ohne_grund() };
    while !crate::start_laeuft()
        && let Some(genug) = fehlt()
        && let Some(s) = crate::bereichspool::stand().filter(|s| s.1 < genug)
    {
        // (zuletzt rückt auch zusammen, was für alles nicht reicht: Neben drei
        // Programmen waren im App-Store 3,2 MB frei, 2,3 fehlten zum Rollen,
        // und das grösste Stück hatte 1,2)
        if zusammenruecken(genug) || ablegen_von(true, &ab(2)) || zusammenruecken(s.0) {
            continue;
        }
        // (kleine Stücke, die niemand verschieben kann, liegen verstreut:
        // Neben drei Programmen waren 5,7 MB frei, am Stück 1,4, und der
        // Kalender sprang um. Dann muss auch das zweite weichen)
        let ring = crate::rollflaeche::ring_fehlt();
        // (vorher das Startmenü: Es entsteht danach neu, wenn es noch passt. Es
        // lag mitten im freien Platz, am Stück waren 1,8 MB, und Dateien,
        // Taskmanager und App-Store rollten ohne Ring)
        if s.1 < ring + 1024 && glas::merkbild_weg() {
            continue;
        }
        if s.1 > ganzes_bild().max(ring) + 1024 && !crate::blaettern::steht_an() || !ablegen_von(true, &ab(1)) {
            break;
        }
        ENG.store(vorn_und_wie_viele(), Relaxed);
    }
    // (neu anlegen, jetzt mit Glas darunter)
    if crate::rollflaeche::ohne_grund().is_some_and(|n| crate::bereichspool::stand().is_none_or(|s| s.1 >= n)) {
        crate::rollflaeche::bereite_weg();
    }
    crate::blaettern::glas_nachholen();
    // (es versuchte es eben noch umsonst und wartete sonst 2 s)
    mit_welt(|w| w.aktiv().and_then(|s| w.slots[s].as_mut()).map(|f| f.bereit_ab = 0));
    fenster::wecken();
}

/// In Ruhe: Platz für ein zweites Bild eines grossen Fensters am Stück, wenn
/// insgesamt genug frei ist. Ohne ihn hängt keine Seite am Finger, und nach
/// einem Tipp fehlt der Übergang. (Waveshare 28.12., Kalender neben Startmenü,
/// Übersicht und Tastatur, alle vorgezeichnet: 4 MB frei, am Stück 1,5.)
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn luft() {
    let n = ganzes_bild();
    // (etwas mehr als genau: Dann rückt es auch zusammen, wenn nur die Lücke
    // eines anderen Bilds da ist)
    while crate::abgang::an() && !eilig() && !crate::abgang::platz_fuer_bild(n + 1) && (kern_abschnitt(|| glas::merkbild_hinab(0)) || zusammenruecken(n + 1025)) {}
}

/// Etwas, das im Pool der Programme im Weg liegt, beiseite rücken.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn beiseite() -> bool {
    ruecken() || glas::desktop_ruecken() || gepackte_ruecken() || glas::kleines_ruecken() || slots_ruecken()
}

/// Dasselbe für die Liste der Fenster: Sie wächst mit der Zahl der Fäden, kam
/// dabei in den Pool, wenn der Heap des Systems gerade knapp war, und blieb
/// dort. (Waveshare 28.12.: 24 KB mitten im freien Platz; 8,8 MB waren frei,
/// und der Browser, der 7,3 braucht, startete nicht.)
fn slots_ruecken() -> bool {
    kern_abschnitt(|| mit_welt(|w| crate::alloc::aus_dem_pool(&mut w.slots)))
}

/// Dasselbe für abgelegte Bilder, eines nach dem anderen: Ihre kleinen Stücke
/// entstanden, als überall Bilder lagen, und liegen danach mitten im freien
/// Platz.
fn gepackte_ruecken() -> bool {
    kern_abschnitt(|| {
        let _reihe = der_reihe_nach();
        // (mit der Welt in der Hand liest die Ausgabe nicht daraus)
        mit_welt(|w| {
            let mut gepackte = w.slots.iter_mut().flatten().filter_map(|f| f.fenster.as_mut()?.gepackt.as_mut());
            gepackte.any(|g| match Arc::get_mut(g) {
                Some(g) => g.umziehen(),
                None => {
                    BESETZT.store(true, Relaxed);
                    false
                }
            })
        })
    })
}

/// Ein Fensterbild, das sich ablegen lässt, ablegen; false, wenn es keines
/// gibt. Zuerst der Schreibtisch: Er wird sehr klein, und er zeichnet selten.
/// Andere Programme (`alle`) nur, wenn es sonst nicht geht: Kommen sie wieder
/// nach vorn, brauchen sie den Platz zurück.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn ablegen(alle: bool) -> bool {
    ablegen_von(alle, &|_, _| true)
}

/// Dasselbe unter den Fenstern, für die `nur` gilt.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn ablegen_von(alle: bool, nur: &dyn Fn(&Welt, usize) -> bool) -> bool {
    kern_abschnitt(|| {
        let _reihe = der_reihe_nach();
        let faelle: Vec<(usize, Bild, bool)> = mit_welt(|w| {
            let fall = |&s: &usize| {
                let fz = w.slots[s].as_ref()?;
                Some((s, fz.fenster.as_ref()?.buf.clone(), fz.name == "@icon"))
            };
            w.stapel.iter().filter(|&&s| nur(w, s) && w.ablegbar(s, alle)).filter_map(fall).collect()
        });
        let grund = glas::desktop_teilen();
        let da = faelle.into_iter().any(|(s, bild, genau)| {
            let Some(q) = frei_oder_besetzt(&bild) else { return false };
            // (nur, wenn es sich lohnt)
            let gepackt = Gepackt::neu(&q, grund.clone().filter(|_| genau), genau, q.px.len() * 2 / 10 * 6).map(Arc::new);
            fenster::im_griff();
            // Nun zur Welt, mit dem Bild in der Hand: dazwischen darf niemand
            // hineinzeichnen. Umgekehrt wartet vielleicht jemand mit der Welt
            // auf das Bild, darum nur versuchen
            let _eilig = Eilig::neu();
            for _ in 0..40 {
                if let Some(mut g) = fenster::welt_versuchen() {
                    let Some(w) = g.as_mut() else { return false };
                    let ablegbar = w.ablegbar(s, alle);
                    let Some(f) = w.slots[s].as_mut().and_then(|f| f.fenster.as_mut()).filter(|f| Arc::ptr_eq(&f.buf, &bild)) else { return false };
                    let Some(p) = gepackt else {
                        f.packt_schlecht = true;
                        return false;
                    };
                    // (ausser dem Fenster und uns hält es niemand)
                    if !ablegbar || Arc::strong_count(&bild) > 2 {
                        BESETZT.store(true, Relaxed);
                        return false;
                    }
                    // (nicht gleich wieder auspacken: Der Platz ist für
                    // jemand anderen, und zu sehen ist der Unterschied nicht)
                    f.ablegen(p, (!genau).then(|| spaeter(SPAETER)));
                    f.ungefaehr = !genau;
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            BESETZT.store(true, Relaxed);
            false
        });
        rahmen_nachholen();
        da
    })
}

/// Bilder waren gesperrt, obwohl ihre Programme nicht zeichnen: Wurde eines
/// der Fenster derweil aktiv oder inaktiv, holt sonst niemand den Rahmen nach.
fn rahmen_nachholen() {
    mit_welt(|w| (0..w.slots.len()).for_each(|s| _ = w.rahmen_nachholen(s)));
}

/// Letzter Ausweg: ein Bild, das niemand sieht und das auch gepackt zu gross
/// ist (Fotos), vergessen. Kommt sein Fenster wieder zum Vorschein, malt sein
/// Programm es neu; so lange steht da eine Fläche.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn wegwerfen() -> bool {
    kern_abschnitt(|| {
        let _reihe = der_reihe_nach();
        mit_welt(|w| {
            let Some(&s) = w.stapel.iter().find(|&&s| w.wegwerfbar(s)) else { return false };
            let Some(f) = w.slots[s].as_mut().and_then(|f| f.fenster.as_mut()) else { return false };
            let Some(farbe) = f.bild_frei().map(|q| q.px[q.px.len() / 2]) else { return false };
            if Arc::strong_count(&f.buf) > 1 {
                BESETZT.store(true, Relaxed);
                return false;
            }
            let Some(g) = Gepackt::flaeche(f.w as usize, f.h as usize, crate::mass::display(), farbe) else { return false };
            f.ablegen(Arc::new(g), Some(spaeter(0)));
            true
        })
    })
}

/// Das fertige Fenster eines Dienstes, das gerade niemand sieht (die im
/// Voraus gezeichnete Bildschirmtastatur, am Waveshare 1,2 MB), ganz
/// schliessen; false, wenn es keines gibt. Der Dienst merkt es
/// ([`crate::sys::hat_fenster`]) und zeichnet es ein andermal neu.
pub(crate) fn bereite_weg() -> bool {
    kern_abschnitt(|| {
        let _reihe = der_reihe_nach();
        mit_welt(|w| {
            let entbehrlich = |s: usize| {
                let fz = w.slots[s].as_ref().filter(|f| f.entbehrlich)?;
                let f = fz.fenster.as_ref().filter(|f| f.minimiert)?;
                (w.unbenutzt(s, fz) && Arc::strong_count(&f.buf) == 1 && f.bild_frei().is_some()).then_some(fz.tid)
            };
            let Some(tid) = (0..w.slots.len()).find_map(entbehrlich) else { return false };
            w.fenster_entfernen(tid);
            true
        })
    })
}

/// Bevor der eigene Faden in sein Fenster zeichnet (`alles`: von Grund auf):
/// Ist dessen Bild abgelegt, auspacken.
pub(crate) fn eigenes_holen(alles: bool) {
    if !crate::gepackt::gibt_es() {
        return;
    }
    let Some(tid) = prozess::eigene_tid() else { return };
    kern_abschnitt(|| {
        let g = mit_welt(|w| {
            let s = w.slot_von(tid)?;
            let umsonst = w.umsonst(s);
            let f = w.slots[s].as_mut()?.fenster.as_mut()?;
            if umsonst {
                f.nachmalen_vormerken();
            }
            f.gepackt.clone().filter(|_| !umsonst)
        });
        if let Some(g) = g {
            holen(tid, g, true, alles);
        }
    });
}

/// So lange wartet ein Programm, das malen möchte, aber nicht muss (1/100 s).
const SPAETER: u32 = 300;

/// In `dauer` (1/100 s).
fn spaeter(dauer: u32) -> u32 {
    crate::zeit::hundertstel().wrapping_add(dauer)
}

/// Das Bild `g` des Fadens `tid` auspacken. `dringend`: dafür auch
/// Zwischenspeicher räumen. `alles`: Das Programm malt es gleich ganz neu.
fn holen(tid: u32, mut g: Arc<Gepackt>, dringend: bool, alles: bool) {
    let mit_fenster = |g: &Arc<Gepackt>, f: &mut dyn FnMut(&mut Fenster) -> bool| {
        mit_welt(|w| {
            let Some(fz) = w.slot_von(tid).and_then(|s| w.slots[s].as_mut()) else { return };
            if let Some(fe) = fz.fenster.as_mut().filter(|f| f.gepackt.as_ref().is_some_and(|h| Arc::ptr_eq(h, g)))
                && f(fe)
            {
                fz.redraw = true;
                fenster::wecken();
            }
        });
    };
    let (w, h) = (g.w, g.h);
    let platz = || loop {
        let p = Puffer::versuche_leer(w, h, prozess::fenster_frei());
        if p.is_some() || !dringend || !platz_schaffen(2 * crate::mass::display().anzahl(w, h).unwrap_or(0)) {
            return p;
        }
    };
    let mut p = platz();
    if p.is_none() && dringend && g.grund_stand().is_some_and(|s| s != glas::DESKTOP_STAND.load(Relaxed)) {
        // Es liegt auf einem abgelösten Hintergrundbild und hält es fest –
        // genau der Platz, der fehlt
        if let Some(leer) = g.nur_farbe().map(Arc::new) {
            mit_fenster(&g, &mut |f| {
                f.gepackt = Some(leer.clone());
                (f.nachmalen, f.ungefaehr) = (Some(spaeter(0)), false);
                false
            });
            g = leer;
            p = platz();
        }
    }
    if let Some(p) = &mut p {
        g.auspacken(&mut p.px);
    }
    mit_fenster(&g, &mut |f| match p.take() {
        Some(p) => {
            f.bild_setzen(p);
            f.nachmalen.take().is_some() && !alles
        }
        None => {
            // (jeder Versuch räumt die Zwischenspeicher)
            f.nachmalen = Some(spaeter(SPAETER));
            // (was sein Programm eben malen wollte, fehlt)
            f.ungefaehr &= !dringend;
            false
        }
    });
}

/// Der Aufräumer soll [`zurueck`] rufen, denn gleich ist zu sehen, was hinter
/// dem vordersten Fenster liegt. So oft versucht er es (0: gar nicht), denn
/// das Programm hält den Platz dafür manchmal noch einen Streifen lang.
pub(crate) static GLEICH_ZU_SEHEN: AtomicU32 = AtomicU32::new(0);

/// Ein Programm ist zu Ende, sein Speicher frei: Was zu sehen ist, wieder
/// auspacken (daraus zu zeichnen ist schneller), solange viel übrig bleibt.
/// false: Für eines fehlt noch der Platz.
pub(crate) fn zurueck(gleich: bool) -> bool {
    if !crate::gepackt::gibt_es() {
        return true;
    }
    kern_abschnitt(|| {
        let da: Vec<(u32, Arc<Gepackt>)> = mit_welt(|w| {
            w.abgelegte_wecken();
            let hat_bild = |&&s: &&usize| w.slots[s].as_ref().is_some_and(|f| (f.name == "@icon" || !f.name.starts_with('@')) && f.fenster.as_ref().is_some_and(|f| !f.minimiert));
            let dahinter = w.stapel.iter().rev().filter(hat_bild).nth(1).filter(|_| gleich);
            w.stapel.iter().rev().filter(|&s| !w.umsonst(*s) || dahinter == Some(s)).filter_map(|&s| w.slots[s].as_ref().and_then(|f| Some((f.tid, f.fenster.as_ref()?.gepackt.clone()?)))).collect()
        });
        let mut alle = true;
        for (tid, g) in da {
            let bytes = 2 * g.mass.anzahl(g.w, g.h).unwrap_or(0);
            if crate::sys::system_platz_fuer(bytes + 1024, bytes + 2 * 1024 * 1024) {
                holen(tid, g, false, false);
            } else {
                alle = false;
            }
        }
        alle
    })
}

/// So viel soll frei bleiben, wenn in Ruhe ein Bild ausgepackt wird.
const FREI_DANACH: usize = 1024 * 1024;

/// In Ruhe: Das vorderste Fenster und das dahinter wieder auspacken. Wer das
/// vordere verschiebt oder schliesst, sieht das andere, und daraus zu zeichnen
/// kostet gepackt ein Drittel der Zeit eines Bilds (Waveshare 26.12.:
/// Einstellungen über dem Browser verschoben, 16 von 91 Bildern fielen aus).
/// Dafür gibt ein grosses Programm im Hintergrund ab, was es nicht benutzt
/// (ausser es lädt gerade); das vordere behält alles, es braucht den Platz
/// vielleicht gleich, auch den, den es schon abgegeben hat.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn hervorholen() {
    if !crate::gepackt::gibt_es() {
        return;
    }
    let eng = ENG.load(Relaxed);
    let zwei = if eng != 0 && eng == vorn_und_wie_viele() { 1 } else { 2 };
    kern_abschnitt(|| {
        let oben: Vec<(u32, u32, Option<Arc<Gepackt>>)> = mit_welt(|w| {
            let programme = w.stapel.iter().rev().filter_map(|&s| w.slots[s].as_ref()).filter(|f| !f.name.starts_with('@'));
            programme.filter_map(|f| Some((f.pid, f.tid, f.fenster.as_ref().filter(|f| !f.minimiert)?.gepackt.clone()))).take(zwei).collect()
        });
        let Some(vorn) = oben.first().map(|o| o.0) else { return };
        let abgeben = !prozess::ist_elastisch(vorn);
        for (_, tid, g) in oben {
            let Some(g) = g else { continue };
            let bytes = 2 * g.mass.anzahl(g.w, g.h).unwrap_or(0) + 1024;
            let mut versuche = 24;
            let (mehr, schon) = prozess::abgebbar(vorn);
            let alles = bytes + FREI_DANACH + schon;
            // (reicht es doch nicht, gäbe es seinen Platz umsonst her)
            if !crate::sys::system_platz_fuer(0, alles.saturating_sub(if abgeben { mehr } else { 0 })) {
                return;
            }
            while !crate::sys::system_platz_fuer(bytes, alles) {
                versuche -= 1;
                if versuche == 0 || crate::start_laeuft() || !(abgeben && prozess::heap_abgeben_von(bytes, true) || zusammenruecken(bytes)) {
                    return;
                }
            }
            holen(tid, g, false, false);
        }
    });
}

/// Das unterste Fensterbild im Pool der Programme, das weiter oben Platz
/// hat, dorthin verschieben; false, wenn es keines gibt.
pub fn ruecken() -> bool {
    kern_abschnitt(|| {
        let _reihe = der_reihe_nach();
        let mut bilder: Vec<(usize, Bild)> = mit_welt(|w| w.slots.iter().flatten().filter_map(|f| f.fenster.as_ref()).map(|f| (0, f.buf.clone())).collect());
        for b in &mut bilder {
            b.0 = wenn_frei(&b.1).map_or(0, |q| q.px.as_ptr() as usize);
        }
        crate::ordnen::Ordnen::ordnen_je(&mut bilder[..], |b| b.0);
        let da = bilder.iter().filter(|b| crate::bereichspool::enthaelt(b.0)).any(|(_, b)| {
            let Some(mut q) = frei_oder_besetzt(b) else { return false };
            // (wer es sonst noch hält, liest vielleicht gerade daraus:
            // `rollflaeche::Plan::bauen`)
            if Arc::strong_count(b) > 2 {
                BESETZT.store(true, Relaxed);
                return false;
            }
            fenster::im_griff();
            crate::alloc::im_pool_hoeher(&mut q.px)
        });
        rahmen_nachholen();
        da
    })
}

/// Bevor ein kleines Programm startet, das einen Bereich von `n` Byte braucht:
/// Bilder, die oben im Pool zwischen ihm und den anderen Programmen lägen,
/// rücken nach unten. Bereiche bleiben, wo sie sind; weicht das Bild erst
/// später, ist da ein Loch, solange beide laufen (Waveshare 26.12., neben Uhr,
/// Wetter und Notizen: 10,9 MB frei, davon 1,6 in so einem Loch, und der
/// Browser startete nicht). Ist unten kein Platz, weichen dafür
/// Zwischenspeicher und verdeckte Bilder (28.12.: Der Pool war voll, „Dateien“
/// lag dann mitten darin, und der Browser startete in 1 von 38 Versuchen
/// nicht).
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn oben_platz(n: usize) {
    kern_abschnitt(|| {
        // Zeigt es die Ausgabe gerade, oder zeichnet sein Programm, ist es
        // gleich wieder frei: Ein einziger Versuch liess das Loch am Board
        // trotzdem entstehen
        let mut versuche = 50;
        glas::stuecke_hinab();
        // Was nicht rückt: das Bild des Schreibtischs und was sonst niemand
        // verschieben kann
        let mut fest = [glas::desktop_bei(), 0, 0, 0];
        let mut feste = 1;
        while feste < fest.len() {
            let ab = crate::bereichspool::im_weg(n, &fest);
            if ab == 0 {
                break;
            }
            if glas::merkbild_hinab(ab) {
                continue;
            }
            match fenster_hinab(ab) {
                Hinab::Besetzt if versuche > 0 => {
                    versuche -= 1;
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                Hinab::Da => {}
                // Lieber jetzt als erst beim Start: Dort entstünde der Platz
                // weiter unten, und das Programm läge genau darin
                Hinab::KeinPlatz if glas::speicher_schaffen() || ablegen(true) => {}
                _ => {
                    fest[feste] = ab;
                    feste += 1;
                }
            }
            rahmen_nachholen();
        }
    })
}

/// Ergebnis von [`fenster_hinab`].
enum Hinab {
    Da,
    /// Vielleicht ist es eines, das gerade jemand benutzt.
    Besetzt,
    /// Weiter unten passt es nirgends hin.
    KeinPlatz,
    /// Dort liegt kein Fensterbild.
    Anderes,
}

/// Das Fensterbild bei `ab` weiter nach unten rücken.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn fenster_hinab(ab: usize) -> Hinab {
    let _reihe = der_reihe_nach();
    let bilder: Vec<Bild> = mit_welt(|w| w.slots.iter().flatten().filter_map(|f| f.fenster.as_ref()).map(|f| f.buf.clone()).collect());
    let mut r = Hinab::Anderes;
    for b in &bilder {
        match wenn_frei(b) {
            None => r = Hinab::Besetzt,
            Some(mut q) if q.px.as_ptr() as usize == ab => {
                // (wie in `ruecken`)
                if Arc::strong_count(b) > 2 {
                    return Hinab::Besetzt;
                }
                fenster::im_griff();
                return if crate::alloc::im_pool_nach(&mut q.px, crate::bereichspool::Ort::Unter(ab)) { Hinab::Da } else { Hinab::KeinPlatz };
            }
            _ => {}
        }
    }
    r
}

impl Gepackt {
    /// Nur noch eine Farbe davon.
    fn nur_farbe(&self) -> Option<Gepackt> {
        Gepackt::flaeche(self.w, self.h, self.mass, self.punkt(0, 0))
    }
}

impl Fenster {
    /// Statt seines Bilds nur noch `g`.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn ablegen(&mut self, g: Arc<Gepackt>, nachmalen: Option<u32>) {
        self.buf = leeres_bild();
        self.gepackt = Some(g);
        self.gepackt_bei = crate::rollflaeche::aussehen();
        (self.nachmalen, self.ungefaehr) = (nachmalen, false);
        fenster::lage_neu();
    }

    /// Ist sein Bild abgelegt, stimmt es nicht mehr.
    pub(crate) fn nachmalen_vormerken(&mut self) {
        self.ungefaehr = false;
        if self.abgelegt() && self.nachmalen.is_none() {
            self.nachmalen = Some(spaeter(0));
        }
    }

    /// Neues Bild statt des bisherigen.
    pub(crate) fn bild_setzen(&mut self, p: Puffer) {
        self.buf = bild_aus(p);
        (self.gepackt, self.packt_schlecht) = (None, false);
        fenster::lage_neu();
    }

    /// Fände sein Bild Platz, ohne dass ein anderes weicht?
    fn hat_platz(&self) -> bool {
        let punkte = crate::mass::display().anzahl(self.w as usize, self.h as usize).unwrap_or(0);
        let frei = crate::grafik::fenster_grenze(false, prozess::system_frei(), prozess::system_frei_gesamt());
        2 * punkte + crate::grafik::RESERVE + 1024 <= frei
    }

    /// Ist sein Bild abgelegt?
    pub fn abgelegt(&self) -> bool {
        self.gepackt.is_some()
    }
}

impl Welt {
    /// Darf das Bild des Fensters in Slot `s` jetzt abgelegt werden? Dienste
    /// zeichnen oft und haben meist kleine; nur der Schreibtisch nicht. `alle`:
    /// auch das eines Programms.
    fn ablegbar(&self, s: usize, alle: bool) -> bool {
        let Some(fz) = self.slots.get(s).and_then(|f| f.as_ref()) else { return false };
        let Some(f) = &fz.fenster else { return false };
        let punkte = crate::mass::display().anzahl(f.w as usize, f.h as usize).unwrap_or(0);
        !f.abgelegt()
            && !f.packt_schlecht
            && 2 * punkte >= AB
            && (fz.name == "@icon" || alle && !fz.name.starts_with('@'))
            && {
                let frei = self.unbenutzt(s, fz);
                BESETZT.fetch_or(!frei, Relaxed);
                frei
            }
    }

    /// Zeichnet gerade niemand in das Fenster `fz` in Slot `s`, und bewegt
    /// oder blättert es niemand, und rollt nichts darin?
    fn unbenutzt(&self, s: usize, fz: &FadenZ) -> bool {
        fz.neuzeichnen_seit.is_none() && !self.altes_bild_davor(s) && !self.einblenden_laeuft(s) && !self.wird_gezogen(s) && self.rolle_slot() != Some(s) && self.blatt_flaeche(s).is_none()
    }

    /// Ist vom Fenster in Slot `s` nichts zu sehen (vom Schreibtisch
    /// höchstens der Rand mit dem Hintergrund)?
    fn verdeckt(&self, s: usize) -> bool {
        let r = self.fenster_rechteck(s);
        let schreibtisch = self.slots.get(s).and_then(|f| f.as_ref()).is_some_and(|f| f.name == "@icon");
        let genug = if schreibtisch { r.flaeche() * 3 / 4 } else { r.flaeche() };
        let davor = self.stapel.iter().rev().take_while(|&&t| t != s);
        r.leer() || davor.map(|&t| self.fenster_rechteck(t).schnitt(r)).any(|v| !v.leer() && v.flaeche() >= genug)
    }

    /// Ist das Bild des Fensters in Slot `s` weder klein zu bekommen noch zu
    /// sehen?
    fn wegwerfbar(&self, s: usize) -> bool {
        let Some(fz) = self.slots.get(s).and_then(|f| f.as_ref()) else { return false };
        // (packt es schlecht, liess es sich nur darum nicht ablegen)
        fz.fenster.as_ref().is_some_and(|f| f.packt_schlecht && !f.abgelegt()) && self.unbenutzt(s, fz) && self.verdeckt(s)
    }

    /// Lohnt es sich nicht, das Bild des Fensters in Slot `s` auszupacken? Es
    /// ist verdeckt und sieht noch aus wie beim Ablegen.
    fn umsonst(&self, s: usize) -> bool {
        let Some(fz) = self.slots.get(s).and_then(|f| f.as_ref()) else { return true };
        let Some(f) = fz.fenster.as_ref() else { return true };
        self.verdeckt(s) && f.gepackt_bei == crate::rollflaeche::aussehen()
    }

    /// Abgelegte Fenster, die inzwischen anders aussehen sollten und wieder
    /// zu sehen sind: neu zeichnen lassen. Hängt ein Fenster am Finger, erst
    /// danach: Der Schreibtisch hielt es am Waveshare 0,2 s auf (29.12.).
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub(crate) fn abgelegte_wecken(&mut self) {
        if !crate::gepackt::gibt_es() || self.zieht_eines() {
            return;
        }
        let jetzt = spaeter(0);
        let aktiv = self.aktiv();
        let mut geweckt = false;
        for s in 0..self.slots.len() {
            let faellig = |f: &Fenster| f.abgelegt() && f.nachmalen.is_some_and(|t| jetzt.wrapping_sub(t) as i32 >= 0);
            if self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).is_some_and(faellig)
                && !self.umsonst(s)
                && let Some(fz) = self.slots[s].as_mut()
                && let Some(f) = fz.fenster.as_mut()
            {
                // (malt es nicht, ein andermal wieder)
                f.nachmalen = Some(spaeter(SPAETER));
                // Wer malt, dem macht ein anderes Fenster Platz. Ist das auch
                // zu sehen, wäre es danach dran, und immer so weiter: Das darf
                // nur das aktive
                if !f.ungefaehr || aktiv == Some(s) || f.gepackt_bei != crate::rollflaeche::aussehen() || f.hat_platz() {
                    fz.redraw = true;
                    geweckt = true;
                }
            }
        }
        if geweckt {
            fenster::wecken();
        }
    }

    /// Das Hintergrundbild geht, weil der Platz für ein neues fehlt: Was
    /// darauf abgelegt ist, hielte es fest. (Der Schreibtisch malt gleich neu.)
    pub(crate) fn abgelegte_vergessen(&mut self) {
        for f in self.slots.iter_mut().flatten().filter_map(|f| f.fenster.as_mut()) {
            if let Some(leer) = f.gepackt.as_ref().filter(|g| g.grund_stand().is_some()).and_then(|g| g.nur_farbe()) {
                f.gepackt = Some(Arc::new(leer));
                (f.nachmalen, f.ungefaehr) = (Some(spaeter(0)), false);
            }
        }
    }
}
