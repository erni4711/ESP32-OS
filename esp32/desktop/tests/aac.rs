//! AAC-Dekoder (`desktop::aac`) und AAC-Dateien (`desktop::aacdatei`) gegen
//! das Original, gegen den Dekoder von Windows und mit kaputten Daten. Die
//! Prüfdaten macht `werkzeuge/test_aac.py`.

use desktop::aac::{Dekoder, PCM_MIN, RATEN, Rahmen, WERTE_JE_RAHMEN, erkennen};
use desktop::aacdatei::AacLeser;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f64::consts::TAU;
use std::io::Cursor;

/// Zählt, was der eigene Faden belegt.
struct Zaehler;
thread_local!(static BELEGT: Cell<usize> = const { Cell::new(0) });

// SAFETY: reicht alles unverändert an `System` weiter.
unsafe impl GlobalAlloc for Zaehler {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let _ = BELEGT.try_with(|b| b.set(b.get().wrapping_add(l.size())));
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let _ = BELEGT.try_with(|b| b.set(b.get().wrapping_sub(l.size())));
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static A: Zaehler = Zaehler;

const STEREO: &[u8] = include_bytes!("daten/aac_stereo.aac");
const MONO: &[u8] = include_bytes!("daten/aac_mono.aac");
const MONO_MP4: &[u8] = include_bytes!("daten/aac_mono.m4a");
const HE: &[u8] = include_bytes!("daten/aac_he.aac");
const ALLES: &[u8] = include_bytes!("daten/aac_alles.aac");
const ALLES_PCM: &[u8] = include_bytes!("daten/aac_alles.pcm");

struct Zufall(u32);

impl Zufall {
    fn n(&mut self, bis: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (u64::from(self.0) * bis as u64 >> 32) as usize
    }
}

/// Alles dekodieren, in Stücken wie das Radio.
fn dekodieren(d: &[u8]) -> (Vec<i16>, Vec<Rahmen>) {
    let (mut k, mut pcm) = (Dekoder::neu(), vec![0; PCM_MIN]);
    let (mut aus, mut rahmen, mut ab, mut runden) = (Vec::new(), Vec::new(), 0, 0);
    while ab < d.len() {
        runden += 1;
        assert!(runden <= d.len() + 1, "kein Fortschritt bei {ab}");
        let ein = &d[ab..d.len().min(ab + 16 * 1024)];
        let (n, r) = k.dekodieren(ein, &mut pcm);
        assert!(n <= ein.len() && (n > 0 || r.is_none()));
        ab += n;
        match r {
            Some(r) => {
                aus.extend_from_slice(&pcm[..WERTE_JE_RAHMEN * r.kanaele]);
                rahmen.push(r);
            }
            None if n == 0 => break,
            None => {}
        }
    }
    (aus, rahmen)
}

/// Ein Kanal als Werte zwischen −1 und 1.
fn kanal(pcm: &[i16], k: usize, kanaele: usize) -> Vec<f64> {
    pcm.iter().skip(k).step_by(kanaele).map(|&v| f64::from(v) / 32768.0).collect()
}

/// Was kodiert wurde (`signal` in `test_aac.py`).
fn original(rate: u32, kanal: usize, n: usize) -> f64 {
    let t = n as f64 / f64::from(rate);
    if t < 1.0 {
        if kanal == 1 { 0.25 * (TAU * 1500.0 * t).sin() } else { 0.4 * (TAU * 1000.0 * t).sin() }
    } else if t < 1.2 {
        0.0
    } else if t < 2.0 {
        let mut x = ((2 * n + kanal) as u32).wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        x ^= x >> 15;
        x = x.wrapping_mul(0x2C1B_3C6D);
        x ^= x >> 12;
        (f64::from(x) / 2f64.powi(31) - 1.0) * 0.2
    } else {
        0.3 * (TAU * 440.0 * t).sin() * (-8.0 * (4.0 * t).fract()).exp()
    }
}

fn pegel(v: &[f64]) -> f64 {
    10.0 * (v.iter().map(|x| x * x).sum::<f64>() / v.len() as f64).max(1e-12).log10()
}

/// Stärke eines Tons (dB, 0 = Sinus mit Ausschlag 1).
fn ton(v: &[f64], rate: u32, hz: f64) -> f64 {
    let w = TAU * hz / f64::from(rate);
    let (s, c) = v.iter().enumerate().fold((0.0, 0.0), |(s, c), (i, x)| (s + x * (w * i as f64).sin(), c + x * (w * i as f64).cos()));
    20.0 * (2.0 * (s * s + c * c).sqrt() / v.len() as f64).max(1e-9).log10()
}

/// Um so viele Werte ist `ist` später als das Original: Die Anschläge am
/// Schluss passen am besten.
fn versatz(ist: &[f64], rate: u32) -> usize {
    let ab = 2 * rate as usize;
    let soll: Vec<f64> = (ab..ab + 4000).map(|n| original(rate, 0, n)).collect();
    let gleich = |v: usize| soll.iter().zip(&ist[ab + v..]).map(|(a, b)| a * b).sum::<f64>();
    (0..4096).max_by(|&a, &b| gleich(a).total_cmp(&gleich(b))).unwrap()
}

/// Tonhöhe, Pegel, Kanaltrennung und Signal-Rausch-Abstand.
#[test]
fn wie_das_original() {
    for (name, d, rate, kanaele, abstand) in [("Stereo", STEREO, 44_100u32, 2, [40.0, 40.0, 20.0]), ("Mono", MONO, 48_000, 1, [40.0, 40.0, 20.0])] {
        let (pcm, rahmen) = dekodieren(d);
        assert!(rahmen.iter().all(|r| r.gut && (r.rate, r.kanaele) == (rate, kanaele)));
        let v = versatz(&kanal(&pcm, 0, kanaele), rate);
        for k in 0..kanaele {
            let ist = kanal(&pcm, k, kanaele);
            let teil = |von: f64, bis: f64| {
                let (a, b) = ((von * f64::from(rate)) as usize, (bis * f64::from(rate)) as usize);
                ((a..b).map(|n| original(rate, k, n)).collect::<Vec<_>>(), ist[a + v..b + v].to_vec())
            };
            let snr = |(soll, ist): &(Vec<f64>, Vec<f64>)| pegel(soll) - pegel(&soll.iter().zip(ist).map(|(a, b)| a - b).collect::<Vec<_>>());
            let (toene, stille, rauschen, schlaege) = (teil(0.1, 0.9), teil(1.08, 1.15), teil(1.25, 1.95), teil(2.05, 2.9));
            let [eigener, fremder] = if k == 0 { [1000.0, 1500.0] } else { [1500.0, 1000.0] };
            let (laut, trennung) = (ton(&toene.1, rate, eigener), ton(&toene.1, rate, eigener) - ton(&toene.1, rate, fremder));
            println!("{name} Kanal {k}: Versatz {v}, Töne {:.1} dB (SNR), {laut:.2} dB laut, Trennung {trennung:.0} dB, Pause {:.0} dB, Rauschen {:.2} dB zu laut, Anschläge {:.1} dB (SNR)", snr(&toene), pegel(&stille.1), pegel(&rauschen.1) - pegel(&rauschen.0), snr(&schlaege));
            assert!(snr(&toene) > abstand[0] && trennung > abstand[1] && snr(&schlaege) > abstand[2]);
            assert!((laut - 20.0 * if k == 0 { 0.4f64 } else { 0.25 }.log10()).abs() < 0.1, "{laut}");
            // (beim Rauschen lässt der Kodierer die höchsten Töne weg)
            assert!(pegel(&stille.1) < -70.0 && (-2.5..0.5).contains(&(pegel(&rauschen.1) - pegel(&rauschen.0))));
        }
    }
}

/// HE-AAC: Es spielt der Kern mit halber Rate. Tempo, Tonhöhe und Pegel
/// stimmen, die Fülldaten (SBR) stören nicht.
#[test]
fn he_aac_mit_dem_kern() {
    let (pcm, rahmen) = dekodieren(HE);
    assert!(rahmen.iter().all(|r| r.gut && (r.rate, r.kanaele) == (24_000, 2)));
    let dauer = pcm.len() as f64 / 2.0 / 24_000.0;
    assert!((3.0..3.2).contains(&dauer), "3 s, nicht 1,5 oder 6: {dauer}");
    for (k, hz, staerke) in [(0, 1000.0, 0.4f64), (1, 1500.0, 0.25)] {
        let v = &kanal(&pcm, k, 2)[4800..21_600];
        println!("HE Kanal {k}: {:.2} dB bei {hz} Hz", ton(v, 24_000, hz));
        assert!((ton(v, 24_000, hz) - 20.0 * staerke.log10()).abs() < 0.5 && ton(v, 24_000, 2500.0 - hz) < -50.0);
    }
    assert!((40..=56).contains(&rahmen.last().unwrap().kbit), "{:?}", rahmen.last());
}

/// Zufällige Rahmen mit allen Verfahren und Fenstern bei acht Raten: wie der
/// Dekoder von Windows (über 48 kHz: ffmpeg), auf eine Stufe genau.
#[test]
fn alle_verfahren_wie_windows() {
    let (pcm, rahmen) = dekodieren(ALLES);
    let soll: Vec<i16> = ALLES_PCM.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    assert!(rahmen.iter().all(|r| r.gut) && pcm.len() == soll.len(), "{} {}", pcm.len(), soll.len());
    let (mut ab, mut alt, mut groesste) = (0, 0, 0);
    for (i, r) in rahmen.iter().enumerate() {
        let n = WERTE_JE_RAHMEN * r.kanaele;
        let ab_hier = ab;
        ab += n;
        let anfang = std::mem::replace(&mut alt, r.rate) != r.rate;
        let weit = pcm[ab_hier..ab].iter().zip(&soll[ab_hier..ab]).map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs()).max().unwrap();
        // (vor dem ersten Rahmen eines Stroms war für Windows nichts)
        if !anfang {
            assert!(weit <= 1, "Rahmen {i} ({} Hz): {weit}", r.rate);
            groesste = groesste.max(weit);
        }
    }
    println!("{} Rahmen, grösste Abweichung {groesste}", rahmen.len());
}

