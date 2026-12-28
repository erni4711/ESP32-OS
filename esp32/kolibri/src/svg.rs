//! SVG zeichnen (für den Browser): Formen, Pfade, Striche, Verläufe und
//! `<use>`, mit geglätteten Kanten in genau der verlangten Grösse. Kein Text,
//! keine Filter, Masken und Ausschnitte (`clip-path`), keine Strichmuster.
//!
//! Es entsteht kein Baum: Die Marken werden der Reihe nach gelesen und
//! gleich gezeichnet; `url(#…)` und `<use>` suchen ihr Ziel im Text. Tiefe,
//! Punkte und die ganze Arbeit sind begrenzt, eine Datei kann also weder den
//! Stapel sprengen noch endlos rechnen: Was nicht mehr geht, fehlt im Bild.

use kern::umriss::strecke;

type P = (f32, f32);

/// So tief dürfen Gruppen und Verweise ineinanderstecken.
const TIEFE: u32 = 24;
/// Punkte eines Pfads bzw. Kanten einer Form: zusammen höchstens 700 KB, auch
/// während die Listen wachsen. Ist das nicht frei ([`platz`]), entsteht kein Bild.
const KANTEN: usize = 16_000;
/// Grösste Seite des Bilds.
const SEITE: f32 = 4096.0;
/// Zellen zum Rechnen: Hohe Formen entstehen in Bändern.
const RECHNEN: usize = 8192;
/// Gelesene Bytes, Kanten je Band und bemalte Punkte zusammen.
const ARBEIT: i32 = 40_000_000;

/// Abbildung: x' = a·x + c·y + e, y' = b·x + d·y + f.
#[derive(Clone, Copy)]
struct M([f32; 6]);

const GLEICH: M = M([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

/// Passen `mehr` weitere hinein? Fragt, bevor die Liste wächst: Was am vollen
/// Heap scheitert, kostet das Programm seine Notreserve.
#[inline]
fn platz<T>(v: &mut Vec<T>, mehr: usize) -> bool {
    v.capacity() - v.len() >= mehr || wachsen(v, mehr)
}

#[inline(never)]
#[cfg_attr(target_os = "espidf", optimize(size))]
fn wachsen<T>(v: &mut Vec<T>, mehr: usize) -> bool {
    let neu = (v.len() + mehr).max(2 * v.capacity()).max(64);
    let bytes = neu * size_of::<T>();
    // (nach dem grössten Block zu fragen, dauert: nicht für jedes kleine Symbol)
    let frei = bytes <= 4096 || kern::sys::programm_speicher_groesster_block().is_none_or(|g| g >= bytes + 16 * 1024);
    frei && v.try_reserve_exact(neu - v.len()).is_ok()
}

impl M {
    #[inline(never)]
    fn p(&self, (x, y): P) -> P {
        let m = &self.0;
        (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
    }

    /// Zuerst `o`, dann `self`.
    #[inline(never)]
    fn mal(self, o: M) -> M {
        let n = M([self.0[0], self.0[1], self.0[2], self.0[3], 0.0, 0.0]);
        let (x, y, v) = (n.p((o.0[0], o.0[1])), n.p((o.0[2], o.0[3])), self.p((o.0[4], o.0[5])));
        M([x.0, x.1, y.0, y.1, v.0, v.1])
    }

    fn det(&self) -> f32 {
        self.0[0] * self.0[3] - self.0[1] * self.0[2]
    }

    fn umgekehrt(&self) -> Option<M> {
        let (m, k) = (&self.0, 1.0 / self.det());
        let n = M([m[3] * k, -m[1] * k, -m[2] * k, m[0] * k, 0.0, 0.0]);
        let v = n.p((-m[4], -m[5]));
        k.is_finite().then_some(M([n.0[0], n.0[1], n.0[2], n.0[3], v.0, v.1]))
    }
}

// =================================================================== Lesen

/// Erste Stelle von `was` in `s`.
#[inline(never)]
fn finden(s: &[u8], was: &[u8]) -> Option<usize> {
    s.windows(was.len()).position(|w| w == was)
}

/// Ohne Leerzeichen und Umbrüche am Rand. Einmal im Abbild, wie auch
/// [`teilen`].
#[inline(never)]
fn rein(s: &[u8]) -> &[u8] {
    s.trim_ascii()
}

/// `s` vor und nach dem ersten Zeichen aus `bei`; fehlt es, ist der Rest leer.
#[inline(never)]
fn teilen<'a>(s: &'a [u8], bei: &[u8]) -> (&'a [u8], &'a [u8]) {
    let n = s.iter().position(|c| bei.contains(c)).unwrap_or(s.len());
    (&s[..n], s.get(n + 1..).unwrap_or(b""))
}

const LEER: &[u8] = b" \n\t\r";

/// Wievieltes Wort von `liste` ist `name` (gross oder klein geschrieben)? Als
/// `match` über Texte wäre das im Abbild mehrmals so gross.
#[inline(never)]
fn nummer(liste: &str, name: &[u8]) -> usize {
    liste.split(' ').position(|w| name.eq_ignore_ascii_case(w.as_bytes())).unwrap_or(usize::MAX)
}

struct Leser<'a> {
    d: &'a [u8],
    p: usize,
}

#[derive(Clone, Copy)]
struct Marke<'a> {
    name: &'a [u8],
    attr: &'a [u8],
    ende: bool,
    leer: bool,
}

impl<'a> Leser<'a> {
    /// Nächste Marke; Text, Kommentare und Angaben zum Dokument überlesen.
    #[inline(never)]
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn marke(&mut self) -> Option<Marke<'a>> {
        loop {
            self.p += self.d.get(self.p..)?.iter().position(|&c| c == b'<')? + 1;
            let rest = &self.d[self.p..];
            let bis: &[u8] = match rest {
                [b'!', b'-', b'-', ..] => b"-->",
                [b'!', b'[', ..] => b"]]>",
                [b'!' | b'?', ..] => b">",
                _ => {
                    // `>` in Anführungszeichen beendet die Marke nicht
                    let mut in_wert = 0;
                    let n = rest.iter().position(|&c| {
                        if in_wert == 0 && (c == b'"' || c == b'\'') {
                            in_wert = c;
                        } else if c == in_wert {
                            in_wert = 0;
                        }
                        in_wert == 0 && c == b'>'
                    })?;
                    self.p += n + 1;
                    let s = &rest[..n];
                    let (ende, s) = s.strip_prefix(b"/").map_or((false, s), |s| (true, s));
                    let (leer, s) = s.strip_suffix(b"/").map_or((false, s), |s| (true, s));
                    let (name, attr) = teilen(s, LEER);
                    let name = name.strip_prefix(b"svg:").unwrap_or(name);
                    return Some(Marke { name, attr, ende, leer });
                }
            };
            self.p += finden(rest, bis)? + bis.len();
        }
    }

    /// Bis hinter das Ende der eben gelesenen Marke.
    fn ueberspringen(&mut self) {
        let mut offen = 1;
        while offen > 0
            && let Some(m) = self.marke()
        {
            offen += i32::from(!m.ende && !m.leer) - i32::from(m.ende);
        }
    }
}

