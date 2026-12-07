//! ESPN adapter: endpoint definitions and lenient parsers. The only crate that
//! knows ESPN's JSON shapes.

mod endpoint;
mod parse;

pub use endpoint::*;
pub use parse::*;
