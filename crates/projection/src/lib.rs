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

pub use backtest::{BacktestReport, FactorAblation, backtest, backtest_games, hindsight_outs};
pub use baseline::{Baseline, baseline};
pub use factors::{Adjustment, Ctx};
pub use history::{History, PlayerGame};
pub use minutes::{MinutesPlan, expected_minutes};
pub use params::{Factor, ModelParams};
pub use project::{Confidence, Projection, project_game};