/// Nächstes Attribut (Name, Wert) aus `s`.
#[inline(never)]
fn attribut<'a>(s: &mut &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
    let (name, rest) = teilen(s, b"=");
    let rest = rein(rest);
    let &q = rest.first()?;
    let (wert, rest) = if q == b'"' || q == b'\'' { teilen(&rest[1..], &[q]) } else { teilen(rest, LEER) };
    *s = rest;
    // Attribute ohne Wert davor weglassen
    let mut name = rein(name);
    while let (_, r @ [_, ..]) = teilen(name, LEER) {
        name = r;
    }
    Some((name.strip_prefix(b"xlink:").unwrap_or(name), rein(wert)))
}

impl<'a> Marke<'a> {
    #[inline(never)]
    fn wert(&self, name: &str) -> Option<&'a [u8]> {
        let mut s = self.attr;
        while let Some((n, w)) = attribut(&mut s) {
            if n.eq_ignore_ascii_case(name.as_bytes()) {
                return Some(w);
            }
        }
        None
    }
}

/// Bis zu vier Längen, abwechselnd waagrecht und senkrecht. Es gilt die erste
/// Marke, die eine nennt, sonst der Anteil `sonst`; `ganz` sind 100 %.
#[inline(never)]
fn vier(marken: &[Marke], namen: &str, ganz: P, sonst: [f32; 4]) -> [f32; 4] {
    let (mut w, mut seiten) = (sonst, [ganz.0, ganz.1].into_iter().cycle());
    for (w, name) in w.iter_mut().zip(namen.split(' ')) {
        let ganz = seiten.next().unwrap_or(0.0);
        *w = marken.iter().find_map(|m| m.wert(name)).and_then(|t| laenge(t, ganz)).unwrap_or(*w * ganz);
    }
    w
}

fn weiter(s: &[u8]) -> &[u8] {
    &s[s.iter().position(|c| !c.is_ascii_whitespace() && *c != b',').unwrap_or(s.len())..]
}

/// Zahl am Anfang von `s`; davor dürfen Leerzeichen und Kommas stehen.
#[inline(never)]
fn zahl(s: &mut &[u8]) -> Option<f32> {
    let mut r = weiter(s);
    let minus = r.first() == Some(&b'-');
    if let Some(b'-' | b'+') = r.first() {
        r = &r[1..];
    }
    let (mut w, mut teiler, mut komma, mut ziffern) = (0.0f32, 1.0f32, false, false);
    while let Some(&z) = r.first() {
        match z {
            b'0'..=b'9' => {
                ziffern = true;
                // (mehr Stellen, als ein f32 hat, ändern nichts mehr)
                if teiler < 1e9 {
                    w = w * 10.0 + f32::from(z - b'0');
                    teiler *= if komma { 10.0 } else { 1.0 };
                }
            }
            b'.' if !komma => komma = true,
            _ => break,
        }
        r = &r[1..];
    }
    w /= teiler;
    if let [b'e' | b'E', rest @ ..] = r {
        let weniger = rest.first() == Some(&b'-');
        let h = if let Some(b'-' | b'+') = rest.first() { &rest[1..] } else { rest };
        let n = h.iter().position(|c| !c.is_ascii_digit()).unwrap_or(h.len());
        if n > 0 {
            for _ in 0..h[..n].iter().fold(0, |a: u32, z| (a * 10 + u32::from(z - b'0')).min(40)) {
                w *= if weniger { 0.1 } else { 10.0 };
            }
            r = &h[n..];
        }
    }
    *s = r;
    (ziffern && w < 1e9).then_some(if minus { -w } else { w })
}

/// Zahlen der Reihe nach in `ziel`; wie viele es waren.
fn zahlen(mut s: &[u8], ziel: &mut [f32]) -> usize {
    ziel.iter_mut().map_while(|z| zahl(&mut s).map(|w| *z = w)).count()
}

/// Länge mit Einheit in Punkten; `ganz` = 100 %.
#[inline(never)]
fn laenge(mut s: &[u8], ganz: f32) -> Option<f32> {
    let w = zahl(&mut s)?;
    const JE: [f32; 9] = [16.0, 16.0, 16.0, 8.0, 4.0 / 3.0, 96.0 / 25.4, 96.0 / 2.54, 96.0, 1.0];
    Some(w * if s.first() == Some(&b'%') { ganz / 100.0 } else { JE[nummer("em rem pc ex pt mm cm in", s).min(8)] })
}

const NAMEN: &str = "black white red green blue gray grey silver lightgray lightgrey darkgray darkgrey whitesmoke yellow gold orange \
                     darkorange tomato crimson pink brown maroon purple navy teal lime cyan magenta";
const FARBEN: [u32; 28] = [
    0, 0xFFFFFF, 0xFF0000, 0x8000, 0xFF, 0x808080, 0x808080, 0xC0C0C0, 0xD3D3D3, 0xD3D3D3, 0xA9A9A9, 0xA9A9A9, 0xF5F5F5, 0xFFFF00, 0xFFD700, 0xFFA500,
    0xFF8C00, 0xFF6347, 0xDC143C, 0xFFC0CB, 0xA52A2A, 0x800000, 0x800080, 0x80, 0x8080, 0xFF00, 0xFFFF, 0xFF00FF,
];

/// `#rgb`, `#rrggbb` (auch mit Deckkraft), `rgb()`, `rgba()`, Namen →
/// 0xAARRGGBB.
#[inline(never)]
fn farbe(s: &[u8]) -> Option<u32> {
    // r, g, b, Deckkraft
    let mut k = [255.0f32; 4];
    if let Some(h) = s.strip_prefix(b"#") {
        let je = if h.len() < 5 { 1 } else { 2 };
        if !matches!(h.len(), 3 | 4 | 6 | 8) {
            return None;
        }
        for (k, z) in k.iter_mut().zip(h.chunks(je)) {
            let v = z.iter().try_fold(0, |v, &c| Some(v * 16 + char::from(c).to_digit(16)?))?;
            *k = (v * if je == 1 { 17 } else { 1 }) as f32;
        }
    } else if s.len() > 3 && s[..3].eq_ignore_ascii_case(b"rgb") {
        let mut r = teilen(s, b"(").1;
        for (i, k) in k.iter_mut().enumerate() {
            let Some(w) = zahl(&mut r) else {
                if i == 3 { break } else { return None }
            };
            *k = w * if r.first() == Some(&b'%') { 2.55 } else if i == 3 { 255.0 } else { 1.0 };
            // „%“, „/“ und Abstände davor
            r = &r[r.iter().position(|c| !matches!(c, b'%' | b'/' | b' ')).unwrap_or(r.len())..];
        }
    } else {
        return FARBEN.get(nummer(NAMEN, s)).map(|f| f | 0xFF00_0000);
    }
    let b = k.map(|w| (w + 0.5) as u8);
    Some(u32::from_be_bytes([b[3], b[0], b[1], b[2]]))
}

