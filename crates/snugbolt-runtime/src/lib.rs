//! Snugbolt runtime: everything that touches the network, processes or hardware.
//! Kept free of Tauri so it can be tested (and reused by a phone shell) on its own.

pub mod engine;
pub mod hardware;
pub mod hf;
pub mod install;
pub mod llm;
pub mod process;
pub mod web;

/// One shared HTTP agent policy: short connect timeout, no global read timeout (streams are long).
pub(crate) fn http() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(10))
        .user_agent("Snugbolt/0.1 (+https://github.com/KartikLangwan/snugbolt)")
        .build()
}
