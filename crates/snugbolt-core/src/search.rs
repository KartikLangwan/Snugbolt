//! Search provider interface + result trimming. Network backends (DuckDuckGo, Exa, Tavily,
//! Brave, SearXNG) are added in Phase 4; this module has no network code on purpose.

use crate::prompt::estimate_tokens;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const MAX_RESULTS: usize = 5;
pub const RESULT_TOKEN_BUDGET: usize = 1500;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    #[error("search engine blocked or rate limited the request")]
    Blocked,
    #[error("network error: {0}")]
    Network(String),
}

/// Implemented by every backend. Blocking on purpose: the shell runs it off the UI thread.
pub trait SearchProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn search(&self, query: &str, count: usize) -> Result<Vec<SearchResult>, SearchError>;
}

/// Keep at most MAX_RESULTS, strip whitespace noise, and stay under the token budget.
/// The app adds source links itself from `url`; the model never writes URLs.
pub fn trim_results(results: Vec<SearchResult>) -> Vec<SearchResult> {
    let mut out = Vec::new();
    let mut used = 0usize;
    for mut r in results.into_iter().take(MAX_RESULTS) {
        r.title = collapse(&r.title);
        r.snippet = collapse(&r.snippet);
        let cost = estimate_tokens(&r.title) + estimate_tokens(&r.snippet) + 4;
        if used + cost > RESULT_TOKEN_BUDGET {
            let room = RESULT_TOKEN_BUDGET.saturating_sub(used + estimate_tokens(&r.title) + 4);
            if room < 20 {
                break;
            }
            r.snippet = r.snippet.chars().take(room * 4).collect();
            out.push(r);
            break;
        }
        used += cost;
        out.push(r);
    }
    out
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Render results as plain text for the model, numbered so the UI can map [n] to sources.
pub fn format_for_model(results: &[SearchResult]) -> String {
    results
        .iter()
        .enumerate()
        .map(|(i, r)| format!("[{}] {}: {}", i + 1, r.title, r.snippet))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Same query inside `ttl_secs` returns the cached answer (be polite to free engines).
#[derive(Default)]
pub struct QueryCache {
    items: HashMap<String, (i64, Vec<SearchResult>)>,
}

impl QueryCache {
    pub fn get(&self, query: &str, now: i64, ttl_secs: i64) -> Option<&Vec<SearchResult>> {
        self.items.get(&query.trim().to_lowercase()).filter(|(t, _)| now - *t <= ttl_secs).map(|(_, v)| v)
    }
    pub fn put(&mut self, query: &str, now: i64, v: Vec<SearchResult>) {
        self.items.insert(query.trim().to_lowercase(), (now, v));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(n: usize, snippet_len: usize) -> SearchResult {
        SearchResult { title: format!("T{n}"), url: format!("https://e.com/{n}"), snippet: "word ".repeat(snippet_len) }
    }

    #[test]
    fn keeps_top_five_only() {
        let t = trim_results((0..9).map(|i| r(i, 5)).collect());
        assert_eq!(t.len(), 5);
    }

    #[test]
    fn respects_token_budget() {
        let t = trim_results((0..5).map(|i| r(i, 400)).collect());
        let total: usize = t.iter().map(|x| estimate_tokens(&x.title) + estimate_tokens(&x.snippet) + 4).sum();
        assert!(total <= RESULT_TOKEN_BUDGET + 4, "total {total}");
        assert!(!t.is_empty());
    }

    #[test]
    fn model_text_is_numbered_without_urls() {
        let s = format_for_model(&trim_results(vec![r(1, 3)]));
        assert!(s.starts_with("[1] T1:"));
        assert!(!s.contains("https://"), "model must never see or write URLs");
    }

    #[test]
    fn cache_hits_within_ttl_only() {
        let mut c = QueryCache::default();
        c.put("Rust Version", 100, vec![r(1, 1)]);
        assert!(c.get("rust version ", 150, 300).is_some());
        assert!(c.get("rust version", 500, 300).is_none());
    }
}
