# Courtside Phase 1 (Foundation + Always-On Archiver) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Rust service that politely polls ESPN, archives every raw response, parses games / injuries / box
scores / starters into Postgres, can backfill and replay history, and runs 24/7 in Docker on an Oracle ARM VM,
plus a React skeleton and CI for both.

**Architecture:** Cargo workspace "modular monolith": `domain` (pure types), `espn` (HTTP client, rate limiter,
raw archive, parsers; the only crate that knows ESPN JSON), `store` (Postgres via sqlx), `ingest` (pure poll
scheduler + job runner), `api` (axum health/status), `app` (service binary), `cli` (backfill/replay). Docker
Compose runs `app` + Postgres; GitHub Actions builds arm64 images and deploys over SSH.

**Tech Stack:** Rust stable (edition 2024), tokio, axum, sqlx (Postgres, `query!` macros, offline mode),
reqwest (rustls), serde/serde_json, chrono + chrono-tz, sha2, flate2, tracing, clap, wiremock (tests);
PostgreSQL 18; Vite + React + TypeScript + Vitest; Docker Compose; GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-06-courtside-design.md`

## Global Constraints

- **$0/month.** No paid APIs or services.
- **Container images build for `linux/arm64`** (Oracle Ampere A1). Local dev may also use amd64.
- **No secrets in the repo.** Config via env; `.env` is gitignored; `.env.example` holds placeholders only.
- **ESPN politeness:** one global rate limiter, **≥ 1 s between requests**; exponential backoff on 429/5xx/timeouts.
  User-Agent is `courtside/0.1 (personal project)`, never an email address.
- **Every ESPN response is archived raw** (gzip) before parsing; parsing failures never lose the raw payload.
- **ESPN parsing is lenient:** a malformed entry is skipped with `tracing::warn!`; only a missing top-level
  structure is an error. The polling loop never panics on bad data.
- **NBA "game date" is the America/New_York calendar date of tip-off.**
- **Postgres 18** (`postgres:18` image; volume mounted at `/var/lib/postgresql`, not `/var/lib/postgresql/data`).
- **Every PR description explains the why:** data structures and algorithms chosen (with complexity),
  alternatives considered, and the system-design trade-off. Tim reviews every PR as a learning artifact.
- Repo is public at `github.com/ttmuangkeo/courtside`; images at `ghcr.io/ttmuangkeo/courtside`.

## Review Focus

1. **ESPN shape drift / missing fields:** a box-score athlete with no `stats`, or an injury with no athlete
   id, is skipped and logged, and the rest of the payload still ingests; a payload missing its top-level array
   fails that job only, and the service keeps polling. (Task 3, Task 6)
2. **DNP players:** an athlete marked did-not-play becomes a `BoxScoreLine` with `dnp = Some(reason)` and
   `stats = None`, not a zero line and not a crash. (Task 3)
3. **Late games crossing midnight UTC:** a 02:00Z tip belongs to the previous ET date, and games from
   "yesterday ET" that aren't final keep being polled. (Task 2, Task 6)
4. **Player dropped from the league injury list = healthy:** gets an `Active` snapshot, so history shows the
   return. (Task 5)
5. **Re-running is safe:** same payload twice → one archive file; backfill re-run → no duplicate rows; replay
   into an empty DB reproduces the tables. (Tasks 4, 5, 8)

## Parallel tracks (for separate sessions)

- **Track A (do first, alone):** Tasks 1–2.
- **Then in parallel:** **Track B** Tasks 3–4 (`crates/espn`), **Track C** Task 5 (`crates/store`),
  **Track D** Task 10 (`web/`). They touch disjoint directories.
- **Then sequential:** Tasks 6 → 7 → 8 → 9 → 11.

Each track works on its own branch and opens a PR into `main`.

---

## File structure

```
Cargo.toml                      workspace members + shared deps
rust-toolchain.toml             channel = "stable", components rustfmt, clippy
.gitignore  .env.example  README.md  Dockerfile  compose.yaml
.sqlx/                          sqlx offline query data (committed)
crates/domain/src/{lib,ids,position,game,injury,boxscore,scoring,day}.rs
crates/espn/src/{lib,endpoint,rate_limit,client,archive}.rs
crates/espn/src/parse/{mod,scoreboard,injuries,summary}.rs
crates/espn/tests/fixtures/*.json
crates/store/src/{lib,raw,catalog,boxscore,injury,lineup}.rs
crates/store/migrations/0001_init.sql
crates/ingest/src/{lib,schedule,runner,backfill}.rs
crates/api/src/lib.rs
crates/app/src/{lib,main}.rs     lib holds Config (shared with cli)
crates/cli/src/main.rs
web/                            Vite React TS app
.github/workflows/{ci,deploy}.yml
deploy/oracle/{bootstrap.sh,README.md}
```

---

### Task 1: Workspace skeleton + Rust CI

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `.gitignore`, `README.md`, `.env.example`
- Create: `crates/{domain,espn,store,ingest,api,app,cli}/Cargo.toml` + `src/lib.rs` (`src/main.rs` for `app`, `cli`)
- Create: `.github/workflows/ci.yml`

**Interfaces:**
- Produces: workspace with crates `courtside-domain`, `courtside-espn`, `courtside-store`, `courtside-ingest`,
  `courtside-api`, binary crates `courtside` (app) and `courtside-cli` (cli). Dependency direction:
  `domain ← espn, store ← ingest ← api ← app, cli`.

- [ ] **Step 1:** Create the workspace `Cargo.toml` (`resolver = "3"`, `members = ["crates/*"]`,
  `[workspace.package] edition = "2024"`, `[workspace.dependencies]` for the tech stack, added with current
  versions via `cargo add`). Each crate uses `workspace = true` deps. `.gitignore`: `target/`, `.env`, `data/`,
  `web/node_modules/`, `web/dist/`.
- [ ] **Step 2:** Add one placeholder test in `crates/domain/src/lib.rs` (`fn workspace_builds() { assert!(true) }`).
- [ ] **Step 3:** Run `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`. Expected: all pass.
- [ ] **Step 4:** Write `.github/workflows/ci.yml` with job `rust` on `ubuntu-latest`, triggered on push and
  pull_request: `dtolnay/rust-toolchain@stable` (rustfmt, clippy), `Swatinem/rust-cache@v2`, then the three
  commands from Step 3. Add a `services.postgres` (`postgres:18`, user/password/db `courtside`, health-checked)
  and env `DATABASE_URL=postgres://courtside:courtside@localhost:5432/courtside`, `SQLX_OFFLINE=true` now so
  later tasks don't touch CI setup.
- [ ] **Step 5:** `README.md`: one paragraph on what Courtside is, link to the spec, and "Local dev" commands
  (filled in by Task 9). Commit: `chore: workspace skeleton and CI`.

### Task 2: Domain types, scoring, and NBA game date

**Files:**
- Create: `crates/domain/src/{ids,position,game,injury,boxscore,scoring,day}.rs`; re-export all from `lib.rs`

**Interfaces:**
- Produces (all `Debug, Clone, PartialEq, Serialize, Deserialize`; ids also `Copy, Eq, Hash, Ord`):
  - `TeamId(pub i64)`, `PlayerId(pub i64)`, `GameId(pub i64)`, `VenueId(pub i64)`
  - `enum Position { PG, SG, SF, PF, C, G, F }`, `Position::from_espn(&str) -> Option<Position>`, `Position::as_str(&self) -> &'static str`
  - `enum GameStatus { Scheduled, InProgress, Halftime, EndOfPeriod, Final, Postponed, Canceled, Delayed, Other(String) }`,
    `GameStatus::from_espn(&str) -> GameStatus` (`"STATUS_SCHEDULED"` → `Scheduled`, … `"STATUS_FINAL"` → `Final`),
    `as_espn(&self) -> String` (inverse; `Other(s)` → `s`), `is_final(&self) -> bool`, `is_dead(&self) -> bool` (Postponed | Canceled)
  - `struct Team { id: TeamId, abbreviation: String, name: String }`
  - `struct Venue { id: VenueId, name: String, city: Option<String> }`
  - `struct Player { id: PlayerId, name: String, position: Option<Position>, team: Option<TeamId> }`
  - `struct Game { id: GameId, tip_at: DateTime<Utc>, home: TeamId, away: TeamId, venue: Option<VenueId>, status: GameStatus }`
  - `enum InjuryStatus { Out, Doubtful, Questionable, Probable, DayToDay, Suspended, Active, Other(String) }`,
    `from_espn(&str)` (case-insensitive; `"Day-To-Day"` → `DayToDay`, `"Suspension"` → `Suspended`), `as_str(&self) -> String`
  - `struct InjuryReport { player: PlayerId, team: Option<TeamId>, status: InjuryStatus, comment: Option<String> }`
  - `struct StatLine { minutes: u16, pts: u16, fgm: u16, fga: u16, tpm: u16, tpa: u16, ftm: u16, fta: u16, oreb: u16, dreb: u16, reb: u16, ast: u16, stl: u16, blk: u16, tov: u16, pf: u16, plus_minus: i16 }`
  - `struct BoxScoreLine { game: GameId, player: PlayerId, team: TeamId, started: bool, dnp: Option<String>, stats: Option<StatLine> }`
  - `struct ScoringSettings { pts, fgm, fga, ftm, fta, tpm, reb, ast, stl, blk, tov: f64 }`,
    `ScoringSettings::espn_standard() -> Self`, `fantasy_points(&self, s: &StatLine) -> f64`
  - `fn nba_game_date(tip_at: DateTime<Utc>) -> NaiveDate` (America/New_York via `chrono-tz`)

- [ ] **Step 1: Write failing tests**

```rust
#[test]
fn espn_standard_scoring() {
    let s = StatLine { minutes: 34, pts: 25, fgm: 9, fga: 18, tpm: 3, tpa: 7, ftm: 4, fta: 5,
        oreb: 1, dreb: 6, reb: 7, ast: 6, stl: 2, blk: 1, tov: 3, pf: 2, plus_minus: 5 };
    assert_eq!(ScoringSettings::espn_standard().fantasy_points(&s), 52.0);
}
#[test]
fn espn_standard_weights() {
    let w = ScoringSettings::espn_standard();
    assert_eq!((w.pts, w.fgm, w.fga, w.ftm, w.fta, w.tpm, w.reb, w.ast, w.stl, w.blk, w.tov),
               (1.0, 2.0, -1.0, 1.0, -1.0, 1.0, 1.0, 2.0, 4.0, 4.0, -2.0));
}
#[test]
fn late_tip_belongs_to_previous_et_date() {
    let tip = "2026-12-07T02:00:00Z".parse().unwrap();
    assert_eq!(nba_game_date(tip), NaiveDate::from_ymd_opt(2026, 12, 6).unwrap());
    let day = "2026-12-06T20:30:00Z".parse().unwrap();
    assert_eq!(nba_game_date(day), NaiveDate::from_ymd_opt(2026, 12, 6).unwrap());
}
```
Plus: `GameStatus::from_espn("STATUS_HALFTIME") == Halftime`, `from_espn("STATUS_WEIRD") == Other("STATUS_WEIRD")`,
round-trip `as_espn`; `InjuryStatus::from_espn("Day-To-Day") == DayToDay`, `from_espn("out") == Out`;
`Position::from_espn("PG") == Some(PG)`, `from_espn("XX") == None`.

- [ ] **Step 2:** `cargo test -p courtside-domain`. Expected: FAIL (types not defined).
- [ ] **Step 3:** Implement the types listed in Interfaces. Remove the Task 1 placeholder test.
- [ ] **Step 4:** `cargo test -p courtside-domain`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(domain): core types, ESPN points scoring, NBA game date`.

### Task 3: ESPN endpoints, fixtures, and parsers

**Files:**
- Create: `crates/espn/src/endpoint.rs`, `crates/espn/src/parse/{mod,scoreboard,injuries,summary}.rs`
- Create: `crates/espn/tests/fixtures/{scoreboard_20261206,injuries,summary_final,summary_scheduled}.json`
- Test: `crates/espn/tests/parse.rs`

**Interfaces:**
- Consumes: domain types (Task 2).
- Produces:
  - `enum Endpoint { Scoreboard { date: NaiveDate }, Injuries, Summary { game: GameId } }` (`Debug, Clone, PartialEq, Eq, Hash`)
  - `Endpoint::name(&self) -> &'static str` → `"scoreboard" | "injuries" | "summary"`
  - `Endpoint::params(&self) -> serde_json::Value` → `{"date":"2026-12-06"}` / `{}` / `{"event":401937102}`
  - `Endpoint::from_parts(name: &str, params: &Value) -> Option<Endpoint>` (inverse, used by replay)
  - `Endpoint::url(&self, site_base: &Url) -> Url` → `{base}scoreboard?dates=YYYYMMDD`, `{base}injuries`, `{base}summary?event=<id>`
  - `const DEFAULT_SITE_BASE: &str = "https://site.api.espn.com/apis/site/v2/sports/basketball/nba/";`
  - `enum ParseError { MissingField(&'static str), Json(serde_json::Error) }` (thiserror)
  - `fn parse_scoreboard(body: &[u8]) -> Result<ScoreboardData, ParseError>`; `struct ScoreboardData { games: Vec<Game>, teams: Vec<Team>, venues: Vec<Venue> }`
  - `fn parse_injuries(body: &[u8]) -> Result<InjuriesData, ParseError>`; `struct InjuriesData { reports: Vec<InjuryReport>, players: Vec<Player> }`
  - `fn parse_summary(body: &[u8]) -> Result<SummaryData, ParseError>`; `struct SummaryData { game: GameId, status: GameStatus, venue: Option<Venue>, teams: Vec<Team>, players: Vec<Player>, lines: Vec<BoxScoreLine>, injuries: Vec<InjuryReport> }`

**ESPN JSON paths (verified 2026-12-06; confirm against fixtures):**
- scoreboard: `events[]` → `id` (string → i64), `date` (ISO UTC), `status.type.name`,
  `competitions[0].venue{id, fullName, address.city}`, `competitions[0].competitors[]{homeAway, team{id, abbreviation, displayName}}`
- injuries: `injuries[]` (one per team) → `injuries[]{status, shortComment, athlete{…}}`. If `athlete.id` is
  absent, take the id from the `/id/<n>/` segment of `athlete.links[].href`; if neither, skip and warn.
- summary: `header.id`, `header.competitions[0].status.type.name`, `gameInfo.venue{id, fullName, address.city}`,
  `boxscore.players[]{team{id, abbreviation, displayName}, statistics[0]{names|labels, athletes[]{athlete{id, displayName, position.abbreviation}, starter, didNotPlay, reason, stats[]}}}`,
  `injuries[]{team{id}, injuries[]{status, athlete{id,…}}}`. Map stat columns **by label** (`MIN, PTS, FG, 3PT, FT, REB, AST, TO, STL, BLK, OREB, DREB, PF, +/-`), never by position;
  `"9-18"` splits into made/attempted. A scheduled game has `boxscore.players` absent or empty → `lines = []`.

- [ ] **Step 1: Capture fixtures** (real data, committed):
```bash
UA="courtside/0.1 (personal project)"; B=https://site.api.espn.com/apis/site/v2/sports/basketball/nba
F=crates/espn/tests/fixtures
curl -s -A "$UA" "$B/scoreboard?dates=20261206" > $F/scoreboard_20261206.json
curl -s -A "$UA" "$B/injuries" > $F/injuries.json
curl -s -A "$UA" "$B/summary?event=401937102" > $F/summary_final.json      # SAC @ DEN, 2026-12-06
# a not-yet-played game: first event on tomorrow's scoreboard
EID=$(curl -s -A "$UA" "$B/scoreboard?dates=$(date -v+1d +%Y%m%d)" | python3 -c "import sys,json;print(json.load(sys.stdin)['events'][0]['id'])")
curl -s -A "$UA" "$B/summary?event=$EID" > $F/summary_scheduled.json
```
  Pretty-print each with `python3 -m json.tool` for reviewable diffs. Then hand-edit **one** athlete in
  `summary_final.json` to delete its `stats` key and record the player name in a comment in the test file.
- [ ] **Step 2: Write failing tests** in `crates/espn/tests/parse.rs`:
  - `scoreboard_parses_all_events`: `games.len() == 7`; game `401937102` has `home` = DEN's team id, `tip_at == 2026-12-07T02:00:00Z`; every game has a venue.
  - `injuries_parse`: `reports.len() > 50`; every report's `player.0 > 0`; at least one `Out`.
  - `injury_id_from_link_or_skipped` (inline JSON): an athlete with no `id` but `links[0].href = ".../id/4066261/..."` → `PlayerId(4066261)`; an athlete with neither → skipped, the other report in the same payload still parsed.
  - `summary_final_has_box`: `status == Final`; exactly 5 lines with `started == true` per team; every
    `started` line has `stats.is_some()`; the sum of `stats.pts` per team equals that team's score in `header.competitions[0].competitors[].score`.
  - `summary_final_dnp`: every athlete with `didNotPlay: true` → `dnp.is_some() && stats.is_none()`.
  - `summary_skips_athlete_without_stats`: the hand-edited athlete is absent from `lines`, and every other athlete is still present.
  - `summary_scheduled_has_no_lines`: `status == Scheduled`, `lines.is_empty()`, `venue.is_some()`.
  - `summary_missing_header_errors`: `parse_summary(b"{}")` → `Err(ParseError::MissingField(_))`.
  - `endpoint_roundtrip`: for each variant, `Endpoint::from_parts(e.name(), &e.params()) == Some(e)`; `Summary{game: GameId(401937102)}.url(base)` ends with `summary?event=401937102`.
- [ ] **Step 3:** `cargo test -p courtside-espn`. Expected: FAIL.
- [ ] **Step 4:** Implement using `serde_json::Value` navigation (not full typed structs), so unknown/missing
  fields degrade per-entry. Make the parsers pure functions with no I/O.
- [ ] **Step 5:** `cargo test -p courtside-espn`. Expected: PASS. Commit `feat(espn): endpoints and lenient parsers with real fixtures`.

### Task 4: Rate-limited client + raw archive

**Files:**
- Create: `crates/espn/src/{rate_limit,client,archive}.rs`
- Test: `crates/espn/tests/{client,archive}.rs`

**Interfaces:**
- Consumes: `Endpoint` (Task 3).
- Produces:
  - `struct RateLimiter`, `RateLimiter::new(min_interval: Duration)`, `async fn acquire(&self)` (shared via `Arc`; guarantees ≥ `min_interval` between successive grants across tasks)
  - `struct Fetched { endpoint: Endpoint, body: Bytes, sha256: String /* lowercase hex */, fetched_at: DateTime<Utc>, status: u16 }`
  - `enum FetchError { Http(reqwest::Error), Status(u16), RetriesExhausted { last_status: Option<u16> } }`
  - `struct EspnClient`, `EspnClient::new(site_base: Url, limiter: Arc<RateLimiter>) -> Self`,
    `async fn fetch(&self, ep: &Endpoint) -> Result<Fetched, FetchError>`
    (UA `courtside/0.1 (personal project)`, 20 s timeout; retries on 429/5xx/timeout up to 4 times with
    backoff 2 s, 4 s, 8 s, 16 s (±20 % jitter; base delay injectable for tests); other 4xx → `Status(code)` immediately)
  - `struct Archive { root: PathBuf }`, `Archive::new(root)`, `fn store(&self, f: &Fetched) -> io::Result<PathBuf>`
    writing `{root}/{endpoint.name()}/{YYYY}/{MM}/{DD}/{sha256}.json.gz` (date = `fetched_at` UTC), skipping
    the write if the file exists; `fn load(&self, path: &Path) -> io::Result<Vec<u8>>`; returned paths are relative to `root`.

- [ ] **Step 1: Write failing tests:**
  - `rate_limiter_spaces_requests` (`#[tokio::test(start_paused = true)]`): 3 `acquire()`s with 1 s interval → elapsed ≥ 2 s and < 2.1 s.
  - `fetch_retries_then_succeeds` (wiremock): 503, 503, then 200 `{"ok":true}` → `Ok`, body matches, `sha256` = sha256 of body, 3 requests received.
  - `fetch_404_no_retry`: → `Err(Status(404))`, exactly 1 request.
  - `fetch_gives_up`: always 500 → `Err(RetriesExhausted{last_status: Some(500)})`, 5 requests.
  - `archive_dedupes`: storing the same `Fetched` twice → same path, exactly one file under root; `load` returns the original bytes.
