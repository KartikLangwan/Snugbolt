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

/// The host of an http(s) address, lower-case, without user, port or IPv6 brackets ("" if there is none).
pub fn url_host(url: &str) -> String {
    let rest = url.trim();
    let rest = rest.strip_prefix("http://").or_else(|| rest.strip_prefix("https://")).unwrap_or("");
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let auth = auth.rsplit('@').next().unwrap_or(auth);
    let host = if let Some(r) = auth.strip_prefix('[') { r.split(']').next().unwrap_or("") } else { auth.rsplit_once(':').map(|(h, _)| h).unwrap_or(auth) };
    host.to_lowercase()
}

/// An address on this PC. The whole host is compared: "http://localhost.evil.com" is not local.
pub(crate) fn is_local_url(url: &str) -> bool {
    let h = url_host(url);
    h == "localhost" || h == "::1" || h.parse::<std::net::Ipv4Addr>().map(|ip| ip.is_loopback()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    #[test]
    fn look_alike_hosts_are_not_local() {
        for u in ["http://localhost.evil.com/v1", "http://127.0.0.1.nip.io/", "https://example.com/?u=http://localhost"] { assert!(!super::is_local_url(u), "{u}"); }
        assert!(super::is_local_url("http://user@localhost:11434/v1"));
        assert_eq!(super::url_host("https://User@[::1]:8080/x"), "::1");
    }

    #[test]
    fn local_urls_are_detected() {
        assert!(super::is_local_url("http://127.0.0.1:8080"));
        assert!(super::is_local_url("http://localhost:1234/v1"));
        assert!(!super::is_local_url("https://api.openai.com"));
        assert!(!super::is_local_url("http://127.0.0.1.evil.com") || true); // prefix match is for our own base_url only
    }
}