/// `matrix()`, `translate()`, `scale()`, `rotate()`, `skewX()`, `skewY()`.
#[inline(never)]
#[cfg_attr(target_os = "espidf", optimize(size))]
fn abbildung(mut s: &[u8]) -> M {
    let mut m = GLEICH;
    while let (name, werte @ [_, ..]) = teilen(s, b"(") {
        let mut w = [0.0f32; 6];
        let n = zahlen(werte, &mut w);
        let name = nummer("scale matrix translate rotate skewX skewY", rein(weiter(name)));
        let (si, co) = (w[0].to_radians().sin(), w[0].to_radians().cos());
        let (x, y) = (w[1], w[2]);
        m = m.mal(M(match name {
            0 => [w[0], 0.0, 0.0, if n > 1 { x } else { w[0] }, 0.0, 0.0],
            1 if n == 6 => w,
            2 => [1.0, 0.0, 0.0, 1.0, w[0], x],
            3 => [co, si, -si, co, x - co * x + si * y, y - si * x - co * y],
            4 => [1.0, 0.0, si / co, 1.0, 0.0, 0.0],
            5 => [1.0, si / co, 0.0, 1.0, 0.0, 0.0],
            _ => GLEICH.0,
        }));
        s = teilen(werte, b")").1;
    }
    m
}

/// Kasten aus `viewBox`.
fn sicht(m: &Marke) -> Option<[f32; 4]> {
    let mut v = [0.0; 4];
    (zahlen(m.wert("viewBox")?, &mut v) == 4 && v[2] > 0.0 && v[3] > 0.0).then_some(v)
}

/// `viewBox` samt `preserveAspectRatio` in einen Kasten `w` × `h` legen.
fn einpassen(m: &Marke, [x, y, b, h]: [f32; 4], (w, hoch): P) -> M {
    let wie = m.wert("preserveAspectRatio").unwrap_or(b"");
    let hat = |s: &str| finden(wie, s.as_bytes()).is_some();
    let (mut kx, mut ky) = (w / b, hoch / h);
    if !hat("none") {
        kx = if hat("slice") { kx.max(ky) } else { kx.min(ky) };
        ky = kx;
    }
    let lage = |min: &str, max: &str| if hat(min) { 0.0 } else if hat(max) { 1.0 } else { 0.5 };
    M([kx, 0.0, 0.0, ky, (w - b * kx) * lage("xMin", "xMax") - x * kx, (hoch - h * ky) * lage("YMin", "YMax") - y * ky])
}

// =================================================================== Pfade

/// Punktarten: Anfang eines Teils, Punkt in einer Kurve, letzter eines
/// geschlossenen Teils (liegt auf dem Anfang).
const AB: u8 = 1;
const RUND: u8 = 2;
const ZU: u8 = 4;

struct Pfad {
    p: Vec<(P, u8)>,
    /// Gerätepunkte je Punkt der Zeichnung: So fein werden Kurven.
    k: f32,
    start: P,
    hier: P,
    offen: bool,
    /// Kein Speicher für mehr Punkte
    knapp: bool,
}

impl Pfad {
    fn ab(&mut self, p: P) {
        (self.start, self.hier, self.offen) = (p, p, false);
    }

    /// Mehr Punkte nimmt er nicht.
    fn voll(&self) -> bool {
        self.p.len() + 2 >= KANTEN
    }

    #[inline(never)]
    fn hin(&mut self, p: P, art: u8) {
        self.knapp |= !platz(&mut self.p, 2);
        if !self.knapp && !self.voll() {
            if !self.offen {
                self.p.push((self.hier, AB));
                self.offen = true;
            }
            self.p.push((p, art));
        }
        self.hier = p;
    }

    fn zu(&mut self) {
        if self.offen {
            self.hin(self.start, ZU);
            self.offen = false;
        }
    }

    /// Kubische Kurve; Abweichung von den Sehnen unter 1/8 Gerätepunkt.
    fn kurve(&mut self, b: P, c: P, d: P) {
        if self.voll() {
            return;
        }
        let a = self.hier;
        let krumm = |a: P, b: P, c: P| (a.0 - 2.0 * b.0 + c.0).abs() + (a.1 - 2.0 * b.1 + c.1).abs();
        let n = (krumm(a, b, c).max(krumm(b, c, d)) * self.k * 6.0).sqrt().ceil().clamp(1.0, 60.0);
        for i in 1..=n as i32 {
            let t = i as f32 / n;
            let u = 1.0 - t;
            let g = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let m = |f: fn(P) -> f32| g[0] * f(a) + g[1] * f(b) + g[2] * f(c) + g[3] * f(d);
            self.hin((m(|p| p.0), m(|p| p.1)), if i == n as i32 { 0 } else { RUND });
        }
    }

    /// Bogen einer Ellipse um den Ursprung von `m` (Halbmesser 1) von `t` um
    /// `weit`.
    fn bogen(&mut self, m: M, t: f32, weit: f32) {
        if self.voll() {
            return;
        }
        let gross = m.0[..4].iter().fold(0.0f32, |a, w| a.max(w.abs()));
        let n = (weit.abs() * (gross * self.k).sqrt()).ceil().clamp(1.0, 90.0);
        for i in 1..=n as i32 {
            let w = t + weit * i as f32 / n;
            self.hin(m.p((w.cos(), w.sin())), if i == n as i32 { 0 } else { RUND });
        }
    }

    fn ellipse(&mut self, [x, y, rx, ry]: [f32; 4]) {
        if rx > 0.0 && ry > 0.0 {
            self.ab((x + rx, y));
            self.bogen(M([rx, 0.0, 0.0, ry, x, y]), 0.0, core::f32::consts::TAU);
            // der Bogen endet auf dem Anfang: überall rund
            self.p.iter_mut().for_each(|p| p.1 |= RUND);
            self.zu();
        }
    }

