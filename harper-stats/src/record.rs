use harper_core::{
    Document, FatStringToken,
    linting::{FlatConfig, Lint, LintKind},
};
use serde::{Deserialize, Serialize};

use crate::Uuid;

#[derive(Debug, Deserialize, Serialize, Clone, Eq, PartialEq)]
pub struct Record {
    pub kind: RecordKind,
    /// Recorded as seconds from the Unix Epoch
    pub when: i64,
    pub uuid: Uuid,
}

impl Record {
    /// Record a new instance at the current system time.
    pub fn now(kind: RecordKind) -> Self {
        Self {
            kind,
            when: unix_seconds(),
            uuid: Uuid::new_v4(),
        }
    }
}

/// Whole seconds since the Unix epoch, rounded down.
fn unix_seconds() -> i64 {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        (js_sys::Date::now() / 1000.0).floor() as i64
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        unix_seconds_at(std::time::SystemTime::now())
    }
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn unix_seconds_at(time: std::time::SystemTime) -> i64 {
    match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(after) => after.as_secs() as i64,
        Err(before) => {
            let before = before.duration();
            -(before.as_secs() as i64) - i64::from(before.subsec_nanos() > 0)
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, Eq, PartialEq)]
pub enum RecordKind {
    Lint {
        kind: LintKind,
        context: Vec<FatStringToken>,
    },
    LintConfigUpdate(FlatConfig),
}

impl RecordKind {
    pub fn from_lint(lint: &Lint, doc: &Document) -> Self {
        Self::Lint {
            kind: lint.lint_kind,
            context: doc
                .fat_tokens_intersecting(lint.span)
                .into_iter()
                .map(|t| t.into())
                .collect(),
        }
    }
}

#[cfg(all(test, not(all(target_arch = "wasm32", target_os = "unknown"))))]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::unix_seconds_at;

    #[test]
    fn seconds_are_rounded_down() {
        // Far enough from the epoch for the last part to be lost in a floating point number. Windows
        // counts in parts of 100 nanoseconds.
        let far = 8_600_000_000;
        let part = Duration::from_nanos(100);
        let second = Duration::from_secs(1);

        for whole in [0, 1, far] {
            let (after, before) = (
                UNIX_EPOCH + Duration::from_secs(whole),
                UNIX_EPOCH - Duration::from_secs(whole),
            );
            let whole = whole as i64;
            assert_eq!(unix_seconds_at(after), whole);
            assert_eq!(unix_seconds_at(after + part), whole);
            assert_eq!(unix_seconds_at(after + second - part), whole);
            assert_eq!(unix_seconds_at(before), -whole);
            assert_eq!(unix_seconds_at(before - part), -whole - 1);
            assert_eq!(unix_seconds_at(before - second + part), -whole - 1);
        }
    }
}
