//! RFC 3339 timestamps for everything git-same writes to disk.
//!
//! Stamps are byte-for-byte what chrono's `to_rfc3339()` wrote before the
//! move to jiff: UTC with a numeric `+00:00` offset, and no fraction for a
//! whole second, otherwise 3, 6 or 9 fractional digits, trailing zeros kept.
//! `status.json`, sync history, the monitor's runtime and install records,
//! and `last_synced` therefore read the same in the Finder extension, the app
//! UI, and older builds, and files mixing old and new stamps stay uniform.
//! Parse a stamp with `raw.parse::<jiff::Timestamp>()`, which accepts both
//! `Z` and numeric offsets.

use jiff::tz::Offset;
use jiff::Timestamp;

/// Format `ts` as an RFC 3339 string in UTC, e.g. `2026-12-06T21:30:04.500+00:00`.
pub fn rfc3339(ts: Timestamp) -> String {
    // chrono's `SecondsFormat::AutoSi`. jiff's default trims trailing zeros
    // (`.64903` where chrono wrote `.649030`), so the precision is explicit.
    let nanos = Offset::UTC.to_datetime(ts).subsec_nanosecond();
    let digits = if nanos == 0 {
        0
    } else if nanos % 1_000_000 == 0 {
        3
    } else if nanos % 1_000 == 0 {
        6
    } else {
        9
    };
    format!("{:.*}", digits, ts.display_with_offset(Offset::UTC))
}

/// The current time as an RFC 3339 string in UTC; see [`rfc3339`].
pub fn now_rfc3339() -> String {
    rfc3339(Timestamp::now())
}

#[cfg(test)]
#[path = "timestamp_tests.rs"]
mod tests;
