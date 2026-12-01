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
            .timeout(std::time::Duration::from_secs(20))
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
            .timeout(std::time::Duration::from_secs(20))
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
        if b[i] == b'%' && i + 2 < b.len() {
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

/// Is this address on the public internet? Loopback, private, link-local, carrier-grade NAT and other
/// special ranges are not: web tools driven by a model must never reach this PC or the local network
/// (a router page, a NAS, or the local engine itself), even if a page or file tells the model to.
pub fn is_public_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_loopback() || v.is_private() || v.is_link_local() || v.is_unspecified() || v.is_broadcast() || v.is_documentation() || v.is_multicast()
                || o[0] == 0 || (o[0] == 100 && (64..128).contains(&o[1])) || (o[0] == 192 && o[1] == 0 && o[2] == 0) || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) || o[0] >= 240)
        }
        IpAddr::V6(v) => {
            if let Some(v4) = v.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(v4));
            }
            let seg = v.segments();
            !(v.is_loopback() || v.is_unspecified() || v.is_multicast() || (seg[0] & 0xfe00) == 0xfc00 || (seg[0] & 0xffc0) == 0xfe80)
        }
    }
}

/// Host and port of an http(s) URL (no external URL parser needed).
pub fn url_host_port(url: &str) -> Option<(String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let default = match scheme.to_ascii_lowercase().as_str() { "http" => 80, "https" => 443, _ => return None };
    let auth = rest.split(['/', '?', '#']).next()?;
    let auth = auth.rsplit('@').next()?;
    if let Some(r) = auth.strip_prefix('[') {
        let (h, tail) = r.split_once(']')?;
        let port = tail.strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(default);
        return Some((h.to_string(), port));
    }
    match auth.rsplit_once(':') {
        Some((h, p)) => Some((h.to_string(), p.parse().ok()?)),
        None => Some((auth.to_string(), default)),
    }
}

/// Refuse URLs that point at this PC or the local network.
pub fn check_public_url(url: &str) -> Result<(), String> {
    use std::net::ToSocketAddrs;
    let (host, port) = url_host_port(url).ok_or("not a web address")?;
    let h = host.to_ascii_lowercase();
    if h.is_empty() || h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") || h.ends_with(".internal") || h.ends_with(".lan") || h.ends_with(".home.arpa") {
        return Err("web tools cannot open addresses on this PC or the local network".into());
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return if is_public_ip(ip) { Ok(()) } else { Err("web tools cannot open addresses on this PC or the local network".into()) };
    }
    let addrs: Vec<_> = match (h.as_str(), port).to_socket_addrs() {
        Ok(a) => a.collect(),
        // Behind a proxy without local name lookup, the proxy resolves the name; the literal checks above still apply.
        Err(_) if ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy", "HTTP_PROXY", "http_proxy"].iter().any(|k| std::env::var(k).is_ok()) => return Ok(()),
        Err(e) => return Err(format!("could not find that site ({e})")),
    };
    if addrs.is_empty() || addrs.iter().any(|a| !is_public_ip(a.ip())) {
        return Err("web tools cannot open addresses on this PC or the local network".into());
    }
    Ok(())
}

/// Fetch a page as readable text (scripts and styles removed), capped for the model's context.
/// Every hop (including redirects) must be a public address.
pub fn fetch_page_text(url: &str, max_chars: usize) -> Result<String, String> {
    crate::netlog::record("Open web page", url);
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout_connect(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .redirects(0)
        .user_agent("Snugbolt/0.1 (+https://github.com/KartikLangwan/snugbolt)")
        .build();
    let mut current = url.to_string();
    let mut hops = 0;
    let resp = loop {
        check_public_url(&current)?;
        let r = match agent.get(&current).call() {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) if (300..400).contains(&r.status()) => r,
            Err(e) => return Err(format!("could not load the page: {e}")),
        };
        if (300..400).contains(&r.status()) {
            hops += 1;
            let loc = r.header("location").ok_or("the page redirected without an address")?.to_string();
            if hops > 5 { return Err("too many redirects".into()); }
            current = if loc.starts_with("http://") || loc.starts_with("https://") {
                loc
            } else if let Some(path) = loc.strip_prefix('/') {
                let (scheme, rest) = current.split_once("://").ok_or("bad address")?;
                format!("{scheme}://{}/{path}", rest.split('/').next().unwrap_or(""))
            } else {
                return Err("the page redirected to an unsupported address".into());
            };
            continue;
        }
        break r;
    };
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
        let open = format!("<{tag}");
        let end_tag = format!("</{tag}>");
        let mut from = 0;
        loop {
            // ASCII lowercase keeps every byte position (full Unicode lowercasing can shift them and break the cut).
            let lower = s.to_ascii_lowercase();
            // The tag itself, not a longer one that starts the same way: "<head" must not match "<header".
            let Some(a) = lower[from..].match_indices(&open).map(|(i, _)| from + i).find(|&i| matches!(lower.as_bytes().get(i + open.len()), Some(b' ' | b'>' | b'/' | b'\t' | b'\n' | b'\r'))) else { break };
            match lower[a..].find(&end_tag) {
                Some(b) => { s.replace_range(a..a + b + end_tag.len(), " "); from = a; }
                // No closing tag: an unclosed script or style is code to the end, so it goes; an unclosed <head> only loses its tag.
                None if tag != "head" => { s.truncate(a); break; }
                None => { let e = lower[a..].find('>').map(|x| a + x + 1).unwrap_or(s.len()); s.replace_range(a..e, " "); from = a; }
            }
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
    fn page_text_keeps_the_content_after_a_header_element() {
        let html = "<html><head><title>T</title><style>p{}</style></head><body><header><nav>Menu</nav></header><main><p>The kettle uses 0.11 kWh per boil.</p><script>x()</script></main><svg><path/></svg><p>İstanbul café</p></body></html>";
        let t = html_to_text(html);
        assert!(t.contains("Menu") && t.contains("0.11 kWh per boil") && t.contains("İstanbul café"), "{t}");
        assert!(!t.contains("x()") && !t.contains("p{}"), "{t}");
        assert_eq!(html_to_text("<p>a</p><script>never closed"), "a", "an unclosed script is dropped, the text before it stays");
    }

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
    fn local_and_private_addresses_are_refused() {
        for u in ["http://127.0.0.1:8080/", "http://localhost/x", "http://[::1]/", "http://192.168.1.1/admin", "http://10.0.0.5", "http://169.254.169.254/latest/meta-data", "http://user@172.16.0.1:81/", "http://0.0.0.0/", "http://printer.local/", "http://[fd00::1]/", "http://100.64.1.1/"] {
            assert!(check_public_url(u).is_err(), "{u}");
        }
        assert!(is_public_ip("8.8.8.8".parse().unwrap()));
        assert!(is_public_ip("2606:4700::1111".parse().unwrap()));
        assert_eq!(url_host_port("https://a.com:8443/x?y"), Some(("a.com".into(), 8443)));
        assert_eq!(url_host_port("http://[::1]:9/"), Some(("::1".into(), 9)));
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("a%20b%2Fc+d"), "a b/c d");
        assert_eq!(percent_decode("100%"), "100%");
    }
}
