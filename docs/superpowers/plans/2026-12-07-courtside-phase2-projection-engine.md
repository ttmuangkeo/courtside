# Courtside Phase 2 (Projection Engine + Backtest) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A pure Rust projection engine that, for any game, projects each rotation player's ESPN-points fantasy
output versus his baseline with a reasoned list of adjustments, plus a backtest harness proving whether each
factor beats the baseline, and CLI commands to print tonight's scorecard and run backtests.

**Architecture:** New crate `courtside-projection` (no I/O, no async): an in-memory `History` index built from
final box scores, a `baseline` + minutes model, one module per context factor, `project_game` combining them,
and `backtest`. The `store` crate gains two read queries; `courtside-cli` gains `project` and `backtest`
commands that load from Postgres, build `History`, and call the engine. Live recompute-on-event is Phase 3.

**Tech Stack:** Rust (edition 2024), chrono, `courtside-domain`; sqlx for the two new store queries; clap for
CLI; `comfy-table` for terminal tables; serde_json for `--json` output.

**Spec:** `docs/superpowers/specs/2026-12-06-courtside-design.md` (§9 is the model; §2 goals 1, 6, 7).

## Global Constraints

- **`courtside-projection` is pure:** depends only on `courtside-domain`, `chrono`, `serde`. No tokio, sqlx,
  reqwest, filesystem or clock reads. Same inputs → same outputs.
- **As-of discipline:** every engine query takes `as_of: DateTime<Utc>` and uses **only games with
  `tip_at < as_of`**. Projecting game `g` uses `as_of = g.tip_at`. No exceptions; this is what makes the backtest honest.
- **Fantasy points** come only from `ScoringSettings::fantasy_points` (default `espn_standard()`).
- **Every adjustment is explainable:** `Adjustment { factor, delta_fp, n, reason }`; `reason` is plain English
  with the numbers, e.g. `"+2.4: Curry OUT; Podziemski averages +0.18 FP/min without him (14 games)"`.
- **All outputs are finite.** A factor that would divide by zero or lacks data returns `None`, never `NaN`.
- **Small-sample shrinkage** for every data-driven factor: `shrink(raw, n, k) = raw * n / (n + k)`.
- Every PR description explains the why: data structures (with complexity), formulas, alternatives considered,
  and trade-offs. Tim reviews every PR as a learning artifact.

## Model parameters (defaults; `ModelParams::default()`)

| Field | Default | Meaning |
|---|---|---|
| `half_life_games` | 10.0 | EWMA half-life for baseline rate/minutes |
| `lookback_games` | 40 | max player games in baseline |
| `min_games` | 3 | fewer played games → player not projected |
| `max_minutes` | 40.0 | cap after redistribution |
| `rotation_window` | 10 | team games scanned to define the rotation |
| `out_recent_window` | 5 | team games used to size an OUT player's minutes |
| `same_group_affinity` | 2.0 | redistribution weight boost for same position group |
| `usage_min_teammate_minutes` | 15.0 | teammate must average this (recent) for a with/without split |
| `usage_window` | 82 | team games scanned for with/without splits |
| `k_usage` | 10.0 | shrinkage k |
| `dvp_window` | 15 | opponent games for defense vs. position |
| `dvp_half_life` | 8.0 | recency half-life (games) for DvP |
| `k_dvp` | 10.0 | shrinkage k |
| `league_window_days` | 30 | league-average reference window |
| `pace_window` | 20 | team games for pace |
| `pace_half_life` | 10.0 | |
| `k_pace` | 5.0 | |
| `k_h2h` | 20.0 | |
| `k_arena` | 20.0 | |
| `k_opp_starter` | 50.0 | shrinkage on the learned opponent-starter-out bump |
| `absent_statuses` | `[Out, Doubtful]` | statuses treated as not playing (as-of mode) |
| `disabled` | `{}` | `HashSet<Factor>` for ablation |

## Review Focus

1. **Data leakage:** appending a game at or after `as_of` to `History` must not change any projection or
   factor for an earlier game. (Task 1, Task 6)
2. **Traded players:** a player's team is the team of his most recent line before `as_of`; with/without
   splits and the rotation use only games with that team. (Task 1, Task 5)
