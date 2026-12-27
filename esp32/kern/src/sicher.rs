//! Z21: Datei so schreiben, dass ein Reset oder Stromausfall mittendrin den
//! letzten guten Stand nicht kostet: erst `<pfad>.neu` schreiben und auf den
//! Datenträger bringen, dann `<pfad>` → `<pfad>.alt`, `<pfad>.neu` → `<pfad>`.
//! FAT kann nicht auf eine vorhandene Datei umbenennen, darum die Schritte.
//! Beim Lesen gilt die erste gültige von `<pfad>`, `<pfad>.alt`, `<pfad>.neu`.
//! Fehlt `<pfad>` ganz, brach es zwischen den Umbenennungen ab: Dann ist
//! `<pfad>.neu` fertig geschrieben und gilt vor `<pfad>.alt`.
//! Ist keine gültig, wird `<pfad>` zu `<pfad>.kaputt` (statt beim nächsten
//! Speichern still überschrieben zu werden).

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

fn mit(pfad: &Path, endung: &str) -> PathBuf {
    let mut s = OsString::from(pfad.as_os_str());
    s.push(endung);
    s.into()
}

/// `bytes` sicher nach `pfad` schreiben (siehe Moduldoku).
pub fn schreiben(pfad: &Path, bytes: &[u8]) -> io::Result<()> {
    let neu = mit(pfad, ".neu");
    let alt = mit(pfad, ".alt");
    {
        let mut f = fs::File::create(&neu)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if pfad.exists() {
        let _ = fs::remove_file(&alt);
        fs::rename(pfad, &alt)?;
    }
    fs::rename(&neu, pfad)
}

/// Ersten gültigen Stand lesen (siehe Moduldoku).
pub fn lesen(pfad: &Path, gueltig: impl Fn(&[u8]) -> bool) -> Option<Vec<u8>> {
    let (alt, neu) = (mit(pfad, ".alt"), mit(pfad, ".neu"));
    let [a, b] = if pfad.exists() { [alt, neu] } else { [neu, alt] };
    for p in [pfad.to_path_buf(), a, b] {
        if let Ok(d) = fs::read(&p)
            && gueltig(&d)
        {
            return Some(d);
        }
    }
    if pfad.exists() {
        let kaputt = mit(pfad, ".kaputt");
        let _ = fs::remove_file(&kaputt);
        let _ = fs::rename(pfad, &kaputt);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(d: &[u8]) -> bool {
        d.starts_with(b"OK") && d.ends_with(b"!")
    }

    #[test]
    fn abbruch_an_jeder_stelle_laesst_einen_guten_stand() {
        let ordner = std::env::temp_dir().join(format!("kern_sicher_{}", std::process::id()));
        let _ = fs::remove_dir_all(&ordner);
        fs::create_dir_all(&ordner).unwrap();
        let p = ordner.join("welt.bin");
        assert_eq!(lesen(&p, ok), None, "noch nichts");
        schreiben(&p, b"OK 1!").unwrap();
        schreiben(&p, b"OK 2!").unwrap();
        assert_eq!(lesen(&p, ok).as_deref(), Some(&b"OK 2!"[..]));
        assert_eq!(fs::read(mit(&p, ".alt")).unwrap(), b"OK 1!");
        // Abbruch beim Schreiben der neuen Datei: die alte gilt
        fs::write(mit(&p, ".neu"), b"OK 3").unwrap();
        assert_eq!(lesen(&p, ok).as_deref(), Some(&b"OK 2!"[..]));
        // Abbruch nach dem Umbenennen der alten: Sicherung gilt
        fs::rename(&p, mit(&p, ".alt")).unwrap();
        assert_eq!(lesen(&p, ok).as_deref(), Some(&b"OK 2!"[..]));
        // genauso, aber die neue Datei ist fertig: Sie gilt, nicht die ältere
        fs::write(mit(&p, ".neu"), b"OK 3!").unwrap();
        assert_eq!(lesen(&p, ok).as_deref(), Some(&b"OK 3!"[..]));
        // Hauptdatei kaputt (abgeschnitten): Sicherung gilt
        fs::write(&p, b"OK").unwrap();
        assert_eq!(lesen(&p, ok).as_deref(), Some(&b"OK 2!"[..]));
        // nur die fertig geschriebene neue Datei ist gut
        fs::write(mit(&p, ".alt"), b"kaputt").unwrap();
        fs::write(mit(&p, ".neu"), b"OK 4!").unwrap();
        assert_eq!(lesen(&p, ok).as_deref(), Some(&b"OK 4!"[..]));
        // nichts gültig: die Hauptdatei wird beiseite gelegt, nicht überschrieben
        fs::remove_file(mit(&p, ".neu")).unwrap();
        assert_eq!(lesen(&p, ok), None);
        assert!(!p.exists());
        assert_eq!(fs::read(mit(&p, ".kaputt")).unwrap(), b"OK");
        schreiben(&p, b"OK 5!").unwrap();
        assert_eq!(lesen(&p, ok).as_deref(), Some(&b"OK 5!"[..]));
        let _ = fs::remove_dir_all(&ordner);
    }
}