/// Mitten im Strom angefangen und mit Müll dazwischen: Nach dem ersten ganzen
/// Rahmen klingt es wie sonst.
#[test]
fn einstieg_mitten_im_strom() {
    let ganz = dekodieren(STEREO).0;
    for ab in [1, 7, 1000, 20_011] {
        let (pcm, rahmen) = dekodieren(&STEREO[ab..]);
        assert!(rahmen.iter().all(|r| r.gut));
        let hinten = pcm.len() - 2 * PCM_MIN;
        assert!(pcm[pcm.len() - hinten..] == ganz[ganz.len() - hinten..], "ab {ab}");
    }
    let mut d = STEREO[..20_000].to_vec();
    d.extend([0xFF, 0xF1, 0x50, 0x80, 0xFF, 0xFF, 0xFC].repeat(50));
    d.extend(&STEREO[20_000..]);
    let (pcm, rahmen) = dekodieren(&d);
    let schlecht = rahmen.iter().filter(|r| !r.gut).count();
    assert!(schlecht <= 2, "{schlecht}");
    assert!(pcm[pcm.len() - 60_000..] == ganz[ganz.len() - 60_000..]);

    // erkennen: AAC ja, MP3 und Müll nein
    assert_eq!(erkennen(&STEREO[500..16_000]).map(|e| e.0), Some(44_100));
    assert!(erkennen(&HE[..8192]).is_some());
    assert_eq!(erkennen(include_bytes!("daten/Testton 1.mp3")), None);
    assert_eq!(erkennen(&[0xFF; 4096]), None);
}

