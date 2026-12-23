use kern::fenster::{self, DirektZielFehler};
use kern::grafik::Puffer;
use kern::sys;

#[test]
fn einzelbild_haelt_schaden_bis_zum_erfolgreichen_flush_und_gibt_ziel_frei() {
    fenster::bildschirm(8, 6);
    let mut pixels = vec![0u16; 8 * 6];
    // SAFETY: pixels stays allocated until guard is dropped; its contents are
    // accessed only through einzelbild_ausgeben while the guard is alive.
    let guard = unsafe { fenster::einzelbild_installieren(pixels.as_mut_ptr(), pixels.len(), false) }.unwrap();
    assert!(matches!(
        unsafe { fenster::einzelbild_installieren(pixels.as_mut_ptr(), pixels.len(), false) },
        Err(DirektZielFehler::BereitsBelegt)
    ));
    let mut strip = Puffer::neu(8, 2, 0);
    let mut rows = 0;
    let result = sys::einzelbild_ausgeben(&mut strip, false, |_, _, _| {
        rows += 1;
        Ok::<(), &'static str>(())
    }, |_| Err("flush"));
    assert_eq!(result, Err("flush"));
    assert_eq!(rows, 3);
    rows = 0;
    assert_eq!(sys::einzelbild_ausgeben(&mut strip, false, |_, _, _| {
        rows += 1;
        Ok::<(), &'static str>(())
    }, |_| Ok(())), Ok(true));
    assert_eq!(rows, 3, "failed flush must retain damage");
    assert_eq!(sys::einzelbild_ausgeben(&mut strip, false, |_, _, _| Ok::<(), &'static str>(()), |_| Ok(())), Ok(false));
    assert_eq!(sys::einzelbild_ausgeben(&mut strip, true, |_, _, _| {
        rows += 1;
        Ok::<(), &'static str>(())
    }, |_| Ok(())), Ok(true));
    assert_eq!(rows, 6, "rotation change must recompose the screen");
    drop(guard);
    // SAFETY: the previous guard released the target and pixels is still alive.
    drop(unsafe { fenster::einzelbild_installieren(pixels.as_mut_ptr(), pixels.len(), false) }.unwrap());
}
