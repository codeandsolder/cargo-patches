#[test]
fn registry_timestamp_roundtrips_and_rejects_noncanonical_values() {
    use cargo_util_schemas::index::{format_pubtime, parse_pubtime};
    for stamp in ["1970-01-01T00:00:00Z", "2024-02-29T23:59:59Z", "2026-12-14T05:30:00Z"] {
        let parsed: jiff::Timestamp = parse_pubtime(stamp).unwrap();
        assert_eq!(format_pubtime(parsed), stamp);
    }
    for stamp in ["2025-02-29T12:00:00Z", "2026-12-14T5:30:00Z", "2026-12-14T05:30:00+00:00"] {
        assert!(parse_pubtime(stamp).is_err(), "{stamp}");
    }
}
