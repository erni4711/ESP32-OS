//! Hat ein Programm auf eine Berührung geantwortet, erfährt es die Bildausgabe
//! sofort und nicht erst beim nächsten Nachsehen (K363).
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};
use kern::fenster::{ANDERES, WECKEN, Welt};
use kern::grafik::Clip;

static GEWECKT: AtomicU32 = AtomicU32::new(0);

#[test]
fn die_erste_antwort_weckt() {
    fn zaehlen() {
        assert!(ANDERES.load(SeqCst), "wer geweckt wird, muss es schon sehen");
        GEWECKT.fetch_add(1, SeqCst);
    }
    WECKEN.set(zaehlen).unwrap();
    let mut w = Welt::neu(640, 360);
    ANDERES.store(false, SeqCst);
    GEWECKT.store(0, SeqCst);
    let teil = |x| Clip { x0: x, y0: 10, x1: x + 20, y1: 30 };
    w.markiere(teil(0));
    assert_eq!(GEWECKT.load(SeqCst), 1);
    w.markiere(teil(100));
    assert_eq!(GEWECKT.load(SeqCst), 1, "bis zum nächsten Bild genügt einmal");
    ANDERES.store(false, SeqCst);
    w.markiere(teil(0));
    assert_eq!(GEWECKT.load(SeqCst), 2, "auch wo schon etwas ansteht: Der Inhalt ist neu");
}
