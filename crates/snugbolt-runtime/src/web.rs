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
        let resp = crate::http()
            .post("https://html.duckduckgo.com/html/")
            .set("Referer", "https://html.duckduckgo.com/")
            .send_form(&[("q", query), ("kl", "wt-wt")])
            .map_err(|e| match e {
                ureq::Error::Status(202, _) | ureq::Error::Status(403, _) | ureq::Error::Status(429, _) => SearchError::Blocked,
                other => SearchError::Network(other.to_string()),
            })?;
        let html = resp.into_string().map_err(|e| SearchError::Network(e.to_string()))?;
        if html.contains("anomaly-modal") || html.contains("Unfortunately, bots") {
            return Err(SearchError::Blocked);
        }
        Ok(parse_ddg(&html).into_iter().take(count).collect())
    }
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
