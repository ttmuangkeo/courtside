# Start/Sit Verdicts Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every projection carries a START/SIT verdict with a note, its driving factor and a minutes-bump tag, and the matchup page groups projections by team, sorted plus to minus.

**Architecture:** A pure `verdict` module in `courtside-projection` decides the call from the finished projection; `project_player` attaches it plus a `MinutesOutlook`. The API maps both into the existing `ProjectionDto`, the CLI adds a column, and the web renders badges and per-team sections. The projected numbers do not change.

**Tech Stack:** Rust (projection, axum API, comfy-table CLI), React 19 + TypeScript + Vitest (web).

**Spec:** [docs/superpowers/specs/2026-12-08-start-sit-verdicts-design.md](../specs/2026-12-08-start-sit-verdicts-design.md)

## Global Constraints

- Defaults: `start_floor_fp = 25.0`, `swing_fp = 3.0`, `bump_minutes = 4.0`.
- START when `projected_fp ≥ start_floor_fp` or `delta ≥ swing_fp`; otherwise SIT.
- Note `big_night` when `delta ≥ swing_fp`; `quieter_night` when START and `delta ≤ −swing_fp`; else none.
- Driver: adjustment with largest `|delta_fp|`, only if `≥ 0.05`; ties go to the earlier adjustment.
- Minutes bump when `expected − usual ≥ bump_minutes`.
- Confidence never gates the verdict.
- Projected FP, delta, adjustments and backtest results must be byte-for-byte unchanged.
- Checks before every commit: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (Postgres per README); web: `npm run lint && npm test && npm run build` in `web/`.

## Review Focus

1. **Star on a down night exactly at the boundary** (`projected 42.0`, `delta −3.0`) → START + `quieter_night`, never SIT. (Task 1 unit test.)
2. **A team with no projected players** (whole rotation OUT or no history) → that team's section is omitted; the other team still renders. (Task 4 test.)
3. **Bench player whose minutes jump > 8** (always `low` confidence) still gets START when the delta clears 3.0. (Task 1 integration test on `star_world`.)
4. **`freed_by` naming a player missing from history** → API falls back via `player_ref` (name = id string), no 500. (Task 2 relies on existing `player_ref`; assert names resolve in its test.)
5. **Equal deltas within a team** keep the API's order (stable sort). (Task 4 test.)

---

### Task 1: Verdict in the projection engine

**Files:**
- Create: `crates/projection/src/verdict.rs`
- Modify: `crates/projection/src/lib.rs` (add `pub mod verdict;`, re-export `Call, Note, Verdict, VerdictParams, MinutesOutlook`)
- Modify: `crates/projection/src/params.rs` (add `pub verdict: VerdictParams` to `ModelParams`, default `VerdictParams::default()`)
- Modify: `crates/projection/src/project.rs` (new `Projection` fields, populate in `project_player`)
- Modify: `crates/cli/tests/commands.rs` (the `Projection { .. }` literals gain the two new fields)
- Test: unit tests in `verdict.rs`; `crates/projection/tests/project.rs`

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)] pub enum Call { Start, Sit }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)] pub enum Note { BigNight, QuieterNight }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Serialize)] pub struct Verdict { pub call: Call, pub note: Option<Note>, pub driver: Option<Factor> }`
  - `#[derive(Debug, Clone, Copy, PartialEq)] pub struct VerdictParams { pub start_floor_fp: f64, pub swing_fp: f64, pub bump_minutes: f64 }` with `Default` = 25.0 / 3.0 / 4.0
  - `#[derive(Debug, Clone, PartialEq, Serialize)] pub struct MinutesOutlook { pub usual: f64, pub expected: f64, pub bump: bool, pub freed_by: Vec<(PlayerId, f64)> }`
  - `pub fn verdict(projected_fp: f64, delta: f64, adjustments: &[Adjustment], p: &VerdictParams) -> Verdict`
  - `Projection` gains `pub verdict: Verdict` and `pub minutes: MinutesOutlook`.

