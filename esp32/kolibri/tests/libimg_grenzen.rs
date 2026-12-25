//! Z21: libimg (C-Schnittstelle, nur 32 Bit wie das Board) – Mischen auf ein
//! 8-Bit-Ziel, riesige Masse beim Mischen und Umwandeln/Skalieren in ein
//! vorhandenes Ziel.
#![cfg(target_pointer_width = "32")]

use kolibri::libimg::c::{BPP8I, BPP24, BPP32, img_blend, img_convert, img_create, img_destroy, img_scale};

#[test]
fn mischen_umwandeln_skalieren_ins_ziel() {
    // SAFETY: Bilder nur über libimg angelegt und freigegeben.
    unsafe {
        let quelle = img_create(4, 4, BPP32);
        let ziel8 = img_create(8, 8, BPP8I);
        // vorher: Panik (ungleiche Längen beim Zurückkopieren)
        assert_eq!(img_blend(ziel8, quelle, 2, 2, 0, 0, 4, 4), ziel8);
        assert_eq!(((*ziel8).width, (*ziel8).height, (*ziel8).typ), (8, 8, BPP32), "8-Bit-Ziel wird 32 Bit");
        // vorher: w×h = u32::MAX² Durchläufe
        let t = std::time::Instant::now();
        assert_eq!(img_blend(ziel8, quelle, 0, 0, 0, 0, u32::MAX, u32::MAX), ziel8);
        assert!(t.elapsed().as_secs() < 2, "begrenzt auf die Bildgrösse");
        // Umwandeln in ein vorhandenes Ziel: derselbe Zeiger, neuer Inhalt
        let ziel = img_create(2, 2, BPP32);
        assert_eq!(img_convert(quelle, ziel, BPP24, 0, 0), ziel, "Ergebnis im Ziel");
        assert_eq!(((*ziel).width, (*ziel).height, (*ziel).typ), (4, 4, BPP24));
        // Skalieren in ein vorhandenes Ziel (Typ 3 = auf feste Grösse)
        let r = img_scale(quelle, 0, 0, 4, 4, ziel, 3, 0, 2, 3);
        assert_eq!(r, ziel, "Ergebnis im Ziel");
        assert_eq!(((*ziel).width, (*ziel).height), (2, 3));
        // ohne Ziel: neues Bild wie bisher
        let neu = img_convert(quelle, core::ptr::null_mut(), BPP24, 0, 0);
        assert!(!neu.is_null() && neu != quelle);
        for b in [quelle, ziel8, ziel, neu] {
            assert!(img_destroy(b));
        }
    }
}
