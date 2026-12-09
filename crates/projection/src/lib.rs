//! Pure projection engine: as-of history index, baselines, minutes and factor adjustments.
//!
//! No I/O, no clock reads. Every query takes an explicit `as_of` and sees only games with
//! `tip_at < as_of`.

pub mod backtest;
pub mod baseline;
pub mod factors;
pub mod history;
pub mod minutes;
pub mod params;
pub mod project;
pub mod stats;
pub mod verdict;

pub use backtest::{
    BacktestReport, FactorAblation, backtest, backtest_games, backtest_model_only, hindsight_outs,
};
pub use baseline::{Baseline, baseline};
pub use factors::dvp::dvp_allowed;
pub use factors::pace::{league_pace, team_pace};
pub use factors::{Adjustment, Ctx};
pub use history::{History, PlayerGame};
pub use minutes::{MinutesPlan, expected_minutes};
pub use params::{Factor, ModelParams};
pub use project::{Confidence, Projection, project_game};
pub use verdict::{Call, MinutesOutlook, Note, Verdict, VerdictParams};

/// The position buckets shown on the team strip: guards, forwards, centers.
/// Most players are listed by ESPN as plain `G`/`F`/`C`, and [`dvp_allowed`]
/// counts every guard (PG, SG, G) for `G` and every forward for `F`.
pub const STRIP_POSITIONS: [courtside_domain::Position; 3] = {
    use courtside_domain::Position::{C, F, G};
    [G, F, C]
};