- [ ] **Step 2:** `cargo test -p courtside-espn`. Expected: new tests FAIL.
- [ ] **Step 3:** Implement. `RateLimiter` holds `Mutex<Instant>` of the next allowed time (a simple
  "virtual clock" limiter, O(1) per acquire); explain in the PR why this over a token bucket.
- [ ] **Step 4:** `cargo test -p courtside-espn`. Expected: PASS. Commit `feat(espn): polite client with backoff and gzip raw archive`.

### Task 5: Postgres schema + store

**Files:**
- Create: `crates/store/migrations/0001_init.sql`, `crates/store/src/{lib,raw,catalog,boxscore,injury,lineup}.rs`, `.sqlx/`
- Test: `crates/store/tests/store.rs` (`#[sqlx::test(migrations = "./migrations")]`)

**Interfaces:**
- Consumes: domain types (Task 2).
- Produces:
  - `struct Store { pool: PgPool }` (`Clone`), `Store::connect(url: &str) -> Result<Store>`, `async fn migrate(&self) -> Result<()>`, `Store::from_pool(PgPool)`
  - `async fn record_raw(&self, endpoint: &str, params: &Value, fetched_at: DateTime<Utc>, sha256: &str, path: &str, bytes: i64) -> Result<i64>`
  - `struct RawRow { id: i64, endpoint: String, params: Value, fetched_at: DateTime<Utc>, path: String }`; `async fn raw_page(&self, after_id: i64, limit: i64) -> Result<Vec<RawRow>>` (ordered by `fetched_at, id`)
  - `async fn last_fetch_by_endpoint(&self) -> Result<Vec<(String, DateTime<Utc>)>>`
  - `async fn upsert_teams(&self, &[Team])`, `upsert_venues(&[Venue])`, `upsert_players(&[Player])` (null `position`/`team` never overwrite a known value), `upsert_games(&[Game])` (stores `game_date = nba_game_date(tip_at)`)
  - `async fn set_game_status(&self, game: GameId, status: &GameStatus) -> Result<()>`
  - `async fn games_on(&self, date: NaiveDate) -> Result<Vec<Game>>`
  - `async fn upsert_box_lines(&self, &[BoxScoreLine]) -> Result<()>` (key `(game_id, player_id)`)
  - `async fn has_box_lines(&self, game: GameId) -> Result<bool>`
  - `async fn upsert_starters(&self, game: GameId, starters: &[(TeamId, PlayerId)], confirmed_at: DateTime<Utc>, source: &str) -> Result<()>` (keeps the earliest `confirmed_at`)
  - `async fn apply_injuries(&self, reports: &[InjuryReport], observed_at: DateTime<Utc>, full_league: bool) -> Result<usize>` → number of snapshots appended

