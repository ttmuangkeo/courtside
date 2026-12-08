# Matchup Browser Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A read-only JSON API over the stored data and the projection engine, and a lightweight React app on
top of it: schedule → matchup (team strip, OUT list, ranked player projections) → team and player pages.

**Architecture:** The CLI's scorecard pipeline moves into a new `courtside-scorecard` crate so the CLI and the
API share it. `courtside-projection` exposes its pace and DvP math for the team strip. `courtside-store` gains
read queries. `courtside-api` serves `/api/*` with an in-memory `History` cache and a per-day projection
cache. `web/` uses React Router and TanStack Query, with plain CSS, and is reached from a phone over home Wi-Fi
through the Vite dev server.

**Tech Stack:** Rust 2024, axum 0.8, sqlx 0.9 (Postgres 18, `query!` macros + committed `.sqlx/`), tokio;
Vite 8, React 19, TypeScript 7, React Router 7 (`react-router`), TanStack Query 5, Vitest + Testing Library,
oxlint.

**Spec:** [docs/superpowers/specs/2026-12-08-matchup-browser-design.md](../specs/2026-12-08-matchup-browser-design.md)
(parent: [2026-12-06-courtside-design.md](../specs/2026-12-06-courtside-design.md))

## Global Constraints

- Read-only: no endpoint writes to the database; no new migrations.
- No auth, no CORS; the service stays bound to `127.0.0.1`. The phone reaches Vite on the LAN, and Vite proxies `/api`.
- All endpoints are `GET`, return JSON with snake_case fields and live under `/api`. Unknown id → 404, malformed date or id → 400, store failure → 500 (logged with `tracing::error!`).
- Dates are NBA game days (ET, `courtside_domain::nba_game_date`), formatted `YYYY-MM-DD`.
- "This season" means `game_date >= season_start(date)`, where the season starts on 1 October of the year the season began.
- Preseason, All-Star, Cup and playoff games are all included. `/api/teams` lists only teams with **≥ 10 games** in the 365 days before today (`[today − 365 days, today)`; amended in the final review so the list is not empty early in a season).
- Fantasy points use `ScoringSettings::espn_standard()`.
- The matchup endpoint's projections must equal `courtside-cli project` for the same date and instant.
- Every projection shown carries its adjustments (factor, `delta_fp`, `n`, reason).
- CI must stay green: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`; `web`: `npm run lint`, `npm test`, `npm run build`. After adding or changing any `query!` macro, run `cargo sqlx prepare --workspace` and commit `.sqlx/`.
- Frontend: no component library; light and dark themes via `prefers-color-scheme`; laid out for phones first.

## Review Focus

1. **A date with no games** (off-day, All-Star break): the schedule returns `games: []` with working
   prev/next links, and the UI says "No games on this date". Pinned in Task 5 and Task 8.
2. **A past date with no injury report on file** (backfilled history): the matchup still projects, and the
   engine's note shows as a banner. Pinned in Task 6 and Task 9.
3. **A postponed or canceled game:** the matchup returns the header with empty projections (not a 500), and the
   UI says it was not projected. Pinned in Task 6 and Task 9.
4. **A player with no played line this season** (out all year, or DNPs only): the player page has DNP rows
   with `null` stats, the player still appears on the roster via the injury-snapshot rule, and nothing crashes. Pinned in Task 4
   and Task 7.
5. **An in-progress game with partial box lines:** it never shows a score and never counts toward last-10 or
   the season series; only games with `final_box_at` set do. Pinned in Task 3.

---

## File Structure

| Path | Responsibility |
|---|---|
| `crates/domain/src/day.rs` | + `season_start` |
| `crates/projection/src/factors/pace.rs`, `dvp.rs`, `lib.rs` | expose `team_pace`, `league_pace`, `dvp_allowed`, `STRIP_POSITIONS` |
| `crates/scorecard/` (new) | shared scorecard pipeline: history load, injury reports, OUT rule, `project_day` |
| `crates/cli/src/project_cmd.rs`, `backtest_cmd.rs`, `lib.rs` | use and re-export `courtside-scorecard`; keep rendering |
| `crates/store/src/read.rs` (new) | catalog/game reads: teams, venues, game, scores, finals, series, cache versions |
| `crates/store/src/players.rs` (new) | player reads: player, lines, injuries, roster, current team |
| `crates/api/src/{lib,state,error,dto}.rs`, `routes/{schedule,games,teams,players}.rs` | router, caches, errors, JSON shapes, handlers |
| `web/src/api.ts` | TS types mirroring the DTOs + fetch functions |
| `web/src/main.tsx`, `App.tsx` | QueryClient + router + layout |
| `web/src/pages/{Schedule,Matchup,Teams,Team,Player}.tsx` | one page per route |
| `web/src/components/{TeamStrip,ProjectionRow,States}.tsx` | matchup pieces; loading/empty/error states |
| `web/src/test/fixtures.ts`, `web/src/test/render.tsx` | fixture JSON + render helper (QueryClient + MemoryRouter) |

---

### Task 1: Engine helpers for the team strip

**Files:**
- Modify: `crates/domain/src/day.rs`, `crates/domain/src/lib.rs` (re-export)
- Modify: `crates/projection/src/factors/pace.rs`, `crates/projection/src/factors/dvp.rs`, `crates/projection/src/lib.rs`
- Test: `crates/domain/src/day.rs` (unit), `crates/projection/tests/matchup.rs`

**Interfaces:**
- Produces:
  - `courtside_domain::season_start(date: NaiveDate) -> NaiveDate`
  - `courtside_projection::team_pace(h: &History, team: TeamId, as_of: DateTime<Utc>, params: &ModelParams) -> Option<(f64, u32)>`: the existing private fn, lifted out of `Ctx`.
  - `courtside_projection::league_pace(h: &History, as_of: DateTime<Utc>, params: &ModelParams) -> Option<f64>`
  - `courtside_projection::dvp_allowed(h: &History, defense: TeamId, pos: Position, as_of: DateTime<Utc>, params: &ModelParams) -> Option<(f64, u32)>`: returns `(raw, n_opp_games)`, where `raw = Allowed / League − 1`, unshrunk.
  - `courtside_projection::STRIP_POSITIONS: [Position; 3] = [G, F, C]` (amended in the final review: real ESPN positions are mostly plain G/F/C; `dvp_allowed` groups PG/SG/G and SF/PF/F)

- [ ] **Step 1: Write the failing tests**

```rust
// day.rs tests
#[test]
fn season_start_is_previous_october_first() {
    assert_eq!(season_start(d(2026, 12, 8)), d(2026, 10, 1));
    assert_eq!(season_start(d(2027, 4, 2)), d(2026, 10, 1));
    assert_eq!(season_start(d(2026, 10, 1)), d(2026, 10, 1));
    assert_eq!(season_start(d(2026, 9, 30)), d(2025, 10, 1));
}
```

In `crates/projection/tests/matchup.rs`, using the existing `support` league builder:
- `team_pace_matches_pace_factor_inputs`: build a league where the pace factor fires, then assert that `team_pace(&h, team, as_of, &p)` returns `Some((x, n))` with `n` equal to the factor's `Adjustment.n` when the opponent has at least as many games.
- `league_pace_none_without_games`: on an empty `History`, `league_pace(..)` is `None`.
- `dvp_allowed_matches_dvp_reason`: for a PG facing a defense that allows +X%, `dvp_allowed(&h, defense, Position::PG, as_of, &p)` returns `(raw, n)`, and `format!("{:+.0}%", raw * 100.0)` appears in that player's DvP `reason`.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p courtside-domain season_start && cargo test -p courtside-projection --test matchup`
Expected: compile errors (`season_start`, `team_pace`, `league_pace` and `dvp_allowed` are not found).

