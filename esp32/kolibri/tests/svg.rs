//! SVG-Zeichner: Formen, Farben, Verweise und Grenzen.
use kolibri::svg::{masse, zeichnen};

/// 40 × 40 Punkte, viewBox `0 0 40 40`, `currentColor` ist Grün
fn bild(innen: &str) -> Vec<u32> {
    roh(&format!("<svg viewBox='0 0 40 40' color='#0f0' xmlns='http://www.w3.org/2000/svg'>{innen}</svg>"), 40, 40)
}

fn roh(svg: &str, w: u32, h: u32) -> Vec<u32> {
    let mut px = vec![0x1234_5678; (w * h) as usize];
    assert!(zeichnen(svg.as_bytes(), &mut px, (w, h)), "{svg}");
    px
}

/// r, g, b, k (Schwarz): deckend; ' ': leer; '~': halb
fn art(p: u32) -> char {
    match (p >> 24, p & 0xFF_FFFF) {
        (0, _) => ' ',
        (255, 0xFF_0000) => 'r',
        (255, 0x00_FF00) => 'g',
        (255, 0x00_00FF) => 'b',
        (255, 0) => 'k',
        (100..=155, _) => '~',
        _ => '?',
    }
}

#[test]
fn formen_und_farben() {
    // (Inhalt, Stellen)
    let faelle: &[(&str, &[(usize, usize, char)])] = &[
        ("<rect x='10' y='10' width='20' height='20' fill='red'/>", &[(10, 10, 'r'), (29, 29, 'r'), (9, 15, ' '), (30, 15, ' ')]),
        ("<rect width='40' height='40' rx='20' fill='#f00'/>", &[(20, 1, 'r'), (1, 1, ' '), (38, 38, ' ')]),
        ("<circle cx='20' cy='20' r='10' fill='rgb(0,0,255)'/>", &[(20, 11, 'b'), (12, 12, ' '), (20, 28, 'b')]),
        ("<ellipse cx='20' cy='20' rx='18' ry='6'/>", &[(4, 20, 'k'), (20, 15, 'k'), (20, 12, ' ')]),
        ("<line x1='0' y1='20' x2='40' y2='20' stroke='red' stroke-width='4'/>", &[(5, 18, 'r'), (5, 21, 'r'), (5, 16, ' '), (5, 23, ' ')]),
        ("<polyline points='5,5 35,5 35,35' fill='none' stroke='#0000ff' stroke-width='2'/>", &[(20, 5, 'b'), (35, 20, 'b'), (25, 15, ' '), (35, 4, 'b')]),
        ("<polygon points='0,0 40,0 40,40' fill='red'/>", &[(35, 5, 'r'), (5, 35, ' '), (20, 20, '~')]),
        // alle Befehle, gross und klein
        ("<path d='M5 5H35V35H5Z' fill='red'/>", &[(20, 20, 'r'), (3, 20, ' '), (36, 20, ' ')]),
        ("<path d='m5,5h30v30h-30z' fill='red'/>", &[(20, 20, 'r'), (3, 20, ' '), (36, 20, ' ')]),
        ("<path d='M5 5l30 0L35 35 5 35z' fill='red'/>", &[(20, 20, 'r'), (6, 33, 'r'), (36, 20, ' ')]),
        ("<path d='M0 40C0 0 40 0 40 40Z' fill='red'/>", &[(20, 12, 'r'), (20, 8, ' '), (2, 5, ' ')]),
        ("<path d='M0 20c0-20 20-20 20 0s20 20 20 0z' fill='red'/>", &[(10, 10, 'r'), (30, 30, 'r'), (30, 10, ' '), (10, 30, ' ')]),
        ("<path d='M0 20Q10 0 20 20T40 20z' fill='red'/>", &[(10, 13, 'r'), (30, 26, 'r'), (30, 13, ' ')]),
        ("<path d='M10 20a10 10 0 0 1 20 0z' fill='red'/>", &[(20, 12, 'r'), (20, 22, ' ')]),
        ("<path d='M10 20A10 10 0 1020 10V20z' fill='red'/>", &[(20, 28, 'r'), (12, 12, ' '), (27, 15, 'r')]),
        // Zahlen ohne Trennung
        ("<path d='M.5.5 39.5.5 39.5 39.5.5 39.5' fill='red'/>", &[(20, 20, 'r'), (1, 1, 'r')]),
        // Regel zum Füllen
        ("<path d='M0 0H40V40H0ZM10 10H30V30H10Z' fill='red'/>", &[(20, 20, 'r')]),
        ("<path fill-rule='evenodd' d='M0 0H40V40H0ZM10 10H30V30H10Z' fill='red'/>", &[(20, 20, ' '), (5, 5, 'r')]),
        // Gegenläufig hebt sich auf
        ("<path d='M0 0H40V40H0ZM10 10V30H30V10Z' fill='red'/>", &[(20, 20, ' '), (5, 5, 'r')]),
        // Farben und Vererbung
        ("<g fill='currentColor'><rect width='40' height='40'/></g>", &[(20, 20, 'g')]),
        ("<g color='#f00'><rect width='40' height='40' fill='currentColor'/></g>", &[(20, 20, 'r')]),
        ("<rect width='40' height='40' style='fill:blue' fill='red'/>", &[(20, 20, 'b')]),
        ("<style>.a{fill:red}#b,rect.c{fill:#00f}</style><rect class='x a' width='20' height='40'/><rect id='b' x='20' width='20' height='20'/>", &[(5, 5, 'r'), (30, 10, 'b')]),
        ("<rect width='40' height='40' fill='none'/>", &[(20, 20, ' ')]),
        ("<g opacity='.5'><rect width='40' height='40' fill='red'/></g>", &[(20, 20, '~')]),
        ("<rect width='40' height='40' fill='rgba(255,0,0,.5)'/>", &[(20, 20, '~')]),
        ("<rect width='40' height='40' fill-opacity='50%'/>", &[(20, 20, '~')]),
        ("<rect width='40' height='40' display='none'/><rect width='40' height='40' visibility='hidden'/>", &[(20, 20, ' ')]),
        // Abbildungen
        ("<g transform='translate(20 10) scale(2)'><rect width='5' height='5' fill='red'/></g>", &[(21, 11, 'r'), (29, 19, 'r'), (31, 11, ' '), (19, 11, ' ')]),
        ("<rect transform='rotate(90 20 20)' x='20' y='15' width='20' height='10' fill='red'/>", &[(20, 30, 'r'), (30, 20, ' ')]),
        ("<rect transform='matrix(1,0,0,1,30,0)' width='10' height='10' fill='red'/>", &[(35, 5, 'r'), (5, 5, ' ')]),
        // Verweise, auch auf später Kommendes
        ("<use href='#z' x='20'/><defs><rect id='z' width='10' height='10' fill='red'/></defs>", &[(25, 5, 'r'), (5, 5, ' ')]),
        ("<symbol id='s' viewBox='0 0 10 10'><rect width='10' height='10' fill='#00f'/></symbol><use xlink:href='#s' width='20' height='20'/>", &[(19, 19, 'b'), (21, 21, ' ')]),
        // Was über ein inneres `<svg>` oder `<symbol>` hinausragt, fehlt
        ("<svg x='10' y='10' width='10' height='10'><rect x='-5' width='40' height='40' fill='red'/></svg>", &[(15, 15, 'r'), (25, 15, ' '), (15, 25, ' '), (8, 15, ' ')]),
        ("<symbol id='s'><circle r='30' fill='red'/></symbol><use href='#s' x='10' width='5' height='5'/>", &[(12, 2, 'r'), (5, 2, ' '), (20, 2, ' ')]),
        // Verläufe
        (
            "<linearGradient id='v'><stop offset='.5' stop-color='red'/><stop offset='.5' stop-color='blue'/></linearGradient><rect width='40' height='40' fill='url(#v)'/>",
            &[(5, 20, 'r'), (35, 20, 'b')],
        ),
        (
            "<radialGradient id='v' gradientUnits='userSpaceOnUse' cx='20' cy='20' r='20'><stop offset='50%' style='stop-color:#f00'/><stop offset='.5' stop-color='#00f'/></radialGradient><circle cx='20' cy='20' r='20' fill='url(#v)'/>",
            &[(20, 20, 'r'), (20, 35, 'b')],
        ),
        // Unbekanntes bleibt weg, was danach kommt nicht
        ("<title>x</title><text x='5' y='20'>Text</text><blub><rect width='40' height='40'/></blub><!-- <rect width='40' height='40'/> --><rect width='5' height='5' fill='red'/>", &[(2, 2, 'r'), (20, 20, ' ')]),
    ];
    let mut falsch = Vec::new();
    for (innen, stellen) in faelle {
        let px = bild(innen);
        for &(x, y, soll) in *stellen {
            let ist = art(px[y * 40 + x]);
            if ist != soll {
                falsch.push(format!("({x}, {y}) „{ist}“ {:08X} statt „{soll}“: {innen}", px[y * 40 + x]));
            }
        }
    }
    assert!(falsch.is_empty(), "{}", falsch.join("\n"));
}

