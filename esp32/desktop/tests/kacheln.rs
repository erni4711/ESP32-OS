//! H5: Die Ausgabe in Kacheln zeigt in jedem Massstab genau dasselbe wie das
//! ganze Bild – auch mitten in Übergängen, für jeden der drei Bildspeicher.
use kern::KernAlloc;
use kern::grafik::Puffer;
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::Mass;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Drei Bildspeicher im Wechsel, wie am Board (nur nicht gedreht).
struct Anzeige {
    schirm: Kachelschirm<3>,
    fb: Vec<Puffer>,
    kachel: Puffer,
    gezeigt: usize,
    /// Stücke, deren Grund aus einem einzigen Bild kam
    mit_grund: usize,
    /// … und über denen gleichmässig ein zweites lag (Übergänge)
    mit_schleier: usize,
    /// … oder durch die eine Fensterkante lief
    mit_kante: usize,
    /// … und die gerade war
    direkt: usize,
    zweite: Vec<u16>,
    /// im Leerlauf nachgezogen
    nachgezogen: usize,
    /// Stücke je ganzem Bild
    stuecke: Vec<usize>,
}

impl Anzeige {
    fn neu() -> Anzeige {
        let bild = || Puffer::fuer_display(640, kern::fenster::hoehe() as usize, 0);
        let (kw, kh) = kachel();
        Anzeige { schirm: Kachelschirm::default(), fb: vec![bild(), bild(), bild()], kachel: Puffer::fuer_display(kw as usize, kh as usize, 0), gezeigt: 0, mit_grund: 0, mit_schleier: 0, mit_kante: 0, direkt: 0, zweite: Puffer::fuer_display(kw as usize, kh as usize, 0).px, nachgezogen: 0, stuecke: Vec::new() }
    }

    fn schritt(&mut self) -> Option<bool> {
        let ziel = (self.gezeigt + 1) % 3;
        let (kachel, fb, gezeigt, mit_grund) = (&mut self.kachel, &mut self.fb, self.gezeigt, &mut self.mit_grund);
        let (zweite, mit_schleier, mit_kante, direkt, stuecke) = (&mut self.zweite, &mut self.mit_schleier, &mut self.mit_kante, &mut self.direkt, &mut self.stuecke);
        let (kw, kh) = kern::kacheln::kachel();
        let mut gehalten = false;
        let neu = self.schirm.aktualisieren(ziel, &mut |a| {
            let m = kachel.mass;
            for r in a.halten {
                gehalten = true;
                let g = m.clip(*r);
                let gw = fb[0].gw();
                for y in g.y0..g.y1 {
                    let (von, bis) = (y as usize * gw + g.x0 as usize, y as usize * gw + g.x1 as usize);
                    let zeile = fb[gezeigt].px[von..bis].to_vec();
                    fb[ziel].px[von..bis].copy_from_slice(&zeile);
                }
            }
            // (ein ganzes Bild am Waveshare: je Stück mehr rund 70 µs)
            if (0..a.anzahl()).map(|i| a.stueck(i).flaeche()).sum::<i64>() > 200_000 {
                stuecke.push(a.anzahl());
            }
            for (i, r) in (0..a.anzahl()).map(|i| (i, a.stueck(i))) {
                assert!((r.x0 % 4 == 0 || kw < 64) && r.y0 % 4 == 0 && r.x1 - r.x0 <= kw && r.y1 - r.y0 <= kh, "Stück {r:?}");
                kachel.px.fill(0xF81F);
                let g = m.clip(r);
                // wie am Board: den Grund am Stück kopieren (dort die DMA),
                // darüber zeichnen, was noch fehlt
                let kachel_breit = kachel.gw();
                let holen = |q: kern::fenster::Grund, ziel: &mut [u16], kb: usize| {
                    let ((zx, zy), (b, h)) = (q.nach, q.masse);
                    assert!(q.x + b <= q.b && q.y + h <= q.h && (kb != kachel_breit || zx + b <= (g.x1 - g.x0) as usize && zy + h <= (g.y1 - g.y0) as usize), "{q:?} in {r:?}");
                    for y in 0..h {
                        // SAFETY: Das Stück liegt im Bild, das der Auftrag gesperrt hält.
                        let zeile = unsafe { std::slice::from_raw_parts(q.px.add(q.reihe(y) * q.b + q.x), b) };
                        ziel[(zy + y) * kb + zx..][..b].copy_from_slice(zeile);
                    }
                };
                let grund = a.grund(i);
                if let Some(q) = grund {
                    *mit_grund += 1;
                    holen(q, &mut kachel.px, kachel_breit);
                }
                zweite.fill(0x07E0);
                // (kleine zweite Bilder holt am Board die CPU selbst)
                use kern::fenster::Schleier;
                let gross = |q: &kern::fenster::Grund| q.masse.0 * q.masse.1 >= kern::kacheln::SCHLEIER_AB;
                let schleier = a.schleier(i).filter(|(s, q)| matches!(s, Schleier::Direkt(_)) || gross(q)).map(|(s, q)| {
                    *match s {
                        Schleier::Kante(_) => &mut *mit_kante,
                        Schleier::Direkt(_) => &mut *direkt,
                        _ => &mut *mit_schleier,
                    } += 1;
                    if matches!(s, Schleier::Direkt(_)) {
                        // (nie über den Grund: Beide kommen am Board zugleich)
                        let g = grund.expect("Grund");
                        let kasten = |q: &kern::fenster::Grund| kern::grafik::Clip { x0: q.nach.0 as i32, y0: q.nach.1 as i32, x1: (q.nach.0 + q.masse.0) as i32, y1: (q.nach.1 + q.masse.1) as i32 };
                        assert!(kasten(&g).schnitt(kasten(&q)).leer(), "{g:?} und {q:?}");
                        holen(q, &mut kachel.px, kachel_breit);
                    } else {
                        holen(q, zweite, s.zeile(&q, kachel_breit));
                    }
                    (s, &zweite[..s.punkte(&q, kachel_breit)])
                });
                a.zeichnen_ueber(i, kachel, grund.is_some(), schleier);
                let (gw, kw, b) = (fb[ziel].gw(), kachel.gw(), (g.x1 - g.x0) as usize);
                for y in 0..(g.y1 - g.y0) as usize {
                    let von = (g.y0 as usize + y) * gw + g.x0 as usize;
                    fb[ziel].px[von..von + b].copy_from_slice(&kachel.px[y * kw..y * kw + b]);
                }
            }
        });
        if neu {
            self.gezeigt = ziel;
        } else {
            // Leerlauf: die beiden anderen Bildspeicher nachziehen
            for n in 1..3 {
                let ziel = (self.gezeigt + n) % 3;
                let stuecke = self.schirm.nachziehen(ziel, self.gezeigt, 40_000).to_vec();
                for r in &stuecke {
                    let g = self.kachel.mass.clip(*r);
                    let gw = self.fb[0].gw();
                    for y in g.y0..g.y1 {
                        let von = y as usize * gw + g.x0 as usize;
                        let zeile = self.fb[self.gezeigt].px[von..von + (g.x1 - g.x0) as usize].to_vec();
                        self.fb[ziel].px[von..von + zeile.len()].copy_from_slice(&zeile);
                    }
                }
                if !stuecke.is_empty() {
                    self.nachgezogen += 1;
                    break;
                }
            }
        }
        neu.then_some(gehalten)
    }
}

