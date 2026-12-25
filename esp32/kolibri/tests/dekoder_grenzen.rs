//! Z21: Dekoder mit präparierten Dateien – Speicher, Laufzeit, abgeschnittene
//! Dateien (Befunde aus dem Review der kolibri-Bibliotheken).

use kolibri::dekoder::{Format, dekodieren};
use std::time::{Duration, Instant};

/// GIF-Kopf: Leinwand `w`×`h`, globale Tabelle mit 2 Farben (schwarz, rot).
fn gif_kopf(w: u16, h: u16) -> Vec<u8> {
    let mut d = b"GIF89a".to_vec();
    d.extend_from_slice(&w.to_le_bytes());
    d.extend_from_slice(&h.to_le_bytes());
    d.extend_from_slice(&[0x80, 0, 0]);
    d.extend_from_slice(&[0, 0, 0, 255, 0, 0]);
    d
}

/// Einzelbild an (0, 0) mit Kopfmassen `fw`×`fh`; die Daten ergeben ein
/// einziges Pixel mit Farbe 1 (Mindestcode 2: Clear, 1, Ende).
fn gif_bild(d: &mut Vec<u8>, fw: u16, fh: u16) {
    d.push(0x2C);
    d.extend_from_slice(&[0, 0, 0, 0]);
    d.extend_from_slice(&fw.to_le_bytes());
    d.extend_from_slice(&fh.to_le_bytes());
    d.push(0);
    d.extend_from_slice(&[2, 2, 0x4C, 0x01, 0]);
}

fn schnell<T>(was: &str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    assert!(t.elapsed() < Duration::from_secs(3), "{was}: {:?}", t.elapsed());
    r
}

#[test]
fn gif_einzelbild_groesser_als_die_leinwand() {
    // 65535×65535 im Kopf, Leinwand 1×1: vorher 4 GB reserviert und
    // 4 Milliarden Schleifendurchläufe
    let mut d = gif_kopf(1, 1);
    gif_bild(&mut d, 65535, 65535);
    d.push(0x3B);
    let (f, b) = schnell("grosses Einzelbild", || dekodieren(&d)).expect("dekodiert");
    assert_eq!(f, Format::Gif);
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].px, vec![0xFFFF_0000], "das sichtbare Pixel ist rot");
}

#[test]
fn gif_viele_einzelbilder_bleiben_im_budget() {
    // gültiges GIF, Leinwand 480×270 (518 KB je Bild), 400 Einzelbilder:
    // vorher 207 MB
    let mut d = gif_kopf(480, 270);
    for _ in 0..400 {
        gif_bild(&mut d, 1, 1);
    }
    d.push(0x3B);
    let (_, b) = schnell("viele Bilder", || dekodieren(&d)).expect("dekodiert");
    let summe: usize = b.iter().map(|b| b.px.len() * 4).sum();
    assert!(!b.is_empty() && summe <= 32 << 20, "{} Bilder, {} Byte", b.len(), summe);
    assert!(b.len() < 400, "gekürzt: {} Bilder", b.len());
    // viele grosse, leere Einzelbilder auf kleiner Leinwand: schnell
    let mut d = gif_kopf(2, 2);
    for _ in 0..2000 {
        gif_bild(&mut d, 60000, 60000);
    }
    d.push(0x3B);
    let (_, b) = schnell("viele grosse Einzelbilder", || dekodieren(&d)).expect("dekodiert");
    assert_eq!(b.len(), 2000);
}

#[test]
fn gif_abgeschnitten_oder_mit_fuellbytes() {
    // endet in der Grafik-Erweiterung (abgebrochener Download): Fehler, keine Panik
    for ende in [b"\x21\xF9\x04".as_slice(), b"\x21\xF9\x04\x01\x00\x00"] {
        let mut d = gif_kopf(1, 1);
        d.extend_from_slice(ende);
        assert!(dekodieren(&d).is_err());
    }
    // Füllbytes hinter dem letzten Bild: das Bild gilt
    let mut d = gif_kopf(1, 1);
    gif_bild(&mut d, 1, 1);
    d.extend_from_slice(&[0, 0, 0]);
    let (_, b) = dekodieren(&d).expect("Bild trotz Füllbytes");
    assert_eq!(b[0].px, vec![0xFFFF_0000]);
}

