use super::*;

#[test]
fn rfc3339_writes_utc_with_numeric_offset() {
    assert_eq!(rfc3339(Timestamp::UNIX_EPOCH), "1970-01-01T00:00:00+00:00");
}

#[test]
fn rfc3339_keeps_subsecond_precision_through_a_round_trip() {
    let ts = Timestamp::new(1_765_056_604, 123_456_789).unwrap();
    let raw = rfc3339(ts);
    assert_eq!(raw, "2025-12-06T21:30:04.123456789+00:00");
    assert_eq!(raw.parse::<Timestamp>().unwrap(), ts);
}

#[test]
fn rfc3339_writes_what_chrono_wrote() {
    // Stamps chrono wrote, taken from real sync histories and workspace
    // configs, plus the 3-digit case.
    for written in [
        "1970-01-01T00:00:00+00:00",
        "2026-03-08T11:47:44.251163+00:00",
        "2026-10-29T18:25:17.649030+00:00",
        "2026-03-23T16:50:23.479310+00:00",
        "2025-12-06T21:30:04.250+00:00",
        "2025-12-06T21:30:04.123456789+00:00",
    ] {
        let ts: Timestamp = written.parse().unwrap();
        assert_eq!(rfc3339(ts), written);
    }
}

#[test]
fn rfc3339_keeps_trailing_zeros_before_1970() {
    let ts = Timestamp::new(-1, 500_000_000).unwrap();
    assert_eq!(rfc3339(ts), "1969-12-31T23:59:59.500+00:00");
}

#[test]
fn now_rfc3339_is_parseable_utc() {
    let before = Timestamp::now();
    let raw = now_rfc3339();
    let after = Timestamp::now();

    assert!(raw.ends_with("+00:00"), "{raw}");
    let parsed = raw.parse::<Timestamp>().unwrap();
    assert!(before <= parsed && parsed <= after);
}

#[test]
fn chrono_era_stamps_still_parse() {
    // `to_rfc3339()` output and chrono's serde output for `DateTime<Utc>`.
    let numeric = "2026-03-01T08:15:00.250+00:00"
        .parse::<Timestamp>()
        .unwrap();
    let zulu = "2026-03-01T08:15:00.250Z".parse::<Timestamp>().unwrap();
    assert_eq!(numeric, zulu);
}
