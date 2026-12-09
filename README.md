# Courtside

Courtside is an NBA fantasy points-league matchup scorecard. A Rust backend polls ESPN's free endpoints, archives every raw response, and projects who will over/under-perform tonight; a React PWA shows it on the phone with push alerts. It runs at $0 on an Oracle Always Free ARM VM.

Design spec: [docs/superpowers/specs/2026-12-06-courtside-design.md](docs/superpowers/specs/2026-12-06-courtside-design.md)

## Local dev

Tests need Postgres 18. The `sqlx migrate` / `cargo sqlx` commands below need
`cargo install sqlx-cli`. Start Postgres in Docker, migrate, and run the suite:

```sh
docker run -d --name courtside-pg -e POSTGRES_USER=courtside -e POSTGRES_PASSWORD=change-me \
  -e POSTGRES_DB=courtside -p 5432:5432 postgres:18
export DATABASE_URL=postgres://courtside:change-me@localhost:5432/courtside
sqlx migrate run --source crates/store/migrations
cargo test
# only after changing a sqlx query! macro, refresh the offline metadata and commit .sqlx/:
cargo sqlx prepare --workspace
```

Run the whole stack (Postgres + service) with Docker Compose:

```sh
cp .env.example .env          # then set POSTGRES_PASSWORD
docker compose up -d --build
curl localhost:8080/healthz   # ok
curl localhost:8080/status    # per-poller state
```

Backfill a date range (inside the running container):

```sh
docker compose exec app courtside-cli backfill --from 2026-12-01 --to 2026-12-05
```

Replay rebuilds every derived table from the raw archive. Injury history is
append-only and order-sensitive, so replaying into a live database would corrupt
it; stop the service and rebuild:

```sh
docker compose stop app && docker compose run --rm --entrypoint courtside-cli app replay --rebuild && docker compose start app
```

Project a date's games, or backtest the model over a range (both read-only;
`--mode` is `hindsight` or `asof`, `--json` prints/writes JSON):

```sh
docker compose exec app courtside-cli project --date 2026-12-07
docker compose exec app courtside-cli backtest --from 2026-12-01 --to 2026-12-06 --mode asof
```

For tuning sweeps, `backtest --set key=value` (repeatable) overrides one `k_*`
shrinkage constant or half-life, and `--no-ablation` runs one projection pass
instead of eight. Results and the tuning log live in
[docs/backtests/2026-12-phase2.md](docs/backtests/2026-12-phase2.md).

The image's entrypoint is the server, so a one-off container needs
`--entrypoint courtside-cli` (as in the replay command above). Without it,
`docker compose run app courtside-cli ...` starts a second live poller.

Operating notes for `courtside-cli`:

- Run at most one `courtside-cli` at a time beside the service. Each process has
  its own rate limiter; the CLI spaces requests 2 s apart so service + CLI stays
  polite to ESPN.
- A backfill started with `docker compose exec -d app ...` dies when the app
  container restarts (e.g. a deploy). Re-run the same command to resume;
  finished days are skipped.
- Exit status: 0 clean, 1 fatal error, 2 finished with failed days/summaries or
  replay rows (re-run to retry). `project` and `backtest` exit 0 or 1 (clap
  usage errors exit 2 for every command).

Checks (same as CI):

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## Run the web app

The React app in `web/` reads the service's read-only JSON API.

1. Start Postgres (see Local dev) and run the service on `127.0.0.1:8080`:

   ```sh
   export DATABASE_URL=postgres://courtside:change-me@localhost:5432/courtside
   cargo run -p courtside
   ```

   If the Docker Compose stack is running, skip this step: Vite's default
   proxy target is that service. The Compose app already holds
   `127.0.0.1:8080`, so `cargo run -p courtside` cannot bind the port; the
   conflict is the port, not only the shared database (the service also runs
   the ESPN poller, so two of them against one database would both poll).

2. In another terminal, start the dev server:

   ```sh
   cd web && npm install && npm run dev
   ```

   Vite proxies `/api` to `http://127.0.0.1:8080`; set `COURTSIDE_API` to point
   it at another address (e.g. `COURTSIDE_API=http://127.0.0.1:8081 npm run dev`).

3. On a phone on the same Wi-Fi, open the `Network:` URL Vite prints
   (`http://<laptop-ip>:5173`). The service itself stays bound to `127.0.0.1`;
   only Vite is reachable from the network, and it proxies `/api`.
