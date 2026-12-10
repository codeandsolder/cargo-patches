use tracing::instrument;

#[instrument]
extern "C" fn safe_abi(value: u64) -> u64 {
    value + 1
}

#[instrument]
unsafe extern "C" fn unsafe_abi(value: u64) -> u64 {
    value + 1
}

#[instrument]
fn generic_iterator<T>(value: T) -> impl Iterator<Item = T>
where
    T: std::fmt::Debug,
{
    std::iter::once(value)
}

#[test]
fn instrument_preserves_full_signature() {
    let safe: extern "C" fn(u64) -> u64 = safe_abi;
    let _unsafe: unsafe extern "C" fn(u64) -> u64 = unsafe_abi;
    assert_eq!(safe(41), 42);
    assert_eq!(generic_iterator(7).collect::<Vec<_>>(), vec![7]);
}
