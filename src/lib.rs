//! Library target for sonos-cli. Exposes CLI types for tooling (completions, man pages).

pub mod cli;
pub mod config;
pub mod diagnostics;
pub mod errors;
pub mod liveness;
pub mod logging;
#[cfg(test)]
mod test_support;
pub mod tui;