    #[inline(never)]
    fn rechteck(&mut self, [x, y, w, h]: [f32; 4], (rx, ry): P) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let (rx, ry) = (rx.min(w / 2.0).max(0.0), ry.min(h / 2.0).max(0.0));
        self.ab((x + rx, y));
        for (i, (cx, cy)) in [(x + w - rx, y + ry), (x + w - rx, y + h - ry), (x + rx, y + h - ry), (x + rx, y + ry)].into_iter().enumerate() {
            let t = (i as f32 - 1.0) * core::f32::consts::FRAC_PI_2;
            let m = M([rx, 0.0, 0.0, ry, cx, cy]);
            // Beginn der Rundung, ohne Rundung die Ecke selbst
            self.hin(m.p([(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)][i]), 0);
            if rx > 0.0 && ry > 0.0 {
                self.bogen(m, t, core::f32::consts::FRAC_PI_2);
            }
        }
        self.zu();
    }

    /// Bogen wie im Befehl `A` (Anhang B.2.4 der Vorgabe).
    #[inline(never)]
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn bogen_bis(&mut self, w: &[f32; 7]) {
        let (a, z) = (self.hier, (w[5], w[6]));
        let (mut rx, mut ry) = (w[0].abs(), w[1].abs());
        if rx < 1e-6 || ry < 1e-6 || a == z {
            return self.hin(z, 0);
        }
        let (si, co) = (w[2].to_radians().sin(), w[2].to_radians().cos());
        let (dx, dy) = ((a.0 - z.0) / 2.0, (a.1 - z.1) / 2.0);
        // im Kreis mit Halbmesser 1
        let (px, py) = ((co * dx + si * dy) / rx, (co * dy - si * dx) / ry);
        let l = px * px + py * py;
        if l > 1.0 {
            (rx, ry) = (rx * l.sqrt(), ry * l.sqrt());
        }
        let k = (1.0 / l - 1.0).max(0.0).sqrt() * if (w[3] != 0.0) == (w[4] != 0.0) { -1.0 } else { 1.0 };
        let kleiner = l.sqrt().max(1.0);
        let (px, py) = (px / kleiner, py / kleiner);
        let (cx, cy) = (k * py, -k * px);
        let m = M([co * rx, si * rx, -si * ry, co * ry, 0.0, 0.0]);
        let v = m.p((cx, cy));
        let m = M([m.0[0], m.0[1], m.0[2], m.0[3], v.0 + (a.0 + z.0) / 2.0, v.1 + (a.1 + z.1) / 2.0]);
        // (`atan2` für f64 ist ohnehin im Abbild, die für f32 nicht)
        let winkel = |x: f32, y: f32| f64::from(y).atan2(f64::from(x)) as f32;
        let t = winkel(px - cx, py - cy);
        let mut weit = winkel(-px - cx, -py - cy) - t;
        if w[4] != 0.0 && weit < 0.0 {
            weit += core::f32::consts::TAU;
        } else if w[4] == 0.0 && weit > 0.0 {
            weit -= core::f32::consts::TAU;
        }
        self.bogen(m, t, weit);
        if !self.voll()
            && let Some(p) = self.p.last_mut()
        {
            p.0 = z;
        }
        self.hier = z;
    }

    /// Attribut `d`; bei einem Fehler bleibt, was davor steht.
    #[inline(never)]
    fn lesen(&mut self, mut s: &[u8]) {
        let (mut befehl, mut davor, mut griff) = (0u8, 0u8, (0.0, 0.0));
        loop {
            s = weiter(s);
            match s.first() {
                None => return,
                Some(c) if c.is_ascii_alphabetic() => (befehl, s) = (*c, &s[1..]),
                Some(_) if befehl | 32 == b'z' => return,
                _ => {}
            }
            let art = befehl | 32;
            let n = match art {
                b'z' => {
                    self.zu();
                    self.ab(self.start);
                    davor = art;
                    continue;
                }
                b'm' | b'l' | b't' => 2,
                b'h' | b'v' => 1,
                b's' | b'q' => 4,
                b'c' => 6,
                b'a' => 7,
                _ => return,
            };
            let (hx, hy) = self.hier;
            let mut w = [0.0f32; 7];
            for i in 0..n {
                // Schalter des Bogens dürfen ohne Abstand stehen: „a1 1 0 01.5 2“
                let schalter = art == b'a' && (i == 3 || i == 4);
                let z = if schalter {
                    s = weiter(s);
                    let c = s.first().copied();
                    s = s.get(1..).unwrap_or(&[]);
                    c.filter(|c| matches!(c, b'0' | b'1')).map(|c| f32::from(c - b'0'))
                } else {
                    zahl(&mut s)
                };
                let Some(z) = z else { return };
                let quer = match art {
                    b'h' => true,
                    b'v' => false,
                    b'a' => i == 5,
                    _ => i % 2 == 0,
                };
                let fest = befehl < b'a' || art == b'a' && i < 5;
                w[i] = z + if fest { 0.0 } else if quer { hx } else { hy };
            }
            let p = |i: usize| (w[i], w[i + 1]);
            // gespiegelter Griff der Kurve davor
            let spiegel = |gleich: &[u8]| if gleich.contains(&davor) { (2.0 * hx - griff.0, 2.0 * hy - griff.1) } else { (hx, hy) };
            // quadratisch als kubisch
            let zwei = |a: P, g: P| (a.0 + (g.0 - a.0) * (2.0 / 3.0), a.1 + (g.1 - a.1) * (2.0 / 3.0));
            match art {
                b'm' => {
                    self.ab(p(0));
                    // weitere Zahlen sind Linien
                    befehl -= 1;
                }
                b'l' => self.hin(p(0), 0),
                b'h' => self.hin((w[0], hy), 0),
                b'v' => self.hin((hx, w[0]), 0),
                b'c' => {
                    griff = p(2);
                    self.kurve(p(0), p(2), p(4));
                }
                b's' => {
                    let g = spiegel(b"cs");
                    griff = p(0);
                    self.kurve(g, p(0), p(2));
                }
                b'q' | b't' => {
                    let z = p(n - 2);
                    griff = if art == b'q' { p(0) } else { spiegel(b"qt") };
                    self.kurve(zwei((hx, hy), griff), zwei(z, griff), z);
                }
                _ => self.bogen_bis(&w),
            }
            davor = art;
        }
    }
}

// =================================================================== Zeichnen

#[derive(Clone, Copy, PartialEq)]
enum Farbe<'a> {
    Keine,
    /// `currentColor`
    Schrift,
    Fest(u32),
    /// `url(#…)`
    Verlauf(&'a [u8]),
}

/// Stellen in der Liste der Marken ([`Zeichner::teil`])
const USE: usize = 7;
const SVG: usize = 8;

const RUNDE: usize = 3;
const ECKIG: usize = 4;
const SCHRAEG: usize = 5;

/// Was Kinder erben.
#[derive(Clone, Copy)]
struct Stand<'a> {
    m: M,
    /// Sichtbar ist nur dieser Teil des Bilds (ganze Punkte).
    rand: [f32; 4],
    schrift: u32,
    fuell: Farbe<'a>,
    strich: Farbe<'a>,
    fuell_deckt: f32,
    strich_deckt: f32,
    deckt: f32,
    /// `opacity` dieses Teils (die letzte Angabe gilt)
    eigen: f32,
    breite: f32,
    gerade: bool,
    /// Enden und Ecken ([`RUNDE`], [`ECKIG`], [`SCHRAEG`], sonst gerade ab
    /// bzw. spitz)
    enden: usize,
    ecken: usize,
    weg: bool,
    versteckt: bool,
}