**Schema (`0001_init.sql`):** `teams(id bigint pk, abbreviation, name)`, `venues(id pk, name, city)`,
`players(id pk, name, position text null, team_id null fk)`, `games(id pk, tip_at timestamptz, game_date date,
home_id fk, away_id fk, venue_id null fk, status text)` + index on `game_date`,
`box_score_lines(game_id, player_id, team_id, started bool, dnp text null, minutes … plus_minus smallint null, pk(game_id, player_id))`,
`injury_snapshots(id bigserial, player_id, team_id null, status text, comment text null, observed_at timestamptz)` + index `(player_id, observed_at desc)`,
`lineups(game_id, team_id, player_id, confirmed_at, source text, pk(game_id, player_id))`,
`raw_responses(id bigserial pk, endpoint text, params jsonb, fetched_at timestamptz, sha256 text, path text, bytes bigint)` + index `(endpoint, fetched_at desc)`.
Upserts of box lines/lineups referencing unknown players/teams must not fail: callers upsert catalog rows first (Task 6 orders this).

- [ ] **Step 1: Write failing tests:**
  - `injury_snapshot_only_on_change`: apply `[A Out "ankle"]` at t1 → 1; same at t2 → 0; `[A Questionable "ankle"]` at t3 → 1.
  - `dropped_from_league_list_becomes_active`: A Out at t1 (full_league) → then `[]` at t2 full_league → 1 snapshot, latest status `Active`; then `[]` at t3 → 0.
  - `per_game_list_does_not_clear`: A Out at t1; `[]` at t2 with `full_league = false` → 0.
  - `box_lines_upsert_idempotent`: upsert 2 lines twice → `count(*) == 2`; a DNP line round-trips `dnp` and null stats.
  - `starters_keep_earliest_time`: upsert at t2 then t1 → stored `confirmed_at == t1`.
  - `games_on_uses_et_date`: a game tipping `2026-12-07T02:00Z` is returned by `games_on(2026-12-06)`, not `2026-12-07`.
  - `player_upsert_keeps_known_position`: upsert with `Some(PG)` then `None` → still `PG`.