- [ ] **Step 1: Write failing unit tests in `verdict.rs`** (helper `adj(f, d)` builds an `Adjustment` with `n: 1, kept: 1.0, reason: String::new()`; `P = VerdictParams::default()`)
  - `floor_starts`: `verdict(25.0, 0.0, &[], &P)` → `Start`, note `None`; `verdict(24.99, 2.99, &[], &P)` → `Sit`, `None`.
  - `big_night_starts_below_floor`: `verdict(10.0, 3.0, ..)` → `Start`, `Some(BigNight)`.
  - `star_quieter_night_is_start`: `verdict(42.0, -3.0, ..)` → `Start`, `Some(QuieterNight)`.
  - `sit_has_no_quieter_note`: `verdict(12.0, -3.0, ..)` → `Sit`, `None`.
  - `driver_is_largest_abs`: adjustments `[Minutes +1.0, Dvp -2.0, Pace +0.5]` → `driver == Some(Factor::Dvp)`.
  - `driver_tie_goes_first`: `[Minutes +2.0, Usage -2.0]` → `Some(Factor::Minutes)`.
  - `driver_ignores_negligible`: `[Pace 0.04]` → `None`; `[]` → `None`.
- [ ] **Step 2: Run** `cargo test -p courtside-projection verdict` — expect compile failure (module missing).
- [ ] **Step 3: Implement `verdict.rs`** per the Interfaces and Global Constraints; add `ModelParams.verdict`.
- [ ] **Step 4: Run** `cargo test -p courtside-projection verdict` — expect PASS.
- [ ] **Step 5: Write failing integration test** `star_out_bench_gets_bump_and_verdict` in `tests/project.rs` using `star_world()` with Curry OUT:
  - `poole.minutes.expected > poole.minutes.usual`, `poole.minutes.bump == (expected − usual ≥ 4.0)`, `poole.minutes.freed_by.iter().any(|&(o, m)| o == w.curry && m > 0.0)`.
  - For every projection `p`: `p.verdict == verdict(p.projected_fp, p.delta, &p.adjustments, &params.verdict)` and `p.minutes.usual == baseline(&w.h, p.player, as_of, &params).unwrap().minutes`.
  - Poole's verdict is `Start` even though his confidence is `Low` whenever `delta ≥ 3.0` (assert the implication).
  - Projecting the same game with no OUTs gives `bump == false` and `freed_by.is_empty()` for everyone.
