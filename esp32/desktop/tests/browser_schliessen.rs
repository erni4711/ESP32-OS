//! Schliesst man den Browser, ist er gleich weg; Verlauf und Cookies sichert
//! danach das System. (Waveshare 28.12.: Das dauert 3 bis 4 s, und so lange
//! hielt er bis 7 MB fest. Das Startmenü kam erst danach.) Öffnet man ihn
//! währenddessen wieder, kennt er den neuen Stand trotzdem.
#![cfg(target_pointer_width = "32")]
use kern::{KernAlloc, Plattform, bereichspool as pool, sys};
use std::io::{Read, Write};
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Der Speicher der Programme liegt am Stück, wie am Waveshare.
static GERAET: Plattform = Plattform {
    bereich_holen: |n| pool::bereich_holen(n).map_or(core::ptr::null_mut(), |a| a as *mut u8),
    bereich_frei: |p, n| assert!(pool::bereich_frei(p as usize, n)),
    ..kern::PC
};

fn browser() -> Option<kern::ProzessInfo> {
    kern::liste().into_iter().find(|p| p.name == "browser")
}

fn bis(was: &str, sekunden: u64, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(sekunden), "{was}: {:?}", browser());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Im Browser `seite` öffnen, warten, bis sie steht (dann kommt sie in den
/// Verlauf), und schliessen. Danach braucht der Flash 4 s je Datei.
fn einmal(port: u16, seite: &str) {
    assert!(kern::datei::starten("/sys/browser", &format!("http://127.0.0.1:{port}{seite}")) > 0);
    // ganz da: rund 6 MB, und eine Sekunde lang kommt nichts mehr dazu
    let (mut zuletzt, mut seit) = (0, Instant::now());
    bis("Seite geladen", 90, || {
        let jetzt = browser().map_or(0, |p| p.heap_belegt);
        if jetzt != zuletzt {
            (zuletzt, seit) = (jetzt, Instant::now());
        }
        jetzt > 5 << 20 && seit.elapsed() > Duration::from_secs(1)
    });
    kern::nachher::TEST_BREMSE.store(4000, SeqCst);
    let slot = sys::fenster_liste().into_iter().find(|f| Some(f.pid) == browser().map(|p| p.pid)).expect("Fenster").slot;
    kern::fenster::knopf_druecken_in(slot, 1);
}

#[test]
fn gleich_weg_und_nichts_verloren() {
    let ordner = std::env::temp_dir().join("browser_schliessen");
    // Die C-Laufzeit kennt nur die Umgebung vom Programmstart
    if std::env::var_os("NETSURF_RES1").is_none() {
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        let q = std::env::var("NETSURF_QUELLEN").unwrap_or_else(|_| r"C:\ns\3.11".into());
        // ohne Laufwerk: „:“ trennt die Einträge
        let ohne_lw = |p: String| p.replace('\\', "/").split_once(':').map_or(p.clone(), |(_, rest)| rest.to_string());
        let aus = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--nocapture")
            .env("NETSURF_RES1", ohne_lw(format!("{q}/erzeugt/res")))
            .env("NETSURF_RES2", ohne_lw(format!("{q}/netsurf/frontends/framebuffer/res")))
            .env("NETSURF_RES3", ohne_lw(format!("{}/../netsurf/res", env!("CARGO_MANIFEST_DIR"))))
            .env("NS_DATEN_ORDNER", ohne_lw(ordner.to_string_lossy().into()))
            .status()
            .unwrap();
        assert!(aus.success(), "im zweiten Start gescheitert (siehe oben)");
        let _ = std::fs::remove_dir_all(&ordner);
        return;
    }
    let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = s.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let text: String = (0..2500).map(|i| format!("<p>Absatz {i} mit <b>etwas</b> Text und <a href='/{i}'>Link</a></p>\n")).collect();
        // Der ersten reicht der Speicher für JavaScript nicht: Der Browser lädt
        // sie ohne neu (28.12.: Dann fehlte sie im Verlauf)
        let voll = "<script>const a = []; while (true) a.push(new Array(1000).fill(1));</script>";
        let seite = |script| format!("<html><head><title>Lang</title></head><body>{script}{text}</body></html>");
        let seiten = [seite(voll), seite("")];
        for mut c in s.incoming().flatten() {
            let mut b = [0; 2048];
            let n = c.read(&mut b).unwrap_or(0);
            let (kopf, inhalt) = match b[..n].strip_prefix(b"GET /seite").and_then(|r| r.first()) {
                Some(b'1') => ("200 OK", &seiten[0][..]),
                Some(_) => ("200 OK", &seiten[1][..]),
                None => ("404 Not Found", ""),
            };
            let _ = write!(c, "HTTP/1.0 {kopf}\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{inhalt}", inhalt.len());
        }
    });
    kern::init(&GERAET, desktop::PROGRAMME);
    let speicher = Vec::leak(vec![0u8; 15_804 << 10]);
    pool::anlegen(speicher.as_ptr() as usize, speicher.len());
    let leer = pool::stand().unwrap();
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    // (der Browser nimmt die Variable beim Start weg; seine C-Laufzeit kennt sie)
    let ziel = std::env::var("NS_DATEN_ORDNER").unwrap() + "/Adressen";
    einmal(port, "/seite1");
    let t = Instant::now();
    bis("Browser zu Ende", 20, || browser().is_none());
    bis("alles wieder frei", 5, || pool::stand().unwrap() == leer);
    let weg = t.elapsed();
    println!("weg nach {weg:?}, zu sichern: {:?}", kern::nachher::wartet(&ziel).map(|v| String::from_utf8_lossy(&v.inhalt).into_owned()));
    assert!(weg < Duration::from_millis(1500), "erst nach {weg:?} weg");
    assert!(kern::neue_abstuerze().is_empty());
    // Noch ehe es im Flash steht, wieder auf
    assert!(kern::nachher::wartet(&ziel).is_some(), "zu schnell gesichert, der Test prüft nichts");
    einmal(port, "/seite2");
    bis("wieder zu", 20, || browser().is_none());
    kern::nachher::TEST_BREMSE.store(0, SeqCst);
    kern::nachher::fertig();
    let text = std::fs::read_to_string(&ziel).expect("Verlauf");
    assert!(text.contains("/seite1") && text.contains("/seite2"), "im Verlauf fehlt etwas: {text}");
    let mut namen: Vec<_> = std::fs::read_dir(&ordner).unwrap().flatten().map(|e| e.file_name()).collect();
    namen.sort();
    println!("{namen:?}, Verlauf {} Byte", text.len());
    assert!(kern::neue_abstuerze().is_empty() && !namen.iter().any(|n| n.to_string_lossy().ends_with(".neu")));
}