- [ ] **Step 2:** `docker run -d --name courtside-pg -e POSTGRES_USER=courtside -e POSTGRES_PASSWORD=courtside -p 5432:5432 postgres:18`, then
  `DATABASE_URL=postgres://courtside:courtside@localhost:5432/courtside cargo test -p courtside-store`. Expected: FAIL.
- [ ] **Step 3:** Implement with `sqlx::query!` macros; multi-row upserts via `UNNEST` arrays.
- [ ] **Step 4:** Tests PASS; then `cargo sqlx prepare --workspace` and commit `.sqlx/`. Add to CI (Task 1's
  workflow) a step `cargo install sqlx-cli --no-default-features --features rustls,postgres --locked` (or
  `taiki-e/install-action`) and `cargo sqlx prepare --workspace --check`. Commit `feat(store): schema and idempotent upserts`.

### Task 6: Poll scheduler + ingest runner

**Files:**
- Create: `crates/ingest/src/{schedule,runner}.rs`
- Test: `crates/ingest/tests/{schedule,runner}.rs`

**Interfaces:**
- Consumes: `Endpoint`, `EspnClient`, `Archive`, parsers (Tasks 3–4); `Store` (Task 5).
- Produces:
  - `fn due_polls(now: DateTime<Utc>, games: &[Game], needs_final_box: &HashSet<GameId>, last: &HashMap<Endpoint, DateTime<Utc>>) -> Vec<Endpoint>` (pure).
    `games` = stored games for today and yesterday (ET); `needs_final_box` = final games with no box lines yet.
  - `struct Ingestor { client: EspnClient, archive: Archive, store: Store }`, `Ingestor::new(...)`
  - `async fn run_job(&self, ep: &Endpoint) -> anyhow::Result<()>`: fetch → `archive.store` → `store.record_raw` → `ingest_body`
  - `async fn ingest_body(&self, ep: &Endpoint, body: &[u8], fetched_at: DateTime<Utc>) -> anyhow::Result<()>` (shared with replay)
  - `async fn run_forever(self: Arc<Self>, shutdown: CancellationToken)` (tokio-util)