- [ ] **Step 3: Implement**

- `season_start`: October 1 of `date.year()` if `date.month() >= 10`, else of `date.year() - 1`.
- `team_pace` and `league_pace`: extract the bodies already in `pace.rs` (`team_pace(c, team)` and the league loop). `pace(c)` must call the new functions so there is one implementation.
- `dvp_allowed`: extract the Allowed/League computation from `dvp()` (bucket rule `same_bucket` unchanged); `dvp()` calls it and keeps its shrink and reason text.
- Re-export everything from `lib.rs`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p courtside-domain -p courtside-projection`
Expected: all pass, including every pre-existing projection and backtest test (the factor output is unchanged).

- [ ] **Step 5: Commit**

```bash
git add crates/domain crates/projection
git commit -m "feat(projection): expose team pace, league pace and DvP for the team strip"
```

---

### Task 2: `courtside-scorecard` crate shared by CLI and API

**Files:**
- Create: `crates/scorecard/Cargo.toml`, `crates/scorecard/src/lib.rs`
- Modify: root `Cargo.toml` (`courtside-scorecard = { path = "crates/scorecard" }` under internal crates)
- Modify: `crates/cli/Cargo.toml`, `crates/cli/src/lib.rs`, `crates/cli/src/project_cmd.rs`, `crates/cli/src/backtest_cmd.rs`
- Test: `crates/scorecard/tests/project_day.rs`; existing `crates/cli/tests/{commands,db}.rs` must pass **unmodified**

**Interfaces:**
- Produces (in `courtside_scorecard`), moved verbatim from `project_cmd.rs` unless noted:
  - `pub const HISTORY_SINCE: NaiveDate` (2023-10-01)
  - `pub async fn load_history(store: &Store) -> anyhow::Result<History>`
  - `#[derive(Default)] pub struct InjuryReports` with `pub async fn at(&mut self, store: &Store, at: DateTime<Utc>) -> anyhow::Result<&HashMap<PlayerId, InjuryStatus>>`
  - `pub fn outs_from_statuses(h: &History, game: &Game, statuses: &HashMap<PlayerId, InjuryStatus>, params: &ModelParams) -> HashSet<PlayerId>`
  - `pub fn missing_report_note(game: &Game, at: DateTime<Utc>, statuses: &HashMap<PlayerId, InjuryStatus>) -> Option<String>`
  - `pub fn matchup(game: &Game) -> String`
  - **New:** `pub struct GameCard { pub game: Game, pub projections: Vec<Projection>, pub outs: Vec<PlayerId> /* ascending */, pub note: Option<String> }`
  - **New:** `pub async fn project_day(store: &Store, history: &History, games: Vec<Game>, now: DateTime<Utc>) -> anyhow::Result<Vec<GameCard>>`. This is the body of today's `scorecard()` loop: one `fit_opp_starter` as of the earliest tip in `games`, `ModelParams::default()`, and dead games get empty projections, empty outs and no note. It returns an empty vec for empty `games`.
