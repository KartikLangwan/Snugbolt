//! Web tools: DuckDuckGo search (free, best effort) and a plain-text page fetcher.
//! DuckDuckGo has no official API; this reads its HTML results page, so it can break or be
//! rate-limited. Polite by design: one request at a time, a descriptive User-Agent, clear errors.

use snugbolt_core::search::{SearchError, SearchProvider, SearchResult};

pub struct DuckDuckGo;

impl SearchProvider for DuckDuckGo {
    fn id(&self) -> &'static str {
        "duckduckgo"
    }

    fn search(&self, query: &str, count: usize) -> Result<Vec<SearchResult>, SearchError> {
        crate::netlog::record("Web search (DuckDuckGo)", "https://html.duckduckgo.com/html/");
        let resp = crate::http()
            .post("https://html.duckduckgo.com/html/")
            .set("Referer", "https://html.duckduckgo.com/")
            .send_form(&[("q", query), ("kl", "wt-wt")])
            .map_err(|e| match e {
                ureq::Error::Status(202, _) | ureq::Error::Status(403, _) | ureq::Error::Status(429, _) => SearchError::Blocked,
                other => SearchError::Network(other.to_string()),
            })?;
        if resp.status() == 202 {
            return Err(SearchError::Blocked); // DuckDuckGo's bot-check page
        }
        let html = resp.into_string().map_err(|e| SearchError::Network(e.to_string()))?;
        if html.contains("anomaly-modal") || html.contains("Unfortunately, bots") {
            return Err(SearchError::Blocked);
        }
        Ok(parse_ddg(&html).into_iter().take(count).collect())
    }
}

/// Exa's hosted, keyless search endpoint (a JSON-RPC call; no API key, no scraping).
/// The query is sent to Exa's servers, which Settings > Privacy says plainly.
pub struct ExaHosted;

impl SearchProvider for ExaHosted {
    fn id(&self) -> &'static str {
        "exa"
    }

    fn search(&self, query: &str, count: usize) -> Result<Vec<SearchResult>, SearchError> {
        let body = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "web_search_exa", "arguments": { "query": query, "numResults": count } }
        });
        crate::netlog::record("Web search (Exa)", "https://mcp.exa.ai/mcp");
        let resp = crate::http()
            .post("https://mcp.exa.ai/mcp")
            .set("content-type", "application/json")
            .set("accept", "application/json, text/event-stream")
            .send_json(body)
            .map_err(|e| match e {
                ureq::Error::Status(429, _) => SearchError::Blocked,
                other => SearchError::Network(other.to_string()),
            })?;
        let text = resp.into_string().map_err(|e| SearchError::Network(e.to_string()))?;
        parse_exa_response(&text).map(|v| v.into_iter().take(count).collect())
    }
}

/// The answer is JSON or an SSE stream (`data: {...}`) holding `result.content[0].text`.
pub fn parse_exa_response(body: &str) -> Result<Vec<SearchResult>, SearchError> {
    let envelope = body
        .lines()
        .filter_map(|l| l.strip_prefix("data:").map(str::trim))
        .filter_map(|f| serde_json::from_str::<serde_json::Value>(f).ok())
        .find(|v| v.get("result").is_some() || v.get("error").is_some())
        .or_else(|| serde_json::from_str::<serde_json::Value>(body.trim()).ok())
        .ok_or_else(|| SearchError::Network("unreadable response from Exa".into()))?;
    if let Some(e) = envelope.get("error") {
        return Err(SearchError::Network(format!("Exa error: {e}")));
    }
    let result = envelope.get("result").ok_or_else(|| SearchError::Network("Exa response had no result".into()))?;
    let limited = result.get("_meta").and_then(|m| m.as_object()).is_some_and(|m| m.iter().any(|(k, v)| (k == "rateLimited" || k.ends_with("/rateLimited")) && v.as_bool() == Some(true)));
    if limited || result.get("isError").and_then(|v| v.as_bool()) == Some(true) {
        return Err(SearchError::Blocked);
    }
    let text = result.pointer("/content/0/text").and_then(|t| t.as_str()).unwrap_or("");
    Ok(parse_exa_text(text))
}

