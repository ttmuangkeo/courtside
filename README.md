# Courtside

Courtside is an NBA fantasy points-league matchup scorecard. A Rust backend polls ESPN's free endpoints, archives every raw response, and projects who will over/under-perform tonight; a React PWA shows it on the phone with push alerts. It runs at $0 on an Oracle Always Free ARM VM.

Design spec: [docs/superpowers/specs/2026-12-06-courtside-design.md](docs/superpowers/specs/2026-12-06-courtside-design.md)

## Local dev

Tests need Postgres 18. Start one in Docker, migrate, and run the suite:

```sh
docker run -d --name courtside-pg -e POSTGRES_USER=courtside -e POSTGRES_PASSWORD=change-me \
  -e POSTGRES_DB=courtside -p 5432:5432 postgres:18
export DATABASE_URL=postgres://courtside:change-me@localhost:5432/courtside
sqlx migrate run --source crates/store/migrations
cargo test
# after changing any sqlx query! macro, refresh the offline metadata and commit .sqlx/:
cargo sqlx prepare --workspace
```

Run the whole stack (Postgres + service) with Docker Compose:

```sh
cp .env.example .env          # then set POSTGRES_PASSWORD
docker compose up -d --build
curl localhost:8080/healthz   # ok
curl localhost:8080/status    # per-poller state
```

Backfill a date range and replay archived responses (inside the running container):

```sh
docker compose exec app courtside-cli backfill --from 2026-12-01 --to 2026-12-05
docker compose exec app courtside-cli replay
```

Checks (same as CI):

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