- The CLI keeps `courtside_cli::HISTORY_SINCE`, and `project_cmd::{InjuryReports, load_history, outs_from_statuses, missing_report_note}` as `pub use` re-exports, plus its own `Scorecard` and `scorecard()`. `scorecard()` now calls `games_on`, then `load_history`, then `project_day`, and maps the cards into `games` and `notes`.

- [ ] **Step 1: Write the failing test**

`crates/scorecard/tests/project_day.rs` (`#[sqlx::test(migrations = "../store/migrations")]`). Seed it like `crates/cli/tests/db.rs`; copy its seeding helpers.
- `project_day_matches_cli_scorecard`: for the same seeded date and `now`, `project_day(&store, &load_history(&store).await?, store.games_on(date).await?, now)` gives projections per game equal (`==`) to `courtside_cli::project_cmd::scorecard(..)`'s. Add `courtside-cli` as a dev-dependency only.
- `project_day_lists_outs_and_postponed`: an OUT player appears in `GameCard.outs` and in no projection, and a `Postponed` game gives `projections.is_empty() && outs.is_empty() && note.is_none()`.

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p courtside-scorecard`
Expected: FAIL, because the package does not exist.

- [ ] **Step 3: Create the crate and move the code**

The dependencies are `anyhow`, `chrono`, `courtside-domain`, `courtside-projection` and `courtside-store`. Move the functions listed above and write `project_day`. Rewrite the CLI so its own copies go away and its public paths still resolve via `pub use`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p courtside-scorecard -p courtside-cli && cargo clippy --all-targets -- -D warnings`
Expected: all pass; no test file under `crates/cli/tests` was edited.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml Cargo.lock crates/scorecard crates/cli
git commit -m "refactor: move scorecard pipeline into courtside-scorecard for CLI and API"
```

---

### Task 3: Store reads for games, teams and scores

**Files:**
- Create: `crates/store/src/read.rs` (register in `lib.rs`)
- Test: `crates/store/tests/read.rs`
- Modify: `.sqlx/` (regenerated)

**Interfaces:**
- Produces (`impl Store`, all `-> Result<_>`):
  - `teams(&self) -> Vec<Team>`, ordered by abbreviation
  - `teams_with_games_since(&self, since: NaiveDate, until: NaiveDate, min_games: i64) -> Vec<Team>`: teams appearing as home or away in at least `min_games` games with `since <= game_date < until`, any status; ordered by abbreviation (`until` added in the final review)
  - `venues(&self) -> Vec<Venue>`
  - `game(&self, id: GameId) -> Option<Game>`
  - `team_scores(&self, games: &[GameId]) -> HashMap<(GameId, TeamId), u32>`: `SUM(pts)` per team, **only for games with `final_box_at IS NOT NULL`**
  - `team_finals(&self, team: TeamId, before: DateTime<Utc>, limit: i64) -> Vec<Game>`: `final_box_at IS NOT NULL AND tip_at < before`, newest first
  - `series(&self, a: TeamId, b: TeamId, since: NaiveDate, before: DateTime<Utc>) -> Vec<Game>`: finals between `a` and `b` (either side home) with `game_date >= since AND tip_at < before`, oldest first
  - `latest_final_box_at(&self) -> Option<DateTime<Utc>>`
  - `latest_injury_observed_at(&self) -> Option<DateTime<Utc>>`

- [ ] **Step 1: Write the failing tests** (in `crates/store/tests/read.rs`, seeded with `upsert_teams`, `upsert_games`, `upsert_box_lines` and `mark_final_box`)

- `team_scores_sum_points_for_final_games_only`: a final game with home lines of 30 and 25 points and away lines of 40 and 10 gives `{(g,home):55,(g,away):50}`. An **in-progress game with lines but no `final_box_at` is absent** from the map.
- `team_finals_excludes_unfinished_and_respects_before_and_limit`: three finals plus one in-progress game, with `limit = 2`, give the two newest finals strictly before `before`.
- `series_is_both_directions_since_season_start`: A@B and B@A this season are included; one before `since` and one against C are excluded; the result is oldest first.
- `teams_with_games_since_hides_low_count_teams`: a team with 10 games is listed and a team with 2 is not.
- `game_and_latest_versions`: `game(unknown)` is `None`; `latest_final_box_at` and `latest_injury_observed_at` return the max, and `None` on an empty DB.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p courtside-store --test read`
Expected: compile errors (the methods are not found).

