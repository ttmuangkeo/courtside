//! Head-to-head: how has this player scored against this specific opponent?
//!
//! # Formula
//! Over all of the player's played games against `c.opponent` before `as_of` (the whole
//! history, not a window): `rate_vs = Σ FP / Σ min`, then
//! `e = shrink(rate_vs / base.rate − 1, n, k_h2h)` with `n` = games vs the opponent, and
//! `delta_fp = e × base.rate × expected_minutes`. The large `k_h2h` keeps a single outlier game
//! from moving the projection much.
//!
//! Returns `None` with no games vs the opponent or when `base.rate <= 0`.
//!
//! # Complexity
//! O(N) for N games in the player's log (one linear scan).

use super::{Adjustment, Ctx, pct, plural};
use crate::params::Factor;
use crate::stats::{ratio, shrink};

pub fn h2h(c: &Ctx) -> Option<Adjustment> {
    let (mut fp, mut min, mut n) = (0.0, 0.0, 0u32);
    for pg in
        c.h.player_log(c.player, c.as_of)
            .iter()
            .filter(|pg| pg.played && pg.opponent == c.opponent)
    {
        fp += pg.fp;
        min += pg.minutes;
        n += 1;
    }
    if n == 0 {
        return None;
    }
    let rate_vs = ratio(fp, min)?;
    let raw = ratio(rate_vs, c.base.rate)? - 1.0;
    let e = shrink(raw, n, c.params.k_h2h);
    let delta_fp = e * c.base.rate * c.expected_minutes;
    if !delta_fp.is_finite() {
        return None;
    }
    Some(Adjustment {
        factor: Factor::HeadToHead,
        delta_fp,
        n,
        kept: shrink(1.0, n, c.params.k_h2h),
        reason: format!(
            "{delta_fp:+.1}: in {n} past game{} vs this opponent, scored {rate_vs:.2} FP per \
             minute, {} than usual ({:.2})",
            plural(n),
            pct(raw, "better", "worse"),
            c.base.rate
        ),
    })
}