fn rahmen_von(d: &[u8]) -> Vec<&[u8]> {
    let (mut v, mut i) = (Vec::new(), 0);
    while i < d.len() {
        let n = usize::from(d[i + 3] & 3) << 11 | usize::from(d[i + 4]) << 3 | usize::from(d[i + 5]) >> 5;
        v.push(&d[i..i + n]);
        i += n;
    }
    v
}

/// Mehrere Blöcke in einem ADTS-Rahmen und Prüfsummen, alle Mischungen.
#[test]
fn bloecke_und_pruefsummen() {
    let ganz = dekodieren(STEREO).0;
    for bloecke in 1..=4usize {
        for pruefsumme in [false, true] {
            let mut d = Vec::new();
            for g in rahmen_von(STEREO)[..64].chunks(bloecke) {
                let mut daten = Vec::new();
                if pruefsumme {
                    daten.extend(vec![0; 2 * bloecke]);
                }
                for r in g {
                    daten.extend(&r[7..]);
                    if pruefsumme && bloecke > 1 {
                        daten.extend([0; 2]);
                    }
                }
                let n = daten.len() + 7;
                d.extend([0xFF, 0xF1 & !u8::from(pruefsumme), 0x50, 0x80 | (n >> 11) as u8, (n >> 3) as u8, (n << 5) as u8 | 31, 0xFC | (bloecke - 1) as u8]);
                d.extend(daten);
            }
            let (pcm, rahmen) = dekodieren(&d);
            assert!(rahmen.len() == 64 && rahmen.iter().all(|r| r.gut), "{bloecke} {pruefsumme}");
            assert!(pcm[..] == ganz[..pcm.len()], "{bloecke} {pruefsumme}");
        }
    }
}

