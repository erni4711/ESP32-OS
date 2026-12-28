//! Shell: `mv`, `cp` und `ren` verlieren nie eine Datei, auch wenn Quelle und
//! Ziel dieselbe sind (am Gerät zeigen /sys und /rd/1 auf denselben Ordner),
//! und kommen mit grossen Dateien zurecht. `ps` und `pkill` finden Programme
//! nach ihrem Namen. Eingabe wie über die Bildschirmtastatur.
#![cfg(target_pointer_width = "32")]
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn warte(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// Eine Taste wie von der Bildschirmtastatur (`desktop::tastatur::senden`):
/// `\u{8}` löscht, `\u{b0}` geht nach links.
fn taste(c: char) {
    let code = match c {
        '\n' => 13 << 8,
        '\0'..='\u{ff}' if c.is_ascii() || c == '\u{b0}' => (c as u32) << 8,
        _ => (c as u32) << 16 | 3,
    };
    sys::eingabe::taste(code);
    warte(8);
}

/// Einen Befehl tippen und warten, bis er fertig ist: Die Zeile danach
/// schreibt eine Datei.
fn befehl(d: &Path, t: &str) {
    let fertig = d.join("fertig.txt");
    let _ = std::fs::remove_file(&fertig);
    for c in format!("{t}\necho x > fertig.txt\n").chars() {
        taste(c);
    }
    let ab = Instant::now();
    while std::fs::read(&fertig).map_or(0, |b| b.len()) == 0 && ab.elapsed() < Duration::from_secs(10) {
        warte(20);
    }
    warte(50);
}

fn text(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

#[test]
fn dateien_und_programme() {
    let d = std::env::temp_dir().join(format!("esp32os_shell_dateien_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("ordner")).unwrap();
    kern::init(&kern::PC, kolibri::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &d);
    kern::datei::einhaengen("/rd/1", &d);
    // (mit anderen Programmen daneben ist im Ganzen viel mehr frei, als die
    // Konsole selbst hat)
    let _bild = kern::starte_name("libimg_demo").unwrap();
    let matrix = kern::starte_name("matrix").unwrap();
    warte(500);
    let shell = kern::starte_name("shell").unwrap();
    warte(800);
    let mut fehler: Vec<String> = Vec::new();
    let mut pruefe = |ok: bool, was: &str| {
        if !ok {
            println!("ROT: {was}");
            fehler.push(was.to_string());
        }
    };

    // Auf sich selbst verschoben oder kopiert: Die Datei bleibt, wie sie ist
    let a = d.join("a.txt");
    for b in ["mv a.txt .", "mv a.txt ./", "mv a.txt ./a.txt", "mv a.txt A.TXT", "mv a.txt a.txt.", "mv a.txt /rd/1/", "mv /rd/1/a.txt /sys", "cp a.txt .", "cp a.txt /rd/1/a.txt"] {
        std::fs::write(&a, "Liste").unwrap();
        befehl(&d, b);
        pruefe(text(&a) == "Liste", b);
    }
    // … und wirklich verschoben, wenn das Ziel ein anderes ist
    std::fs::write(&a, "Liste").unwrap();
    befehl(&d, "mv a.txt ordner");
    pruefe(!a.exists() && text(&d.join("ordner/a.txt")) == "Liste", "mv a.txt ordner");
    // Umbenennen: auch nur die Schreibweise, auch in einem anderen Ordner
    let namen = |o: &str| std::fs::read_dir(d.join(o)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>();
    befehl(&d, "ren ordner/a.txt A.txt");
    pruefe(namen("ordner") == ["A.txt"] && text(&d.join("ordner/a.txt")) == "Liste", &format!("ren ordner/a.txt A.txt: {:?}", namen("ordner")));
    std::fs::write(&a, "Liste").unwrap();
    befehl(&d, "ren a.txt b.txt");
    pruefe(!a.exists() && text(&d.join("b.txt")) == "Liste", "ren a.txt b.txt");
    // Umlaute (Guition 28.12.: `touch Prüfung.txt` legte „Prfung.txt“ an).
    // Löschen und Pfeile gelten dem Zeichen, nicht seinen Bytes.
    befehl(&d, "touch Prüfung.txt");
    pruefe(d.join("Prüfung.txt").exists(), "touch Prüfung.txt");
    befehl(&d, "ls -1 > liste.txt");
    pruefe(text(&d.join("liste.txt")).lines().any(|z| z.trim() == "Prüfung.txt"), &format!("ls zeigt den Namen: {:?}", text(&d.join("liste.txt"))));
    befehl(&d, "echo Grüezi > Prüfung.txt");
    pruefe(text(&d.join("Prüfung.txt")).trim() == "Grüezi", "echo Grüezi > Prüfung.txt");
    befehl(&d, "rm Prüfung.txt");
    pruefe(!d.join("Prüfung.txt").exists(), "rm Prüfung.txt");
    befehl(&d, "touch gröö\u{8}ßt\u{b0}\u{b0}\u{b0}\u{8}R");
    pruefe(d.join("gRößt").exists(), &format!("löschen und Pfeile über Umlaute: {:?}", namen(".")));
    let _ = std::fs::remove_file(d.join("gRößt"));
    std::fs::create_dir(d.join("kiste")).unwrap();
    befehl(&d, "ren kiste truhe");
    pruefe(d.join("truhe").is_dir() && !d.join("kiste").exists(), "ren mit einem Ordner");

    // Ordner anlegen (auch mehrere ineinander) und wieder löschen, mit kurzem
    // und mit ganzem Pfad
    befehl(&d, "mkdir neu/tief");
    pruefe(d.join("neu/tief").is_dir(), "mkdir neu/tief");
    befehl(&d, "mkdir /sys/ganz");
    pruefe(d.join("ganz").is_dir(), "mkdir /sys/ganz");
    befehl(&d, "rmdir neu/tief");
    pruefe(d.join("neu").is_dir() && !d.join("neu/tief").exists(), "rmdir neu/tief");
    befehl(&d, "rmdir /sys/neu");
    pruefe(!d.join("neu").exists(), "rmdir /sys/neu");

    // Ein Foto von 2 MB
    let gross: Vec<u8> = (0..2_000_003u32).map(|i| (i ^ i >> 8 ^ i >> 16) as u8).collect();
    let ist = |p: &str| std::fs::read(d.join(p)).is_ok_and(|b| b == gross);
    std::fs::write(d.join("gross.bin"), &gross).unwrap();
    befehl(&d, "cp gross.bin kopie.bin");
    pruefe(ist("kopie.bin"), "cp mit 2 MB");
    std::fs::write(d.join("kopie.bin"), &gross).unwrap();
    befehl(&d, "mv kopie.bin ordner");
    pruefe(ist("ordner/kopie.bin") && !d.join("kopie.bin").exists(), "mv mit 2 MB");
    befehl(&d, "cp gross.bin .");
    pruefe(ist("gross.bin"), "cp auf sich selbst mit 2 MB");
    befehl(&d, "mv gross.bin .");
    pruefe(ist("gross.bin"), "mv auf sich selbst mit 2 MB");

    // Programme nach Namen
    befehl(&d, "ps matrix > p.txt");
    pruefe(text(&d.join("p.txt")).contains(&matrix.to_string()), &format!("ps matrix: {:?}", text(&d.join("p.txt"))));
    befehl(&d, "pkill matrix > k.txt");
    pruefe(kern::ende_von(matrix).is_some(), &format!("pkill matrix: {:?}", text(&d.join("k.txt"))));
    // auch das zuletzt gestartete (letzter Platz)
    let matrix = kern::starte_name("matrix").unwrap();
    warte(500);
    let vorn = sys::fenster_liste().into_iter().find(|f| f.pid == shell).expect("Konsole").slot;
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.aktivieren(vorn)));
    warte(200);
    befehl(&d, "pkill matrix > k2.txt");
    pruefe(kern::ende_von(matrix).is_some(), &format!("pkill matrix, letzter Platz: {:?}", text(&d.join("k2.txt"))));

    // Ausgabe ohne, mit und mit leerem Text; `kill` ohne brauchbare Zahl
    befehl(&d, "echo Hallo");
    befehl(&d, "echo \"a > b\" > anf.txt");
    pruefe(text(&d.join("anf.txt")).trim() == "a > b", &format!("echo mit > in Anführungszeichen: {:?}", text(&d.join("anf.txt"))));
    befehl(&d, "echo \"\" > leer.txt");
    pruefe(text(&d.join("leer.txt")).trim().is_empty(), &format!("echo mit leerem Text: {:?}", text(&d.join("leer.txt"))));
    befehl(&d, "kill abc > kill.txt");
    pruefe(text(&d.join("kill.txt")).contains("rror"), &format!("kill abc: {:?}", text(&d.join("kill.txt"))));
    pruefe(kern::ende_von(shell).is_none(), "die Konsole läuft weiter");
    kern::zwangsbeenden(shell, 2000);
    let _ = std::fs::remove_dir_all(&d);
    assert!(fehler.is_empty(), "{} von den Proben scheitern: {fehler:#?}", fehler.len());
}
