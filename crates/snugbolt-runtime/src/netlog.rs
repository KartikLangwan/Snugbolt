//! "What left my PC": a short in-memory list of the network requests Snugbolt made (what for, and to which
//! site). Contents are never recorded, only the purpose and the host. Local engine traffic is not listed
//! because it never leaves the machine.

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct NetEvent {
    pub at: i64,
    pub purpose: String,
    pub host: String,
}

static LOG: OnceLock<Mutex<VecDeque<NetEvent>>> = OnceLock::new();
const MAX: usize = 200;

fn log() -> &'static Mutex<VecDeque<NetEvent>> {
    LOG.get_or_init(|| Mutex::new(VecDeque::new()))
}

pub fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("").to_string()
}

pub fn record(purpose: &str, url: &str) {
    let mut l = log().lock().unwrap();
    if l.len() >= MAX {
        l.pop_front();
    }
    l.push_back(NetEvent { at: crate::applog::now_secs(), purpose: purpose.into(), host: host_of(url) });
}

pub fn recent() -> Vec<NetEvent> {
    log().lock().unwrap().iter().rev().cloned().collect()
}

pub fn clear() {
    log().lock().unwrap().clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_only_the_host() {
        assert_eq!(host_of("https://huggingface.co/api/models?search=secret+query"), "huggingface.co");
        assert_eq!(host_of("https://user:pw@example.com:8443/a/b"), "example.com:8443");
        assert_eq!(host_of("http://127.0.0.1:5050/health"), "127.0.0.1:5050");
    }

    #[test]
    fn records_newest_first_and_never_the_query() {
        clear();
        record("Web search", "https://mcp.exa.ai/mcp");
        record("Model search", "https://huggingface.co/api/models?search=my+private+topic");
        let r = recent();
        assert_eq!(r[0].host, "huggingface.co");
        assert_eq!(r[1].purpose, "Web search");
        assert!(!format!("{r:?}").contains("private"));
        clear();
        assert!(recent().is_empty());
    }
}
