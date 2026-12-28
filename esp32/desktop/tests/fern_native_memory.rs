use desktop::{fern, shell};
use kern::{KernAlloc, sys};
use konsole::Spiel;
use pudding_core::input::Input;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn uhr() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as u64
}

struct FakeScanout(Mutex<(Vec<u16>, [u32; 50])>, AtomicBool);

impl sys::FernScanout for FakeScanout {
    fn streifen(&self, ziel: &mut kern::grafik::Puffer, y: usize, hoehe: usize, gesehen: Option<u32>) -> Result<Option<u32>, String> {
        let mut state = self.0.lock().unwrap();
        if y == 16 && self.1.swap(false, Relaxed) {
            state.0[0] ^= 0xffff;
            state.1[0] += 1;
        }
        let revision = state.1[y / sys::FERN_STREIFEN_H];
        if gesehen == Some(revision) { return Ok(None); }
        sys::panel_streifen(&state.0, false, ziel, y, hoehe).map_err(str::to_string)?;
        Ok(Some(revision))
    }
}

fn browser(port: u16) -> (mpsc::Receiver<(Vec<u8>, usize)>, mpsc::Sender<()>, TcpStream) {
    let (bilder, empfang) = mpsc::channel();
    let (bestaetigen, warte) = mpsc::channel();
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let pruefen = s.try_clone().unwrap();
    std::thread::spawn(move || {
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        s.write_all(b"GET /esp32test/ws HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").unwrap();
        let mut antwort = Vec::new();
        let mut b = [0; 1];
        while !antwort.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut b).unwrap();
            antwort.push(b[0]);
        }
        assert!(antwort.starts_with(b"HTTP/1.1 101 "));
        loop {
            let mut bild = Vec::new();
            let mut max_fragment = 0;
            let mut first = true;
            loop {
                let mut k = [0u8; 2];
                if s.read_exact(&mut k).is_err() { return; }
                assert_eq!(k[0] & 15, if first { 2 } else { 0 });
                first = false;
                let n = match k[1] {
                    126 => { let mut n = [0; 2]; s.read_exact(&mut n).unwrap(); usize::from(u16::from_be_bytes(n)) }
                    127 => { let mut n = [0; 8]; s.read_exact(&mut n).unwrap(); u64::from_be_bytes(n) as usize }
                    n => usize::from(n),
                };
                max_fragment = max_fragment.max(n);
                let offset = bild.len();
                bild.resize(offset + n, 0);
                s.read_exact(&mut bild[offset..]).unwrap();
                if k[0] & 0x80 != 0 { break; }
            }
            if bild[0] == 2 {
                assert_eq!(&bild[1..], &[0, 5, 0x20, 3]);
                continue;
            }
            if bilder.send((bild, max_fragment)).is_err() || warte.recv().is_err() { return; }
            if s.write_all(&[0x81, 0x81, 1, 2, 3, 4, b'z' ^ 1]).is_err() { return; }
        }
    });
    (empfang, bestaetigen, pruefen)
}

fn dekodieren(d: &[u8], bild: &mut [u16]) -> usize {
    assert_eq!(d[0], 1);
    let mut i = 1;
    let zahl = |i: usize| usize::from(u16::from_le_bytes([d[i], d[i + 1]]));
    let mut zeilen = 0;
    while i < d.len() {
        let (x, y, w, h) = (zahl(i), zahl(i + 2), zahl(i + 4), zahl(i + 6));
        i += 8;
        assert_eq!((x, w), (0, 1280));
        assert!(y.is_multiple_of(16) && h <= 16 && y + h <= 800);
        let mut p: Vec<u16> = Vec::with_capacity(w * h);
        while p.len() < w * h {
            let o = d[i];
            i += 1;
            let (art, len) = if o >> 6 == 3 {
                i += 1;
                (o >> 5 & 1, (usize::from(o & 31) << 8 | usize::from(d[i - 1])) + 1)
            } else {
                (o >> 6, usize::from(o & 63) + 1)
            };
            for _ in 0..len {
                let v = match art {
                    0 => p.last().copied().unwrap_or(0),
                    1 => p[p.len() - w],
                    _ => { i += 2; zahl(i - 2) as u16 }
                };
                p.push(v);
            }
        }
        assert_eq!(p.len(), w * h);
        bild[y * w..(y + h) * w].copy_from_slice(&p);
        zeilen += h;
    }
    zeilen
}

