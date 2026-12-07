//! `courtside-cli` as a library: the clap command line and the read-only
//! `project` / `backtest` commands, so their pure parts (argument parsing, the
//! OUT rule, table rendering) are testable from `tests/`. `main.rs` owns the
//! runtime, the store connection and dispatch.

pub mod backtest_cmd;
mod cli;
pub mod project_cmd;

use chrono::NaiveDate;

pub use cli::{Cli, Command};

/// Earliest game date loaded into the projection engine's history (before the
/// start of the 2023-24 season). Shared by `project` and `backtest` so both see
/// the same history.
pub const HISTORY_SINCE: NaiveDate = NaiveDate::from_ymd_opt(2023, 10, 1).expect("valid date");

/// `x` with `decimals` places and an explicit sign; a value that rounds to zero
/// prints as `+0.0`, never `-0.0`.
pub(crate) fn signed(x: f64, decimals: usize) -> String {
    let s = format!("{x:+.decimals$}");
    match s.strip_prefix('-') {
        Some(rest) if rest.bytes().all(|b| b == b'0' || b == b'.') => format!("+{rest}"),
        _ => s,
    }
}

#[cfg(test)]
mod tests {
    use super::signed;

    #[test]
    fn signed_never_prints_negative_zero() {
        assert_eq!(signed(3.06, 1), "+3.1");
        assert_eq!(signed(-2.06, 1), "-2.1");
        assert_eq!(signed(-0.04, 1), "+0.0");
        assert_eq!(signed(-0.0, 3), "+0.000");
        assert_eq!(signed(-0.0004, 3), "+0.000");
        assert_eq!(signed(-0.0006, 3), "-0.001");
    }
}