- [ ] **Step 3: Implement the queries** with `sqlx::query!`, mapping rows as `catalog.rs::games_on` does.

- [ ] **Step 4: Run the tests and refresh the metadata**

Run: `cargo test -p courtside-store && cargo sqlx prepare --workspace`
Expected: the tests pass and `.sqlx/` gains the new query files.

- [ ] **Step 5: Commit**

```bash
git add crates/store .sqlx
git commit -m "feat(store): read queries for teams, games, scores, series"
```

---

### Task 4: Store reads for players, injuries and rosters

**Files:**
- Create: `crates/store/src/players.rs` (register in `lib.rs`; export `InjuryRow`)
- Test: `crates/store/tests/players.rs`
- Modify: `.sqlx/`

**Interfaces:**
- Produces:
  - `pub struct InjuryRow { pub status: InjuryStatus, pub comment: Option<String>, pub observed_at: DateTime<Utc> }`
  - `player(&self, id: PlayerId) -> Result<Option<Player>>`
  - `player_lines(&self, id: PlayerId, since: NaiveDate) -> Result<Vec<(Game, BoxScoreLine)>>`: lines of **final** games (`final_box_at IS NOT NULL`) with `game_date >= since`, newest first, DNP lines included (`stats: None`)
  - `injury_history(&self, id: PlayerId) -> Result<Vec<InjuryRow>>`: newest first
  - `injury_rows_as_of(&self, at: DateTime<Utc>) -> Result<HashMap<PlayerId, InjuryRow>>`: latest snapshot per player with `observed_at <= at` (same `DISTINCT ON` as `injury_statuses_as_of`)
  - `roster(&self, team: TeamId, since: NaiveDate) -> Result<Vec<Player>>`: ordered by name. A player is on `team` if **(a)** their most recent box-score line (by game `tip_at`) among games with `game_date >= since` is for `team`, or **(b)** they have no line with `game_date >= since`, `players.team_id = team`, and an injury snapshot with `observed_at >= since` (midnight ET).
  - `current_team(&self, id: PlayerId, since: NaiveDate) -> Result<Option<TeamId>>`: the same rule for one player

- [ ] **Step 1: Write the failing tests**

