//! Polling and ingest: decides what to fetch ([`due_polls`]), archives every
//! raw response, then parses it into Postgres ([`Ingestor`]).

mod runner;
mod schedule;

pub use runner::Ingestor;
pub use schedule::due_polls;
