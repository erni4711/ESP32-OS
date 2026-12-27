//! WebP: verlustbehaftet (VP8), verlustfrei (VP8L), mit Deckkraft (ALPH)
//! und animiert. Die Bilder sind selbst erzeugt; die Prüfsummen stammen von
//! libwebp 1.6.0 (über Pillow): Das Ergebnis muss Bit für Bit gleich sein.

use kolibri::dekoder::{Fehler, Format, dekodieren, masse, verkleinert, verkleinert_aus};

fn datei(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/webp_bilder/{name}.webp", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Name, Masse, FNV-1a über die Bytes r, g, b, a
const BILDER: [(&str, u32, u32, u64); 10] = [
    ("kreis", 64, 48, 0x10E7907A6D061138),
    ("foto", 400, 300, 0x13D8CBCCD47D9F27),
    // vier Teilströme, einfaches Filter mit Schärfe 3
    ("teile", 400, 300, 0xCE31E204405D17CF),
    ("scharf", 400, 300, 0xEB7250971651606F),
    ("decke", 101, 77, 0x15A37366BB5CC459),
    ("zeichnung", 400, 300, 0x2C5DDA580634DFD6),
    ("verlustfrei", 64, 48, 0x93FE73CF7C944362),
    // Paletten: vier bzw. zwei Punkte je Byte
    ("palette4", 101, 77, 0xB81616B4F18044C7),
    ("palette16", 64, 48, 0xA3DE04837810C8C4),
    // Animation: das erste Bild
    ("anim", 80, 60, 0x6DDBF8B4C866E736),
];

#[test]
fn gleich_wie_libwebp() {
    for (name, w, h, soll) in BILDER {
        let d = datei(name);
        assert_eq!(masse(&d), Some((w, h)), "{name}");
        assert_eq!(masse(&d[..70]), Some((w, h)), "{name}: Masse aus dem Anfang");
        let (f, v) = dekodieren(&d).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!((f, v.len(), v[0].w, v[0].h), (Format::Webp, 1, w, h), "{name}");
        let ist = v[0].px.iter().flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8]);
        let ist = ist.fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3));
        assert_eq!(ist, soll, "{name}: {ist:016X}");
    }
}

/// Verkleinert: Mittel aus f × f Punkten; Speicher nur nach Vorgabe. Aus
/// einer Datei in krummen Stücken kommt dasselbe wie aus dem Speicher.
#[test]
fn verkleinert_gemittelt() {
    for (name, w, h, _) in BILDER {
        let d = datei(name);
        let voll = dekodieren(&d).unwrap().1.remove(0).px;
        for max_px in [u64::from(w * h), u64::from(w * h) / 4, 200] {
            let k = verkleinert_aus(&d, max_px, u64::MAX).unwrap();
            let f = k.teiler;
            assert_eq!((k.original, k.bild.w, k.bild.h), ((w, h), w.div_ceil(f), h.div_ceil(f)), "{name}");
            assert!(u64::from(k.bild.w * k.bild.h) <= max_px && k.bild.px.len() as u32 == k.bild.w * k.bild.h);
            for (i, &p) in k.bild.px.iter().enumerate() {
                let (ox, oy) = (i as u32 % k.bild.w, i as u32 / k.bild.w);
                let (mut s, mut n) = ([0u32; 4], 0);
                for y in oy * f..(oy * f + f).min(h) {
                    for x in ox * f..(ox * f + f).min(w) {
                        s.iter_mut().zip(voll[(y * w + x) as usize].to_be_bytes()).for_each(|(s, v)| *s += u32::from(v));
                        n += 1;
                    }
                }
                assert_eq!(p.to_be_bytes(), s.map(|s| (s / n) as u8), "{name} 1/{f} ({ox}, {oy})");
            }
            let lesen = |ab: u64, puf: &mut [u8]| {
                let rest = &d[(ab as usize).min(d.len())..];
                let n = puf.len().min(97).min(rest.len());
                puf[..n].copy_from_slice(&rest[..n]);
                n
            };
            assert_eq!(verkleinert(lesen, max_px, u64::MAX).unwrap().bild, k.bild, "{name}: aus der Datei");
        }
        assert_eq!(verkleinert_aus(&d, u64::MAX, 4096).unwrap_err(), Fehler::ZuGross, "{name}");
    }
    // ein Foto braucht kaum mehr als das fertige Bild (hier 1/2: 120 KB)
    let k = verkleinert_aus(&datei("foto"), u64::MAX, 200 << 10).unwrap();
    assert_eq!(k.teiler, 2);
}

/// Abgeschnitten oder verfälscht: nie eine Panik, nie mehr Speicher als
/// erlaubt, nie lange. Zufall mit festem Anfang.
#[test]
fn beschaedigte_dateien() {
    let mut z = 0x1234_5678u32;
    let mut zufall = move |n: usize| {
        z ^= z << 13;
        z ^= z >> 17;
        z ^= z << 5;
        z as usize % n
    };
    let beginn = std::time::Instant::now();
    let mut lesbar = 0;
    for (name, ..) in BILDER {
        let gut = datei(name);
        // (die letzten Bytes dürfen fehlen, wenn das Bild schon fertig ist,
        // bei der Animation alle weiteren Bilder)
        let noetig = if name == "anim" { 2000 } else { gut.len() * 9 / 10 };
        for n in (0..noetig).step_by(gut.len() / 40 + 1) {
            assert!(dekodieren(&gut[..n]).is_err(), "{name}: nach {n} Bytes zu Ende");
        }
        for runde in 0..400 {
            let mut d = gut.clone();
            // jede zweite Runde nur vorn, wo Köpfe und Codetabellen stehen
            let bis = if runde % 2 == 0 { d.len().min(120) } else { d.len() };
            for _ in 0..1 + zufall(4) {
                d[12 + zufall(bis - 12)] = zufall(256) as u8;
            }
            let Some((w, h)) = masse(&d) else { continue };
            // wie Browser und Betrachter: Masse prüfen, Speicher begrenzen
            if let Ok(k) = verkleinert_aus(&d, 1 << 20, 6 << 20) {
                assert_eq!((k.original, k.bild.px.len()), ((w, h), (k.bild.w * k.bild.h) as usize));
                lesbar += 1;
            }
        }
    }
    assert!(lesbar > 500, "{lesbar} noch lesbar");
    assert!(beginn.elapsed().as_secs() < 60, "{:?}", beginn.elapsed());
}
