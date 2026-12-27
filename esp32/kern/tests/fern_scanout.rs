use kern::sys;
use std::sync::{Arc, Mutex};

struct Foto {
    pixel: Arc<[u16]>,
    revision: u32,
}

impl sys::DirektFoto for Foto {
    fn pixel(&self) -> &[u16] { &self.pixel }
    fn flip(&self) -> bool { false }
    fn revision(&self) -> Option<u32> { Some(self.revision) }
}

struct Quelle(Mutex<Foto>);

impl sys::DirektFotoQuelle for Quelle {
    fn aufnehmen(&self) -> Result<Box<dyn sys::DirektFoto>, String> {
        let foto = self.0.lock().unwrap();
        Ok(Box::new(Foto { pixel: foto.pixel.clone(), revision: foto.revision }))
    }
}

#[test]
fn direktaufnahme_erkennt_bestaetigte_bildwechsel() {
    kern::init(&kern::PC, &[]);
    kern::fenster::bildschirm(7, 5);
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.direkt_redraw_einschalten(0)));
    let quelle = Arc::new(Quelle(Mutex::new(Foto { pixel: Arc::from(vec![1; 35]), revision: 7 })));
    assert!(sys::direkt_fotoquelle_setzen(quelle.clone()).is_ok());
    let mut teil = kern::grafik::Puffer::neu(7, 2, 0);
    assert_eq!(sys::fern_streifen(&mut teil, 0, 5, None), Ok(Some(7)));
    assert_eq!(sys::fern_streifen(&mut teil, 0, 5, Some(7)), Ok(None));
    {
        let mut foto = quelle.0.lock().unwrap();
        foto.pixel = Arc::from(vec![2; 35]);
        foto.revision = 8;
    }
    assert_eq!(sys::fern_streifen(&mut teil, 0, 5, Some(7)), Ok(Some(8)));
    assert!(teil.px.iter().all(|&p| p == 2));
}

#[test]
fn panel_streifen_lesen_beide_drehrichtungen_und_rand() {
    let (w, h) = (7, 5);
    let logisch: Vec<u16> = (0..w * h).map(|p| p as u16 + 1).collect();
    for flip in [false, true] {
        let mut panel = vec![0; w * h];
        for y in 0..h {
            for x in 0..w {
                let i = if flip { x * h + h - 1 - y } else { (w - 1 - x) * h + y };
                panel[i] = logisch[y * w + x];
            }
        }
        let mut teil = kern::grafik::Puffer::neu(w, 3, 0);
        sys::panel_streifen(&panel, flip, &mut teil, 1, h).unwrap();
        assert_eq!(&teil.px, &logisch[w..4 * w]);
        teil.h = 1;
        sys::panel_streifen(&panel, flip, &mut teil, h - 1, h).unwrap();
        assert_eq!(&teil.px[..w], &logisch[(h - 1) * w..]);
        assert!(sys::panel_streifen(&panel, flip, &mut teil, h, h).is_err());
        assert!(sys::panel_streifen(&panel[..panel.len() - 1], flip, &mut teil, 0, h).is_err());
    }
}
