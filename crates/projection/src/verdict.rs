//! Start/sit verdict and minutes outlook attached to every projection.
//!
//! The call depends only on the projected fantasy points and how far they moved from the
//! baseline; confidence never gates it.

use courtside_domain::PlayerId;
use serde::Serialize;

use crate::factors::Adjustment;
use crate::params::Factor;

/// An adjustment smaller than this (in FP) is never named as the driver.
const MIN_DRIVER_FP: f64 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Call {
    Start,
    Sit,
}

/// A flag on the call: a swing worth a second look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Note {
    BigNight,
    QuieterNight,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Verdict {
    pub call: Call,
    pub note: Option<Note>,
    /// The factor with the largest absolute adjustment, if any is worth naming.
    pub driver: Option<Factor>,
}

/// Thresholds for [`verdict`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VerdictParams {
    /// Projected FP at or above which a player is a start regardless of the swing.
    pub start_floor_fp: f64,
    /// A change of at least this many FP from the baseline is a swing.
    pub swing_fp: f64,
    /// Expected minutes this far above the usual count as a minutes bump.
    pub bump_minutes: f64,
}

impl Default for VerdictParams {
    fn default() -> Self {
        Self {
            start_floor_fp: 25.0,
            swing_fp: 3.0,
            bump_minutes: 4.0,
        }
    }
}

/// Usual vs expected minutes, and the OUT teammates whose minutes were freed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MinutesOutlook {
    pub usual: f64,
    pub expected: f64,
    /// Expected minutes exceed the usual by at least `VerdictParams::bump_minutes`.
    pub bump: bool,
    /// `(OUT teammate, his usual recent minutes a game)`. With the team-minute budget only part
    /// of that may be handed out; `expected − usual` is what this player actually gains.
    pub freed_by: Vec<(PlayerId, f64)>,
}

/// `Start` when `projected_fp ≥ start_floor_fp` or `delta ≥ swing_fp`, else `Sit`. The note is
/// `BigNight` on a swing up, `QuieterNight` on a swing down for a start. The driver is the
/// adjustment with the largest `|delta_fp|` (earlier wins ties), if at least 0.05.
pub fn verdict(
    projected_fp: f64,
    delta: f64,
    adjustments: &[Adjustment],
    p: &VerdictParams,
) -> Verdict {
    let call = if projected_fp >= p.start_floor_fp || delta >= p.swing_fp {
        Call::Start
    } else {
        Call::Sit
    };
    let note = if delta >= p.swing_fp {
        Some(Note::BigNight)
    } else if call == Call::Start && delta <= -p.swing_fp {
        Some(Note::QuieterNight)
    } else {
        None
    };
    let mut driver: Option<(Factor, f64)> = None;
    for a in adjustments {
        let size = a.delta_fp.abs();
        if size >= MIN_DRIVER_FP && driver.is_none_or(|(_, best)| size > best) {
            driver = Some((a.factor, size));
        }
    }
    Verdict {
        call,
        note,
        driver: driver.map(|(f, _)| f),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: VerdictParams = VerdictParams {
        start_floor_fp: 25.0,
        swing_fp: 3.0,
        bump_minutes: 4.0,
    };

    fn adj(factor: Factor, delta_fp: f64) -> Adjustment {
        Adjustment {
            factor,
            delta_fp,
            n: 1,
            kept: 1.0,
            reason: String::new(),
        }
    }

    #[test]
    fn floor_starts() {
        let v = verdict(25.0, 0.0, &[], &P);
        assert_eq!((v.call, v.note), (Call::Start, None));
        let v = verdict(24.99, 2.99, &[], &P);
        assert_eq!((v.call, v.note), (Call::Sit, None));
    }

    #[test]
    fn big_night_starts_below_floor() {
        let v = verdict(10.0, 3.0, &[], &P);
        assert_eq!((v.call, v.note), (Call::Start, Some(Note::BigNight)));
    }

    #[test]
    fn star_quieter_night_is_start() {
        let v = verdict(42.0, -3.0, &[], &P);
        assert_eq!((v.call, v.note), (Call::Start, Some(Note::QuieterNight)));
    }

    #[test]
    fn quieter_boundary() {
        let v = verdict(42.0, -2.99, &[], &P);
        assert_eq!((v.call, v.note), (Call::Start, None));
    }

    #[test]
    fn sit_has_no_quieter_note() {
        let v = verdict(12.0, -3.0, &[], &P);
        assert_eq!((v.call, v.note), (Call::Sit, None));
    }

    #[test]
    fn driver_is_largest_abs() {
        let a = [
            adj(Factor::Minutes, 1.0),
            adj(Factor::Dvp, -2.0),
            adj(Factor::Pace, 0.5),
        ];
        assert_eq!(verdict(20.0, 0.0, &a, &P).driver, Some(Factor::Dvp));
    }

    #[test]
    fn driver_tie_goes_first() {
        let a = [adj(Factor::Minutes, 2.0), adj(Factor::Usage, -2.0)];
        assert_eq!(verdict(20.0, 0.0, &a, &P).driver, Some(Factor::Minutes));
    }

    #[test]
    fn driver_ignores_negligible() {
        assert_eq!(
            verdict(20.0, 0.0, &[adj(Factor::Pace, 0.04)], &P).driver,
            None
        );
        assert_eq!(verdict(20.0, 0.0, &[], &P).driver, None);
    }
}
