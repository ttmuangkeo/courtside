//! ESPN adapter: endpoint definitions, lenient parsers, a polite rate-limited
//! client and a raw-response archive. The only crate that knows ESPN's JSON shapes.

mod archive;
mod client;
mod endpoint;
mod parse;
mod rate_limit;

pub use archive::*;
pub use client::*;
pub use endpoint::*;
pub use parse::*;
pub use rate_limit::*;