#[test]
fn kacheln_zeigen_das_ganze_bild() {
    let m = match std::env::var("KACHEL_MASS").as_deref() {
        Ok("8") => Mass::ZWEI,
        Ok("4") => Mass::EINS,
        _ => Mass::FUENF_VIERTEL,
    };
    let wurzel = std::env::temp_dir().join(format!("esp32os_kacheln_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nstyle=0\nwidgets=15\nmotion=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::mass::display_setzen(m);
    kern::fenster::bildschirm(640, if m == Mass::FUENF_VIERTEL { 384 } else { 360 });
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    let _ = desktop::konfig::stil_setzen(0);
    let mut a = Anzeige::neu();
    let mut voll = Puffer::fuer_display(640, kern::fenster::hoehe() as usize, 0);
    let (mut verglichen, mut gepackt, mut bilder, mut gezogen, mut beim_ziehen) = (0, 0, 0, 0usize, Vec::new());
    let beginn = Instant::now();
    // („-“ beendet, „_“ in die Leiste, „+“ zurück nach vorn, „*“ tippt eine
    // Seite an, „x“ tippt auf Schliessen)
    let ablauf: [(u64, &str); 16] = [
        (1500, "rechner"),
        (2500, "uhr"),
        (3500, "@menu"),
        (4500, "-@menu"),
        (5000, "einstellungen"),
        (6500, "kalender"),
        (7500, "-einstellungen"),
        (8200, "-uhr"),
        (8800, "@schnell"),
        (9800, "-@schnell"),
        (10400, "_kalender"),
        (11000, "+kalender"),
        (11800, "+rechner"),
        (12400, "+kalender"),
        (13000, "*kalender"),
        (13600, "xkalender"),
    ];
    let mut naechster = 0;
    let fenster = |name: &str| {
        let pid = kern::liste().iter().find(|p| p.name == name).map(|p| p.pid);
        kern::sys::fenster_liste().into_iter().find(|f| Some(f.pid) == pid && f.ebene == 0)
    };
    let tippen = |name: &str, schliessen: bool| {
        let (Some(f), true) = (fenster(name), true) else { return };
        let Some((x, y)) = kern::fenster::mit_welt(|w| {
            let f = w.slots[f.slot].as_ref()?.fenster.as_ref()?;
            let k = f.knoepfe.iter().find(|k| if schliessen { k.system && k.id == 1 } else { !k.system && !k.kein_rahmen })?;
            Some((f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))
        }) else {
            panic!("{name}: kein Knopf");
        };
        [0, 1, 0].into_iter().for_each(|t| kern::sys::eingabe::maus(x, y, t));
    };
    while beginn.elapsed() < Duration::from_secs(15) {
        if let Some(&(t, name)) = ablauf.get(naechster)
            && beginn.elapsed() >= Duration::from_millis(t)
        {
            naechster += 1;
            match (name.as_bytes()[0], &name[1..]) {
                (b'-', n) => kern::liste().iter().filter(|p| p.name == n).for_each(|p| {
                    kern::beende(p.pid);
                }),
                (b'_', n) => drop(fenster(n).map(|f| kern::sys::minimieren(0, f.slot as u32))),
                (b'+', n) => drop(fenster(n).map(|f| kern::sys::minimieren(2, f.slot as u32))),
                (b'*', n) => tippen(n, false),
                (b'x', n) => tippen(n, true),
                _ => {
                    let _ = kern::starte_name(name);
                }
            }
        }
        // zwischendurch zieht jemand das oberste Programmfenster umher
        let t = beginn.elapsed().as_millis() as u64;
        if (3000..3450).contains(&t) || (5800..6450).contains(&t) {
            if gezogen == 0 {
                a.stuecke.clear();
            }
            gezogen += 1;
            beim_ziehen.append(&mut a.stuecke);
            if let Some(f) = kern::sys::fenster_liste().iter().rev().find(|f| f.ebene == 0 && !f.titel.starts_with('@')) {
                kern::sys::eingabe::verschieben(f.slot, [7, -3, 1, -5][gezogen % 4], [-1, 5, -3, 2][gezogen % 4]);
            }
        }
        // Von da an liegt das Bild des Schreibtischs gepackt, wie neben dem
        // Browser: beim Ziehen, Schliessen und in der Schnelleinstellung
        if (5500..9500).contains(&t) || t > 13_000 {
            kern::ablegen::ablegen(false);
        }
        if a.schritt() == Some(false) {
            bilder += 1;
            // KACHEL_BILDER=<Ordner>: jedes Bild zum Ansehen (Übergänge)
            if let Ok(ordner) = std::env::var("KACHEL_BILDER") {
                let fb = &a.fb[a.gezeigt];
                let px: Vec<u32> = fb.px.iter().map(|&p| kern::grafik::von565(p)).collect();
                desktop::bild_schreiben(&std::path::Path::new(&ordner).join(format!("{:05}.png", beginn.elapsed().as_millis())), &spatz::image::encode_png(fb.gw(), fb.gh(), &px));
            }
            // nur vergleichen, wenn seither niemand gezeichnet hat (auch
            // mitten in einem Übergang: er läuft erst mit `schritt` weiter)
            // Wer ausserhalb von 12.1/12.2 malt, meldet es bis zu 60 ms später:
            // Dann gilt der Vergleich nicht
            let gleich = |a: &Anzeige, voll: &Puffer| a.fb[a.gezeigt].px == voll.px;
            if kern::sys::mitlesen(&mut voll, None) == Some(a.schirm.stand)
                && (gleich(&a, &voll) || {
                    std::thread::sleep(Duration::from_millis(80));
                    kern::sys::mitlesen(&mut voll, None) == Some(a.schirm.stand)
                })
            {
                let fb = &a.fb[a.gezeigt];
                let anders: Vec<(usize, usize)> = (0..fb.px.len()).filter(|&i| fb.px[i] != voll.px[i]).map(|i| (i % fb.gw(), i / fb.gw())).collect();
                if !anders.is_empty() {
                    let (x, y) = (anders.iter().map(|p| p.0), anders.iter().map(|p| p.1));
                    let (x0, x1, y0, y1) = (x.clone().min(), x.max(), y.clone().min(), y.max());
                    kern::sys::fenster_liste().iter().for_each(|f| println!("  {} {:?} aktiv {}", f.titel, kern::fenster::mit_welt(|w| w.fenster_rechteck(f.slot)), f.aktiv));
                    panic!("Bild {bilder} ({:?}): {} Gerätepunkte anders, {x0:?}–{x1:?}, {y0:?}–{y1:?}", beginn.elapsed(), anders.len());
                }
                verglichen += 1;
                gepackt += usize::from(kern::fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.fenster.as_ref().is_some_and(|f| f.abgelegt()))));
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    beim_ziehen.sort_unstable();
    println!("{bilder} Bilder, {} im Leerlauf nachgezogen, {verglichen} verglichen ({gepackt} über dem abgelegten Schreibtisch), {} Stücke mit fertigem Grund, {} mit Schleier, {} mit Kante, {} mit gerader, {} Stücke je ganzem Bild beim Ziehen, Massstab {m:?}", a.nachgezogen, a.mit_grund, a.mit_schleier, a.mit_kante, a.direkt, beim_ziehen.get(beim_ziehen.len() / 2).unwrap_or(&0));
    assert!(a.mit_grund > 200 && a.mit_schleier > 100 && a.mit_kante + a.direkt > 200 && (a.direkt > 100 || m == Mass::FUENF_VIERTEL) && a.nachgezogen > 10);
    assert!(verglichen > 20 && gepackt > 5, "nur {verglichen} von {bilder} Bildern verglichen, {gepackt} über dem abgelegten Schreibtisch");
}