- [ ] **Step 6: Run** `cargo test -p courtside-projection --test project` — expect FAIL (fields missing).
- [ ] **Step 7: Populate the fields in `project_player`:** `minutes = MinutesOutlook { usual: c.base.minutes, expected: c.expected_minutes, bump: expected − usual ≥ params.verdict.bump_minutes, freed_by: plan.sources.clone() }`; `verdict` computed after `projected_fp`/`delta`. Update the `Projection` literals in `crates/cli/tests/commands.rs` (use `verdict(...)` on the literal's own numbers and a `MinutesOutlook` with `bump: false, freed_by: vec![]`).
- [ ] **Step 8: Run** full checks (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`) — expect PASS, including backtest tests unchanged.
- [ ] **Step 9: Commit** `feat(projection): start/sit verdict and minutes outlook on every projection`

### Task 2: API carries verdict and minutes

**Files:**
- Modify: `crates/api/src/dto.rs`, `crates/api/src/routes/games.rs`
- Test: `crates/api/tests/games.rs`

**Interfaces:**
- Consumes: `Projection.verdict`, `Projection.minutes` (Task 1).
- Produces (JSON on each projection):
  - `verdict: { call: "start" | "sit", note: "big_night" | "quieter_night" | null, driver: <factor label> | null }` — `VerdictDto { call: &'static str, note: Option<&'static str>, driver: Option<&'static str> }`, driver via existing `factor_label`.
  - `minutes: { usual: number, expected: number, bump: boolean, freed_by: [{ player: PlayerRef, minutes: number }] }` — `MinutesDto`, `FreedDto { player: PlayerRef, minutes: f64 }`, names via `self.player_ref`.

- [ ] **Step 1: Extend `matchup_projections_equal_project_day`:** for each pair, `g["verdict"]["call"] == (w.verdict.call == Start ? "start" : "sit")`, `g["verdict"]["note"]` is null or one of the two strings, `assert_close(&g["minutes"]["expected"], w.minutes.expected)`, `g["minutes"]["bump"] == w.minutes.bump`, `g["minutes"]["freed_by"].len() == w.minutes.freed_by.len()` and every entry has a string `player.name`.
- [ ] **Step 2: Run** `cargo test -p courtside-api --test games matchup_projections_equal_project_day` — expect FAIL.
- [ ] **Step 3: Implement** the DTOs and mapping in `projections()`.
- [ ] **Step 4: Run** full Rust checks — expect PASS.
- [ ] **Step 5: Commit** `feat(api): verdict and minutes outlook on matchup projections`

### Task 3: CLI verdict column

**Files:**
- Modify: `crates/cli/src/project_cmd.rs` (`render_scorecard`)
- Test: `crates/cli/tests/commands.rs`

**Interfaces:**
- Consumes: `Projection.verdict`, `Projection.minutes` (Task 1).
- Produces: a `Call` column between `Conf` and `Top reasons`, text `START` / `SIT`, then ` · big night` / ` · quieter night`, then on a new line `+N min` (N = `expected − usual` rounded to whole minutes) when `bump`.

- [ ] **Step 1: Extend `render_scorecard_shows_reasons`:** set the literal so it is a big night (`delta ≥ 3.0`) with `bump: true`, `usual 20.0`, `expected 29.0`; assert output contains `"Call"`, `"START · big night"` and `"+9 min"`.
- [ ] **Step 2: Run** `cargo test -p courtside-cli --test commands render_scorecard` — expect FAIL.
- [ ] **Step 3: Implement** the column.
- [ ] **Step 4: Run** full Rust checks — expect PASS.
- [ ] **Step 5: Commit** `feat(cli): start/sit column in project output`

### Task 4: Web — verdict badges and per-team sections

**Files:**
- Modify: `web/src/api.ts`, `web/src/components/ProjectionRow.tsx`, `web/src/pages/Matchup.tsx`, `web/src/index.css`
- Test: `web/src/test/fixtures.ts`, `web/src/pages/Matchup.test.tsx`

**Interfaces:**
- Consumes: the Task 2 JSON.
- Produces (`api.ts`): `type Call = 'start' | 'sit'`, `type Note = 'big_night' | 'quieter_night'`, `interface Verdict { call: Call; note: Note | null; driver: Factor | null }`, `interface Freed { player: PlayerRef; minutes: number }`, `interface Minutes { usual: number; expected: number; bump: boolean; freed_by: Freed[] }`; `ProjectionRow` gains `verdict: Verdict` and `minutes: Minutes`.

Copy (exact):
- Badge: `START` / `SIT` (class `verdict start` / `verdict sit`).
- Verdict line after the badge: note as `big night` / `quieter night`, then `· {FACTOR_LABEL[driver]}` when driver is set.
- Bump tag (only when `bump`): `+{Math.round(expected − usual)} min`, then ` · {names joined ", "} out` when `freed_by` is non-empty.
- Expanded summary starts with `Start.` / `Sit.` (plus ` Big night.` / ` Quieter night.`), then the existing sentence.

Layout: one `<section aria-label="{team.name} projections">` per side, **away first then home**, each headed `<h2>` with the team abbreviation linked via `TeamLink`; rows within a section sorted by `delta` descending with a stable sort. A side with no projections gets no section. Rows drop the per-row team abbreviation (the section names the team).

- [ ] **Step 1: Update fixtures:** give Tatum `verdict { start, big_night, usage }`, `minutes { usual 34, expected 39.4, bump true, freed_by [{Jrue Holiday, 30.1}] }`; Brunson `verdict { start, null, pace }`, `minutes { usual 35, expected 35, bump false, freed_by [] }`; add BOS player Derrick White (id 202, delta −1.0, projected 20.0, `verdict { sit, null, dvp }`, no bump) and a BOS player Sam Hauser (id 203) with delta −1.0 listed after White (tie).
- [ ] **Step 2: Write failing tests** in `Matchup.test.tsx` (replace `ranks projections and colors over/under`):
  - `groups projections by team, away first`: section labels in order `New York Knicks projections`, `Boston Celtics projections` (use fixture team names); Brunson in the NYK section; Tatum, White, Hauser in BOS in that order (tie keeps API order).
  - `shows verdict badges, note, driver and minutes bump`: Tatum row text contains `START`, `big night`, `Usage`, `+5 min · Jrue Holiday out`; White row contains `SIT`; Brunson row has no `min ·` tag.
  - `summary leads with the verdict`: expanding Tatum shows text starting `Start. Big night.`.
  - `omits a team with no projections`: fixture with only BOS projections → no NYK projections section, BOS section present.
  - Keep the over/under color and link assertions from the old test.
- [ ] **Step 3: Run** `npm test -- Matchup` in `web/` — expect FAIL.
- [ ] **Step 4: Implement** types, row, page and CSS (badges green/red reusing the over/under palette tokens; wraps cleanly at 375 px).
- [ ] **Step 5: Run** `npm run lint && npm test && npm run build` — expect PASS.
- [ ] **Step 6: Check in the app** against the running stack (README "Run the web app"): open today's matchup at 375 px and desktop width; two team sections, badges visible, no horizontal scroll.
- [ ] **Step 7: Commit** `feat(web): start/sit verdicts and per-team projection sections`
