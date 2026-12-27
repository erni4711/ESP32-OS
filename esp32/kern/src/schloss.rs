//! Eine Sperre für Programme, die nichts belegt.
//!
//! Die der Standardbibliothek holt am Board beim ersten Sperren drei kleine
//! Blöcke aus dem internen Speicher und gibt sie erst zurück, wenn sie
//! zerstört wird. Ein Programm, das der Kern beendet, räumt aber nicht mehr
//! auf: Es hält einfach an, und sein Bereich geht als Ganzes zurück. Die
//! Blöcke lagen ausserhalb davon und blieben für immer.
//!
//! Gleiche Namen und Aufrufe wie `std::sync::Mutex`, damit nur das `use`
//! ein anderes ist. Vergiftet wird sie nie.
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::LockResult;

/// Sperre um einen Wert; siehe oben.
#[derive(Default)]
pub struct Mutex<T: ?Sized> {
    zu: AtomicBool,
    wert: UnsafeCell<T>,
}

// SAFETY: Den Wert erreicht nur, wer die Sperre hält.
unsafe impl<T: ?Sized + Send> Send for Mutex<T> {}
// SAFETY: wie oben.
unsafe impl<T: ?Sized + Send> Sync for Mutex<T> {}

/// Hält die Sperre, bis es fällt.
pub struct MutexGuard<'a, T: ?Sized> {
    sperre: &'a Mutex<T>,
    /// (gehört dem Faden, der gesperrt hat)
    _faden: core::marker::PhantomData<*const ()>,
}

impl<T> Mutex<T> {
    pub const fn new(wert: T) -> Mutex<T> {
        Mutex { zu: AtomicBool::new(false), wert: UnsafeCell::new(wert) }
    }

    /// Der Wert, wenn die Sperre niemand mehr braucht.
    pub fn into_inner(self) -> LockResult<T> {
        Ok(self.wert.into_inner())
    }
}

impl<T: ?Sized> Mutex<T> {
    /// Wartet, bis sie frei ist. Soll das Programm enden, endet der Faden
    /// hier: Der andere, der sie hält, gibt sie vielleicht nie zurück.
    pub fn lock(&self) -> LockResult<MutexGuard<'_, T>> {
        let mut runden = 0u32;
        while self.zu.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            runden += 1;
            if runden < 64 {
                core::hint::spin_loop();
            } else {
                // (wer sie hält, läuft vielleicht auf demselben Kern)
                std::thread::sleep(std::time::Duration::from_millis(1));
                crate::prozess::pruefe_ende();
            }
        }
        Ok(MutexGuard { sperre: self, _faden: core::marker::PhantomData })
    }
}

impl<T: ?Sized> Deref for MutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: Die Sperre ist gehalten.
        unsafe { &*self.sperre.wert.get() }
    }
}

impl<T: ?Sized> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: Die Sperre ist gehalten, und nur dieses Objekt hält sie.
        unsafe { &mut *self.sperre.wert.get() }
    }
}

impl<T: ?Sized> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        self.sperre.zu.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn schliesst_andere_aus_und_belegt_nichts() {
        let m = Arc::new(Mutex::new(0u32));
        let faeden: Vec<_> = (0..4)
            .map(|_| {
                let m = m.clone();
                std::thread::spawn(move || {
                    for _ in 0..2000 {
                        let mut w = m.lock().unwrap();
                        let alt = *w;
                        if alt % 64 == 0 {
                            std::thread::yield_now();
                        }
                        *w = alt + 1;
                    }
                })
            })
            .collect();
        for f in faeden {
            f.join().unwrap();
        }
        assert_eq!(*m.lock().unwrap(), 8000);
        assert_eq!(Arc::into_inner(m).unwrap().into_inner().unwrap(), 8000);
        assert_eq!(size_of::<Mutex<u32>>(), 8, "kein Zeiger auf etwas Belegtes");
    }
}