/// Blocks look like `Title: ..\nURL: ..\nPublished: ..\nAuthor: ..\nHighlights:\n<text>` separated by `---`.
pub fn parse_exa_text(text: &str) -> Vec<SearchResult> {
    text.split("\n---\n")
        .filter_map(|block| {
            let mut title = String::new();
            let mut url = String::new();
            let mut body: Vec<&str> = Vec::new();
            let mut in_body = false;
            for line in block.lines() {
                if in_body {
                    body.push(line);
                } else if let Some(t) = line.trim().strip_prefix("Title:") {
                    title = t.trim().to_string();
                } else if let Some(u) = line.trim().strip_prefix("URL:") {
                    url = u.trim().to_string();
                } else if line.trim().starts_with("Highlights:") || line.trim().starts_with("Text:") || line.trim().starts_with("Summary:") {
                    in_body = true;
                }
            }
            if !url.starts_with("http") {
                return None;
            }
            let joined = body.join(" ").replace(['#', '*', '`'], "");
            let snippet: String = joined.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(700).collect();
            Some(SearchResult { title: if title.is_empty() { url.clone() } else { title }, url, snippet })
        })
        .collect()
}

/// Parse DuckDuckGo's HTML results page.
pub fn parse_ddg(html: &str) -> Vec<SearchResult> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(pos) = rest.find("class=\"result__a\"") {
        rest = &rest[pos..];
        let tag_start = html_tag_start(rest);
        let href = attr(&rest[..tag_start.min(rest.len())], "href").or_else(|| attr_after(rest, "href"));
        let Some(gt) = rest.find('>') else { break };
        let after = &rest[gt + 1..];
        let Some(end) = after.find("</a>") else { break };
        let title = clean(&after[..end]);
        let tail = &after[end..];
        let snippet = tail
            .find("result__snippet")
            .and_then(|p| {
                let s = &tail[p..];
                let g = s.find('>')?;
                let e = s[g + 1..].find("</a>").or_else(|| s[g + 1..].find("</td>"))?;
                Some(clean(&s[g + 1..g + 1 + e]))
            })
            .unwrap_or_default();
        if let Some(h) = href {
            let url = resolve_ddg_url(&h);
            if url.starts_with("http") && !title.is_empty() {
                out.push(SearchResult { title, url, snippet });
            }
        }
        rest = tail;
    }
    out
}

fn html_tag_start(s: &str) -> usize {
    s.find('>').unwrap_or(s.len())
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let pat = format!("{name}=\"");
    let i = tag.find(&pat)? + pat.len();
    let j = tag[i..].find('"')?;
    Some(tag[i..i + j].to_string())
}

/// The `href` may sit before `class=` in the tag; search a bit before the match.
fn attr_after(s: &str, name: &str) -> Option<String> {
    let end = s.find('>')?;
    attr(&s[..end], name)
}