3. **Long-term injuries already priced in:** an OUT player who played 0 of the team's last 5 games
   redistributes 0 minutes and triggers no usage bump. (Task 3, Task 5)
4. **Tiny samples:** fewer than `min_games` played games → not projected; a single great game in an arena or
   vs. a team moves the projection by less than 5% of the raw effect (k = 20). (Tasks 3, 4)
5. **Minute conservation:** redistribution never pushes anyone above `max_minutes` and hands out all missing
   minutes when there is room (water-filling). (Task 3)

## Parallel tracks (for separate sessions)

- **Track A (first, alone):** Task 1.
- **Then in parallel:** **Track B** Task 2 (`crates/store`), **Track C** Tasks 3 + 5 (`projection/src/minutes.rs`,
  `factors/usage.rs`, `factors/opp_starter.rs`), **Track D** Task 4 (`factors/{dvp,pace,h2h,arena}.rs`).
  Task 1 creates every module file as a stub, so tracks never edit the same file.
- **Then sequential:** Task 6 → 7 → 8.
- **Operator step before Task 8:** the local stack runs the history backfill
  (`docker compose exec -d app courtside-cli backfill --from 2023-10-24 --to <yesterday>`), started after the
  night's last game so it doesn't share the request budget with live polling.

---

## File structure

```
crates/domain/src/position.rs              + PosGroup, Position::group()
crates/projection/Cargo.toml
crates/projection/src/lib.rs               re-exports
crates/projection/src/params.rs            ModelParams, Factor
crates/projection/src/history.rs           History index + as-of queries
crates/projection/src/stats.rs             ewma, shrink, ratio helpers
crates/projection/src/baseline.rs          Baseline, baseline()
crates/projection/src/minutes.rs           expected_minutes() water-filling
crates/projection/src/factors/mod.rs       Ctx, Adjustment
crates/projection/src/factors/{usage,opp_starter,dvp,pace,h2h,arena}.rs
crates/projection/src/project.rs           project_game, Projection, Confidence
crates/projection/src/backtest.rs          backtest, hindsight_outs, BacktestReport
crates/projection/tests/support/mod.rs     synthetic-league builder for tests
crates/store/src/history.rs                history_rows, injury_statuses_as_of
crates/cli/src/{main,project_cmd,backtest_cmd}.rs
docs/backtests/2026-12-phase2.md           results (Task 8)
```

---

### Task 1: Projection crate, History index, and test-league builder

**Files:**
- Modify: `crates/domain/src/position.rs` (add `PosGroup`)
- Create: `crates/projection/**` per file structure (factor/minutes/project/backtest files as compiling stubs that return `None`/empty)
- Test: `crates/projection/tests/history.rs`, `crates/projection/tests/support/mod.rs`