/// Abgeschnitten, verdreht, zufällig: kein Absturz, immer Fortschritt, und
/// danach spielt es wieder.
#[test]
fn kaputte_daten() {
    let mut z = Zufall(1);
    let ganz = dekodieren(STEREO).0;
    for quelle in [STEREO, HE, ALLES, MONO] {
        for n in 0..300 {
            let laenge = if n % 3 == 0 { z.n(quelle.len()) } else { quelle.len().min(12_000) };
            let mut d = quelle[..laenge].to_vec();
            for _ in 0..[1, 10, 200][n % 3] {
                if laenge > 0 {
                    d[z.n(laenge)] ^= 1 << z.n(8);
                }
            }
            dekodieren(&d);
        }
    }
    for n in 0..200 {
        // zufälliger Inhalt hinter richtigen Köpfen
        let mut d = Vec::new();
        for _ in 0..20 {
            let n = 8 + z.n(1500);
            d.extend([0xFF, 0xF1, 1 << 6 | 3 << 2, 0x80 | (n >> 11) as u8, (n >> 3) as u8, (n << 5) as u8 | 31, 0xFC]);
            d.extend((7..n).map(|_| z.n(256) as u8));
        }
        if n % 2 == 0 {
            d.iter_mut().for_each(|b| *b = z.n(256) as u8);
        }
        d.extend(STEREO);
        let (pcm, rahmen) = dekodieren(&d);
        assert!(rahmen.last().is_some_and(|r| r.gut));
        assert!(pcm[pcm.len() - 100_000..] == ganz[ganz.len() - 100_000..], "{n}: danach wie immer");
    }
}

