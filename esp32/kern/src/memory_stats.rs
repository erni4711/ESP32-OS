//! Accounting for independently sampled memory measurements.

/// Bytes not covered by the named heap allocations, including allocator
/// overhead. Returns None if the independently sampled values disagree.
pub fn unattributed(heap_total: usize, heap_free: usize, allocations: &[usize]) -> Option<usize> {
    let used = heap_total.checked_sub(heap_free)?;
    allocations.iter().try_fold(used, |remaining, &bytes| remaining.checked_sub(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtracts_only_named_allocations() {
        assert_eq!(unattributed(1000, 200, &[300, 100, 50]), Some(350));
        assert_eq!(unattributed(1000, 200, &[]), Some(800));
    }

    #[test]
    fn inconsistent_samples_are_unavailable() {
        assert_eq!(unattributed(1000, 1001, &[]), None);
        assert_eq!(unattributed(1000, 200, &[700, 101]), None);
        assert_eq!(unattributed(usize::MAX, 0, &[usize::MAX, 1]), None);
    }
}