**Polling rules (`due_polls`):** "since last" uses `last`; a never-polled endpoint is due.
- `Scoreboard{date: today_et}` every **15 min**; `Scoreboard{date: yesterday_et}` every 15 min **while any yesterday game is not final and not dead**.
- `Injuries` every **5 min** if any game in `games` is not final and not dead, else every **60 min**.
- `Summary{game}` every **60 s** for each game with `now >= tip_at - 90 min`, `now < tip_at + 6 h`, not dead, and not final;
  a final game in `needs_final_box` is still due (every 60 s, no window), so its final box score is captured.

**`ingest_body` per endpoint** (catalog first, then facts):
- Scoreboard → `upsert_venues`, `upsert_teams`, `upsert_games`.
- Injuries → `upsert_players`, `apply_injuries(…, full_league = true)`.
- Summary → `upsert_venues`, `upsert_teams`, `upsert_players`, `set_game_status`, `upsert_box_lines` (if any),
  `upsert_starters(source = "espn_boxscore")` from lines with `started` (if any), `apply_injuries(…, full_league = false)`.
- A `ParseError` is logged with endpoint + archive path and returned as `Err`; `run_forever` logs job errors and continues.

**`run_forever`:** every 10 s: load `games_on(today_et)` + `games_on(yesterday_et)`, compute `needs_final_box`, call
`due_polls`, run due jobs sequentially (the limiter enforces spacing), update the in-memory `last` map on
success **and** on failure (no tight retry loops); exit promptly on `shutdown`.

