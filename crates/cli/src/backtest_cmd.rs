//! `courtside-cli backtest --from <date> --to <date> --mode hindsight|asof [--json <path>]
//! [--set key=value ...] [--no-ablation]`.
//!
//! Loads the same history as `project`, decides each game's OUT set by `mode`
//! and hands everything to the pure [`backtest`]. In `asof` mode the injury
//! reports are read from the store up front into a per-game map, because the
//! engine's `outs` callback is synchronous and pure. Games whose report was
//! empty at tip (typically before live injury polling began) are counted and
//! flagged ([`InjuryCoverage`]): their as-of OUT sets are empty by necessity,
//! not by knowledge. Read-only on the database.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use clap::ValueEnum;
use comfy_table::{Table, presets};
use courtside_domain::{GameId, PlayerId};
use courtside_projection::{
    BacktestReport, History, ModelParams, backtest, backtest_games, backtest_model_only,
    hindsight_outs,
};
use courtside_store::Store;

use crate::project_cmd::{InjuryReports, load_history, outs_from_statuses};
use crate::signed;

/// How each game's OUT players are decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Mode {
    /// Rotation players without a played line in the game (an upper bound:
    /// perfect injury knowledge).
    Hindsight,
    /// The injury report as of the tip, via the same rule as `project`.
    Asof,
}

impl Mode {
    /// The label recorded in [`BacktestReport::mode`].
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Hindsight => "hindsight",
            Mode::Asof => "asof",
        }
    }
}

/// One `--set key=value` model-parameter override, validated at parse time.
#[derive(Debug, Clone, PartialEq)]
pub struct Override {
    pub key: String,
    pub value: f64,
}

/// clap value parser for `--set`: `key=value` where `key` is one of
/// [`ModelParams::TUNABLE`] and `value` a positive number.
pub fn parse_override(s: &str) -> std::result::Result<Override, String> {
    let (key, value) = s
        .split_once('=')
        .ok_or_else(|| format!("{s}: expected key=value"))?;
    let value: f64 = value
        .trim()
        .parse()
        .map_err(|_| format!("{s}: value is not a number"))?;
    let key = key.trim().to_string();
    // Validate against a scratch copy so a bad key fails here, not mid-run.
    ModelParams::default().set(&key, value)?;
    Ok(Override { key, value })
}

/// The default parameters with `overrides` applied in order (already
/// validated by [`parse_override`]).
pub fn params_with(overrides: &[Override]) -> ModelParams {
    let mut p = ModelParams::default();
    for o in overrides {
        p.set(&o.key, o.value)
            .expect("overrides are validated at parse time");
    }
    p
}

/// How much of an as-of backtest had an injury report to work from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InjuryCoverage {
    /// Games backtested.
    pub games: u32,
    /// Of those, games with no injury report on file before tip (the as-of
    /// report was empty, so nobody was OUT).
    pub without_report: u32,
}

impl InjuryCoverage {
    /// A warning when any game lacked an injury report, else `None`.
    pub fn warning(&self) -> Option<String> {
        (self.without_report > 0).then(|| {
            format!(
                "warning: {} of {} games had no injury report before tip - as-of outs are empty for them; \
                 run as-of only over dates since live polling began",
                self.without_report, self.games
            )
        })
    }
}

/// A backtest result plus, in as-of mode, its injury-report coverage.
#[derive(Debug, Clone, PartialEq)]
pub struct BacktestRun {
    pub report: BacktestReport,
    /// `Some` in as-of mode only.
    pub coverage: Option<InjuryCoverage>,
}

/// Run the command against `store`, print the report, and write it as JSON to
/// `json` when given. The coverage warning goes to stderr as well as into the
/// table.
pub async fn run(
    store: &Store,
    from: NaiveDate,
    to: NaiveDate,
    mode: Mode,
    json: Option<PathBuf>,
    params: &ModelParams,
    ablate: bool,
) -> Result<()> {
    let run = report_with(store, from, to, mode, params, ablate).await?;
    if let Some(warning) = run.coverage.and_then(|c| c.warning()) {
        eprintln!("{warning}");
    }
    print!("{}", render_report(&run.report, run.coverage));
    if let Some(path) = json {
        let body = serde_json::to_string_pretty(&run.report)? + "\n";
        std::fs::write(&path, body).with_context(|| format!("write {}", path.display()))?;
        println!("wrote {}", path.display());
    }
    Ok(())
}

/// Backtest final games with ET date in `[from, to]` under `mode`'s OUT rule,
/// with the default model parameters and the ablation.
pub async fn report(
    store: &Store,
    from: NaiveDate,
    to: NaiveDate,
    mode: Mode,
) -> Result<BacktestRun> {
    report_with(store, from, to, mode, &ModelParams::default(), true).await
}

