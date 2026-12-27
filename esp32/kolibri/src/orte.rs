//! Laufwerke und Ordner, wie „Dateien“, die Datei-Auswahl und Meldungen sie
//! zeigen. Am Speicher heissen die eigenen Ordner immer gleich, gezeigt werden
//! sie in der Sprache der Oberfläche.

use kern::datei;
use kern::sprache::t;

/// Laufwerke in der Reihenfolge der Anzeige.
const LAUFWERKE: [(&str, &str, &str); 3] = [("/sd0/1", "SD card", "SD-Karte"), ("/rd/1", "Internal", "Intern"), ("/sys", "System", "System")];

/// Was das System im internen Speicher für sich ablegt.
const DES_SYSTEMS: [&str; 8] = ["doom", "karte", "logo.png", "netsurf", "netsurf_test", "quake", "settings", "welt.bin"];

/// Ordner, die Programme anlegen (Name am Speicher, englisch, deutsch).
const EIGENE: [(&str, &str, &str); 8] = [
    ("Bilder", "Pictures", "Bilder"),
    ("Dokumente", "Documents", "Dokumente"),
    ("Fotos", "Photos", "Fotos"),
    ("Musik", "Music", "Musik"),
    ("Notizen", "Notes", "Notizen"),
    ("Papierkorb", "Recycle bin", "Papierkorb"),
    ("Screenshots", "Screenshots", "Bildschirmfotos"),
    ("Zeichnungen", "Drawings", "Zeichnungen"),
];

/// Liegt `/sys` im selben Speicher wie `/rd/1` (am Board)? Dann ist beides
/// „Intern“.
fn sys_ist_intern(e: &[(String, std::path::PathBuf)]) -> bool {
    let host = |k: &str| e.iter().find(|(p, _)| p == k).map(|(_, h)| h);
    host("rd/1").is_some_and(|h| host("sys") == Some(h))
}

/// Die Laufwerke, die es gerade gibt, jeder Speicher einmal.
pub fn laufwerke() -> Vec<&'static str> {
    let e = datei::einhaengungen();
    let gemeinsam = sys_ist_intern(&e);
    LAUFWERKE.iter().map(|l| l.0).filter(|l| e.iter().any(|(p, _)| p == l.trim_matches('/')) && !(gemeinsam && *l == "/sys")).collect()
}

/// Derselbe Ort unter dem Pfad, den die Anzeige kennt: `/sys/x` wird am Board
/// `/rd/1/x`, `/rd` das Laufwerk selbst; „/“ bleibt.
pub fn einheitlich(pfad: &str) -> String {
    let teile = datei::normalisieren(pfad, "/");
    let ab = |kopf: &str, n: usize| teile[n..].iter().fold(kopf.to_string(), |p, t| format!("{p}/{t}"));
    let ist = |i: usize, was: &str| teile.get(i).is_some_and(|t| t.eq_ignore_ascii_case(was));
    match teile.len() {
        0 => "/".into(),
        1 if ist(0, "rd") => "/rd/1".into(),
        1 if ist(0, "sd0") => "/sd0/1".into(),
        _ if ist(0, "sys") && sys_ist_intern(&datei::einhaengungen()) => ab("/rd/1", 1),
        _ => ab("", 0),
    }
}

/// Laufwerk von `pfad` und der Weg darin ohne Schrägstrich am Anfang.
fn zerlegt(pfad: &str) -> Option<(&'static str, &str)> {
    LAUFWERKE.iter().find_map(|(l, ..)| {
        let rest = pfad.strip_prefix(l)?;
        (rest.is_empty() || rest.starts_with('/')).then(|| (*l, rest.trim_matches('/')))
    })
}

fn laufwerksname(l: &str) -> &'static str {
    let l = if l == "/sys" && sys_ist_intern(&datei::einhaengungen()) { "/rd/1" } else { l };
    LAUFWERKE.iter().find(|x| x.0 == l).map_or("", |x| t(x.1, x.2))
}