- `roster_uses_latest_line_this_season`: a player traded A→B mid-season (lines for A, then B) is on B's roster and not A's, even though `players.team_id` still says A (insert with `upsert_players` setting A last).
- `roster_drops_players_without_a_line_or_injury_this_season`: a player whose only lines are from last season and whose `team_id` is A is not on A's roster.
- `roster_keeps_injured_player_who_has_not_played`: no lines this season, `team_id = A`, and an `Out` snapshot this season mean the player is on A's roster, and `current_team` is `Some(A)`.
- `player_lines_include_dnp_newest_first_finals_only`: a DNP line comes back with `stats == None`; a line from an in-progress game is excluded; the order is newest first.
- `injury_history_and_as_of`: three snapshots give history newest first, and `injury_rows_as_of(t)` returns the one current at `t` with its comment.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p courtside-store --test players`
Expected: compile errors.

- [ ] **Step 3: Implement.** `roster` and `current_team` share one CTE: the latest line per player this season via `DISTINCT ON (player_id) ... ORDER BY player_id, tip_at DESC`, unioned with the injury fallback.

- [ ] **Step 4: Run the tests and refresh the metadata**

Run: `cargo test -p courtside-store && cargo sqlx prepare --workspace`
Expected: all pass.

- [ ] **Step 5: Commit**

```bash
git add crates/store .sqlx
git commit -m "feat(store): player, injury and roster read queries"
```

---

### Task 5: API foundation, `/api/schedule` and `/api/teams`

**Files:**
- Modify: `crates/api/Cargo.toml` (add `serde`, `anyhow`, `tokio`, `courtside-projection` and `courtside-scorecard`), `crates/api/src/lib.rs`
- Create: `crates/api/src/state.rs`, `error.rs`, `dto.rs`, `routes/mod.rs`, `routes/schedule.rs`, `routes/teams.rs`
- Test: `crates/api/tests/schedule.rs`; the existing `crates/api/tests/api.rs` stays green

**Interfaces:**
- Produces:
  - `pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;`
  - `pub fn router(store: Store) -> Router`: unchanged signature, equal to `router_with_clock(store, Arc::new(Utc::now))`
  - `pub fn router_with_clock(store: Store, clock: Clock) -> Router`
  - `state.rs`: `AppState { store, clock, history: HistoryCache, days: DayCache }` (`Clone` via `Arc`s)
    - `HistoryCache::get(&self, store: &Store) -> anyhow::Result<(Arc<History>, Option<DateTime<Utc>>)>`: rebuilds via `load_history` only when `latest_final_box_at()` differs from the cached version. The rebuild is serialized behind a `tokio::sync::Mutex`, so concurrent requests trigger one build.
    - `DayCache::get_or_compute(key: DayKey, f) -> anyhow::Result<Arc<Vec<GameCard>>>` where `DayKey = (NaiveDate, Option<DateTime<Utc>> /*history ver*/, Option<DateTime<Utc>> /*latest injury*/, Vec<(GameId, String /*status*/)>)`. It holds at most 32 entries and clears all when full.
  - `error.rs`: `enum ApiError { BadRequest(String), NotFound, Internal(anyhow::Error) }` implementing `IntoResponse` as 400 `{"error": msg}`, 404 `{"error":"not found"}`, or 500 `{"error":"internal"}` with `tracing::error!`. It is `From<StoreError>` and `From<anyhow::Error>`.
  - `dto.rs` (all `Serialize`), with the shapes the frontend mirrors:
    - `TeamRef { id: i64, abbreviation: String, name: String }`
    - `PlayerRef { id: i64, name: String, position: Option<String> }`
    - `VenueDto { name: String, city: Option<String> }`
    - `GameDto { id: i64, date: NaiveDate, tip_at: DateTime<Utc>, status: &'static str, venue: Option<VenueDto>, home: TeamRef, away: TeamRef, home_score: Option<u32>, away_score: Option<u32> }`. `status` is one of `scheduled | live | final | postponed | canceled | delayed | other`; `InProgress`, `Halftime` and `EndOfPeriod` map to `live`. Scores are present only when `team_scores` has them.
    - `ScheduleDto { date, prev_date, next_date, games: Vec<GameDto> }`
- Routes: `GET /api/schedule?date=YYYY-MM-DD` (if absent, the date is `nba_game_date(clock())`) and `GET /api/teams` (`teams_with_games_since(today − 365 days, today, 10)` → `Vec<TeamRef>`).

- [ ] **Step 1: Write the failing tests** (`crates/api/tests/schedule.rs`, via `router_with_clock` with a fixed clock and the `get` helper from `api.rs`)

- `schedule_defaults_to_clock_date_and_links_days`: with the clock at `2026-12-08T20:00:00Z`, the response has `date == "2026-12-08"`, `prev_date == "2026-12-07"` and `next_date == "2026-12-09"`.
- `schedule_lists_games_in_tip_order_with_final_scores`: two games, one final with lines and `final_box_at`. The final has `home_score` and `away_score` set to the line sums and `status == "final"`; the other has `null` scores and `status == "scheduled"`; `home.abbreviation` is filled in.
- `schedule_empty_day_returns_empty_list` (Review Focus 1): `?date=2026-12-24` with no games gives 200 and `games == []`.
- `schedule_bad_date_is_400`: `?date=12-08-2026` gives 400.
- `teams_lists_only_teams_with_ten_games_this_season`.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p courtside-api --test schedule`
Expected: compile error (`router_with_clock` is not found).

- [ ] **Step 3: Implement** the state, error type, DTOs and the two handlers. Nest the routes under `/api` in `router_with_clock`, keeping `/healthz` and `/status`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p courtside-api`
Expected: all pass, including `api.rs`.

- [ ] **Step 5: Commit**

```bash
git add crates/api Cargo.lock
git commit -m "feat(api): app state, caches, schedule and teams endpoints"
```

---

### Task 6: `/api/games/{id}`, the matchup endpoint

**Files:**
- Create: `crates/api/src/routes/games.rs`
- Modify: `crates/api/src/dto.rs`, `routes/mod.rs`
- Test: `crates/api/tests/games.rs`

**Interfaces:**
- Consumes: `HistoryCache`, `DayCache`, `project_day`, `team_finals`, `team_scores`, `series`, `injury_rows_as_of`, `team_pace`, `league_pace`, `dvp_allowed`, `STRIP_POSITIONS` and `season_start`.
- Produces these DTOs:
  - `MatchupDto { game: GameDto, strip: StripDto, outs: Vec<OutDto>, projections: Vec<ProjectionDto>, notes: Vec<String> }`
  - `StripDto { home: SideDto, away: SideDto, league_pace: Option<f64>, series: Vec<GameDto> }`
  - `SideDto { team: TeamRef, last10: RecordDto { wins: u32, losses: u32 }, pace: Option<f64>, pace_games: u32, dvp: Vec<DvpDto> }`
  - `DvpDto { position: &'static str /* "G" | "F" | "C" */, pct: f64 /* raw × 100 */, games: u32 }`
  - `OutDto { player: PlayerRef, team_id: i64, status: String /* InjuryStatus::as_str */, comment: Option<String> }`
  - `ProjectionDto { player: PlayerRef, team_id: i64, baseline_fp: f64, projected_fp: f64, delta: f64, confidence: "low"|"medium"|"high", adjustments: Vec<AdjustmentDto> }`
  - `AdjustmentDto { factor: &'static str, delta_fp: f64, n: u32, reason: String }`. `factor` is one of `minutes | usage | dvp | opp_starter_out | pace | head_to_head | arena`.
- Behaviour:
  - Load the game (404 if missing). Take `date = nba_game_date(tip_at)`. Get the history, then the day's cards from `DayCache`, keyed as Task 5 describes, with the `games_on(date)` statuses. Pick this game's `GameCard`.
  - Everything in the strip is computed as of `game.tip_at`: last-10 comes from `team_finals(team, tip, 10)` plus `team_scores`, and the series from `series(home, away, season_start(date), tip)`.
  - The OUT list is the card's `outs`, labelled from `injury_rows_as_of(min(now, tip))`.
  - Player names and positions come from `History::player`, falling back to `store.player`.
  - `notes` = the card's `note` as a one-element vec, or empty.
  - Projections stay in the engine's order (delta descending).

- [ ] **Step 1: Write the failing tests** (seed as in `crates/scorecard/tests/project_day.rs`)

- `matchup_projections_equal_project_day`: with a fixed clock, each `ProjectionDto`'s `(player.id, projected_fp, delta, adjustments.len())` equals the corresponding entry from `courtside_scorecard::project_day` for the same date and `now`. Task 2 already pins `project_day` to the CLI, so this closes the CLI = API chain without a dev-dependency on the CLI.
- `matchup_has_strip_with_last10_series_and_dvp`: `strip.home.last10.wins + losses <= 10`; `strip.series` lists only this season's earlier meetings; `strip.home.dvp.len() == 3` with positions `["G","F","C"]` where data exists.
- `matchup_lists_outs_with_status_and_comment`: an `Out` player with the comment "Left knee" appears in `outs` with `status == "Out"` and `comment == "Left knee"`, and not in `projections`.
- `matchup_without_injury_report_has_note` (Review Focus 2): no snapshots on file gives 200 with `notes.len() == 1`.
- `matchup_postponed_game_has_no_projections` (Review Focus 3): gives 200, `game.status == "postponed"` and `projections == []`.
- `matchup_unknown_game_404` and `matchup_non_numeric_id_400`.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p courtside-api --test games`
Expected: FAIL with 404 on `/api/games/…` (the route is not registered).

- [ ] **Step 3: Implement** the handler and DTO mapping.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p courtside-api`
Expected: all pass.

- [ ] **Step 5: Commit**

```bash
git add crates/api Cargo.lock
git commit -m "feat(api): matchup endpoint with team strip, outs and projections"
```

---

### Task 7: `/api/teams/{id}` and `/api/players/{id}`

**Files:**
- Modify: `crates/api/src/routes/teams.rs`, `crates/api/src/dto.rs`, `routes/mod.rs`
- Create: `crates/api/src/routes/players.rs`
- Test: `crates/api/tests/people.rs`

**Interfaces:**
- Produces these DTOs:
  - `InjuryDto { status: String, comment: Option<String>, observed_at: DateTime<Utc> }`
  - `TeamPageDto { team: TeamRef, roster: Vec<RosterDto>, recent: Vec<TeamGameDto> }`
  - `RosterDto { player: PlayerRef, injury: Option<InjuryDto> }`. `injury` is `None` when there is no snapshot or the latest status is `Active`.
  - `TeamGameDto { game_id: i64, date: NaiveDate, opponent: TeamRef, home: bool, team_score: u32, opp_score: u32, result: "W"|"L" }`. These are the last 10 finals before `now`, newest first.
  - `PlayerPageDto { player: PlayerRef, team: Option<TeamRef>, injury: Option<InjuryDto>, injury_history: Vec<InjuryDto>, log: Vec<LogLineDto> }`
  - `LogLineDto { game_id, date, opponent: TeamRef, home: bool, started: bool, dnp: Option<String>, minutes, pts, reb, ast, stl, blk, tov, fgm, fga, tpm, tpa, ftm, fta: Option<u16>, fp: Option<f64> }`. `fp` is `ScoringSettings::espn_standard().fantasy_points(&stats)`, with stats `None` on DNP lines. The log is this season, newest first.
- "Today" means `nba_game_date(clock())`; the season is `season_start(today)`. The player's team comes from `current_team`.

- [ ] **Step 1: Write the failing tests**

- `team_page_roster_and_recent`: the roster follows Task 4's rule (a traded player shows on the new team); `recent` has `result` "W" or "L" consistent with the scores; a player with an `Out` snapshot has `injury.status == "Out"`, and an `Active` one has `injury == null`.
- `player_page_log_fp_and_injuries`: a line with 20 pts, 10 reb and 5 ast (other stats zero) gives `fp == espn_standard().fantasy_points(..)` for that line; injury history is newest first.
- `player_page_all_dnp_season` (Review Focus 4): a player with only DNP lines gives 200, every `log[i].fp == null` with `dnp` set, and the team is still present via the injury fallback.
- `team_unknown_404`, `player_unknown_404`.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p courtside-api --test people`
Expected: FAIL (404s).

- [ ] **Step 3: Implement** both handlers.

- [ ] **Step 4: Run the full backend checks**

Run: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
Expected: clean.

- [ ] **Step 5: Commit**

```bash
git add crates/api
git commit -m "feat(api): team and player endpoints"
```

---

### Task 8: Web foundation, schedule page and teams list

**Files:**
- Modify: `web/package.json` (`npm install react-router @tanstack/react-query`), `web/vite.config.ts`, `web/src/main.tsx`, `web/src/App.tsx`, `web/src/index.css`
- Create: `web/src/api.ts`, `web/src/pages/Schedule.tsx`, `web/src/pages/Teams.tsx`, `web/src/components/States.tsx`, `web/src/test/fixtures.ts`, `web/src/test/render.tsx`
- Test: `web/src/pages/Schedule.test.tsx`, `web/src/pages/Teams.test.tsx`; replace `web/src/App.test.tsx`

**Interfaces:**
- Produces:
  - `api.ts`: TS types matching Tasks 5–7's DTOs field for field (`TeamRef`, `PlayerRef`, `Game`, `Schedule`, `Matchup`, `Side`, `Dvp`, `Out`, `ProjectionRow`, `Adjustment`, `TeamPage`, `RosterEntry`, `TeamGame`, `PlayerPage`, `LogLine`, `Injury`) and the fetchers `getSchedule(date?: string)`, `getTeams()`, `getMatchup(id: string)`, `getTeam(id: string)` and `getPlayer(id: string)`. All fetch `/api/...` and throw `ApiError { status: number }` when the response is not ok.
  - `App.tsx`: a layout with a top bar (Courtside → `/`, Teams → `/teams`) and routes `/`, `/day/:date`, `/games/:id`, `/teams`, `/teams/:id` and `/players/:id` (the last three pages are filled in by Tasks 9 and 10; until then they are placeholders).
  - `States.tsx`: `<Loading/>`, `<Empty message/>` and `<ErrorState error onRetry/>`.
  - `test/render.tsx`: `renderAt(path: string)` renders `<App/>` inside a fresh `QueryClient` (retries off) and a `MemoryRouter`; `mockApi(routes: Record<string, unknown>)` stubs `fetch` by URL path and search.
- `vite.config.ts`: `server: { host: true, proxy: { '/api': 'http://127.0.0.1:8080' } }`.

- [ ] **Step 1: Write the failing tests**

- `schedule shows games with teams, local tip time and final score`: given a fixture of two games (one final, 112–104), the page shows both matchups as `AWAY @ HOME` abbreviations, the final shows `104` and `112`, and each game links to `/games/<id>`.
- `schedule prev/next links use response dates`: the links point to `/day/2026-12-07` and `/day/2026-12-09`.
- `schedule empty day says so` (Review Focus 1): `games: []` shows the text "No games on this date".
- `schedule error shows retry`: a 500 from the API shows a "Retry" button.
- `teams lists teams linking to team pages`.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cd web && npm test`
Expected: FAIL (the modules are missing).

- [ ] **Step 3: Implement.** Show the tip time with `toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })`. Status chip text: `scheduled` shows the time, `live` shows "Live", and `final` shows "Final". In CSS, define color tokens on `:root` plus a `prefers-color-scheme: dark` override, use a single column with a 16px gutter, and keep tap targets ≥ 44px tall.

- [ ] **Step 4: Run the tests to verify they pass, then lint and build**

Run: `cd web && npm test && npm run lint && npm run build`
Expected: clean.

- [ ] **Step 5: Commit**

```bash
git add web
git commit -m "feat(web): router, API client, schedule and teams pages"
```

---

### Task 9: Matchup page

**Files:**
- Create: `web/src/pages/Matchup.tsx`, `web/src/components/TeamStrip.tsx`, `web/src/components/ProjectionRow.tsx`
- Modify: `web/src/App.tsx`, `web/src/index.css`, `web/src/test/fixtures.ts`
- Test: `web/src/pages/Matchup.test.tsx`

**Interfaces:**
- Consumes: `getMatchup` and the `Matchup` types (Task 8).
- Layout, top to bottom:
  - header (teams, time and status, venue)
  - notes banner
  - `TeamStrip`: last-10 `W-L`; pace vs. league; DvP as chips like `G +8%`, showing every position group sorted by pct, highest first; season series results
  - OUT list
  - projections

  Each `ProjectionRow` shows name (linked to `/players/:id`), team abbreviation, `proj`, `Δ` formatted `+3.8` or `−2.6` with class `over` or `under`, and confidence. It is a `<button aria-expanded>` that expands to list every adjustment as `+2.1 · Ball OUT…` with `n`.

- [ ] **Step 1: Write the failing tests**

- `matchup ranks projections and colors over/under`: the fixture has deltas +3.8 and −2.6. They render in that order; the first row has class `over` and the second `under`.
- `projection row expands to show every adjustment with reason and n`: clicking the row sets `aria-expanded="true"` and shows each `reason` text and `n`.
- `matchup shows team strip`: last-10 `7-3`, a DvP chip `G +8%`, and series rows are visible.
- `matchup shows OUT list with status and comment`.
- `matchup shows engine note as banner` (Review Focus 2).
- `postponed matchup says not projected` (Review Focus 3): `status: "postponed"` with `projections: []` shows "Postponed — not projected".

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cd web && npm test -- Matchup`
Expected: FAIL.

- [ ] **Step 3: Implement.**

- [ ] **Step 4: Run the tests to verify they pass, then lint and build**

Run: `cd web && npm test && npm run lint && npm run build`
Expected: clean.

- [ ] **Step 5: Commit**

```bash
git add web
git commit -m "feat(web): matchup page with team strip and projections"
```

---

### Task 10: Team and player pages, README, end-to-end check

**Files:**
- Create: `web/src/pages/Team.tsx`, `web/src/pages/Player.tsx`
- Modify: `web/src/App.tsx`, `web/src/test/fixtures.ts`, `README.md`
- Test: `web/src/pages/Team.test.tsx`, `web/src/pages/Player.test.tsx`

**Interfaces:**
- Consumes: `getTeam`, `getPlayer` and their types.
- Team page: a roster list (name linked, position, injury badge with comment when present) and recent games (`W 112–104 vs BOS`, linked to `/games/:id`).
- Player page: header (name, position, team linked, current injury); a game log as a horizontally scrollable table (Date, Opp, MIN, PTS, REB, AST, STL, BLK, TO, FG, 3PT, FT, FP) where DNP rows show the `dnp` reason across the stat cells; injury history below.

- [ ] **Step 1: Write the failing tests**

- `team page shows roster with injury badges and recent results`.
- `player page shows game log with FP and DNP rows` (Review Focus 4): a DNP row shows its reason and no FP.
- `player page shows injury history newest first`.
- `unknown player shows not-found message`: a 404 shows "Player not found".

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cd web && npm test -- Team Player`
Expected: FAIL.

- [ ] **Step 3: Implement the pages; add a README "Run the web app" section.** The section covers:
  - start Postgres and run the service with `cargo run -p courtside`, using `DATABASE_URL` set as in Local dev
  - `cd web && npm install && npm run dev`
  - on a phone on the same Wi-Fi, open the "Network:" URL Vite prints (`http://<laptop-ip>:5173`)
  - the service stays on `127.0.0.1`, and Vite proxies `/api`

- [ ] **Step 4: Full verification**

Run: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test && (cd web && npm run lint && npm test && npm run build)`
Expected: everything passes.

Then start the service and `npm run dev` against the backfilled local database, open the app in the
built-in browser at a 375 px width, and walk schedule → matchup → player → team for a past date and for today.
Confirm one matchup's top projection matches the output of `cargo run -p courtside-cli -- project --date <that date>`.

- [ ] **Step 5: Commit**

```bash
git add web README.md
git commit -m "feat(web): team and player pages; README for running the app"
```
