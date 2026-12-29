//! Das Kreuz des Browsers wirkt sofort, auch während er eine grosse Seite
//! liest, ihre Stile umschreibt, ihre Kästen baut oder sie anordnet (am
//! Guition dauert das bis 1,1 s am Stück, und so lange blieb das Fenster
//! stehen).
#![cfg(target_pointer_width = "32")]
use kern::{KernAlloc, Plattform, bereichspool as pool, sys};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static GERAET: Plattform = Plattform {
    bereich_holen: |n| pool::bereich_holen(n).map_or(core::ptr::null_mut(), |a| a as *mut u8),
    bereich_frei: |p, n| assert!(pool::bereich_frei(p as usize, n)),
    ..kern::PC
};

fn fenster() -> Option<usize> {
    let pid = kern::liste().into_iter().find(|p| p.name == "browser")?.pid;
    sys::fenster_liste().into_iter().find(|f| f.pid == pid).map(|f| f.slot)
}

fn belegt() -> usize {
    kern::liste().iter().find(|p| p.name == "browser").map_or(0, |p| p.heap_belegt)
}

fn bis(was: &str, sekunden: u64, mut f: impl FnMut() -> bool) -> Duration {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(sekunden), "{was}");
        std::thread::sleep(Duration::from_millis(1));
    }
    t.elapsed()
}

#[test]
fn kreuz_wirkt_waehrend_der_arbeit() {
    let ordner = std::env::temp_dir().join("browser_kreuz");
    // Die C-Laufzeit kennt nur die Umgebung vom Programmstart
    if std::env::var_os("NETSURF_RES1").is_none() {
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        let q = std::env::var("NETSURF_QUELLEN").unwrap_or_else(|_| r"C:\ns\3.11".into());
        let ohne_lw = |p: String| p.replace('\\', "/").split_once(':').map_or(p.clone(), |(_, rest)| rest.to_string());
        let aus = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--nocapture")
            .env("NETSURF_RES1", ohne_lw(format!("{q}/erzeugt/res")))
            .env("NETSURF_RES2", ohne_lw(format!("{q}/netsurf/frontends/framebuffer/res")))
            .env("NETSURF_RES3", ohne_lw(format!("{}/../netsurf/res", env!("CARGO_MANIFEST_DIR"))))
            .env("NS_DATEN_ORDNER", ohne_lw(ordner.to_string_lossy().into()))
            .env("NS_BREMSE", "1")
            .status()
            .unwrap();
        assert!(aus.success(), "im zweiten Start gescheitert (siehe oben)");
        let _ = std::fs::remove_dir_all(&ordner);
        return;
    }
    let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = s.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let text: String = (0..600).map(|i| format!("<p>Absatz {i} mit <b>etwas</b> Text und <a href='/{i}'>Link</a></p>\n")).collect();
        let seite = format!("<html><head><title>Lang</title><link rel=stylesheet href='/stil'></head><body>{text}</body></html>");
        let regeln: String = (0..1500).map(|i| format!(".k{i} p, .k{i} > a:hover {{ color: var(--f{}); margin: calc(2px + {i}px) var(--rand) }}\n", i % 50)).collect();
        let farben: String = (0..50).map(|i| format!("--f{i}: #0{}{};", i % 10, i / 10)).collect();
        let stil = format!("{regeln}:root {{ --rand: 3px; {farben} }}\n");
        for mut c in s.incoming().flatten() {
            let mut b = [0; 2048];
            let n = c.read(&mut b).unwrap_or(0);
            let (kopf, art, inhalt) = match &b[..n] {
                w if w.starts_with(b"GET /seite") => ("200 OK", "html", &seite[..]),
                w if w.starts_with(b"GET /stil") => ("200 OK", "css", &stil[..]),
                _ => ("404 Not Found", "html", ""),
            };
            let _ = write!(c, "HTTP/1.0 {kopf}\r\nContent-Type: text/{art}\r\nContent-Length: {}\r\n\r\n{inhalt}", inhalt.len());
        }
    });
    kern::init(&GERAET, desktop::PROGRAMME);
    let speicher = Vec::leak(vec![0u8; 15_804 << 10]);
    pool::anlegen(speicher.as_ptr() as usize, speicher.len());
    let leer = pool::stand().unwrap();
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    let (mut alle, mut arbeit) = (Vec::new(), Duration::ZERO);
    // Der erste Durchgang misst, wie lange die Seite braucht; das Anordnen
    // liegt am Schluss davon, dort tippen die nächsten 16, die übrigen davor
    let mut dauer = Duration::ZERO;
    for i in 0..25u32 {
        assert!(kern::datei::starten("/sys/browser", &format!("http://127.0.0.1:{port}/seite")) > 0);
        bis("Fenster da", 20, || fenster().is_some());
        if i == 0 {
            let (t, mut zuletzt, mut seit) = (Instant::now(), 0, Instant::now());
            bis("Seite geladen", 90, || {
                let jetzt = belegt();
                if jetzt != zuletzt {
                    (zuletzt, seit) = (jetzt, Instant::now());
                }
                jetzt > 3 << 20 && seit.elapsed() > Duration::from_millis(1500)
            });
            dauer = seit - t;
            println!("Seite fertig nach {dauer:?}");
        } else {
            std::thread::sleep(dauer * if i < 17 { 16 + i } else { 2 * (i - 17) + 1 } / 32);
        }
        kern::fenster::knopf_druecken_in(fenster().expect("noch offen"), 1);
        let weg = bis("Fenster weg", 20, || fenster().is_none());
        let ende = bis("Browser zu Ende", 30, || kern::liste().iter().all(|p| p.name != "browser"));
        println!("Kreuz {i}: Fenster weg nach {weg:?}, Programm nach weiteren {ende:?}");
        alle.push(weg);
        arbeit = arbeit.max(weg + ende);
        kern::nachher::fertig();
        bis("alles wieder frei", 5, || pool::stand().unwrap() == leer);
    }
    assert!(kern::neue_abstuerze().is_empty());
    assert!(arbeit > Duration::from_millis(400), "kein Tipp fiel in lange Arbeit, der Test prüft nichts ({arbeit:?})");
    let laengste = alle.iter().max().unwrap();
    assert!(*laengste < Duration::from_millis(200), "das Fenster blieb {laengste:?} stehen");
}
