//! H6: Seiten und Bilder schieben, Massstab 2 (Waveshare).
mod rollen_gemeinsam;
mod schau_gemeinsam;

use kern::KernAlloc;
use kern::mass::Mass;

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[test]
fn schieben() {
    schau_gemeinsam::pdf(Mass::ZWEI);
}