- [ ] **Step 1: Write failing schedule tests** (fixed times, no I/O):
  - `fresh_start_polls_scoreboard_and_injuries`: empty `last`, no games → contains `Scoreboard{today}` and `Injuries`.
  - `summary_window`: game tips 02:00Z; at 00:20Z → no `Summary`; at 00:31Z (89 min before) → `Summary` due; at 08:01Z → not due.
  - `summary_respects_60s`: polled at 01:00:00Z → not due at 01:00:30Z, due at 01:01:00Z.
  - `postponed_game_not_polled`: status `Postponed`, inside window → no `Summary`.
  - `final_game_polled_once_for_box`: status `Final`, game in `needs_final_box` → `Summary` due; not in set → not due.
  - `late_game_keeps_yesterday_scoreboard`: now `2026-12-07T05:30Z` (Dec 7 00:30 ET), a Dec 6 game `InProgress` → `Scoreboard{2026-12-06}` due.
  - `injuries_slow_when_no_live_games`: all games final, last injuries poll 10 min ago → not due; 61 min ago → due.
- [ ] **Step 2: Write failing runner tests** (wiremock serving Task 3 fixtures, `#[sqlx::test]` DB, temp archive dir):
  - `summary_job_ingests_box_and_starters`: `run_job(Summary{401937102})` → 10 starters in `lineups`, box lines present, game status `Final`, one `raw_responses` row, one archive file.
  - `bad_payload_is_archived_then_errors`: server returns `{}` for summary → `run_job` is `Err`, yet the `raw_responses` row and archive file exist.
- [ ] **Step 3:** `cargo test -p courtside-ingest`. Expected: FAIL.
- [ ] **Step 4:** Implement.
- [ ] **Step 5:** Tests PASS. Commit `feat(ingest): pure poll scheduler and archive-first ingest runner`.

### Task 7: Service binary + health/status API

**Files:**
- Create: `crates/api/src/lib.rs`, `crates/app/src/lib.rs` (holds `Config`; package `courtside` is lib + bin), `crates/app/src/main.rs`
- Test: `crates/api/tests/api.rs`, `crates/app/tests/config.rs` (defaults applied when only `DATABASE_URL` is set; missing `DATABASE_URL` → error)