fn naechstes_bild(desktop: &mut desktop::Desktop, rx: &mpsc::Receiver<(Vec<u8>, usize)>) -> (Vec<u8>, usize) {
    let ende = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(bild) = rx.try_recv() { return bild; }
        assert!(Instant::now() < ende, "kein natives Fernbild; {}", fern::stand());
        let _ = desktop.update(&Input::default(), 0.016);
        std::thread::sleep(Duration::from_millis(8));
    }
}

fn pruefe_panel_rotation() {
    let (w, h) = (1280, 800);
    let logisch: Vec<u16> = (0..w * h).map(|p| (p ^ (p >> 16)) as u16).collect();
    for flip in [false, true] {
        let layout = pudding_core::present::Layout::new(w, h, h, w, flip);
        let mut panel = vec![0u16; w * h];
        for y in (0..h).step_by(8) {
            unsafe {
                pudding_core::present::drehen_skaliert(&logisch[y * w..(y + 8) * w], 8, (0, w), panel.as_mut_ptr(), y, &layout, false);
            }
        }
        let mut strip = kern::grafik::Puffer::neu(w, 16, 0);
        for y in (0..h).step_by(16) {
            sys::panel_streifen(&panel, flip, &mut strip, y, h).unwrap();
            assert_eq!(strip.px, logisch[y * w..(y + 16) * w]);
        }
    }
}