/// Gezeigter Name eines Ordners.
pub fn name(pfad: &str) -> &str {
    let zuletzt = pfad.trim_end_matches('/').rsplit('/').next().unwrap_or(pfad);
    let Some((l, rest)) = zerlegt(pfad) else {
        return if zuletzt.is_empty() { t("Device", "Gerät") } else { zuletzt };
    };
    if rest.is_empty() {
        return laufwerksname(l);
    }
    // nur, wo Programme sie anlegen: Ein Ordner „Musik“ woanders ist einer des
    // Nutzers und heisst, wie er ihn genannt hat
    let eigen = match l {
        "/sd0/1" => ["Screenshots", "Zeichnungen"].contains(&rest) || rest.strip_prefix("ESP32-OS/").is_some_and(|r| !r.contains('/')),
        _ => !rest.contains('/'),
    };
    match EIGENE.iter().find(|e| eigen && e.0 == zuletzt) {
        Some((_, englisch, deutsch)) => t(englisch, deutsch),
        None => zuletzt,
    }
}

/// Weg bis zum Ordner, ohne ihn selbst: „SD-Karte / Fotos“; leer beim
/// Laufwerk. Andere Orte zeigen ihren Pfad.
pub fn weg_dorthin(pfad: &str) -> String {
    let Some((l, rest)) = zerlegt(pfad) else {
        return if pfad.trim_matches('/').contains('/') { pfad.to_string() } else { String::new() };
    };
    let Some((davor, _)) = rest.rsplit_once('/') else {
        return if rest.is_empty() { String::new() } else { laufwerksname(l).into() };
    };
    let mut p = l.to_string();
    davor.split('/').fold(laufwerksname(l).to_string(), |weg, teil| {
        p = format!("{p}/{teil}");
        format!("{weg} / {}", name(&p))
    })
}

/// Gehört `pfad` dem System (Spieldaten, Seiten des Browsers, Einstellungen,
/// Papierkorb)? Solche Einträge stehen in „Dateien“ blass am Ende und fehlen
/// in der Datei-Auswahl.
pub fn des_systems(pfad: &str) -> bool {
    match zerlegt(pfad) {
        Some(("/sd0/1", rest)) => rest == "ESP32-OS/Papierkorb",
        Some((_, rest)) => rest == "Papierkorb" || DES_SYSTEMS.contains(&rest),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weg_statt_geraetepfad() {
        assert_eq!(weg_dorthin("/sd0/1"), "");
        assert_eq!(weg_dorthin("/sys"), "");
        assert_eq!(weg_dorthin("/sd0/1/Fotos"), t("SD card", "SD-Karte"));
        assert_eq!(weg_dorthin("/rd/1/a/b/c"), format!("{} / a / b", t("Internal", "Intern")));
        assert_eq!(weg_dorthin("/rd/1/Notizen/a.txt"), format!("{} / {}", t("Internal", "Intern"), t("Notes", "Notizen")));
        // unbekannte Geräte zeigen ihren Pfad
        assert_eq!(weg_dorthin("/hd0/1/x"), "/hd0/1/x");
    }

    #[test]
    fn eigene_ordner_in_der_sprache() {
        assert_eq!(name("/rd/1"), t("Internal", "Intern"));
        assert_eq!(name("/rd/1/Musik"), t("Music", "Musik"));
        assert_eq!(name("/sd0/1/ESP32-OS/Papierkorb"), t("Recycle bin", "Papierkorb"));
        assert_eq!((name("/rd/1/Screenshots"), name("/sd0/1/Screenshots")), (t("Screenshots", "Bildschirmfotos"), t("Screenshots", "Bildschirmfotos")));
        // Ordner des Nutzers bleiben, wie sie heissen
        assert_eq!(name("/sd0/1/Musik"), "Musik");
        assert_eq!(name("/rd/1/Reise/Musik"), "Musik");
        assert_eq!(name("/rd/10/Musik"), "Musik");
        assert_eq!(name("/"), t("Device", "Gerät"));
    }

    #[test]
    fn was_dem_system_gehoert() {
        for p in ["/rd/1/doom", "/sys/settings", "/rd/1/Papierkorb", "/sd0/1/ESP32-OS/Papierkorb"] {
            assert!(des_systems(p), "{p}");
        }
        for p in ["/rd/1", "/rd/1/Notizen", "/rd/1/Notizen/doom", "/sd0/1/doom", "/sd0/1/ESP32-OS"] {
            assert!(!des_systems(p), "{p}");
        }
    }
}