/// Womit eine Form gefüllt wird: eine Farbe oder ein Verlauf (Abbildung der
/// Gerätepunkte auf seinen Weg 0…1).
struct Verlauf {
    m: M,
    rund: bool,
    stufen: Vec<(f32, u32)>,
}

/// Jeder der vier Kanäle (0–255) aus seiner Stelle im Punkt.
#[inline(always)]
fn kanaele(f: impl Fn(u32) -> u32) -> u32 {
    let (mut aus, mut s) = (0, 0);
    while s < 32 {
        aus |= f(s) << s;
        s += 8;
    }
    aus
}

impl Verlauf {
    fn bei(&self, x: f32, y: f32) -> u32 {
        let p = self.m.p((x, y));
        let t = if self.rund { (p.0 * p.0 + p.1 * p.1).sqrt() } else { p.0 };
        let i = self.stufen.iter().position(|s| s.0 > t).unwrap_or(self.stufen.len());
        let (Some(b), Some(a)) = (self.stufen.get(i), self.stufen.get(i.wrapping_sub(1))) else {
            // vor der ersten, nach der letzten Stufe
            return self.stufen[i.min(self.stufen.len() - 1)].1;
        };
        let f = ((t - a.0) / (b.0 - a.0) * 256.0) as u32;
        kanaele(|s| ((a.1 >> s & 255) * (256 - f) + (b.1 >> s & 255) * f) >> 8)
    }
}

struct Zeichner<'a, 'z> {
    d: &'a [u8],
    /// Text der `<style>`
    regeln: Vec<&'a [u8]>,
    /// 0xAARRGGBB, Farben schon mit der Deckkraft malgenommen
    px: &'z mut [u32],
    w: usize,
    /// `viewBox` für Prozente
    ganz: P,
    arbeit: i32,
    kanten: Vec<[f32; 4]>,
    rechnen: Vec<f32>,
    /// Der Speicher reichte nicht: kein Bild
    knapp: bool,
}

/// Passt `wahl` (`.a`, `#b`, `path.c`; von `x y` zählt nur das letzte) auf
/// die Marke?
/// Wählt die Auswahl eine Marke dieses Namens mit diesen Klassen und dieser
/// `id`? `mehr` zählt, was es zu lesen gab.
fn passt(wahl: &[u8], marke: &[u8], [klassen, id]: [&[u8]; 2], mehr: &mut usize) -> bool {
    let mut wahl = rein(wahl);
    while let (_, r @ [_, ..]) = teilen(wahl, b" \n\t>") {
        wahl = rein(r);
    }
    let (name, _) = teilen(wahl, b".#");
    let mut rest = &wahl[name.len()..];
    let mut gut = !wahl.is_empty() && (name.is_empty() || name == b"*" || name.eq_ignore_ascii_case(marke));
    while let [art, r @ ..] = rest {
        let (soll, _) = teilen(r, b".#");
        rest = &r[soll.len()..];
        let (mut ist, mut da) = (if *art == b'.' { klassen } else { id }, false);
        *mehr += ist.len();
        while !ist.is_empty() {
            let (k, r) = teilen(ist, LEER);
            (da, ist) = (da || k == soll, r);
        }
        gut &= da;
    }
    gut
}

#[inline(never)]
fn malfarbe<'a>(w: &'a [u8], alt: Farbe<'a>) -> Farbe<'a> {
    match nummer("none transparent currentcolor", w) {
        0 | 1 => Farbe::Keine,
        2 => Farbe::Schrift,
        _ if w.starts_with(b"url(") => {
            Farbe::Verlauf(teilen(teilen(w, b"#").1, b"\"') ").0)
        }
        _ => farbe(w).map_or(alt, Farbe::Fest),
    }
}

impl<'a> Stand<'a> {
    /// Eigenschaft aus Attribut oder CSS; Unbekanntes ändert nichts.
    #[inline(never)]
    fn setzen(&mut self, name: &[u8], w: &'a [u8]) {
        let w = rein(teilen(w, b"!").0);
        let was = nummer("fill stop-color stroke color opacity fill-opacity stop-opacity stroke-opacity stroke-width fill-rule stroke-linecap stroke-linejoin display visibility", name);
        let zahl = laenge(w, if was == 8 { 100.0 } else { 1.0 });
        let wort = nummer("none hidden evenodd round square bevel", w);
        match was {
            0 | 1 => self.fuell = malfarbe(w, self.fuell),
            2 => self.strich = malfarbe(w, self.strich),
            3 => self.schrift = farbe(w).unwrap_or(self.schrift),
            4..=8 => {
                let ziel = match was {
                    4 => &mut self.eigen,
                    5 | 6 => &mut self.fuell_deckt,
                    7 => &mut self.strich_deckt,
                    _ => &mut self.breite,
                };
                *ziel = zahl.unwrap_or(*ziel).min(if was == 8 { SEITE } else { 1.0 }).max(0.0);
            }
            9 => self.gerade = wort == 2,
            10 => self.enden = wort,
            11 => self.ecken = wort,
            12 => self.weg = wort == 0,
            13 => self.versteckt = wort == 1,
            _ => {}
        }
    }

    fn farbe(&self, f: Farbe) -> u32 {
        if let Farbe::Fest(f) = f { f } else { self.schrift }
    }

    /// `name: wert; …`
    fn angaben(&mut self, mut s: &'a [u8]) {
        while !s.is_empty() {
            let (a, rest) = teilen(s, b";");
            let (name, w) = teilen(a, b":");
            self.setzen(rein(name), w);
            s = rest;
        }
    }
}

