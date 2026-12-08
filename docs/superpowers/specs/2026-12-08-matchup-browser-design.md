# Matchup Browser — Design

**Date:** 2026-12-08
**Status:** Draft, awaiting approval
**Parent spec:** [2026-12-06-courtside-design.md](2026-12-06-courtside-design.md) (§11 Frontend, §12 Phases 3–4)

---

## 1. Intent and why

Tim wants a **lightweight app to look at teams and players**, organised around the schedule: open it, see the
games, tap a game, and see **how well the two sides match up**, both player-by-player (who will beat or miss
their normal fantasy output tonight, and why) and team-vs-team (who has the edge).

Today the projection engine exists but is only reachable from a terminal (`courtside-cli project`), and the
API serves only `/healthz` and `/status`. This slice puts the engine and the stored data behind read-only
endpoints and builds the first real screens of the React app on top of them.

It is the first cut of the parent spec's Phase 3 (API) and Phase 4 (PWA), narrowed to **read-only browsing**.

## 2. Goals

1. **Schedule (home):** games for a date in tip order, defaulting to today (NBA game day, ET); step to the
   previous / next day. Each game shows both teams, tip time (shown in the viewer's local time), status, venue,
   and the final score once the game is final.
2. **Matchup page** for one game:
   - **Team strip** (team vs. team): for each side, last-10 record, recent pace, the season series between the
     two teams so far, and which positions each defense gives up the most / fewest fantasy points to (relative
     to league average).
   - **OUT list:** players treated as OUT for the projection, with ESPN status and note.
   - **Player projections:** every projected player of both teams, ranked by delta (over → under), with
     baseline FP, projected FP, delta, confidence, and the full adjustments list (factor, FP delta, sample size,
     plain-English reason). Green for over, red for under.
3. **Team page:** roster (name, position, current injury status) and recent games with results.
4. **Player page:** team, position, current injury status and its history, and a recent game log (minutes,
   the box-score stats, fantasy points under ESPN standard scoring).
5. Every team and player name on any page links to its page. **Deviation (as built):** rows that are already a
   whole-row link to a game (schedule rows, season-series rows, the team page's recent games) don't nest team
   links inside them; the matchup page, one tap away, links both teams.
6. Works well on a phone first, desktop second.

## 3. Non-goals (this slice)

- Watchlist, settings, configurable scoring weights, push notifications, SSE live updates, PWA install /
  service worker. (All still in the parent spec; later slices.)
- Editing any data. Teams, players and games come from ESPN and are owned by the ingester.
- Auth. The API port is bound to `127.0.0.1` in `compose.yaml` and nothing is public until Phase 5
  (Caddy/DuckDNS). The parent spec's bearer token lands with public exposure.
- Deploying the frontend to Cloudflare Pages, or reaching the app from outside the home network.
- An ESPN roster feed, and separating game types (preseason / All-Star / playoffs).
- New projection factors or model changes.

## 4. Anti-goals

- **Numbers without reasons.** Every projection shown carries its adjustments (parent spec §4).
- **A slow or heavy app.** "Lightweight" is the brief: few dependencies, fast first load on a phone, no
  page that takes seconds to compute on every view.
- **Logic forked between CLI and API.** `courtside-cli project` and the matchup endpoint must produce the same
  projections for the same date and instant.

## 5. Constraints

- Backend: Rust workspace, axum, sqlx with compile-time-checked queries (refresh `.sqlx/` after adding
  queries), Postgres 18. Images build for `linux/arm64`. CI runs `fmt`, `clippy -D warnings`, tests.
- Frontend: existing `web/` scaffold — Vite 8, React 19, TypeScript 7, Vitest, oxlint; CI runs lint, test,
  build.
- Store has **no read queries** for teams, players, rosters or injuries-by-player today; only writes, plus
  `games_on`, `history_rows`, `injury_statuses_as_of`, `last_fetch_by_endpoint`.
- Projecting a date loads every final game since `HISTORY_SINCE` (2023-10-01) into `History`. Doing that per
  request is too slow; it must be cached.
- `History` carries no team abbreviations (the CLI shows `team 13`); names come from the `teams` table.

## 6. Approaches considered

| | Approach | Trade-off | Verdict |
|---|---|---|---|
| **A** | **Real read API first, then the UI** against local Postgres (already backfilled) | Backend and frontend are sequential, not parallel; but every number on screen is the real engine's from day one, and the API is the one Phase 3 needs anyway. | **Chosen by Tim** |
| B | UI against a mocked API, real API later | Screens sooner, but matchups judged on fake numbers, and mock and API drift. | Rejected |
| C | Static JSON from `courtside-cli project --json` | Lightest, no endpoints; but stale until re-run, can't browse arbitrary dates/players, thrown away by Phase 3. | Rejected |

## 7. Design

### 7.1 Shared scorecard logic

The scorecard pipeline in `crates/cli/src/project_cmd.rs` (`scorecard`, `load_history`, `InjuryReports`,
`outs_from_statuses`, `missing_report_note`, and `HISTORY_SINCE`) moves to a place both the CLI and the API
depend on. **My call:** into `courtside-projection` as a `scorecard` module only if it stays free of `store`
I/O; otherwise a small new crate (e.g. `courtside-scorecard`) depending on `store` + `projection`. The CLI keeps
only rendering and argument handling. Existing CLI tests must keep passing unchanged in behaviour.

### 7.2 API endpoints (axum, `crates/api`)

All `GET`, JSON, under `/api`. Dates are `YYYY-MM-DD` NBA game days (ET). IDs are ESPN ids. Unknown id → 404;
bad date → 400.

| Endpoint | Returns |
|---|---|
| `/api/schedule?date=` | Games on that date (default today): id, tip_at, status, venue, home/away team (id, abbreviation, name), final score when final. |
| `/api/games/{id}` | Game header as above; team strip (§7.3); OUT list (player, team, status, comment); projections (player id, name, position, team, baseline_fp, projected_fp, delta, confidence, adjustments[]); notes (e.g. "no injury report on file"). Postponed/canceled games return the header with empty projections. |
| `/api/teams` | All teams (id, abbreviation, name). |
| `/api/teams/{id}` | Team; roster (id, name, position, current injury status + comment); last 10 games (opponent, home/away, date, score, W/L). |
| `/api/players/{id}` | Player (name, position, team); current injury status; injury history (status, comment, observed_at), newest first; game log, newest first (date, opponent, started, minutes, pts, reb, ast, stl, blk, tov, fgm/fga, tpm/tpa, ftm/fta, fantasy points). |

Field names are snake_case. Team and player objects embedded in other responses always carry id + display
name so the UI never needs a second request to label a link.

**Game log length / last-N defaults (my call):** player game log returns the current season; team recent games
returns 10.

**Final score:** the sum of `box_score_lines.pts` per team for a final game (no score column exists).

**Roster definition (my call):** `players.team_id` is *not* ESPN's current team. Nothing ingests rosters; it
is the team from the last summary/injury row written, and `upsert_players` never clears it, so released or
traded players linger. A team's roster is therefore: players whose most recent box-score line this season is
for that team (same rule as `History::current_team`), **plus** players with no line this season whose
`team_id` is the team and who have an injury snapshot this season (injured/new players who haven't played).
The player page's "team" uses the same rule. A real ESPN roster feed is out of scope (later slice).

**Season boundary and game types (my call):** "this season" = games on or after 1 October of the season's
start year. Nothing stores a season type, so preseason / All-Star / NBA Cup / playoff games are all included,
matching what the engine already uses (and keeping API output equal to the CLI's). `/api/teams` lists only
teams with at least 10 games in the rolling 365 days before today (`game_date >= today − 365 days` and
`< today`), which hides All-Star and exhibition opponents; a rolling window rather than "this season" so the
list is not empty for the first weeks of every season. Filtering by season type needs a schema change plus a
re-backfill and is a later slice.

### 7.3 Team strip

Computed from final box scores before the game's tip (as-of, so past games show what was known then):

- **Last-10 record:** W-L over each team's last 10 final games.
- **Pace:** each team's recent possessions per game, and league average, using the same estimate and window
  the engine's pace factor uses (expose it from `factors::pace` rather than re-deriving).
- **Season series:** this season's final games between the two teams, with scores.
- **Defense by position:** for each team, FP allowed per position group (G, F, C) relative to league average,
  using the engine's DvP computation (expose it from `factors::dvp`); shown as e.g. `G +8%`, `C −5%`. Groups,
  not exact positions: most players are listed by ESPN as plain `G`/`F`/`C`, so exact-position buckets were
  nearly always empty on real data.

### 7.4 Caching

**My call:** the API holds the built `History` in memory behind an async lock and rebuilds it when the
newest `final_box_at` in `games` is newer than the one it was built from (a cheap `max()` query per request,
or at most once a minute). Matchup responses for a game are cached keyed by `(game_id, history version,
latest injury observed_at)`, so they recompute only when history or the injury report changes. Final games'
responses never change and can be cached for the life of the process.

### 7.5 Wiring and dev

- The service binary (`crates/app`) already serves the `api` router; the new routes join it. No new env vars
  are needed for this slice.
- Frontend dev: Vite proxies `/api` to `http://127.0.0.1:8080`, so no CORS. (CORS config arrives with the
  Cloudflare Pages deploy.)
- **Phone access (Tim's decision): home Wi-Fi only.** The Vite dev server listens on the LAN (`server.host`
  in `vite.config.ts`), so Tim's phone opens `http://<laptop-ip>:5173` on the same network; the proxy forwards
  `/api` to the service on the laptop. The axum service stays bound to `127.0.0.1`. Serving from the VM and
  remote access are a later slice.
- README gains a "Run the web app" section: start Postgres + service, `cd web && npm run dev`, and how to open
  it from a phone on the same Wi-Fi.

### 7.6 Frontend (`web/`)

- **Libraries (my calls, kept minimal for "lightweight"):** React Router (routing), TanStack Query (fetching
  and caching; per the parent spec). No component library; plain CSS with a small set of CSS variables,
  light and dark via `prefers-color-scheme`.
- **Routes:** `/` and `/day/:date` (schedule), `/games/:id` (matchup), `/teams` and `/teams/:id`,
  `/players/:id`.
- **Types:** hand-written TypeScript types mirroring the JSON in one `api.ts` module with the fetch functions.
- **Layout:** single column on phones; the matchup page shows the team strip first, then the OUT list, then
  the projections list. Each projection row collapses to name / team / proj / Δ / confidence and expands to
  show its adjustments. Wider screens may use a two-column team strip.
- **States:** loading, empty ("No games on this date"), error (with retry), and the engine's notes shown as a
  banner on the matchup page.
- **Tests:** Vitest + Testing Library for each page against fixture JSON (fetch mocked at the module
  boundary). Replace the placeholder `App.test.tsx`.

### 7.7 Backend tests

Integration tests in `crates/api/tests` against Postgres (same pattern as `api.rs`): each endpoint's shape,
404/400 paths, final score summing, and one test that the matchup endpoint's projections equal the CLI's
`scorecard` output for the same date and instant.

## 8. Left to the builder

Exact JSON field names beyond those listed; module layout inside `api` and `web/src`; SQL and indexes for the
new read queries; cache data structures; visual styling details; how the CLI/API sharing is split between
crates (within §7.1); task breakdown and PR boundaries.