fn resolve_ddg_url(href: &str) -> String {
    let h = decode_entities(href);
    if let Some(i) = h.find("uddg=") {
        let enc = &h[i + 5..];
        let enc = enc.split('&').next().unwrap_or(enc);
        return percent_decode(enc);
    }
    if h.starts_with("//") { format!("https:{h}") } else { h }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() + 0 {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#x27;", "'").replace("&#39;", "'").replace("&nbsp;", " ")
}

/// Remove tags and collapse whitespace.
fn clean(s: &str) -> String {
    strip_tags(s).split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => { in_tag = false; out.push(' '); }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    decode_entities(&out)
}

/// Fetch a page as readable text (scripts and styles removed), capped for the model's context.
pub fn fetch_page_text(url: &str, max_chars: usize) -> Result<String, String> {
    crate::netlog::record("Open web page", url);
    let resp = crate::http().get(url).call().map_err(|e| format!("could not load the page: {e}"))?;
    let ctype = resp.content_type().to_string();
    if !(ctype.starts_with("text/") || ctype.contains("json") || ctype.contains("xml")) {
        return Err(format!("not a text page ({ctype})"));
    }
    let mut body = String::new();
    use std::io::Read;
    resp.into_reader().take(2_000_000).read_to_string(&mut body).map_err(|e| e.to_string())?;
    let text = html_to_text(&body);
    Ok(text.chars().take(max_chars).collect())
}

pub fn html_to_text(html: &str) -> String {
    let mut s = html.to_string();
    for tag in ["script", "style", "noscript", "svg", "head"] {
        loop {
            let lower = s.to_lowercase();
            let Some(a) = lower.find(&format!("<{tag}")) else { break };
            let end_tag = format!("</{tag}>");
            let Some(b) = lower[a..].find(&end_tag) else { s.truncate(a); break };
            s.replace_range(a..a + b + end_tag.len(), " ");
        }
    }
    strip_tags(&s).split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
<div class="result results_links results_links_deep web-result">
 <h2 class="result__title"><a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fwww.rust-lang.org%2Ftools%2Finstall&amp;rut=abc">Install <b>Rust</b> - Rust Programming Language</a></h2>
 <a class="result__snippet" href="//duckduckgo.com/l/?uddg=x">Get started with the <b>latest</b> stable release &amp; tools.</a>
</div>
<div class="result">
 <h2 class="result__title"><a rel="nofollow" class="result__a" href="https://blog.rust-lang.org/">Rust Blog</a></h2>
 <a class="result__snippet" href="x">News and releases.</a>
</div>"#;

    #[test]
    fn parses_titles_urls_and_snippets() {
        let r = parse_ddg(SAMPLE);
        assert_eq!(r.len(), 2, "{r:?}");
        assert_eq!(r[0].title, "Install Rust - Rust Programming Language");
        assert_eq!(r[0].url, "https://www.rust-lang.org/tools/install");
        assert_eq!(r[0].snippet, "Get started with the latest stable release & tools.");
        assert_eq!(r[1].url, "https://blog.rust-lang.org/");
    }

    const EXA_SSE: &str = "event: message\ndata: {\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"Title: Rust Release Notes\\nURL: https://doc.rust-lang.org/stable/releases.html\\nPublished: N/A\\nAuthor: N/A\\nHighlights:\\nRust Release Notes\\n\\n# Version 1.100.1 (2026-11-27)\\n\\n- fix regression\\n\\n---\\n\\nTitle: Announcing Rust 1.100.1\\nURL: https://blog.rust-lang.org/2026/11/27/Rust-1.100.1/\\nPublished: 2026-11-27\\nAuthor: The Rust Release Team\\nHighlights:\\nA new point release of Rust.\"}]}}\n\n";

    #[test]
    fn parses_exa_sse_into_results() {
        let r = parse_exa_response(EXA_SSE).unwrap();
        assert_eq!(r.len(), 2, "{r:?}");
        assert_eq!(r[0].title, "Rust Release Notes");
        assert_eq!(r[0].url, "https://doc.rust-lang.org/stable/releases.html");
        assert!(r[0].snippet.contains("Version 1.100.1 (2026-11-27)") && !r[0].snippet.contains('#'));
        assert_eq!(r[1].snippet, "A new point release of Rust.");
    }

    #[test]
    fn exa_rate_limit_and_errors_are_reported_not_hidden() {
        let limited = "data: {\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"slow down\"}],\"_meta\":{\"ai.exa/rateLimited\":true}}}\n";
        assert!(matches!(parse_exa_response(limited), Err(SearchError::Blocked)));
        assert!(matches!(parse_exa_response("data: {\"error\":{\"message\":\"x\"}}\n"), Err(SearchError::Network(_))));
        assert!(parse_exa_response("not json").is_err());
    }

    #[test]
    fn garbage_html_gives_no_results_not_a_panic() {
        assert!(parse_ddg("<html>nothing here</html>").is_empty());
        assert!(parse_ddg("class=\"result__a\"").is_empty());
    }

    #[test]
    fn html_to_text_drops_scripts_and_tags() {
        let t = html_to_text("<html><head><title>x</title></head><body><script>evil()</script><h1>Hi</h1><p>a &amp; b</p><style>p{}</style></body></html>");
        assert_eq!(t, "Hi a & b");
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("a%20b%2Fc+d"), "a b/c d");
        assert_eq!(percent_decode("100%"), "100%");
    }
}
