# Start/Sit Verdicts — Design

**Date:** 2026-12-08
**Status:** Approved
**Builds on:** [2026-12-08-matchup-browser-design.md](2026-12-08-matchup-browser-design.md)

## Intent and why

The matchup page shows numbers (projected FP, +/− vs. usual, a hidden factor list) but leaves Tim to work out
what to do. Tim opens a matchup to **set his fantasy lineup**, so each projected player gets a verdict:
**START** or **SIT**, with a short why. It should answer three questions at a glance: will this player do
well tonight, does this opponent hurt him, and will a bench player who picks up minutes from injured
teammates be worth playing.

The projections list is also split **by team**, each team sorted from biggest plus to biggest minus.

## Goals

1. Every projection carries a verdict (START or SIT), an optional note (**big night** or **quieter night**),
   and the factor that moved it most.
2. A **minutes bump** tag when a player is expected to play notably more than usual, naming the OUT
   teammates whose minutes he inherits ("+9 min · Stewart out").
3. The verdict is computed once, in the projection engine, so the API, the CLI and future push alerts agree.
4. Matchup page: one projections section per team (away first, matching the "AWY @ HOME" header), each sorted
   by delta descending.

## Non-goals

- Roster awareness: the app doesn't know Tim's team, league size or alternatives, so the verdict judges the
  player alone.
- Changing the projection model or its numbers. Verdicts read the existing projection; backtest MAE is
  unaffected.
- "Now starting" detection. ESPN publishes starters only at tip (parent spec §5), so a bench player stepping
  up shows as a minutes bump instead.
- Push alerts (later slice; they'll reuse this verdict).

## Anti-goals

- **Telling Tim to sit a star** on a slightly-down night. A high projection stays START.
- **A verdict without a reason.** Each verdict names its driver, and the full factor list stays one tap away.

## Approaches

| | Approach | Trade-off | Verdict |
|---|---|---|---|
| **1** | **Verdict in the projection engine**, carried by the API, shown by the web | Touches engine, API, CLI and web; one source of truth, testable next to the model, ready for push alerts | **Chosen by Tim** |
| 2 | Verdict computed in the browser from the existing payload | Frontend-only, but expected minutes and freed-by names aren't in the API, so it would parse English reason strings; CLI and alerts wouldn't share it | Rejected |

Verdict rule options (chosen in conversation): A "vs. usual only" (sits stars), B "raw projected FP only"
(ignores the matchup), **C "blend" — chosen by Tim**, specified below.

## The rule (C, blend)

With `projected_fp`, `delta` from the projection:

- **big** = `delta ≥ swing_fp`; **quiet** = `delta ≤ −swing_fp`.
- **START** when `projected_fp ≥ start_floor_fp` **or** big. Otherwise **SIT**.
- **Note:** `big_night` when big; `quieter_night` when START and quiet (the star case); none otherwise.
- **Driver:** the adjustment with the largest `|delta_fp|`, if it is at least 0.05 FP (same rule as today's
  summary line).
- **Minutes bump:** shown when `expected − usual ≥ bump_minutes`, with the team's OUT players whose minutes
  were freed (from the existing `MinutesPlan.sources`).

Confidence is shown unchanged next to the verdict and does not gate it. (Big minutes shifts are always
`low` confidence by construction, so gating would hide exactly the bench pickups Tim asked about.)

Defaults (my call, tunable, live beside `ModelParams`): `start_floor_fp = 25.0` (on today's 2-game slate the
10th-best projection was 31.9 and the 25th was 18.8), `swing_fp = 3.0` (the parent spec's push threshold),
`bump_minutes = 4.0`.

## What changes where

- **projection:** `Projection` gains `verdict { call: Start|Sit, note: Option<BigNight|QuieterNight>,
  driver: Option<Factor> }` and `minutes { usual, expected, freed_by: Vec<(PlayerId, f64)> }`. Thresholds in a
  `VerdictParams` (default as above). Unit tests cover each rule boundary, including the star case.
- **api:** `ProjectionDto` gains `verdict` (`call`: `start|sit`, `note`: `big_night|quieter_night|null`,
  `driver`: factor or null) and `minutes` (`usual`, `expected`, `freed_by: [{player, minutes}]`).
- **cli:** `project` text output gains a verdict column; `--json` includes the new fields.
- **web:** the projections section splits into two team sections, each sorted by delta desc. Each row shows a
  START/SIT badge, the note, and the minutes-bump tag; the expanded breakdown is unchanged and its summary line
  leads with the verdict.

## Left to the builder

Exact badge styling and the row's wrapping at 375 px; CLI column layout; where `VerdictParams` lives
(own struct vs. fields on `ModelParams`) as long as backtests ignore it.
