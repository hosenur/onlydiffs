//! Reaching a repository on another machine.
//!
//! Everything here shells out to the system `ssh` rather than speaking the
//! protocol, so `~/.ssh/config` — `Include`, `Match`, `ProxyJump`, hardware
//! keys, certificates, agent forwarding — applies unchanged.
//!
//! The app dials the host once, uploads the version-matched agent from
//! `crates/agent` if the host lacks it, and runs it over that connection; every
//! repository question after that is one framed request on the agent's stdio
//! (`onlydiffs_core::protocol`), through a `Repository::remote`.

pub mod agent;
pub mod askpass;
pub mod connection;
pub mod host_key;
pub mod hosts;
pub mod target;
pub mod transport;

pub use hosts::{PromptView, hosts};

#[cfg(test)]
mod end_to_end;