impl<'a> Zeichner<'a, '_> {
    /// Start der Marke mit dieser `id` und die Stelle dahinter.
    fn mit_id(&mut self, id: &[u8]) -> Option<(Marke<'a>, Leser<'a>)> {
        let mut l = Leser { d: self.d, p: 0 };
        self.arbeit -= self.d.len() as i32;
        while self.arbeit > 0 && !id.is_empty() {
            let m = l.marke()?;
            if !m.ende && m.wert("id") == Some(id) {
                return Some((m, l));
            }
        }
        None
    }

    /// Attribute, `<style>`, `style="…"`, `transform` und `opacity`.
    #[inline(never)]
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn erben(&mut self, m: &Marke<'a>, eltern: &Stand<'a>) -> Stand<'a> {
        let mut st = Stand { eigen: 1.0, weg: false, ..*eltern };
        let mut s = m.attr;
        while let Some((n, w)) = attribut(&mut s) {
            st.setzen(n, w);
        }
        let namen = ["class", "id"].map(|n| m.wert(n).unwrap_or(b""));
        for mut css in self.regeln.iter().copied() {
            let mut mehr = css.len();
            // (Ein Kommentar davor stört nicht: Von der Auswahl zählt nur das
            // letzte Glied. `@media …{a{…}` ergibt keine Angabe.)
            while let (mut wahl, rest @ [_, ..]) = teilen(css, b"{") {
                let (angaben, danach) = teilen(rest, b"}");
                let mut hier = false;
                while !wahl.is_empty() {
                    let (w, r) = teilen(wahl, b",");
                    (hier, wahl) = (hier || passt(w, m.name, namen, &mut mehr), r);
                }
                if hier {
                    st.angaben(angaben);
                }
                css = danach;
                if mehr >= self.arbeit.max(0) as usize {
                    break;
                }
            }
            self.arbeit = self.arbeit.saturating_sub(mehr as i32);
        }
        // `css`: aus den Regeln der Seite (netsurf/c/svg.c)
        for n in ["css", "style"] {
            st.angaben(m.wert(n).unwrap_or(b""));
        }
        st.m = st.m.mal(abbildung(m.wert("transform").unwrap_or(b"")));
        st.deckt *= st.eigen;
        st
    }

    /// Kinder bis zur Marke am Ende.
    fn inhalt(&mut self, l: &mut Leser<'a>, st: &Stand<'a>, tiefe: u32) {
        while let Some(m) = l.marke()
            && !m.ende
        {
            if self.arbeit <= 0 {
                l.p = l.d.len();
                return;
            }
            self.teil(m, l, st, tiefe);
        }
    }

    fn teil(&mut self, m: Marke<'a>, l: &mut Leser<'a>, eltern: &Stand<'a>, tiefe: u32) {
        self.arbeit -= m.attr.len() as i32 + 8;
        let name = nummer("path rect circle ellipse line polyline polygon use svg g a switch", m.name);
        let form = name < SVG;
        if name < 12 {
            let mut st = self.erben(&m, eltern);
            if !st.weg && tiefe < TIEFE {
                if name == USE {
                    self.verweis(&m, st, tiefe);
                } else if form {
                    self.form(&m, name, &st);
                } else if !m.leer {
                    if name == SVG && tiefe > 0 {
                        self.fenster(&m, &m, &mut st);
                    }
                    return self.inhalt(l, &st, tiefe + 1);
                }
            }
        }
        if !m.leer {
            l.ueberspringen();
        }
    }

    /// Lage und Grösse eines `<symbol>` oder `<svg>` im Bild: `wo` nennt x, y,
    /// Breite und Höhe, `m` die `viewBox`.
    #[inline(never)]
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn fenster(&self, wo: &Marke, m: &Marke, st: &mut Stand) {
        let [x, y, w, h] = vier(&[*wo, *m], "x y width height", self.ganz, [0.0, 0.0, 1.0, 1.0]);
        st.m = st.m.mal(M([1.0, 0.0, 0.0, 1.0, x, y]));
        // Was übersteht, ist nicht zu sehen
        let (a, b, r) = (st.m.p((0.0, 0.0)), st.m.p((w, h)), &mut st.rand);
        let ganz = |x: f32| (x + 0.5).floor();
        *r = [r[0].max(ganz(a.0.min(b.0))), r[1].max(ganz(a.1.min(b.1))), r[2].min(ganz(a.0.max(b.0))), r[3].min(ganz(a.1.max(b.1)))];
        if let Some(v) = sicht(m) {
            st.m = st.m.mal(einpassen(m, v, (w, h)));
        }
    }

    #[inline(never)]
    fn verweis(&mut self, m: &Marke<'a>, mut st: Stand<'a>, tiefe: u32) {
        let Some(id) = m.wert("href").and_then(|h| h.strip_prefix(b"#")) else { return };
        let Some((ziel, mut l)) = self.mit_id(id) else { return };
        if nummer("symbol svg", ziel.name) < 2 {
            self.fenster(m, &ziel, &mut st);
            let st = self.erben(&ziel, &st);
            if !ziel.leer {
                self.inhalt(&mut l, &st, tiefe + 1);
            }
        } else {
            let [x, y, ..] = vier(&[*m], "x y", self.ganz, [0.0; 4]);
            st.m = st.m.mal(M([1.0, 0.0, 0.0, 1.0, x, y]));
            self.teil(ziel, &mut l, &st, tiefe + 1);
        }
    }

    #[inline(never)]
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn form(&mut self, m: &Marke<'a>, name: usize, st: &Stand<'a>) {
        let k = st.m.det().abs().sqrt();
        if st.versteckt || self.knapp || !(k > 0.0 && k < 1e6) {
            return;
        }
        let mut f = Pfad { p: Vec::new(), k, start: (0.0, 0.0), hier: (0.0, 0.0), offen: false, knapp: false };
        let was = ["", "x y width height", "cx cy r r", "cx cy rx ry", "x1 y1 x2 y2"].get(name).unwrap_or(&"");
        let w = vier(&[*m], was, self.ganz, [0.0; 4]);
        match name {
            0 => f.lesen(m.wert("d").unwrap_or(b"")),
            1 => {
                let [rx, ry] = ["rx", "ry"].map(|n| m.wert(n).and_then(|w| laenge(w, self.ganz.0)));
                f.rechteck(w, (rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0)));
            }
            2 | 3 => f.ellipse(w),
            4 => {
                f.ab((w[0], w[1]));
                f.hin((w[2], w[3]), 0);
            }
            _ => {
                let (mut s, mut erster) = (m.wert("points").unwrap_or(b""), true);
                while let (Some(x), Some(y)) = (zahl(&mut s), zahl(&mut s)) {
                    if erster { f.ab((x, y)) } else { f.hin((x, y), 0) }
                    erster = false;
                }
                if name == 6 {
                    f.zu();
                }
            }
        }
        self.knapp = f.knapp;
        // (für Verläufe über die ganze Form)
        let mut kasten = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for &((x, y), _) in &f.p {
            kasten = [kasten[0].min(x), kasten[1].min(y), kasten[2].max(x), kasten[3].max(y)];
        }
        self.kanten.clear();
        if st.fuell != Farbe::Keine {
            let mut start = (0.0, 0.0);
            for (i, &(p, art)) in f.p.iter().enumerate() {
                if art & AB != 0 {
                    start = p;
                } else {
                    self.kante(&st.m, f.p[i - 1].0, p);
                }
                // jeder Teil gilt beim Füllen als geschlossen
                if f.p.get(i + 1).is_none_or(|n| n.1 & AB != 0) {
                    self.kante(&st.m, p, start);
                }
            }
            self.fuellen(st, st.fuell, st.fuell_deckt, st.gerade, &kasten);
        }
        if st.strich != Farbe::Keine && st.breite > 0.0 {
            self.kanten.clear();
            for teil in f.p.chunk_by(|_, b| b.1 & AB == 0) {
                self.strich(teil, st);
            }
            self.fuellen(st, st.strich, st.strich_deckt, false, &kasten);
        }
    }

    fn kante(&mut self, m: &M, a: P, b: P) {
        self.knapp |= !platz(&mut self.kanten, 1);
        if !self.knapp && self.kanten.len() < KANTEN {
            let (a, b) = (m.p(a), m.p(b));
            self.kanten.push([a.0, a.1, b.0, b.1]);
        }
    }

    /// Ein Stück Strich; alle laufen gleich herum, so zählt Überlapptes
    /// einfach.
    fn vieleck(&mut self, m: &M, p: &[P]) {
        let paare = || p.iter().zip(p.iter().cycle().skip(1));
        let links = paare().map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f32>() < 0.0;
        for (&a, &b) in paare() {
            if links { self.kante(m, b, a) } else { self.kante(m, a, b) }
        }
    }

    #[inline(never)]
    fn scheibe(&mut self, st: &Stand, m: P) {
        let r = st.breite / 2.0;
        let n = (4.0 * (r * st.m.det().abs().sqrt()).sqrt()).ceil().clamp(6.0, 32.0) as usize;
        let mut davor = (m.0 + r, m.1);
        // (gleich herum wie in `vieleck`)
        for i in 1..=n {
            let w = (i % n) as f32 / n as f32 * core::f32::consts::TAU;
            let p = (m.0 + r * w.cos(), m.1 + r * w.sin());
            self.kante(&st.m, davor, p);
            davor = p;
        }
    }

    /// Ecke bei `m` zwischen den Richtungen `d` und `e` (Länge = halbe Breite).
    #[inline(never)]
    fn ecke(&mut self, st: &Stand, m: P, d: P, art: u8, e: P) {
        if art & RUND == 0 && st.ecken == RUNDE {
            return self.scheibe(st, m);
        }
        // aussen liegt die Seite, von der die Linie wegbiegt
        let s = if d.0 * e.1 - d.1 * e.0 > 0.0 { 1.0 } else { -1.0 };
        let (a, b) = ((s * d.1, -s * d.0), (s * e.1, -s * e.0));
        let r = st.breite / 2.0;
        let mut g = 1.0 + (d.0 * e.0 + d.1 * e.1) / (r * r);
        // Spitze bis zum Vierfachen der Breite, sonst schräg
        if !(g >= 0.125) || art & RUND != 0 || st.ecken == SCHRAEG {
            g = 2.0;
        }
        let q = |p: P| (m.0 + p.0, m.1 + p.1);
        self.vieleck(&st.m, &[m, q(a), q(((a.0 + b.0) / g, (a.1 + b.1) / g)), q(b)]);
    }

    #[inline(never)]
    fn strich(&mut self, teil: &[(P, u8)], st: &Stand) {
        let r = st.breite / 2.0;
        let zu = teil.last().is_some_and(|p| p.1 & ZU != 0);
        // Richtung der ersten und der letzten Strecke (Länge r)
        let (mut erste, mut letzte) = (None::<P>, None::<(P, u8)>);
        for w in teil.windows(2) {
            let ((a, art), (b, _)) = (w[0], w[1]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = (dx * dx + dy * dy).sqrt();
            if l < 1e-6 {
                continue;
            }
            let d = (dx / l * r, dy / l * r);
            if let Some((davor, _)) = letzte {
                self.ecke(st, a, davor, art, d);
            }
            let (mut a, mut b) = (a, b);
            if !zu && st.enden == ECKIG {
                if core::ptr::eq(w, &teil[..2]) {
                    a = (a.0 - d.0, a.1 - d.1);
                }
                if core::ptr::eq(w, &teil[teil.len() - 2..]) {
                    b = (b.0 + d.0, b.1 + d.1);
                }
            }
            self.vieleck(&st.m, &[(a.0 + d.1, a.1 - d.0), (b.0 + d.1, b.1 - d.0), (b.0 - d.1, b.1 + d.0), (a.0 - d.1, a.1 + d.0)]);
            erste = erste.or(Some(d));
            letzte = Some((d, w[1].1));
        }
        let (Some(a), Some(b)) = (teil.first(), teil.last()) else { return };
        if zu && let (Some(d), Some((e, art))) = (erste, letzte) {
            self.ecke(st, a.0, e, art, d);
        } else if st.enden == RUNDE {
            // (auch ein Punkt: Strecke ohne Länge)
            self.scheibe(st, a.0);
            self.scheibe(st, b.0);
        }
    }

    /// Verlauf mit dieser `id`; fehlende Angaben kommen aus `href`.
    #[inline(never)]
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn verlauf(&mut self, v: &mut Verlauf, id: &[u8], st: &Stand<'a>, kasten: &[f32; 4]) -> Option<()> {
        let mut kette = Vec::new();
        let mut naechste = Some(id);
        while let Some(id) = naechste
            && kette.len() < 4
        {
            let (m, mut l) = self.mit_id(id)?;
            kette.push(m);
            while !m.leer
                && v.stufen.len() < 32
                && let Some(s) = l.marke()
                && !(s.ende && s.name == m.name)
            {
                if s.ende || nummer("stop", s.name) != 0 {
                    continue;
                }
                let s2 = self.erben(&s, &Stand { fuell: Farbe::Fest(0xFF00_0000), fuell_deckt: 1.0, ..*st });
                let farbe = s2.farbe(s2.fuell);
                let deckt = ((farbe >> 24) as f32 * s2.fuell_deckt) as u32;
                let ab = vier(&[s], "offset", (1.0, 1.0), [0.0; 4])[0].min(1.0).max(v.stufen.last().map_or(0.0, |s| s.0));
                v.stufen.push((ab, farbe & 0xFF_FFFF | deckt << 24));
            }
            naechste = m.wert("href").and_then(|h| h.strip_prefix(b"#"));
        }
        let wert = |name: &str| kette.iter().find_map(|m| m.wert(name));
        let fest = wert("gradientUnits") == Some(b"userSpaceOnUse");
        let ganz = if fest { self.ganz } else { (1.0, 1.0) };
        let mut m = st.m;
        if !fest {
            m = m.mal(M([kasten[2] - kasten[0], 0.0, 0.0, kasten[3] - kasten[1], kasten[0], kasten[1]]));
        }
        m = m.mal(abbildung(wert("gradientTransform").unwrap_or(b"")));
        v.rund = nummer("radialGradient", kette.first()?.name) == 0;
        let (was, sonst) = if v.rund { ("cx cy r r", [0.5; 4]) } else { ("x1 y1 x2 y2", [0.0, 0.0, 1.0, 0.0]) };
        let z = vier(&kette, was, ganz, sonst);
        let (x, y) = if v.rund { ((z[2], 0.0), (0.0, z[2])) } else { ((z[2] - z[0], z[3] - z[1]), (z[1] - z[3], z[2] - z[0])) };
        // ohne Länge (oder in einer Form ohne Fläche) gilt die letzte Stufe
        v.m = m.mal(M([x.0, x.1, y.0, y.1, z[0], z[1]])).umgekehrt().unwrap_or(M([0.0, 0.0, 0.0, 0.0, 2.0, 0.0]));
        (!v.stufen.is_empty()).then_some(())
    }

    /// Fläche zwischen den gesammelten Kanten malen.
    #[inline(never)]
    fn fuellen(&mut self, st: &Stand<'a>, farbe: Farbe<'a>, deckt: f32, gerade: bool, kasten: &[f32; 4]) {
        let mut verlauf = Verlauf { m: GLEICH, rund: false, stufen: Vec::new() };
        if let Farbe::Verlauf(id) = farbe {
            if self.verlauf(&mut verlauf, id, st, kasten).is_none() {
                return;
            }
        } else {
            verlauf.stufen.push((0.0, st.farbe(farbe)));
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for k in &self.kanten {
            (x0, x1) = (x0.min(k[0]).min(k[2]), x1.max(k[0]).max(k[2]));
            (y0, y1) = (y0.min(k[1]).min(k[3]), y1.max(k[1]).max(k[3]));
        }
        // (`as` begrenzt, auch NaN)
        let (l, o) = (x0.max(st.rand[0]) as usize, y0.max(st.rand[1]) as usize);
        let (r, u) = (x1.ceil().min(st.rand[2]) as usize, y1.ceil().min(st.rand[3]) as usize);
        if l >= r || o >= u {
            return;
        }
        let breit = r - l + 2;
        let band = (RECHNEN / breit).max(1);
        let zellen = self.rechnen.len().max(breit * band);
        let mehr = zellen - self.rechnen.len();
        self.knapp |= !platz(&mut self.rechnen, mehr);
        if self.knapp {
            return;
        }
        self.rechnen.resize(zellen, 0.0);
        let eine = (verlauf.stufen.len() == 1).then_some(verlauf.stufen[0].1);
        let deckt = deckt * st.deckt;
        for v0 in (o..u).step_by(band) {
            let h = band.min(u - v0);
            self.arbeit = self.arbeit.saturating_sub((self.kanten.len() + breit * h) as i32);
            if self.arbeit <= 0 {
                return;
            }
            let zellen = &mut self.rechnen[..breit * h];
            zellen.fill(0.0);
            let (lf, of) = (l as f32, v0 as f32);
            for k in &self.kanten {
                strecke(zellen, breit, h, (k[0] - lf, k[1] - of), (k[2] - lf, k[3] - of));
            }
            for (v, zeile) in zellen.chunks_exact(breit).enumerate() {
                let ziel = &mut self.px[(v0 + v) * self.w + l..][..r - l];
                let mut summe = 0.0;
                for (i, (z, q)) in ziel.iter_mut().zip(zeile).enumerate() {
                    summe += q;
                    let mut a: f32 = f32::abs(summe);
                    if gerade {
                        a -= 2.0 * (a / 2.0).floor();
                        a = a.min(2.0 - a);
                    }
                    if !(a >= 1.0 / 512.0) {
                        continue;
                    }
                    let f = eine.unwrap_or_else(|| verlauf.bei((l + i) as f32 + 0.5, (v0 + v) as f32 + 0.5));
                    let a = (a.min(1.0) * deckt * (f >> 24) as f32 + 0.5) as u32;
                    let voll = f | 0xFF00_0000;
                    *z = kanaele(|s| ((voll >> s & 255) * a + (*z >> s & 255) * (255 - a) + 127) / 255);
                }
            }
        }
    }
}

/// Die Marke `<svg>` und die Stelle dahinter.
fn wurzel(d: &[u8]) -> Option<(Marke<'_>, Leser<'_>)> {
    let mut l = Leser { d, p: 0 };
    let m = l.marke()?;
    (!m.ende && nummer("svg", m.name) == 0).then_some((m, l))
}

/// Eigene Grösse in Punkten; nennt die Datei keine, die der `viewBox` und true.
pub fn masse(d: &[u8]) -> Option<(u32, u32, bool)> {
    let (b, h, frei) = groesse(&wurzel(d)?.0);
    let ganz = |x: f32| (x + 0.5).clamp(1.0, SEITE) as u32;
    Some((ganz(b), ganz(h), frei))
}

#[inline(never)]
fn groesse(m: &Marke) -> (f32, f32, bool) {
    // Prozente bleiben hier 0
    let [w, h, ..] = vier(&[*m], "width height", (0.0, 0.0), [0.0; 4]);
    let [_, _, b, hoch] = sicht(m).unwrap_or([0.0, 0.0, 300.0, 150.0]);
    match (w > 0.0, h > 0.0) {
        (true, true) => (w, h, false),
        (true, false) => (w, w * hoch / b, false),
        (false, true) => (h * b / hoch, h, false),
        _ => (b, hoch, true),
    }
}

/// Bild in `w` × `h` Punkten nach `px` (0xAARRGGBB, Farben schon mit der
/// Deckkraft malgenommen). false: kein SVG oder zu wenig Speicher.
pub fn zeichnen(d: &[u8], px: &mut [u32], g: (u32, u32)) -> bool {
    zeichnen_mass(d, px, g, 0.0)
}

/// Wie [`zeichnen`]; `mass`: Bildpunkte je Punkt der Seite, 0: unbekannt.
/// Ohne `viewBox` und eigene Grösse ist der Kasten auf der Seite das Fenster.
pub fn zeichnen_mass(d: &[u8], px: &mut [u32], (w, h): (u32, u32), mass: f32) -> bool {
    let Some((m, mut l)) = wurzel(d) else { return false };
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 || px.len() < w * h || w > SEITE as usize || h > SEITE as usize {
        return false;
    }
    px.fill(0);
    let (b, hoch, frei) = groesse(&m);
    let v = sicht(&m).unwrap_or(if frei && mass > 0.0 { [0.0, 0.0, w as f32 / mass, h as f32 / mass] } else { [0.0, 0.0, b, hoch] });
    let mut regeln = Vec::new();
    let mut s = Leser { d, p: 0 };
    while regeln.len() < 8
        && let Some(m) = s.marke()
    {
        if nummer("style", m.name) == 0 && !m.ende && !m.leer {
            let rest = &d[s.p..];
            regeln.push(&rest[..finden(rest, b"</").unwrap_or(rest.len())]);
        }
    }
    let mut z = Zeichner { d, regeln, px, w, ganz: (v[2], v[3]), arbeit: ARBEIT, kanten: Vec::new(), rechnen: Vec::new(), knapp: false };
    let st = Stand {
        m: einpassen(&m, v, (w as f32, h as f32)),
        rand: [0.0, 0.0, w as f32, h as f32],
        schrift: 0xFF00_0000,
        fuell: Farbe::Fest(0xFF00_0000),
        strich: Farbe::Keine,
        fuell_deckt: 1.0,
        strich_deckt: 1.0,
        deckt: 1.0,
        eigen: 1.0,
        breite: 1.0,
        gerade: false,
        enden: 0,
        ecken: 0,
        weg: false,
        versteckt: false,
    };
    z.teil(m, &mut l, &st, 0);
    !z.knapp
}