fn crc32(d: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in d {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn bild(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(name)).unwrap()
}

/// Stelle des ersten Markers `FF m` nach dem Dateianfang.
fn marker(d: &[u8], m: u8) -> usize {
    (2..d.len() - 1).find(|&i| d[i] == 0xFF && d[i + 1] == m).expect("Marker")
}

/// Segment ab `o` (Marker samt Länge und Inhalt).
fn segment(d: &[u8], o: usize) -> &[u8] {
    let len = usize::from(u16::from_be_bytes([d[o + 2], d[o + 3]]));
    &d[o..o + 2 + len]
}

#[test]
fn png_zweites_ihdr_wird_abgelehnt() {
    // zweites IHDR mit 16384×16384 nach dem ersten: vorher galt das letzte
    // (1 GiB), die Prüfung der Aufrufer sah das erste
    // bzw. ein anderes, kleineres Bild als das geprüfte
    let d = bild("bilder/png_rgb8.png");
    let ihdr_ende = 8 + 12 + 13;
    for masse in [16384u32, 1] {
        let mut kopf = d[8..ihdr_ende].to_vec();
        kopf[8..12].copy_from_slice(&masse.to_be_bytes());
        kopf[12..16].copy_from_slice(&masse.to_be_bytes());
        // Prüfsumme des zweiten IHDR stimmt (Typ + Inhalt)
        let crc = crc32(&kopf[4..21]);
        kopf[21..25].copy_from_slice(&crc.to_be_bytes());
        let mut p = d[..ihdr_ende].to_vec();
        p.extend_from_slice(&kopf);
        p.extend_from_slice(&d[ihdr_ende..]);
        assert!(schnell("zweites IHDR", || dekodieren(&p)).is_err(), "zweites IHDR {masse}×{masse}");
    }
}

#[test]
fn png_nullen_nach_dem_bild_werden_nicht_entpackt() {
    // 37×23-Graustufenbild, danach 64 MB Nullen im selben Datenstrom
    // (der PC entpackt 64 MB Nullen in ~0,1 s, das Board braucht Minuten:
    // mit dem Fix endet es nach den 37×23 Bildpunkten, deutlich unter 40 ms)
    let d = bild("grenzen/png_nullen.png");
    let t = Instant::now();
    let (_, b) = dekodieren(&d).expect("dekodiert");
    assert!(t.elapsed() < Duration::from_millis(40), "Nullen nach dem Bild entpackt: {:?}", t.elapsed());
    let (_, soll) = dekodieren(&bild("bilder/png_l8.png")).unwrap();
    assert_eq!(b[0].px, soll[0].px);
}

#[test]
fn jpeg_zweites_sof_wird_abgelehnt() {
    for name in ["bilder/jpg_444.jpg", "bilder/jpg_prog_444.jpg"] {
        let d = bild(name);
        let m = if name.contains("prog") { 0xC2 } else { 0xC0 };
        let o = marker(&d, m);
        let mut sof = segment(&d, o).to_vec();
        sof[5..7].copy_from_slice(&16384u16.to_be_bytes());
        sof[7..9].copy_from_slice(&16384u16.to_be_bytes());
        // zweites SOF direkt vor dem ersten Scan
        let sos = marker(&d, 0xDA);
        let mut p = d[..sos].to_vec();
        p.extend_from_slice(&sof);
        p.extend_from_slice(&d[sos..]);
        assert!(schnell(name, || dekodieren(&p)).is_err(), "{name}");
    }
}

#[test]
fn jpeg_viele_leere_scans_und_abgeschnitten() {
    let d = bild("bilder/jpg_prog_gross.jpg");
    let (_, soll) = dekodieren(&d).unwrap();
    // 100 000 leere Scans vor dem Ende: vorher besuchte jeder alle Blöcke
    let letzter = (2..d.len() - 1).rev().find(|&i| d[i] == 0xFF && d[i + 1] == 0xDA).unwrap();
    let kopf = segment(&d, letzter).to_vec();
    let mut p = d[..d.len() - 2].to_vec();
    for _ in 0..100_000 {
        p.extend_from_slice(&kopf);
    }
    p.extend_from_slice(&[0xFF, 0xD9]);
    let (_, b) = schnell("leere Scans", || dekodieren(&p)).expect("dekodiert");
    assert_eq!((b[0].w, b[0].h), (soll[0].w, soll[0].h));
    // abgeschnitten (ohne Ende): zeigen, was da ist
    let (_, b) = dekodieren(&d[..d.len() * 3 / 4]).expect("abgeschnitten dekodiert");
    assert_eq!((b[0].w, b[0].h), (soll[0].w, soll[0].h));
}

#[test]
fn jpeg_graustufen_mit_abtastung_2x2() {
    // eine Komponente ist laut Norm nie verschachtelt: die Abtastfaktoren
    // ändern das Blockraster nicht (vorher als 2×2-MCU gelesen → vertauscht)
    let d = bild("bilder/jpg_grau.jpg");
    let (_, soll) = dekodieren(&d).unwrap();
    let o = marker(&d, 0xC0);
    let mut p = d.clone();
    assert_eq!(p[o + 9], 1, "eine Komponente");
    p[o + 11] = 0x22;
    let (_, b) = dekodieren(&p).expect("dekodiert");
    assert_eq!(b[0].px, soll[0].px);
}