**Interfaces:**
- Produces (domain): `enum PosGroup { G, F, C }`; `Position::group(&self) -> PosGroup` (PG/SG/G → G, SF/PF/F → F, C → C).
- Produces (projection):
  - `ModelParams` (table above, `Default`), `enum Factor { Minutes, Usage, Dvp, OppStarterOut, Pace, HeadToHead, Arena }` (`Copy, Eq, Hash, Serialize`)
  - `struct PlayerGame { player: PlayerId, game: GameId, tip_at: DateTime<Utc>, team: TeamId, opponent: TeamId, venue: Option<VenueId>, home: bool, started: bool, played: bool, minutes: f64, fp: f64, fga: f64, fta: f64, oreb: f64, tov: f64 }` (`Copy`; `played = dnp.is_none() && minutes > 0`; DNP lines kept with `played = false`)
  - `History::build(games: Vec<Game>, lines: Vec<BoxScoreLine>, players: Vec<Player>, scoring: &ScoringSettings) -> History` (lines whose game is unknown are dropped)
  - `fn game(&self, id: GameId) -> Option<&Game>`, `fn player(&self, id: PlayerId) -> Option<&Player>`
  - `fn player_log(&self, p: PlayerId, as_of: DateTime<Utc>) -> &[PlayerGame]` (ascending by `tip_at`, only `< as_of`)
  - `fn game_lines(&self, g: GameId) -> &[PlayerGame]`
  - `fn team_games(&self, t: TeamId, as_of: DateTime<Utc>) -> &[GameId]` (ascending, `< as_of`)
  - `fn games_in(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> &[GameId]` (all final games with `from <= tip_at < to`, ascending)
  - `fn current_team(&self, p: PlayerId, as_of: DateTime<Utc>) -> Option<TeamId>` (team of latest line `< as_of`)
  - `fn rotation(&self, t: TeamId, as_of: DateTime<Utc>, window: usize) -> Vec<PlayerId>` (players whose `current_team == t` and who `played` in any of `t`'s last `window` games; sorted by id)
  - `fn group(&self, p: PlayerId) -> Option<PosGroup>`
  - `stats.rs`: `fn ewma_weights(n: usize, half_life: f64) -> Vec<f64>` (index 0 = most recent, `w_i = 0.5^(i/half_life)`), `fn shrink(raw: f64, n: u32, k: f64) -> f64`
  - Shared types the parallel tracks build on (defined fully here; only the functions are stubs):
    - `baseline.rs`: `struct Baseline { rate: f64 /* FP per minute */, minutes: f64, games: u32 }` with `fn fp(&self) -> f64 { self.rate * self.minutes }`
    - `factors/mod.rs`: `struct Ctx<'a> { h: &'a History, game: &'a Game, player: PlayerId, team: TeamId, opponent: TeamId, home: bool, as_of: DateTime<Utc>, base: Baseline, expected_minutes: f64, outs: &'a HashSet<PlayerId>, params: &'a ModelParams }`
      and `struct Adjustment { factor: Factor, delta_fp: f64, n: u32, reason: String }` (`Serialize`)
  - `support::League` test builder: `League::new()`, `.team(abbr) -> TeamId`, `.player(name, pos: &str, team) -> PlayerId`,
    `.game(home, away, tip: &str /* RFC 3339 */) -> GameId` (venue = home team's id as `VenueId`), `.line(game, player, minutes: u16, fp: u16)`
    (a `StatLine` with `pts = fp`, everything else 0, so ESPN-standard FP == `fp`), `.line_stats(game, player, StatLine)`,
    `.dnp(game, player)`, `.start(game, player)` (marks `started`), `.build(&ScoringSettings) -> History`.

**Design:** per-player and per-game `Vec<PlayerGame>` (duplicated, ~100k lines × 2 × ~100 B ≈ 20 MB), per-team
`Vec<GameId>`, and a global sorted game list. As-of slicing is `partition_point` on `tip_at`, O(log n) per query.

- [ ] **Step 1: Write failing tests** in `tests/history.rs`:
  - `player_log_is_as_of`: games at t1 < t2 < t3; `player_log(p, t2)` has exactly the t1 game.
  - `dnp_kept_not_played`: a DNP line appears with `played == false`, `minutes == 0.0`.
  - `fp_uses_scoring`: a line with the Phase 1 test StatLine has `fp == 52.0`.
  - `current_team_follows_trade`: lines for team A at t1, team B at t2 → `current_team(p, t3) == B`, `current_team(p, t2) == A`.
  - `rotation_window`: player who last played 11 team games ago is excluded with window 10; DNP-only player excluded.
  - `future_game_invisible` (Review Focus 1): building with an extra game at `as_of` changes none of `player_log`, `team_games`, `rotation`, `current_team` for that `as_of`.
  - `shrink_values`: `shrink(1.0, 10, 10.0) == 0.5`, `shrink(1.0, 0, 20.0) == 0.0`; `ewma_weights(3, 1.0) == [1.0, 0.5, 0.25]`.
  - `position_groups` (domain unit test): PG→G, SF→F, C→C, G→G.
- [ ] **Step 2:** `cargo test -p courtside-projection -p courtside-domain`. Expected: FAIL.
- [ ] **Step 3:** Implement. Stubs for later modules must compile and be declared in `lib.rs`.
- [ ] **Step 4:** Tests PASS; fmt + clippy clean. Commit `feat(projection): crate, as-of History index, test league builder`.

### Task 2: Store history queries

**Files:**
- Create: `crates/store/src/history.rs`; Modify: `crates/store/src/lib.rs`, `.sqlx/`
- Test: `crates/store/tests/history.rs`

**Interfaces:**
- Produces:
  - `struct HistoryRows { games: Vec<Game>, lines: Vec<BoxScoreLine>, players: Vec<Player> }`
  - `async fn history_rows(&self, since: NaiveDate) -> Result<HistoryRows>`: games with `game_date >= since` **and `final_box_at IS NOT NULL`**, all their box lines, and all players.
  - `async fn injury_statuses_as_of(&self, at: DateTime<Utc>) -> Result<HashMap<PlayerId, InjuryStatus>>`: latest snapshot per player with `observed_at <= at` (`DISTINCT ON (player_id) … ORDER BY player_id, observed_at DESC`, served by the existing index).

- [ ] **Step 1: Write failing tests** (`#[sqlx::test]`): `history_excludes_unfinished` (a game without `final_box_at` and its lines are excluded); `history_since_filters_date`; `history_roundtrips_dnp` (DNP line → `dnp.is_some()`, `stats.is_none()`); `injury_as_of_picks_latest_before` (Out at t1, Active at t3 → as of t2 = Out, as of t3 = Active, as of t0 = absent).
- [ ] **Step 2:** Run (migrations applied, `DATABASE_URL` set): FAIL. **Step 3:** Implement with `query!`. **Step 4:** PASS; `cargo sqlx prepare --workspace`; commit `.sqlx/`. Commit `feat(store): history and as-of injury queries`.

### Task 3: Baseline and expected minutes

**Files:**
- Modify: `crates/projection/src/{baseline,minutes}.rs`
- Test: `crates/projection/tests/minutes.rs`

**Interfaces:**
- Consumes: `History`, `ModelParams`, `stats` (Task 1).
- Produces:
  - `fn baseline(h: &History, p: PlayerId, as_of: DateTime<Utc>, params: &ModelParams) -> Option<Baseline>`: last
    `lookback_games` **played** games; `rate = Σwᵢ·fpᵢ / Σwᵢ·minᵢ` (ratio of weighted sums); `minutes = Σwᵢ·minᵢ / Σwᵢ`;
    `None` if fewer than `min_games`.
  - `struct MinutesPlan { expected: HashMap<PlayerId, f64>, redistributed: f64, sources: Vec<(PlayerId, f64)> /* OUT player, minutes freed */ }`
  - `fn expected_minutes(h: &History, team: TeamId, as_of: DateTime<Utc>, outs: &HashSet<PlayerId>, params: &ModelParams) -> MinutesPlan`

**Algorithm (`expected_minutes`):**
1. Available = `rotation(team, as_of, rotation_window)` minus `outs`, each with `Baseline` (players with no baseline are omitted).
2. For each OUT player in the rotation: freed minutes = mean of his minutes over the team's last `out_recent_window`
   games, counting games he missed as 0 (long-term injuries free ≈ 0). M = Σ freed.
3. Water-filling: each available player i gets weight `wᵢ = baseline.minutesᵢ × (same_group_affinity if i shares a PosGroup with the
   OUT player whose minutes are being handed out, else 1)`; give minutes ∝ `wᵢ`, cap at `max_minutes`; repeat with the
   remainder among uncapped players until M is exhausted or everyone is capped. Process each OUT player's minutes separately (affinity differs per source).
4. `expected[i] = baseline.minutes + share`.

- [ ] **Step 1: Write failing tests:**
  - `baseline_ratio_of_sums`: games (30 min, 30 FP), (10 min, 20 FP) with half-life → `rate` equals Σw·fp/Σw·min computed by hand (assert within 1e-9).
  - `baseline_needs_min_games`: 2 played games → `None` (Review Focus 4).
  - `baseline_ignores_dnp`.
  - `out_starter_minutes_go_mostly_to_same_group`: a G averaging 30 min is OUT; another G and an F (equal baselines) gain minutes with G:F = 2:1.
  - `long_term_out_frees_nothing` (Review Focus 3): OUT player missed the team's last 5 games → `redistributed == 0.0`, expected == baselines.
  - `cap_and_conserve` (Review Focus 5): freed 30 min, one player at 38 baseline → he ends at exactly 40.0; Σ shares == 30.0 (within 1e-9); nobody > 40.0.
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS. Commit `feat(projection): EWMA baseline and water-filling minutes redistribution`.

### Task 4: Matchup factors: defense vs. position, pace, head-to-head, arena

**Files:**
- Modify: `crates/projection/src/factors/{dvp,pace,h2h,arena}.rs`
- Test: `crates/projection/tests/matchup.rs`

**Interfaces:**
- Consumes: `Ctx`, `Adjustment`, `Baseline` (Task 1), `History`, `stats`.
  - Rate-style factors convert a relative effect `e` into FP as `delta_fp = e × base.rate × expected_minutes`.
- Produces: `fn dvp(c: &Ctx) -> Option<Adjustment>`, `fn pace(c: &Ctx) -> Option<Adjustment>`, `fn h2h(c: &Ctx) -> Option<Adjustment>`, `fn arena(c: &Ctx) -> Option<Adjustment>`.

**Definitions:**
- **DvP:** bucket = player's exact `Position` if PG/SG/SF/PF/C, else his `PosGroup` (match players by group in that case).
  Allowed(opp) = over the opponent's last `dvp_window` games (EWMA, `dvp_half_life`): Σw·FP / Σw·min of
  *opposing* players in the bucket. League(bucket) = same over all final games in the `league_window_days` before `as_of`.
  `e = shrink(Allowed/League − 1, n_opp_games, k_dvp)`.
- **Pace:** possessions per team-game = Σ over that team's lines (FGA + 0.44·FTA − OREB + TOV). Team pace = EWMA
  over last `pace_window` games (`pace_half_life`). `e = shrink((pace_team + pace_opp)/2 / league_pace − 1, min(n_team, n_opp), k_pace)`, league_pace = mean team-game possessions in the `league_window_days` window.
- **H2H:** player's played games vs `opponent` before `as_of` (all history): `rate_vs / base.rate − 1`, shrink with n = games vs, `k_h2h`. Needs ≥ 1 game.
- **Arena** (my call: road games only, since a home arena split is really a home/away effect the model doesn't claim to measure) — only when the player is **away**: his played games at `game.venue` (as visitor) → `rate_at / base.rate − 1`, shrink with `k_arena`. `None` when home or venue unknown.
- Each `reason` names the numbers, e.g. `"+1.8: MIN allows 12% more FP/min to centers (last 15 games)"`.

- [ ] **Step 1: Write failing tests** (synthetic leagues from `support`):
  - `dvp_soft_defense_positive`: opponent allows centers 1.2× league FP/min over 15 games → C gets positive `delta_fp`, G on same team gets ≈ 0.
  - `dvp_uses_only_past_games` (Review Focus 1): a blowout allowed *after* `as_of` doesn't change the result.
  - `pace_fast_matchup_positive`: both teams 10% above league possessions → `e ≈ shrink(0.10, n, 5)`.
  - `h2h_single_game_barely_moves` (Review Focus 4): one game vs opponent at 2× rate → `|e| < 0.05`.
  - `arena_home_is_none`; `arena_away_uses_visits_only`.
  - `no_data_is_none_not_nan`: empty opponent history → `None` for dvp/pace.
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS. Commit `feat(projection): DvP, pace, head-to-head and arena factors`.

### Task 5: Injury factors: with/without usage and opponent starter out

**Files:**
- Modify: `crates/projection/src/factors/{usage,opp_starter}.rs`
- Test: `crates/projection/tests/injury_factors.rs`

**Interfaces:**
- Consumes: `Ctx`, `Adjustment`, `History`, `baseline()` (Task 3).
- Produces:
  - `fn usage(c: &Ctx) -> Option<Adjustment>`: for each OUT teammate `o` whose minutes over the team's last
    `out_recent_window` games average ≥ `usage_min_teammate_minutes` (long-term outs excluded, Review Focus 3):
    within the team's last `usage_window` games **where the player was on `c.team`** (Review Focus 2), compare
    player's FP/min in games `o` didn't play vs did. `raw = rate_without − rate_with`; `n = games without`;
    effect per minute `shrink(raw, n, k_usage)`; sum over OUT teammates; `delta_fp = Σ × expected_minutes`.
    Needs ≥ 1 game in each group. One combined `Adjustment` naming each teammate.
  - `struct OppStarterModel { beta: HashMap<PosGroup, (f64, u32)> }` (relative effect, sample n);
    `fn fit_opp_starter(h: &History, as_of: DateTime<Utc>, params: &ModelParams) -> OppStarterModel`:
    over all final games before `as_of`, for each played player-game (player baseline ≥ 15 min as of that game):
    `ratio = (fp/min) / baseline.rate(as of that game) − 1`. The opponent's **regular starter** at the player's
    group = player of that group with the most starts in the opponent's previous 10 games; he was "out" if he has no
    played line in that game. `beta[g] = mean(ratio | out) − mean(ratio | present)`, `n = count(out)`.
  - `fn opp_starter_out(c: &Ctx, m: &OppStarterModel) -> Option<Adjustment>`: if the opponent's regular starter at
    the player's group is in `c.outs`: `e = shrink(beta, n, k_opp_starter)`, rate-style `delta_fp`.

- [ ] **Step 1: Write failing tests:**
  - `usage_bump_when_star_out`: in history, player's FP/min is 0.9 with star, 1.2 without (10 games each) → `delta_fp ≈ shrink(0.3,10,10) × expected_minutes`.
  - `usage_ignores_long_term_out` (Review Focus 3).
  - `usage_ignores_games_on_old_team` (Review Focus 2): with/without games from before a trade don't count.
  - `opp_starter_beta_learned`: synthetic league where guards score +20% when the opposing regular G starter is absent → `beta[G] ≈ 0.20` (within 0.02), and 0 effect for C.
  - `opp_starter_only_when_out`: starter present → `None`.
- [ ] **Step 2:** FAIL. **Step 3:** Implement (cache per-game baselines inside `fit_opp_starter`; it's O(player-games × lookback)). **Step 4:** PASS. Commit `feat(projection): with/without usage and learned opponent-starter-out factors`.

### Task 6: `project_game` combiner, confidence, explanations

**Files:**
- Modify: `crates/projection/src/project.rs`
- Test: `crates/projection/tests/project.rs`

**Interfaces:**
- Consumes: all of Tasks 1, 3–5.
- Produces:
  - `enum Confidence { Low, Medium, High }`
  - `struct Projection { game: GameId, player: PlayerId, team: TeamId, baseline_fp: f64, projected_fp: f64, delta: f64, confidence: Confidence, adjustments: Vec<Adjustment> }` (`Serialize`)
  - `fn project_game(h: &History, game: &Game, outs: &HashSet<PlayerId>, opp: &OppStarterModel, params: &ModelParams) -> Vec<Projection>`
    (`as_of = game.tip_at`; both teams; for each available rotation player with a baseline:
    Minutes adjustment = `base.rate × (expected − base.minutes)` (reason names the OUT sources), then each enabled factor;
    `projected = max(0, baseline_fp + Σ delta)`; sorted by `delta` descending.)
  - Confidence: `Low` if `base.games < 8` or `|expected − base.minutes| > 8`; `High` if `base.games >= 20` and `|expected − base.minutes| <= 3`; else `Medium`.
  - `params.disabled` skips factors (for ablation).

- [ ] **Step 1: Write failing tests:**
  - `star_out_teammate_rises`: synthetic game with a 34-min guard OUT → the same-group teammate has positive `Minutes` and `Usage` adjustments and the largest `delta` on his team.
  - `disabled_factor_skipped`: disabling `Dvp` removes Dvp adjustments and changes `projected_fp` by exactly that delta.
  - `outs_not_projected`: OUT players produce no `Projection`.
  - `all_finite`: on a 30-team synthetic season, every `projected_fp`, `delta`, `delta_fp` is finite and `projected_fp >= 0`.
  - `no_leakage_end_to_end` (Review Focus 1): projections for game g identical with and without games after g in `History`.
  - `reasons_have_numbers`: every adjustment's `reason` starts with a signed number (`+`/`-`).
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS. Commit `feat(projection): project_game with confidence and reasons`.

### Task 7: Backtest harness

**Files:**
- Modify: `crates/projection/src/backtest.rs`
- Test: `crates/projection/tests/backtest.rs`

**Interfaces:**
- Consumes: `project_game`, `fit_opp_starter`, `History`.
- Produces:
  - `fn hindsight_outs(h: &History, game: &Game, params: &ModelParams) -> HashSet<PlayerId>`: rotation players (as of tip) of both teams without a `played` line in that game.
  - `struct FactorAblation { factor: Factor, mae_without: f64 }`
  - `struct BacktestReport { mode: String, games: u32, player_games: u32, mae_model: f64, mae_baseline: f64, bias_model: f64, ablation: Vec<FactorAblation> }` (`Serialize`)
  - `fn backtest(h: &History, from: NaiveDate, to: NaiveDate, mode: &str, outs: &dyn Fn(&Game) -> HashSet<PlayerId>, params: &ModelParams) -> BacktestReport`:
    every final game with ET date in `[from, to]`; refit `OppStarterModel` once per calendar month with
    `as_of` = first instant of that month (cache); compare each projection to the player's actual FP **only if he
    played**; `mae_baseline` uses `baseline_fp`; ablation re-runs with each `Factor` disabled in turn.

- [ ] **Step 1: Write failing tests:**
  - `perfect_baseline_world`: every player scores exactly his constant rate × constant minutes → `mae_model == mae_baseline == 0` (within 1e-9).
  - `hindsight_outs_are_missing_rotation`: a rotation player with no line in the game is in the set; a DNP-CD line is too; a player who played isn't.
  - `injury_signal_beats_baseline`: synthetic league where a star's absence lifts a teammate's minutes and rate → `mae_model < mae_baseline`, and the ablation entry for `Usage` has `mae_without > mae_model`.
  - `scratches_excluded`: a projected player with no played line is not counted in `player_games`.
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS. Commit `feat(projection): backtest harness with hindsight outs and factor ablation`.

### Task 8: CLI `project` and `backtest`, real-data results

**Files:**
- Create: `crates/cli/src/{project_cmd,backtest_cmd}.rs`; Modify: `crates/cli/src/main.rs`, `crates/cli/Cargo.toml`
- Create: `docs/backtests/2026-12-phase2.md`
- Test: `crates/cli/tests/commands.rs`

**Interfaces:**
- Consumes: `Store::{history_rows, injury_statuses_as_of, games_on}` (Task 2), engine (Tasks 1–7), `courtside::Config`.
- Produces:
  - `courtside-cli project --date <YYYY-MM-DD> [--json]`: `history_rows(2023-10-01)`; `games_on(date)`; outs per game =
    players on either team whose status `injury_statuses_as_of(min(now, tip_at))` is in `absent_statuses`;
    `fit_opp_starter` as of the date's first tip; print one table per game (comfy-table): Player, Team, Base, Proj, Δ, Conf,
    top two reasons; `--json` prints `Vec<Projection>` instead. Pure formatting lives in `fn render_scorecard(games: &[(Game, Vec<Projection>)], h: &History) -> String` (testable).
  - `courtside-cli backtest --from <date> --to <date> --mode hindsight|asof [--json <path>]`: hindsight uses
    `hindsight_outs`; asof builds outs from `injury_statuses_as_of(tip_at)` per game (precomputed into a
    `HashMap<GameId, HashSet<PlayerId>>` before calling the pure `backtest`). Prints the report as a table.

- [ ] **Step 1: Write failing tests:** `render_scorecard_shows_reasons` (snapshot-style asserts on a synthetic projection: contains player name, `+3.1`, and the first reason); `backtest_cmd_parses_args` (clap: missing `--mode` → error).
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS; fmt/clippy/sqlx check.
- [ ] **Step 5: Real data** (after the operator backfill has finished; confirm with
  `select min(game_date), max(game_date), count(*) from games where final_box_at is not null`):
  - **Tune on 2024-25** (`--from 2024-10-22 --to 2025-04-13`, hindsight): you may adjust only the `k_*` values and half-lives
    in `ModelParams::default()`; record each tried setting and its MAE.
  - **Report on 2025-26 (holdout)** (`--from 2025-10-21 --to 2026-04-12`, hindsight) with the final defaults, untouched by tuning.
  - **As-of mode** on whatever live archive exists (`--mode asof` over dates since live polling began), clearly labeled as a small sample.
  - Write `docs/backtests/2026-12-phase2.md`: setup, the tuning log, holdout table (MAE model vs. baseline, bias, ablation per factor),
    as-of results, and an honest read: which factors earn their keep, which don't, and what to try next.
    The spec's success metric is **holdout `mae_model < mae_baseline`**; if it fails, say so plainly.
  - Run `courtside-cli project --date <today>` and paste tonight's top 5 / bottom 5 into the doc as a sample.
- [ ] **Step 6:** Commit `feat(cli): project and backtest commands; Phase 2 backtest results`.