/// [`report`] with explicit parameters; `ablate == false` skips the ablation.
pub async fn report_with(
    store: &Store,
    from: NaiveDate,
    to: NaiveDate,
    mode: Mode,
    params: &ModelParams,
    ablate: bool,
) -> Result<BacktestRun> {
    ensure!(from <= to, "--from {from} is after --to {to}");
    let h = load_history(store).await?;
    let engine = if ablate {
        backtest
    } else {
        backtest_model_only
    };

    Ok(match mode {
        Mode::Hindsight => BacktestRun {
            report: engine(
                &h,
                from,
                to,
                mode.as_str(),
                &|g| hindsight_outs(&h, g, params),
                params,
            ),
            coverage: None,
        },
        Mode::Asof => {
            let (outs, coverage) = asof_outs(store, &h, from, to, params).await?;
            let report = engine(
                &h,
                from,
                to,
                mode.as_str(),
                // Built from `backtest_games`, the same selection `backtest` uses.
                &|g| {
                    outs.get(&g.id)
                        .expect("as-of outs precomputed for every backtest game")
                        .clone()
                },
                params,
            );
            BacktestRun {
                report,
                coverage: Some(coverage),
            }
        }
    })
}

/// OUT sets for every game [`backtest`] will project ([`backtest_games`]), from
/// the injury report as of its tip, and how many of those reports were empty.
/// One query per distinct tip time.
async fn asof_outs(
    store: &Store,
    h: &History,
    from: NaiveDate,
    to: NaiveDate,
    params: &ModelParams,
) -> Result<(HashMap<GameId, HashSet<PlayerId>>, InjuryCoverage)> {
    let mut reports = InjuryReports::default();
    let mut outs = HashMap::new();
    let mut coverage = InjuryCoverage {
        games: 0,
        without_report: 0,
    };
    for game in backtest_games(h, from, to) {
        let statuses = reports.at(store, game.tip_at).await?;
        coverage.games += 1;
        if statuses.is_empty() {
            coverage.without_report += 1;
        }
        outs.insert(game.id, outs_from_statuses(h, game, statuses, params));
    }
    Ok((outs, coverage))
}

/// A summary table (mode, counts, MAE model vs. baseline, bias, and in as-of
/// mode the games without an injury report) and an ablation table. In the
/// ablation, `Δ vs model` = MAE without the factor − MAE with it: positive
/// means the factor earns its keep.
pub fn render_report(r: &BacktestReport, coverage: Option<InjuryCoverage>) -> String {
    let mut summary = Table::new();
    summary
        .load_preset(presets::UTF8_FULL_CONDENSED)
        .set_header(["Backtest", ""]);
    for (k, v) in [
        ("Mode", r.mode.clone()),
        ("Games", r.games.to_string()),
        ("Player-games", r.player_games.to_string()),
        ("MAE model", format!("{:.3}", r.mae_model)),
        ("MAE baseline", format!("{:.3}", r.mae_baseline)),
        ("RMSE model", format!("{:.3}", r.rmse_model)),
        ("RMSE baseline", format!("{:.3}", r.rmse_baseline)),
        ("Bias model", signed(r.bias_model, 3)),
        ("Bias baseline", signed(r.bias_baseline, 3)),
    ] {
        summary.add_row([k.to_string(), v]);
    }
    if let Some(c) = coverage {
        summary.add_row([
            "No injury report".to_string(),
            format!("{} of {} games", c.without_report, c.games),
        ]);
    }

    let mut ablation = Table::new();
    ablation
        .load_preset(presets::UTF8_FULL_CONDENSED)
        .set_header([
            "Factor",
            "MAE without",
            "Δ vs model",
            "Bias without",
            "Verdict",
        ]);
    for a in &r.ablation {
        let d = a.mae_without - r.mae_model;
        // Below the printed precision the difference is noise.
        let verdict = if d >= 0.0005 {
            "helps"
        } else if d <= -0.0005 {
            "hurts"
        } else {
            "neutral"
        };
        ablation.add_row([
            format!("{:?}", a.factor),
            format!("{:.3}", a.mae_without),
            signed(d, 3),
            signed(a.bias_without, 3),
            verdict.to_string(),
        ]);
    }

    let mut out = String::new();
    let _ = writeln!(out, "{summary}");
    if r.ablation.is_empty() {
        out.push_str("Ablation skipped (--no-ablation)\n");
        return out;
    }
    let _ = writeln!(
        out,
        "Ablation (Δ vs model = MAE without − MAE model; + means the factor helps)"
    );
    let _ = writeln!(out, "{ablation}");
    out
}
