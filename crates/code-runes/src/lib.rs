//! Coding runes for agents.
//!
//! One `runes_batch` call carries a stream of read-only code lookups
//! (`READ`, `GREP`, `DEF`, `REFS`, `LIST`, `OUTLINE`) and returns all the
//! results, so an agent spends one tool call where it would spend several.
//! Writes (`EDIT`) and processes (`TEST`) are never executed from a rune;
//! they name the work for the agent's own audited tools.
//!
//! The grammar lives in [`rune_grammar`]; this crate adds the executor,
//! CAISON input (orders and config, via the `caison` crate), the CLI and
//! the MCP server, over stdio or HTTP.

#![warn(missing_docs)]

pub mod caison_io;
pub mod exec;
pub mod hook;
pub mod http;
pub mod mcp;
pub mod mode;
pub mod packs;
pub mod translate;

pub use exec::{render, run_stream, Config, OpResult, Status};