/// Schräge Kanten sind geglättet: jede Zeile hat einen Übergang.
#[test]
fn glatte_kanten() {
    let px = bild("<path d='M0 0L40 40H0Z'/>");
    for y in 0..40 {
        let a: Vec<u32> = (0..40).map(|x| px[y * 40 + x] >> 24).collect();
        assert!(a.windows(2).all(|w| w[0] >= w[1]) && a.iter().any(|a| (100..156).contains(a)), "Zeile {y}: {a:?}");
    }
}

#[test]
fn groesse_und_seitenverhaeltnis() {
    for (kopf, soll) in [
        ("<svg width='24' height='16px'>", Some((24, 16, false))),
        ("<?xml version='1.0'?><!DOCTYPE svg><!-- x --><svg:svg viewBox='0 0 512 256'>", Some((512, 256, true))),
        ("<svg width='100' viewBox='0 0 20 10'>", Some((100, 50, false))),
        ("<svg width='100%' height='100%' viewBox='0,0,20,10'>", Some((20, 10, true))),
        ("<svg width='1em' height='1em'>", Some((16, 16, false))),
        ("<svg>", Some((300, 150, true))),
        ("<html><svg width='5' height='5'>", None),
        ("", None),
        ("GIF89a", None),
    ] {
        assert_eq!(masse(kopf.as_bytes()), soll, "{kopf}");
    }
    let r = "<rect width='10' height='10' fill='red'/></svg>";
    // mittig, links, gestreckt, beschnitten
    for (wie, stellen) in [
        ("", [(5, 5, ' '), (20, 5, 'r'), (35, 5, ' ')]),
        (" preserveAspectRatio='xMinYMin'", [(5, 5, 'r'), (19, 5, 'r'), (21, 5, ' ')]),
        (" preserveAspectRatio='none'", [(1, 1, 'r'), (20, 5, 'r'), (38, 18, 'r')]),
        (" preserveAspectRatio='xMidYMid slice'", [(1, 1, 'r'), (20, 5, 'r'), (38, 18, 'r')]),
    ] {
        let px = roh(&format!("<svg viewBox='0 0 10 10'{wie}>{r}"), 40, 20);
        for (x, y, soll) in stellen {
            assert_eq!(art(px[y * 40 + x]), soll, "{wie} ({x}, {y})");
        }
    }
}