#[test]
fn fern_streamt_rauschen_mit_nativer_aufloesung() {
    pruefe_panel_rotation();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    fern::TEST_PORT.store(u32::from(port), Relaxed);
    desktop::dateiserver::FESTER_SCHLUESSEL.store(true, Relaxed);
    desktop::dateiserver::TEST_IP.store(u32::from(std::net::Ipv4Addr::LOCALHOST), Relaxed);
    let mut zufall = 1u32;
    let panel: Vec<u16> = (0..1280 * 800).map(|_| {
        zufall ^= zufall << 13;
        zufall ^= zufall >> 17;
        zufall ^= zufall << 5;
        zufall as u16
    }).collect();
    let scanout = Arc::new(FakeScanout(Mutex::new((panel, [1; 50])), AtomicBool::new(false)));
    assert!(sys::fern_scanout_setzen(scanout.clone()).is_ok());
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(1280, 800);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    shell::anwendungen_setzen(&desktop::anwendungen());
    let mut desktop = desktop::Desktop::neu(uhr);
    kern::starte_name("fern").unwrap();
    let bis = Instant::now() + Duration::from_secs(8);
    while Instant::now() < bis && !sys::fenster_liste().iter().any(|w| w.titel.starts_with("Remote control")) {
        let _ = desktop.update(&Input::default(), 0.016);
        std::thread::sleep(Duration::from_millis(8));
    }
    let abstuerze = kern::neue_abstuerze();
    assert!(!fern::schluessel().is_empty() && abstuerze.is_empty(), "Fern ist nicht gestartet: {abstuerze:?}");
    assert!(sys::fenster_liste().iter().any(|w| w.titel.starts_with("Remote control")));

    let (rx, ack, pruefen) = browser(port);
    let (erstes, fragment) = naechstes_bild(&mut desktop, &rx);
    assert!(erstes.len() > 2_000_000, "hochfrequentes Bild wurde nicht vollständig übertragen: {}", erstes.len());
    assert!(fragment <= 1 + 8 + 3 * 1280 * 16, "Fragment nicht begrenzt: {fragment}");
    let mut pixels = vec![0; 1280 * 800];
    assert_eq!(dekodieren(&erstes, &mut pixels), 800);
    {
        let state = scanout.0.lock().unwrap();
        for y in 0..800 {
            for x in 0..1280 {
                assert_eq!(pixels[y * 1280 + x], state.0[(1279 - x) * 800 + y]);
            }
        }
    }
    {
        let mut state = scanout.0.lock().unwrap();
        state.0[0] ^= 0xffff;
        state.1[0] += 1;
    }
    std::thread::sleep(Duration::from_millis(200));
    pruefen.set_nonblocking(true).unwrap();
    assert!(matches!(pruefen.peek(&mut [0]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock), "neues Bild vor Browserbestätigung");
    pruefen.set_nonblocking(false).unwrap();
    ack.send(()).unwrap();
    let (zweites, _) = naechstes_bild(&mut desktop, &rx);
    assert!(zweites.len() < 60_000, "nur ein Streifen sollte übertragen werden");
    assert_eq!(dekodieren(&zweites, &mut pixels), 16);
    assert_eq!(pixels[1279], scanout.0.lock().unwrap().0[0]);
    {
        let mut state = scanout.0.lock().unwrap();
        state.0[0] ^= 0x5a5a;
        state.1[0] += 1;
    }
    scanout.1.store(true, Relaxed);
    ack.send(()).unwrap();
    let (drittes, _) = naechstes_bild(&mut desktop, &rx);
    assert_eq!(dekodieren(&drittes, &mut pixels), 16);
    assert_ne!(pixels[1279], scanout.0.lock().unwrap().0[0]);
    ack.send(()).unwrap();
    let (viertes, _) = naechstes_bild(&mut desktop, &rx);
    assert_eq!(dekodieren(&viertes, &mut pixels), 16);
    assert_eq!(pixels[1279], scanout.0.lock().unwrap().0[0]);
    let (rx2, _ack2, _pruefen2) = browser(port);
    let (neuverbindung, _) = naechstes_bild(&mut desktop, &rx2);
    let mut pixels2 = vec![0; 1280 * 800];
    assert_eq!(dekodieren(&neuverbindung, &mut pixels2), 800);
    assert_eq!(pixels2, pixels);
    let prozess = kern::liste().into_iter().find(|p| p.name == "fern").expect("Fern läuft");
    assert!(prozess.heap_spitze < 512 * 1024, "Fern-Heap-Spitze: {} Byte", prozess.heap_spitze);
    assert!(kern::neue_abstuerze().is_empty(), "Fern muss auch mit verbundenem Browser in seinen Heap passen");

    #[cfg(feature = "hati")]
    {
        let token = "0123456789abcdef0123456789abcdef";
        let mut remote = desktop::fern_admin::AdminRemote::default();
        assert_eq!(remote.start(token.into()).unwrap(), (1280, 800));
        let mut captured = vec![0; 1280 * 800];
        let mut rows = 0;
        for sequence in 1..=50 {
            let request = format!("{token},{sequence}\n");
            let reply = remote.step(request.as_bytes()).unwrap().to_vec();
            assert!(reply.len() <= 64 * 1024);
            assert_eq!(remote.step(request.as_bytes()).unwrap(), reply);
            rows += dekodieren(&reply, &mut captured);
        }
        assert_eq!(rows, 800);
        assert_eq!(captured, pixels);
        {
            let mut state = scanout.0.lock().unwrap();
            state.0[0] ^= 0x1234;
            state.1[0] += 1;
        }
        let reply = remote.step(format!("{token},51\n").as_bytes()).unwrap();
        assert_eq!(dekodieren(reply, &mut captured), 16);
        assert_eq!(captured[1279], scanout.0.lock().unwrap().0[0]);
        assert_eq!(remote.step(format!("{token},52\n").as_bytes()).unwrap(), &[1]);
    }
}