/// Ein kaputter Rahmen klingt aus und hält das Tempo.
#[test]
fn kaputter_rahmen_ist_kurz_still() {
    let ganz = dekodieren(STEREO).0;
    let mut d = STEREO.to_vec();
    let ab = rahmen_von(STEREO)[..20].iter().map(|r| r.len()).sum::<usize>();
    // Vorhersage gibt es in AAC-LC nicht
    d[ab + 7..ab + 60].fill(0xFF);
    let (pcm, rahmen) = dekodieren(&d);
    assert_eq!(rahmen.iter().enumerate().filter(|r| !r.1.gut).map(|r| r.0).collect::<Vec<_>>(), [20]);
    assert_eq!(pcm.len(), ganz.len());
    let w = |i: usize| i * 2 * WERTE_JE_RAHMEN;
    assert!(pcm[..w(20)] == ganz[..w(20)] && pcm[w(22)..] == ganz[w(22)..]);
    assert!(pcm[w(21) - 20..w(21)].iter().all(|v| v.abs() < 700) && pcm[w(21) - 2..w(21)].iter().all(|v| v.abs() < 60), "ausgeklungen");
}

/// Kasten einer MP4-Datei.
fn kasten(typ: &str, inhalt: &[&[u8]]) -> Vec<u8> {
    let inhalt = inhalt.concat();
    [&(inhalt.len() as u32 + 8).to_be_bytes()[..], typ.as_bytes(), &inhalt].concat()
}

fn tabelle(typ: &str, vorn: &[u32], werte: &[u32]) -> Vec<u8> {
    let zahlen: Vec<u8> = [0].iter().chain(vorn).chain(werte).flat_map(|v| v.to_be_bytes()).collect();
    kasten(typ, &[&zahlen])
}