/// Kein Bild der Welt darf den Zeichner aufhalten oder abstürzen lassen.
#[test]
fn kaputte_dateien() {
    let ganz = "<svg viewBox='0 0 40 40'><style>.a{fill:red}@media x{b{c:d}}</style><defs><linearGradient id='v' gradientTransform='rotate(30)'><stop offset='0' stop-color='#f00'/>\
        <stop offset='1' stop-color='blue' stop-opacity='.3'/></linearGradient><symbol id='s' viewBox='0 0 9 9'><path class='a' d='M1 1h7v7h-7zM2 2a3 3 0 1 1 1 1z'/></symbol></defs>\
        <g transform='translate(3,4) rotate(20) skewX(5)' opacity='.8' stroke='#123' stroke-width='2' stroke-linejoin='round' stroke-linecap='round'><use href='#s' x='2' width='20' height='20'/>\
        <path fill='url(#v)' fill-rule='evenodd' d='M3 3c1 2 3-4 9 9s-3 2 4 4q3 3 5 1t4 4l-3-3z'/><circle r='5'/><polyline points='1 1 2 9 30 4'/></g></svg>";
    let mut px = vec![0; 40 * 40];
    let mut malen = |d: &[u8]| {
        let _ = masse(d);
        let _ = zeichnen(d, &mut px, (40, 40));
    };
    let t = std::time::Instant::now();
    for i in 0..ganz.len() {
        malen(&ganz.as_bytes()[..i]);
    }
    let mut s = 0x2545_F491u32;
    let mut zufall = |n: usize| {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s as usize % n
    };
    const STUECKE: [&str; 24] = [
        "<", ">", "/>", "\"", "'", "=", "#", "url(#v)", "#s", "1e38", "-1e39", "99999999999999999999", "nan", ".", "-", "%", "{", "}", "(", ")", "<g>", "</g>", "<use href='#s'/>", "M0 0A0 0 0 0 0 9e9 9e9",
    ];
    for _ in 0..if cfg!(debug_assertions) { 2_000 } else { 20_000 } {
        let mut d = ganz.as_bytes().to_vec();
        for _ in 0..1 + zufall(6) {
            let a = zufall(d.len());
            match zufall(4) {
                0 => d[a] = zufall(256) as u8,
                1 => drop(d.drain(a..(a + zufall(20)).min(ganz.len() / 2).max(a))),
                2 => drop(d.splice(a..a, STUECKE[zufall(STUECKE.len())].bytes())),
                _ => {
                    let e = (a + zufall(60)).min(d.len());
                    let teil = d[a..e].to_vec();
                    let wo = zufall(d.len());
                    d.splice(wo..wo, teil);
                }
            }
        }
        malen(&d);
    }
    // Verweis auf sich selbst, tiefe Schachtelung, sich vervielfachende Verweise
    malen(b"<svg><g id='a'><use href='#a'/><use href='#a'/></g></svg>");
    malen(b"<svg><linearGradient id='a' href='#a'/><rect fill='url(#a)' width='9' height='9'/></svg>");
    malen(format!("<svg>{}", "<g>".repeat(50_000)).as_bytes());
    let lawine: String = (0..30).map(|i| format!("<g id='l{i}'>{}</g>", format!("<use href='#l{}'/>", i + 1).repeat(9))).collect();
    malen(format!("<svg>{lawine}<g id='l30'><rect width='40' height='40'/></g><use href='#l0'/></svg>").as_bytes());
    malen(format!("<svg><path stroke='red' stroke-linejoin='round' d='M0 0{}'/></svg>", "L9 9 3 1".repeat(100_000)).as_bytes());
    malen(format!("<svg>{}</svg>", "<circle r='1e30' stroke='red' stroke-width='1e20' cx='-1e35'/>".repeat(500)).as_bytes());
    malen(format!("<svg><style>{}</style>{}</svg>", "a{b:c}".repeat(5_000), "<rect/>".repeat(5_000)).as_bytes());
    println!("{:?}", t.elapsed());
    // zu kleiner Speicher, keine Fläche
    let mut knapp = [0; 10];
    assert!(!zeichnen(ganz.as_bytes(), &mut knapp, (40, 40)) && !zeichnen(ganz.as_bytes(), &mut knapp, (0, 5)));
}
