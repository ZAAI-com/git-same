//! RFC 3339 timestamps for everything git-same writes to disk.
//!
//! Stamps are always UTC with a numeric `+00:00` offset, the shape chrono's
//! `to_rfc3339()` produced before the move to jiff. `status.json`, sync
//! history, the monitor's runtime and install records, and `last_synced`
//! keep that shape, so the Finder extension, the app UI, and older builds
//! parse them exactly as before. Parse a stamp with
//! `raw.parse::<jiff::Timestamp>()`, which accepts both `Z` and numeric
//! offsets.

use jiff::tz::Offset;
use jiff::Timestamp;

/// Format `ts` as an RFC 3339 string in UTC, e.g. `2026-12-06T21:30:04.5+00:00`.
pub fn rfc3339(ts: Timestamp) -> String {
    ts.display_with_offset(Offset::UTC).to_string()
}

/// The current time as an RFC 3339 string in UTC; see [`rfc3339`].
pub fn now_rfc3339() -> String {
    rfc3339(Timestamp::now())
}

#[cfg(test)]
#[path = "timestamp_tests.rs"]
mod tests;
