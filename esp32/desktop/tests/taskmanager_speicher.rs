//! Taskleiste und Task-Manager nennen denselben freien Speicher: Der Pool für
//! die Programme gehört dazu (am Guition stand in der Leiste „15 MB“ und
//! daneben im Task-Manager 1.3 MB).

use desktop::taskmanager::{frei, speicher_quelle_setzen, summen};

const MB: usize = 1024 * 1024;

#[test]
fn freier_speicher_zaehlt_den_pool_mit() {
    let stil = |s| kern::thema::STIL.store(s, std::sync::atomic::Ordering::Relaxed);
    stil(kern::thema::GLAS);
    speicher_quelle_setzen(|| [(198 * 1024, 438 * 1024), (MB + MB / 2, 26 * MB)]);
    assert!(summen(&[])[1].ends_with(": 1.5 / 26.0 MB"), "ohne Pool: {}", summen(&[])[1]);
    let pool: &'static mut [u64] = Box::leak(vec![0; 8 * MB / 8].into_boxed_slice());
    kern::bereichspool::anlegen(pool.as_ptr() as usize, 8 * MB);
    let mb = kern::sprache::zahl(frei().unwrap() as f64 / MB as f64, 1);
    assert!(mb == "9.5" || mb == "9.4", "{mb}");
    assert!(summen(&[])[1].ends_with(&format!(": {mb} / 26.0 MB")), "mit Pool: {}", summen(&[])[1]);
    stil(kern::thema::OLDSCHOOL);
    assert!(summen(&[])[1].ends_with(&format!(": {mb}/26.0 MB")), "Pixelschrift: {}", summen(&[])[1]);
}