/// MP4 aus den Rahmen von [`STEREO`]: Blöcke mit abwechselnd vielen Rahmen,
/// dazwischen fremde Daten, davor eine Spur ohne Ton.
fn mp4(breit: bool, vorn: bool, je_block: &[usize]) -> Vec<u8> {
    let rahmen: Vec<&[u8]> = rahmen_von(STEREO).iter().map(|r| &r[7..]).collect();
    let (mut daten, mut stellen, mut aufteilung, mut i, mut nr) = (Vec::new(), Vec::new(), Vec::new(), 0, 0);
    while i < rahmen.len() {
        let n = je_block[nr % je_block.len()].min(rahmen.len() - i);
        daten.extend([0xAA; 100]);
        stellen.push(daten.len());
        daten.extend(rahmen[i..i + n].concat());
        nr += 1;
        if aufteilung.chunks(3).last().is_none_or(|a: &[u32]| a[1] != n as u32) {
            aufteilung.extend([nr as u32, n as u32, 1]);
        }
        i += n;
    }
    let esds = [&[0u8; 4][..], &[3, 0x80, 0x80, 0x80, 34, 0, 0, 0, 4, 0x80, 0x80, 0x80, 20, 0x40], &[0; 12], &[5, 0x80, 0x80, 0x80, 2, 0x12, 0x10, 6, 1, 2]].concat();
    let moov = |ab: usize| {
        let stellen: Vec<u32> = stellen.iter().flat_map(|s| if breit { vec![0, (ab + s) as u32] } else { vec![(ab + s) as u32] }).collect();
        let n = stellen.len() as u32 / if breit { 2 } else { 1 };
        let groessen: Vec<u32> = rahmen.iter().map(|r| r.len() as u32).collect();
        let stsd = kasten("stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1], &kasten("mp4a", &[&[0; 28], &kasten("esds", &[&esds])])]);
        let stbl = kasten(
            "stbl",
            &[&stsd, &tabelle("stts", &[1], &[groessen.len() as u32, 1024]), &tabelle("stsc", &[aufteilung.len() as u32 / 3], &aufteilung), &tabelle("stsz", &[0, groessen.len() as u32], &groessen), &tabelle(if breit { "co64" } else { "stco" }, &[n], &stellen)],
        );
        let bild = kasten("trak", &[&kasten("mdia", &[&kasten("minf", &[&kasten("stbl", &[&kasten("stsd", &[&[0; 8], &kasten("jpeg", &[&[0; 70]])])])])])]);
        kasten("moov", &[&bild, &kasten("trak", &[&kasten("mdia", &[&kasten("minf", &[&stbl])])])])
    };
    let ftyp = kasten("ftyp", &[b"M4A \0\0\0\0"]);
    let mdat = kasten("mdat", &[&daten]);
    if vorn {
        let ab = ftyp.len() + moov(0).len() + 8;
        [ftyp, moov(ab), mdat].concat()
    } else {
        let ab = ftyp.len() + 8;
        [ftyp, mdat, moov(ab)].concat()
    }
}

fn lesen<R: std::io::Read + std::io::Seek>(l: &mut AacLeser<R>) -> Vec<i16> {
    let (mut aus, mut pcm) = (Vec::new(), vec![0; PCM_MIN]);
    loop {
        match l.lesen(&mut pcm) {
            0 => return aus,
            n => aus.extend_from_slice(&pcm[..n]),
        }
        assert!(aus.len() < 100_000_000, "kein Ende");
    }
}

fn oeffnen(d: &[u8]) -> Result<AacLeser<Cursor<&[u8]>>, String> {
    AacLeser::neu(Cursor::new(d), d.len() as u64)
}

/// Dateien: ADTS, eine echte M4A-Datei und gebaute mit allen Spielarten der
/// Tabellen; Länge und Spulen.
#[test]
fn dateien() {
    let ganz = dekodieren(STEREO).0;
    let mono: Vec<i16> = dekodieren(MONO).0.iter().flat_map(|&v| [v, v]).collect();
    let mit_id3 = [b"ID3\x04\0\0\0\0\x01\0".as_slice(), &[0xFF; 128], STEREO].concat();
    let gebaut = [mp4(false, true, &[5]), mp4(true, false, &[1, 20, 20, 3]), mp4(false, false, &[200])];
    for (name, d, soll, rate) in [("ADTS", STEREO, &ganz, 44_100), ("ID3", &mit_id3, &ganz, 44_100), ("M4A", MONO_MP4, &mono, 48_000), ("vorn", &gebaut[0], &ganz, 44_100), ("64 Bit", &gebaut[1], &ganz, 44_100), ("ein Block", &gebaut[2], &ganz, 44_100)] {
        let mut l = oeffnen(d).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(l.rate == rate && (2..=3).contains(&l.sekunden), "{name}: {} Hz, {} s", l.rate, l.sekunden);
        assert!(lesen(&mut l) == *soll, "{name}");
        for sek in [2, 0, 1] {
            l.springen(sek).unwrap();
            let rest = lesen(&mut l);
            let erwartet = soll.len() - (sek * rate) as usize / WERTE_JE_RAHMEN * PCM_MIN;
            // ADTS nur ungefähr: die Stelle ist geschätzt
            let spiel = if matches!(name, "ADTS" | "ID3") { 8 * PCM_MIN } else { 0 };
            assert!(rest.len().abs_diff(erwartet) <= spiel, "{name} ab {sek} s: {} statt {erwartet}", rest.len());
            // (Rauschersatz klingt jedes Mal ein wenig anders)
            let gleich = rest.len() - 2 * PCM_MIN;
            let (a, b) = (kanal(&rest[rest.len() - gleich..], 0, 2), kanal(&soll[soll.len() - gleich..], 0, 2));
            let anders: Vec<f64> = a.iter().zip(&b).map(|(a, b)| a - b).collect();
            assert!(pegel(&b) - pegel(&anders) > 10.0, "{name} ab {sek} s: {:.1} dB", pegel(&b) - pegel(&anders));
        }
    }
    assert!(oeffnen(b"").is_err() && oeffnen(include_bytes!("daten/Testton 1.mp3")).is_err() && oeffnen(&mp4(false, true, &[5])[..200]).is_err());
}

/// Was hier nicht spielt, sagt das gleich beim Öffnen und spielt nicht die
/// ganze Länge über Stille: Ton mit sechs Kanälen, und Dateien, deren Ton in
/// lauter eigenen Stücken steht (dann sind die Tabellen leer).
#[test]
fn sagt_was_nicht_geht() {
    let gebaut = mp4(false, true, &[5]);
    let mit = |was: &[u8], ab: usize, neu: &[u8]| {
        let mut d = gebaut.clone();
        let i = d.windows(was.len()).position(|w| w == was).unwrap() + ab;
        d[i..i + neu.len()].copy_from_slice(neu);
        d
    };
    assert!(oeffnen(&gebaut).is_ok());
    assert!(oeffnen(&mit(&[0x80, 2, 0x12, 0x10], 3, &[0x30])).is_err(), "sechs Kanäle (MP4)");
    for t in ["stsz", "stsc", "stco"] {
        assert!(oeffnen(&mit(t.as_bytes(), if t == "stsz" { 12 } else { 8 }, &[0; 4])).is_err(), "{t} leer");
    }
    let mut d = STEREO.to_vec();
    let laengen: Vec<usize> = rahmen_von(STEREO).iter().map(|r| r.len()).collect();
    let mut i = 0;
    for l in laengen {
        (d[i + 2], d[i + 3]) = (d[i + 2] | 1, d[i + 3] & 0x3F | 0x80);
        i += l;
    }
    assert!(oeffnen(&d).is_err() && oeffnen(STEREO).is_ok(), "sechs Kanäle (ADTS)");
}

/// Kaputte Dateien enden oder melden sich, sie stürzen nicht ab.
#[test]
fn kaputte_dateien() {
    let mut z = Zufall(9);
    let gebaut = mp4(true, true, &[1, 20, 3]);
    let tabellen = gebaut.windows(4).position(|w| w == b"mdat").unwrap();
    for n in 0..3000 {
        let mut d = if n % 2 == 0 { gebaut.clone() } else { MONO_MP4.to_vec() };
        let (von, bis) = if n % 2 == 0 { (0, tabellen) } else { (d.len() - 1200, d.len()) };
        for _ in 0..1 + n % 7 {
            let i = von + z.n(bis - von);
            let wert = [z.n(256) as u8, 0, 0xFF, d[i] ^ 0x80][z.n(4)];
            d[i..bis.min(i + [1, 1, 4, 8][z.n(4)])].fill(wert);
        }
        if n % 5 == 0 {
            d.truncate(z.n(d.len()));
        }
        if let Ok(mut l) = oeffnen(&d) {
            let mut pcm = vec![0; PCM_MIN];
            for i in 0..40 {
                if i % 10 == 9 {
                    let _ = l.springen(z.n(5) as u32);
                }
                l.lesen(&mut pcm);
            }
        }
    }
}

/// Speicher je Strom, und wie lange eine Sekunde Ton am PC dauert.
#[test]
fn speicher_und_zeit() {
    let vorher = BELEGT.get();
    let k = Dekoder::neu();
    let belegt = BELEGT.get().wrapping_sub(vorher);
    drop(k);
    println!("Dekoder: {belegt} Bytes im Heap");
    assert!(belegt < 41_000, "{belegt}");
    for (name, d) in [("Stereo 44,1 kHz", STEREO), ("Mono 48 kHz", MONO), ("HE-AAC", HE)] {
        let t = std::time::Instant::now();
        let r = dekodieren(d).1;
        let sekunden = (r.len() * WERTE_JE_RAHMEN) as f64 / f64::from(r[0].rate);
        println!("{name}: {:.2} ms je Sekunde Ton", t.elapsed().as_secs_f64() * 1000.0 / sekunden);
    }
    assert_eq!(RATEN.len(), 13);
}
