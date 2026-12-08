# Courtside — Design

**Date:** 2026-12-06
**Status:** Draft, awaiting approval
**Working name:** `courtside` (placeholder; rename freely)

---

## 1. Intent and why

Tim plays in an **ESPN points-league** fantasy basketball league. The hard part of setting a daily lineup is the
curveball: injuries and late scratches reshuffle minutes and shots, some players reliably do better or worse
against particular teams, defenders, or in particular arenas. Researching that by hand every game day is slow,
and the decisive news (who's out, who starts) lands about 30 minutes before tip, often when Tim is away from his computer.

Courtside answers one question, fast, on his phone: **"Tonight, who is likely to beat their normal fantasy output,
who is likely to fall short, and why?"**

The project has a second, equal purpose: **a long-running vehicle for sharpening engineering skills**: Rust,
algorithms and data structures, infrastructure, and current system-design practice. Where a choice doesn't hurt
the product, prefer the one with more learning value (e.g. self-hosting on a real VM over a fully managed PaaS).

## 2. Goals (v1)

1. **Projection per player per game:** projected fantasy points tonight vs. that player's baseline, with a
   breakdown of every adjustment (factor, fantasy-point delta, sample size, plain-English reason).
2. **Scorecard:** mobile-first view ranking tonight's players from biggest projected over-performance to biggest
   under-performance; filter by game, team, position, watchlist.
3. **Always-on ingestion:** detect injury-status changes and confirmed starters from ESPN and recompute affected
   games within ~2 minutes of ESPN publishing.
4. **Push notifications** (to Tim's phone) for watchlist players when the projection moves ≥ a threshold
   (default **3.0 fantasy points**) or their status flips (ruled OUT, newly starting, back from injury).
5. **Configurable scoring weights**, defaulting to ESPN standard points-league scoring.
6. **Historical backfill** (current season + 3 prior) so head-to-head, arena and defense-vs-position numbers have
   real sample sizes.
7. **Backtest harness** that replays past game days and reports projection error, so we know whether each
   factor actually helps.
8. **$0/month** to run.

## 3. Non-goals (v1)

- Category leagues and daily fantasy salaries (points league only).
- A native iOS/Android app (PWA instead).
- Multiple users / sign-ups. Single user; the instance is protected but not multi-tenant.
- True individual defender matchups (NBA.com tracking). Designed as a future adapter, not built in v1.
- **ESPN league connection** (auto-sync roster and free agents). **Phase 2**. v1 uses a manual watchlist; the
  data model leaves room for it.
- Trained ML models. v1 is a transparent, additive model; ML can come later once the backtest harness exists
  to judge it.

## 4. Anti-goals (fails even if it "works")

- **Black-box numbers.** Every projection must show its reasons.
- **Notification spam.** If Tim starts ignoring pings, the product is dead.
- **Any recurring cost** or paid data API.
- **Getting blocked by ESPN.** Polite polling, caching, backoff. An IP ban kills the app.
- **Snowflake infrastructure.** The server must be rebuildable from the repo (scripts / IaC / Docker), not
  hand-tuned.

## 5. Constraints

### Data: ESPN unofficial endpoints (verified working 2026-12-06)

| Need | Endpoint |
|---|---|
| Slate / game status | `site.api.espn.com/apis/site/v2/sports/basketball/nba/scoreboard[?dates=YYYYMMDD]` |
| League-wide injuries (status + note) | `site.api.espn.com/apis/site/v2/sports/basketball/nba/injuries` |
| Game detail: box score, starters, venue, per-game injuries | `site.api.espn.com/apis/site/v2/sports/basketball/nba/summary?event=<id>` |
| Player game log | `site.web.api.espn.com/apis/common/v3/sports/basketball/nba/athletes/<id>/gamelog` |
| Fantasy player info (injury flag, ownership, ESPN projections) | `lm-api-reads.fantasy.espn.com/apis/v3/games/fba/seasons/<yr>/segments/0/leaguedefaults/1?view=kona_player_info` with `X-Fantasy-Filter` header |

- Box-score stat columns available: MIN, PTS, FG, 3PT, FT, REB, AST, TO, STL, BLK, OREB, DREB, PF, +/-.
- These are undocumented and can change without notice. Hence the adapter layer and raw-response archive (§8).
- NBA.com (`cdn.nba.com`, `stats.nba.com`) returned 403 / timed out from Tim's machine. Not used in v1.

**Verified: ESPN does not publish starters before tip.** On 2026-12-07 four games (MIA @ IND, CHA @ TOR,
BKN @ CHI, GS @ NO) were polled every ~65 s from 75 minutes before scheduled tip to 10 minutes after:
`summary` stayed `STATUS_SCHEDULED` with no box-score players or starter flags the whole time. The live poller
first recorded starters 11–13 minutes after scheduled tip, i.e. once the game actually started. Before tip,
ESPN gives only the injury list. See §13.

### Hosting: Oracle Cloud Always Free

- One **Ampere A1 VM (ARM64)**, up to 4 OCPU / 24 GB RAM, always on. **All images must build for `linux/arm64`.**
- Account upgraded to **Pay-As-You-Go** to avoid idle-instance reclamation; stays $0 within Always Free limits.
  A **$1 budget alert** is mandatory.
- Frontend on **Cloudflare Pages** (free).
- Free HTTPS hostname for the API: **DuckDNS** subdomain + **Caddy** (automatic Let's Encrypt).

### Platform

- Web push to iPhone requires the PWA to be **added to the Home Screen** (iOS 16.4+) and served over HTTPS.

## 6. Approaches considered (hosting)

| | Approach | Trade-off | Verdict |
|---|---|---|---|
| **A** | **Oracle Always Free ARM VM** + Cloudflare Pages | Ample power, always on, maximum hands-on infra learning. Needs a card for identity check, idle-reclaim risk (mitigated by PAYG upgrade), regional capacity can be scarce. | **Chosen by Tim** |
| B | Cloudflare Workers (Rust→WASM) + D1 + Cron Triggers | No server to run, modern edge model. Free plan's ~10 ms CPU per invocation is tight for parsing ~1 MB injury JSON and recomputing a slate; less infra learning. | Rejected |
| C | Home machine + Cloudflare Tunnel | Free, full control. Only works with a spare always-on machine. | Rejected |

Also ruled out: Render / Koyeb free (sleep on idle → miss lineup drops), Fly.io / Railway (no real free tier),
GCP e2-micro (1 GB RAM: tight for Postgres + app; kept as **fallback** if Oracle capacity is unavailable).

**Code shape (my call):** a **modular monolith**, one Rust binary built from a Cargo workspace of focused
crates. Easy to run on one VM; boundaries are clean enough to split into services later as a deliberate
system-design exercise.

## 7. Architecture

```
                  ┌───────────────────────── Oracle A1 VM (Docker Compose) ─────────────────────────┐
 ESPN endpoints ──▶ ingest (scheduler + pollers) ──▶ change detector ──▶ domain events (in-proc bus) │
                  │        │ raw JSON archive                        │                               │
                  │        ▼                                         ▼                               │
                  │   Postgres  ◀──────── projection engine ◀────────┘                               │
                  │        ▲                    │                                                    │
                  │        │                    ▼                                                    │
                  │   api (axum: REST + SSE) ── notify (Web Push / VAPID)                            │
                  │        ▲                                                                         │
                  │      Caddy (TLS, DuckDNS hostname)                                               │
                  └────────┼─────────────────────────────────────────────────────────────────────────┘
                           │ HTTPS
          Cloudflare Pages: React PWA (scorecard, player detail, watchlist, settings) ──▶ phone
```

### Crates (Cargo workspace)

| Crate | Responsibility |
|---|---|
| `domain` | Core types: Team, Player, Position, Game, Venue, BoxScoreLine, InjuryStatus, Lineup, ScoringSettings, Projection. No I/O. |
| `espn` | Typed HTTP clients per endpoint; maps ESPN JSON → `domain`. Writes every raw response to the archive. The **only** crate that knows ESPN's shapes. |
| `store` | Postgres access (sqlx), migrations. |
| `ingest` | Scheduler + pollers; snapshot diffing → domain events (`InjuryStatusChanged`, `StartersConfirmed`, `GameStatusChanged`, `BoxScoreFinal`). |
| `projection` | Pure, deterministic projection engine (§9). Heavily unit-tested. |
| `notify` | Web Push delivery, threshold logic, de-duplication / rate-limiting. |
| `api` | axum HTTP: JSON endpoints + Server-Sent Events for live scorecard updates. |
| `app` | Binary wiring everything; config via env. |
| `cli` | `backfill`, `replay` (re-ingest from archive), `backtest` commands. |

### Tech picks (my calls)

- **Backend:** Rust stable, tokio, axum, sqlx (Postgres, compile-time-checked queries), reqwest, serde, tracing.
- **DB:** PostgreSQL 18 in Docker on the VM; nightly `pg_dump` to OCI Object Storage (Always Free 20 GB).
- **Frontend:** Vite + React + TypeScript, TanStack Query, `vite-plugin-pwa`; Web Push via service worker.
- **Infra:** Docker Compose on the VM, Caddy reverse proxy, GitHub Actions CI (fmt, clippy, tests, arm64 image
  build → GHCR) and deploy (SSH pull + restart). VM provisioning reproducible via Terraform (OCI provider) or,
  at minimum, a checked-in bootstrap script.
- **Repo:** new public GitHub repo under Tim's account (portfolio value; free unlimited Actions minutes).
  **No secrets in the repo**; all via env / GitHub Actions secrets.
- **Auth (single-user):** a long random API token, entered once in the PWA, sent as a bearer token. Enough for v1.

## 8. Data model and ingestion

### Tables (sketch, builder refines)

`teams`, `venues`, `players` (ESPN id, name, listed position, current team), `games` (ESPN id, date, home/away,
venue, status, tip time), `box_score_lines` (player × game: minutes, all stat columns, `started`),
`injury_snapshots` (player, status, comment, observed_at; append-only history),
`lineups` (game × team × player, confirmed_at, source), `projections` (game × player × computed_at, baseline,
adjustments JSONB, projected, confidence), `scoring_settings`, `watchlist`, `push_subscriptions`,
`notifications_sent`, `raw_responses` (endpoint, params, fetched_at, content hash, storage path).

### Raw archive

Every ESPN response is stored compressed on disk (path + hash in `raw_responses`), deduplicated by hash. The
`cli replay` command rebuilds derived tables from the archive. When ESPN changes a shape, fix the adapter and
replay. The archive also feeds the backtest harness.

### Polling schedule (politeness first)

- **Daily (early morning ET):** scoreboard for today; finalize yesterday's box scores; recompute aggregates
  (defense-vs-position, splits, baselines).
- **Game days, from morning:** league injuries every 5 min.
- **Per game, from T-90 min to tip:** game `summary` every 60 s (injuries + starters when present).
- **Global rate limit** (e.g. ≤ 1 req/s total), exponential backoff on errors, conditional requests / hash
  comparison to skip unchanged payloads.

### Projected vs. confirmed lineups (my call)

Lineups exist in two states. **Projected:** inferred from each team's most recent starters, with anyone
OUT replaced by the healthy player at that position with the most recent minutes. **Confirmed:** ESPN
publishes starters (before tip if available, otherwise at tip). The projection engine and factor 5 use whichever
is newest; a projected→confirmed change that alters a starter emits `StartersConfirmed` and can trigger a push.

### Change detection

Each poll is diffed against the last stored snapshot; only real changes emit domain events. Events trigger
recomputation of **only the affected game(s)**.

## 9. Projection model (v1: transparent, additive)

Fantasy points (FP) for a box-score line = Σ (stat × weight from `scoring_settings`).

**Structure:** `projected FP = expected minutes × FP-per-minute rate`, then additive context adjustments.
Minutes are where injuries bite; rate is where matchups bite.

1. **Baseline rate:** exponentially weighted FP/min over recent games (half-life ≈ 10 games; builder may tune).
2. **Expected minutes:** recent weighted minutes, then **injury redistribution**: minutes from teammates ruled
   OUT are redistributed to the remaining players, favoring same-position players by their recent share.
3. **Usage bump (with/without splits):** player's FP/min in historical games where a specific teammate was
   absent vs. present, used when that teammate is OUT tonight.
4. **Defense vs. position (DvP):** opponent's FP allowed to the player's position (PG/SG/SF/PF/C; fall back to
   G/F/C when ESPN lists generically), recency-weighted, relative to league average.
5. **Opponent starter out:** when the opposing team's starter at the player's position is OUT, apply a
   league-wide learned bump (estimated from history).
6. **Pace:** projected game possessions (from both teams' recent box scores) vs. league average.
7. **Head-to-head:** player's FP/min vs. this opponent historically, relative to his overall.
8. **Arena / city:** player's FP/min at this venue historically, relative to his overall.

**Small-sample control:** every factor's raw effect is **shrunk toward zero** by sample size,
`effect × n / (n + k)`, with a per-factor `k` (head-to-head and arena get large `k`, so one hot night in Denver
barely moves anything). Each adjustment records its `n`.

**Output per player:** baseline FP, projected FP, delta, confidence (low/med/high from sample sizes + minutes
uncertainty), and the ordered list of adjustments with plain-English reasons, e.g.
*"+2.4: Lillard OUT, Jones averages +0.18 FP/min without him (14 games)"*.

**Success metric:** in the backtest over the prior season, the full model has lower mean absolute error than the
baseline-only model; per-factor ablation shows which factors earn their keep.

**Backtest honesty (my call):** before live data exists, history has only final box scores, so the backtest
treats a player who didn't play as "known OUT pre-game" and uses actual starters as the lineup. This flatters
the injury factors (no late scratches, no questionable-but-played), so those results are labeled
**hindsight mode**. Once the live archive has a few weeks of real pre-tip snapshots, the backtest also runs in
**as-of mode** on those, using only what was known before tip. That is the number we trust.

## 10. Notifications

- Watchlist players only (v1). Phase 2: roster + top free agents from the ESPN league.
- Trigger when |projection change since last notification| ≥ threshold (default 3.0 FP, configurable), or on
  status flips: ruled OUT, confirmed starter, returns from injury.
- **Batch per game:** one push summarizing all watched players affected by the same news, not one per player.
- Don't re-notify for the same state; suppress after tip.
- Example: *"MIL @ BOS lineups: Portis starting (Giannis OUT), projection 31.5 (+6.2)."* Tapping opens that
  game's scorecard.

## 11. Frontend (PWA)

- **Tonight (home):** games with tip times and lineup status (projected / confirmed); ranked scorecard,
  green (over) to red (under); filter by game / position / watchlist.
- **Player detail:** baseline vs. projection, adjustments list with reasons and sample sizes, recent game log.
- **Watchlist:** add/remove players.
- **Settings:** scoring weights, notification threshold, enable push.
- Live updates via SSE; works well on a phone first, desktop second.

## 12. Phases

1. **Foundation + always-on archiver (my call to pull deployment forward):** repo, workspace skeleton, CI,
   Docker/Compose, Postgres + migrations, ESPN adapters with raw archive, polling scheduler, backfill CLI, **and a
   minimal deploy to the Oracle VM**. The season is already under way and pre-tip states (injury flips,
   lineup timing) can't be recovered later, so the archiver should be recording live as early as possible.
   This needs Tim to create the Oracle account early.
2. **Engine:** projection model + backtest harness.
3. **Live:** change detection, recompute-on-event, API + SSE.
4. **Phone:** React PWA scorecard + Web Push notifications.
5. **Harden:** Terraform/IaC, Caddy/DuckDNS for the public API, backups, budget alert, monitoring, adapter
   health alerts.
6. **Later:** ESPN league connection; NBA.com defender-matchup adapter; ML model judged by the backtest;
   splitting services as a system-design exercise.

### Who builds (Tim's decision)

**AI sessions write the code; Tim reviews.** Work is cut into tightly scoped tasks, each done by its own
session on its own branch and landed as a **pull request Tim reviews** before merge. To keep the learning goal
alive through review, every PR description explains the *why*: the data structure or algorithm chosen and
its complexity, the alternatives considered, and the system-design trade-off made, so reviewing a PR is
studying it.

Independent tracks (good candidates for parallel sessions once Phase 1's workspace and `domain` types exist):
backend engine, frontend PWA (against a mocked API), infrastructure/provisioning. Two sessions never edit the
same files at the same time.

## 13. Open questions and risks

- **Pre-tip starters: ESPN only has them at tip (verified 2026-12-07, §5).** ESPN daily lineups lock at each
  game's start, so ESPN's confirmed starters arrive too late to act on. Consequences: v1's pre-tip value comes
  from injury news (most of the "curveball") plus *projected* lineups (§8); "confirmed starter" pushes
  (§10) fire at tip and are informational only. Whether to add a dedicated pre-tip lineup source (NBA.com
  blocked scripted requests; other sites need a terms-of-use check) is an open decision for Phase 3.
- ESPN endpoint drift: mitigated by adapters + archive + replay; add a daily "adapter health" check that alerts
  on parse failures.
- Oracle capacity in Tim's home region; fallback is GCP e2-micro.

## 14. Left to the builder

Exact schema/columns and indexes; half-life and `k` values (tune via backtest); polling intervals within the
politeness budget; crate-internal APIs; UI styling; Terraform vs. bootstrap script depth; logging/metrics stack.