**Interfaces:**
- Consumes: `Store` (Task 5), `Ingestor` (Task 6).
- Produces:
  - `fn router(store: Store) -> axum::Router`: `GET /healthz` → `200 "ok"`; `GET /status` → `200` JSON
    `{"last_fetch": {"<endpoint>": "<rfc3339>"…}, "games_today": <int>}` (`games_today` = `games_on(today_et).len()`)
  - `struct Config { database_url: String, archive_dir: PathBuf, bind_addr: SocketAddr, espn_site_base: Url }`,
    `Config::from_env() -> anyhow::Result<Config>`: `DATABASE_URL` (required), `ARCHIVE_DIR` (default `./data/archive`),
    `BIND_ADDR` (default `127.0.0.1:8080`), `ESPN_SITE_BASE` (default `DEFAULT_SITE_BASE`)
  - Binary `courtside`: init `tracing_subscriber` (JSON when `LOG_FORMAT=json`), connect + `migrate`, build
    `Ingestor` with a 1 s `RateLimiter`, spawn `run_forever`, serve `router` with graceful shutdown on SIGINT/SIGTERM
    (cancel token, await ingest task).

- [ ] **Step 1: Write failing tests** (`tower::ServiceExt::oneshot`, `#[sqlx::test]`): `healthz_ok`; `status_reports_last_fetch`
  (after `record_raw("injuries", …, t)` → `last_fetch.injuries == t`); `status_counts_games_today` (insert one game for today ET → `games_today == 1`).
- [ ] **Step 2:** Run: FAIL. **Step 3:** Implement. **Step 4:** Run: PASS.
- [ ] **Step 5: Smoke run:** `DATABASE_URL=… ARCHIVE_DIR=/tmp/cs-archive cargo run -p courtside`; within 30 s
  `curl localhost:8080/status` shows `scoreboard` and `injuries` in `last_fetch`, and `/tmp/cs-archive/injuries/…` has a file.
  Commit `feat(app): service binary with health and status endpoints`.

### Task 8: Backfill + replay CLI

**Files:**
- Create: `crates/ingest/src/backfill.rs`, `crates/cli/src/main.rs` (depends on package `courtside` for `Config`)
- Test: `crates/ingest/tests/backfill.rs`

**Interfaces:**
- Consumes: `Ingestor::{run_job, ingest_body}`, `Store::{games_on, has_box_lines, raw_page}`, `Archive::load`, `Endpoint::from_parts`.
- Produces: binary `courtside-cli` (clap) with
  - `backfill --from <YYYY-MM-DD> --to <YYYY-MM-DD>`: for each date ascending: `run_job(Scoreboard{date})`, then
    `run_job(Summary{g})` for each game on that date that `is_final()` and `!has_box_lines(g)`. Logs progress
    `date, games, fetched, skipped`. A failed day is logged and skipped. Re-running is the resume mechanism.
    Expose the loop as `pub async fn backfill(ing: &Ingestor, store: &Store, from: NaiveDate, to: NaiveDate) -> anyhow::Result<BackfillReport>`
    (`struct BackfillReport { days: u32, summaries_fetched: u32, summaries_skipped: u32, failed_days: u32 }`) in `crates/ingest/src/backfill.rs`, so it's testable.
  - `replay`: page through `raw_page` (1000 rows/page), `Endpoint::from_parts`, `archive.load`, `ingest_body(…, row.fetched_at)`; continue past per-row errors and print a count of failures.
  - Uses `courtside::Config::from_env` (Task 7).
- Historical scope from the spec: `backfill --from 2023-10-24 --to <today>` (2023-24 season through current). At ≥ 1 s/request this takes roughly 2 hours; it runs on the VM after deploy.

- [ ] **Step 1: Write failing tests** (wiremock + `#[sqlx::test]`):
  - `backfill_one_day`: serve the 2026-12-06 scoreboard fixture with `events` filtered in-test to only event
    `401937102`, and `summary_final` for `event=401937102` → report `summaries_fetched == 1`, box lines exist.
  - `backfill_rerun_skips`: run twice → second report `summaries_fetched == 0`, `summaries_skipped == 1`, row counts unchanged.
  - `replay_rebuilds`: after `backfill_one_day`, truncate all non-raw tables, run replay → same `box_score_lines` and `games` counts as before.
- [ ] **Step 2:** Run: FAIL. **Step 3:** Implement. **Step 4:** Run: PASS. **Step 5:** Commit `feat(cli): resumable backfill and archive replay`.

### Task 9: Docker image + Compose

**Files:**
- Create: `Dockerfile`, `compose.yaml`, `.dockerignore`; Modify: `.env.example`, `README.md`

**Interfaces:**
- Produces: image with `/usr/local/bin/courtside` (entrypoint) and `/usr/local/bin/courtside-cli`; Compose
  services `db` and `app`, volumes `pgdata`, `archive`.

- [ ] **Step 1:** Multi-stage `Dockerfile`: builder `rust:1-bookworm` with `SQLX_OFFLINE=true`, `cargo build --release -p courtside -p courtside-cli`;
  runtime `debian:bookworm-slim` + `ca-certificates`, non-root user, `ENV ARCHIVE_DIR=/data/archive BIND_ADDR=0.0.0.0:8080`.
