//! Z19: Blockierendes Senden (75.6) an eine Gegenstelle, die nicht liest,
//! hing vorher für immer (`write_all` ohne Zeitlimit im geschützten
//! Abschnitt) – Zwangsbeenden meldete nur „Verwaist“, das Programm lief
//! weiter. Jetzt sendet es in Häppchen und prüft das Programmende.

use kern::netz;
use kern::{KernAlloc, ProgrammEintrag, Zwang};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
use std::sync::atomic::{AtomicU16, AtomicU64, AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static PORT: AtomicU16 = AtomicU16::new(0);
static GESENDET: AtomicU64 = AtomicU64::new(0);
static FEHLER: AtomicU32 = AtomicU32::new(0);

fn sender() {
    let s = netz::oeffnen(netz::AF_INET4, netz::SOCK_STREAM, netz::IPPROTO_TCP).unwrap();
    netz::verbinden(s, SocketAddrV4::new(Ipv4Addr::LOCALHOST, PORT.load(Ordering::SeqCst))).unwrap();
    let block = vec![0x55u8; 64 * 1024];
    loop {
        match netz::senden(s, &block, 0) {
            Ok(n) => {
                GESENDET.fetch_add(n as u64, Ordering::SeqCst);
            }
            Err(e) => {
                FEHLER.store(e, Ordering::SeqCst);
                kern::sys::warte_ereignis_max(1);
            }
        }
    }
}

static PROGRAMME: [ProgrammEintrag; 1] = [ProgrammEintrag { name: "sender", heap_kb: 512, bild_kb: 0, stapel_kb: 64, start: sender }];

#[test]
fn blockierendes_senden_laesst_sich_beenden() {
    kern::init(&kern::PC, &PROGRAMME);
    let server = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
    PORT.store(server.local_addr().unwrap().port(), Ordering::SeqCst);
    let pid = kern::starte_name("sender").unwrap();
    // annehmen, aber nie lesen
    let (_gegenstelle, _) = server.accept().unwrap();

    // warten, bis die Puffer voll sind und das Senden blockiert
    let t = Instant::now();
    let mut zuletzt = (0, Instant::now());
    loop {
        let g = GESENDET.load(Ordering::SeqCst);
        if g != zuletzt.0 {
            zuletzt = (g, Instant::now());
        } else if g > 0 && zuletzt.1.elapsed() > Duration::from_millis(500) {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "Senden blockiert nicht (gesendet {g})");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(kern::liste().iter().any(|p| p.pid == pid), "Sender läuft und hängt im Senden");

    let z = kern::zwangsbeenden(pid, 2000);
    let t = Instant::now();
    while kern::ende_von(pid).is_none() {
        kern::aufraeumen();
        assert!(t.elapsed() < Duration::from_secs(5), "Sender endet nicht (Zwangsbeenden: {z:?})");
        std::thread::sleep(Duration::from_millis(10));
    }
    // ECONNABORTED (oder gar nichts) – nie ein anderer Fehler
    let f = FEHLER.load(Ordering::SeqCst);
    assert!(f == 0 || f == netz::fehler::ECONNABORTED, "Fehler {f}");
    assert!(matches!(z, Zwang::Beendet | Zwang::Verwaist), "{z:?}");
}
