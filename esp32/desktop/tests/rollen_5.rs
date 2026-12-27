//! H6: Rollen im Kern, Massstab 1,25 (Guition).
mod rollen_gemeinsam;

use kern::KernAlloc;
use kern::mass::Mass;

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[test]
fn rollen() {
    rollen_gemeinsam::alles(Mass::FUENF_VIERTEL);
}
