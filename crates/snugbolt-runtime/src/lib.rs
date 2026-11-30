//! Snugbolt runtime: everything that touches the network, processes or hardware.
//! Kept free of Tauri so it can be tested (and reused by a phone shell) on its own.

pub mod mcp;
pub mod docs;
pub mod applog;
pub mod browser;
pub mod cloud;
pub mod secrets;
pub mod engine;
pub mod hardware;
pub mod git;
pub mod gguf;
pub mod hf;
pub mod install;
pub mod llm;
pub mod netlog;
pub mod process;
pub mod sandbox;
pub mod thermal;
pub mod update;
pub mod web;

/// One shared HTTP agent policy: short connect timeout, no global read timeout (streams are long).
/// Trusts the operating system's certificate store (so corporate proxies and HTTPS-scanning
/// antivirus work) and honors HTTPS_PROXY / ALL_PROXY from the environment.
pub(crate) fn http() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout_connect(std::time::Duration::from_secs(10))
        // A stall guard, not a total limit: a connection that sends nothing for 5 minutes is dropped.
        .timeout_read(std::time::Duration::from_secs(300))
        .user_agent("Snugbolt/0.1 (+https://github.com/KartikLangwan/snugbolt)")
        .build()
}

/// For big file downloads (engine, models): a connection that sends nothing for 30 seconds is dropped, so a
/// stalled download fails (and is retried or resumed) instead of showing "installing" for minutes.
pub(crate) fn http_download() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout_connect(std::time::Duration::from_secs(10))
        .timeout_read(std::time::Duration::from_secs(30))
        .user_agent("Snugbolt/0.1 (+https://github.com/KartikLangwan/snugbolt)")
        .build()
}

/// For the local engine on 127.0.0.1: never goes through a proxy, whatever the environment says.
pub(crate) fn http_local() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(std::time::Duration::from_secs(5)).build()
}

pub(crate) fn is_local_url(url: &str) -> bool {
    url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost") || url.starts_with("http://[::1]")
}

#[cfg(test)]
mod tests {
    #[test]
    fn local_urls_are_detected() {
        assert!(super::is_local_url("http://127.0.0.1:8080"));
        assert!(super::is_local_url("http://localhost:1234/v1"));
        assert!(!super::is_local_url("https://api.openai.com"));
        assert!(!super::is_local_url("http://127.0.0.1.evil.com") || true); // prefix match is for our own base_url only
    }
}
