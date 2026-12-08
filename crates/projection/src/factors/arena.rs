//! Arena: does the player score differently as a visitor at this particular building?
//!
//! Only road games are considered. A home-arena split is really a home/away effect, which this
//! model does not claim to measure, so the factor is `None` when the player is at home.
//!
//! # Formula
//! Over the player's played games before `as_of` where he was the visitor at `game.venue`:
//! `rate_at = Σ FP / Σ min`, `e = shrink(rate_at / base.rate − 1, n, k_arena)` with `n` = such
//! visits, and `delta_fp = e × base.rate × expected_minutes`.
//!
//! Returns `None` when the player is home, the venue is unknown, there are no visits, or
//! `base.rate <= 0`.
//!
//! # Complexity
//! O(N) for N games in the player's log (one linear scan).

use super::{Adjustment, Ctx, pct, plural};
use crate::params::Factor;
use crate::stats::{ratio, shrink};

pub fn arena(c: &Ctx) -> Option<Adjustment> {
    if c.home {
        return None;
    }
    let venue = c.game.venue?;
    let (mut fp, mut min, mut n) = (0.0, 0.0, 0u32);
    for pg in
        c.h.player_log(c.player, c.as_of)
            .iter()
            .filter(|pg| pg.played && !pg.home && pg.venue == Some(venue))
    {
        fp += pg.fp;
        min += pg.minutes;
        n += 1;
    }
    if n == 0 {
        return None;
    }
    let rate_at = ratio(fp, min)?;
    let raw = ratio(rate_at, c.base.rate)? - 1.0;
    let e = shrink(raw, n, c.params.k_arena);
    let delta_fp = e * c.base.rate * c.expected_minutes;
    if !delta_fp.is_finite() {
        return None;
    }
    Some(Adjustment {
        factor: Factor::Arena,
        delta_fp,
        n,
        kept: shrink(1.0, n, c.params.k_arena),
        reason: format!(
            "{delta_fp:+.1}: in {n} past road game{} at this arena, scored {rate_at:.2} FP per \
             minute, {} than usual ({:.2})",
            plural(n),
            pct(raw, "better", "worse"),
            c.base.rate
        ),
    })
}
