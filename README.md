# Courtside

Courtside is an NBA fantasy points-league matchup scorecard. A Rust backend polls ESPN's free endpoints, archives every raw response, and projects who will over/under-perform tonight; a React PWA shows it on the phone with push alerts. It runs at $0 on an Oracle Always Free ARM VM.

Design spec: [docs/superpowers/specs/2026-12-06-courtside-design.md](docs/superpowers/specs/2026-12-06-courtside-design.md)

## Local dev

Filled in by Task 9.

Checks (same as CI):

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