- [ ] **Step 2:** `compose.yaml`: `db: postgres:18` (`POSTGRES_USER/DB=courtside`, `POSTGRES_PASSWORD=${POSTGRES_PASSWORD}`,
  volume `pgdata:/var/lib/postgresql`, healthcheck `pg_isready`); `app: image: ${COURTSIDE_IMAGE:-ghcr.io/ttmuangkeo/courtside:latest}`, `build: .`,
  `depends_on: db (service_healthy)`, `DATABASE_URL=postgres://courtside:${POSTGRES_PASSWORD}@db:5432/courtside`,
  `LOG_FORMAT=json`, volume `archive:/data/archive`, `ports: ["127.0.0.1:8080:8080"]`, `restart: unless-stopped` on both.
  `.env.example`: `POSTGRES_PASSWORD=change-me`.
- [ ] **Step 3: Verify:** `cp .env.example .env && docker compose up -d --build`; within 60 s
  `curl -s localhost:8080/healthz` → `ok`, `/status` lists `scoreboard`; `docker compose exec app courtside-cli backfill --from 2026-12-05 --to 2026-12-05` exits 0.
  `docker compose down` (keep volumes).
- [ ] **Step 4:** README "Local dev" section: Postgres-in-Docker for tests, `cargo test`, `docker compose up`, backfill command. Commit `build: docker image and compose stack`.

### Task 10: React web skeleton + CI job

**Files:**
- Create: `web/` (Vite `react-ts` template), `web/src/App.test.tsx`; Modify: `.github/workflows/ci.yml`

**Interfaces:**
- Produces: `web/` with scripts `dev`, `build`, `test` (`vitest run`), `lint` (ESLint from template). Phase 4 builds the PWA on this.

- [ ] **Step 1:** `npm create vite@latest web -- --template react-ts`; add `vitest`, `@testing-library/react`, `jsdom`.
  Replace the template page with a minimal page: heading `Courtside`, line `Tonight's scorecard is coming soon.`
- [ ] **Step 2: Test:** `App.test.tsx` renders `<App/>` and finds heading text `Courtside`. `npm test` → PASS.
- [ ] **Step 3:** CI job `web` (`ubuntu-latest`, `actions/setup-node` Node 24, cache npm, `working-directory: web`): `npm ci`, `npm run lint`, `npm test`, `npm run build`.
- [ ] **Step 4:** Commit `feat(web): React skeleton with test and CI`.

### Task 11: arm64 image publishing + Oracle deploy

**Files:**
- Create: `.github/workflows/deploy.yml`, `deploy/oracle/bootstrap.sh`, `deploy/oracle/README.md`

**Interfaces:**
- Consumes: `Dockerfile`, `compose.yaml` (Task 9).
- Produces: `ghcr.io/ttmuangkeo/courtside:{latest,<git-sha>}` (linux/arm64) on every push to `main`; automatic deploy when repo variable `DEPLOY_ENABLED == 'true'`.

- [ ] **Step 1:** `deploy.yml` on push to `main`: job `image` on `ubuntu-24.04-arm` (`permissions: packages: write`):
  `docker/login-action` (GHCR, `GITHUB_TOKEN`), `docker/build-push-action` with `platforms: linux/arm64`, tags `latest` + `${{ github.sha }}`, GHA cache.
  Job `deploy` (`needs: image`, `if: vars.DEPLOY_ENABLED == 'true'`): SSH with secrets `DEPLOY_HOST`, `DEPLOY_USER`, `DEPLOY_SSH_KEY`,
  copy `compose.yaml` to `/opt/courtside/`, then `cd /opt/courtside && docker compose pull && docker compose up -d && sleep 20 && curl -fsS localhost:8080/healthz`.
- [ ] **Step 2:** `bootstrap.sh` (idempotent, for Ubuntu 24.04 aarch64, run as the default `ubuntu` user with sudo): install
  `docker.io docker-compose-v2 unattended-upgrades`, add user to `docker` group, create `/opt/courtside`, write `.env`
  with a random `POSTGRES_PASSWORD` (`openssl rand -hex 24`) **only if `.env` is absent**, place `compose.yaml`, `docker compose up -d`.
  Verify with `shellcheck deploy/oracle/bootstrap.sh` → no errors.
- [ ] **Step 3:** `deploy/oracle/README.md`, a checklist **Tim does by hand** (agents can't create accounts):
  1. Create Oracle Cloud account (home region with A1 capacity); **upgrade to Pay-As-You-Go**; create a **$1 budget alert**.
  2. Create VM: Ubuntu 24.04 aarch64, shape `VM.Standard.A1.Flex` 4 OCPU / 24 GB, boot volume 100 GB, your SSH public key. No ingress rules beyond SSH.
  3. `scp compose.yaml deploy/oracle/bootstrap.sh ubuntu@<ip>:~ && ssh ubuntu@<ip> ./bootstrap.sh`
  4. Make the GHCR package public (repo → Packages → courtside → visibility), so the VM can pull without credentials.
  5. Add repo secrets `DEPLOY_HOST`, `DEPLOY_USER`, `DEPLOY_SSH_KEY` (a dedicated deploy key) and variable `DEPLOY_ENABLED=true`.
  6. Check: `ssh -L 8080:localhost:8080 ubuntu@<ip>` then `curl localhost:8080/status`.
  7. Start history: `docker compose exec -d app courtside-cli backfill --from 2023-10-24 --to <today>`.
- [ ] **Step 4:** Push to `main`; `image` job green and the package exists at `ghcr.io/ttmuangkeo/courtside`; `deploy` job skipped until `DEPLOY_ENABLED` is set.
  Commit `ci: arm64 image publishing and Oracle deploy`.
