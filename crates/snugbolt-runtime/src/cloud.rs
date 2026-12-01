//! Cloud providers (secondary to local models). The user adds a provider and their own API key; the key
//! goes to the OS keychain. Anything that speaks the OpenAI chat format works: OpenAI, OpenRouter, Groq,
//! DeepSeek, Gemini's compatible endpoint, a company gateway, or another PC running llama-server.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct Provider {
    pub id: String,
    pub name: String,
    /// Up to and including the version segment, for example `https://api.openai.com/v1`.
    pub base_url: String,
    /// Model ids offered in the picker.
    #[serde(default)]
    pub models: Vec<String>,
}

pub const PRESETS: &[(&str, &str, &str)] = &[
    ("ollama", "Ollama", "http://127.0.0.1:11434/v1"),
    ("openai", "OpenAI", "https://api.openai.com/v1"),
    ("anthropic", "Anthropic", "https://api.anthropic.com/v1"),
    ("openrouter", "OpenRouter", "https://openrouter.ai/api/v1"),
    ("groq", "Groq", "https://api.groq.com/openai/v1"),
    ("deepseek", "DeepSeek", "https://api.deepseek.com/v1"),
    ("gemini", "Google Gemini", "https://generativelanguage.googleapis.com/v1beta/openai"),
];

pub fn parse_providers(text: &str) -> Vec<Provider> {
    serde_json::from_str(text).unwrap_or_default()
}

/// Letters, digits, `-` and `_` only, so the id is safe as a keychain name and in file names.
pub fn clean_id(s: &str) -> String {
    s.trim().to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect::<String>().trim_matches('-').chars().take(30).collect()
}

pub fn validate(p: &Provider) -> Result<(), String> {
    if clean_id(&p.id).is_empty() || clean_id(&p.id) != p.id { return Err("The provider needs a short name (letters and numbers).".into()); }
    if p.name.trim().is_empty() { return Err("The provider needs a name.".into()); }
    let u = p.base_url.trim();
    if !(u.starts_with("https://") || u.starts_with("http://")) { return Err("The address must start with https:// (or http:// for a server on your own network).".into()); }
    if u.starts_with("http://") && !crate::is_local_url(u) && !is_private_host(u) {
        return Err("Use https:// for servers on the internet, so your key and chats are encrypted.".into());
    }
    if u.contains(char::is_whitespace) { return Err("The address must not contain spaces.".into()); }
    Ok(())
}

fn is_private_host(url: &str) -> bool {
    let host = crate::url_host(url);
    // Only real addresses count: "10.example.com" or "192.168.evil.com" are internet names, not the home network.
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_private() || (ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1])), // + 100.64.0.0/10 (Tailscale)
        Ok(std::net::IpAddr::V6(ip)) => (ip.segments()[0] & 0xfe00) == 0xfc00 || (ip.segments()[0] & 0xffc0) == 0xfe80,
        Err(_) => !host.is_empty() && (host.ends_with(".local") || host.ends_with(".lan") || host.ends_with(".home.arpa")),
    }
}

/// A server on this PC or the user's own network (Ollama, LM Studio, llama-server on another PC). Chats sent
/// there stay on the user's network: no key is needed and the answer is shown as local, not cloud.
pub fn is_lan(url: &str) -> bool {
    crate::is_local_url(url) || is_private_host(url)
}

/// Parse the answer of `GET {base}/models` into a sorted list of ids.
pub fn parse_models(v: &Value) -> Vec<String> {
    let mut ids: Vec<String> = v.get("data").and_then(Value::as_array).map(|a| a.iter().filter_map(|m| m.get("id").and_then(Value::as_str).map(String::from)).collect()).unwrap_or_default();
    ids.sort();
    ids.dedup();
    ids
}

pub fn fetch_models(base_url: &str, key: Option<&str>) -> Result<Vec<String>, String> {
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    crate::netlog::record(if is_lan(&url) { "Network model list" } else { "Cloud model list" }, &url);
    let agent = if is_lan(&url) { crate::http_local() } else { crate::http() };
    let mut req = agent.get(&url).timeout(std::time::Duration::from_secs(20));
    if let Some(k) = key.filter(|k| !k.is_empty()) { req = req.set("Authorization", &format!("Bearer {k}")); }
    let v: Value = req.call().map_err(|e| if is_lan(&url) { lan_error(e, base_url) } else { friendly_http(e) })?.into_json().map_err(|e| e.to_string())?;
    let ids = parse_models(&v);
    if ids.is_empty() { Err("The server returned no models. Type a model name yourself.".into()) } else { Ok(ids) }
}

fn lan_error(e: ureq::Error, base: &str) -> String {
    match e {
        ureq::Error::Transport(_) => format!("Could not reach {base}. Is the server running, and does it accept connections from this PC? (Ollama on another PC needs OLLAMA_HOST=0.0.0.0.)"),
        other => friendly_http(other),
    }
}

pub fn friendly_http(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(401, _) | ureq::Error::Status(403, _) => "The provider rejected the API key. Check the key and that it has access.".into(),
        ureq::Error::Status(404, _) => "The provider did not recognise that address or model. Check the address and model name.".into(),
        ureq::Error::Status(429, _) => "The provider says you are out of quota or sending too fast (rate limit). Try again later or check your plan.".into(),
        ureq::Error::Status(c, r) => format!("The provider answered {c}: {}", r.into_string().unwrap_or_default().chars().take(200).collect::<String>()),
        other => format!("Could not reach the provider: {other}"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn internet_names_that_look_like_home_addresses_are_cloud() {
        for u in ["http://10.example.com/v1", "http://192.168.evil.com/v1", "http://100.64.attacker.net/v1", "http://172.16.x.io/v1", "http://localhost.evil.com/v1"] {
            assert!(!super::is_lan(u), "{u} must count as cloud");
            let p = super::Provider { id: "x".into(), name: "x".into(), base_url: u.into(), models: vec![] };
            assert!(super::validate(&p).is_err(), "{u}: plain http to the internet is refused");
        }
        for u in ["http://192.168.1.20:11434/v1", "http://10.0.0.5/v1", "http://100.100.1.2:8080/v1", "http://nas.local:1234/v1", "http://127.0.0.1:11434/v1", "http://[fd00::2]:11434/v1"] {
            assert!(super::is_lan(u), "{u}");
        }
    }

    use super::*;

    #[test]
    fn own_network_servers_are_local() {
        for u in ["http://127.0.0.1:11434/v1", "http://localhost:1234/v1", "http://192.168.1.20:11434/v1", "http://10.0.0.5:8080/v1", "http://100.101.5.6:11434/v1", "http://nas.local:11434/v1", "http://172.20.0.2:11434/v1"] {
            assert!(is_lan(u), "{u}");
            assert!(validate(&Provider { id: "o".into(), name: "O".into(), base_url: u.into(), models: vec![] }).is_ok(), "{u}");
        }
        for u in ["https://api.openai.com/v1", "http://8.8.8.8/v1", "http://172.40.0.1/v1", "http://100.200.1.1/v1"] { assert!(!is_lan(u), "{u}"); }
    }
    use serde_json::json;

    fn p(url: &str) -> Provider { Provider { id: "x".into(), name: "X".into(), base_url: url.into(), models: vec![] } }

    #[test]
    fn presets_are_valid_providers() {
        for (id, name, url) in PRESETS {
            validate(&Provider { id: (*id).into(), name: (*name).into(), base_url: (*url).into(), models: vec![] }).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
    }

    #[test]
    fn address_rules_protect_the_key() {
        assert!(validate(&p("https://api.example.com/v1")).is_ok());
        assert!(validate(&p("http://127.0.0.1:8080/v1")).is_ok());
        assert!(validate(&p("http://192.168.1.20:8080/v1")).is_ok());
        assert!(validate(&p("http://api.example.com/v1")).is_err(), "no keys over plain http on the internet");
        assert!(validate(&p("ftp://x")).is_err());
        assert!(validate(&p("https://a b")).is_err());
        assert!(validate(&Provider { id: "Bad Id".into(), ..p("https://x") }).is_err());
        assert_eq!(clean_id(" My Provider! "), "my-provider");
    }

    #[test]
    fn model_lists_are_sorted_and_deduplicated() {
        let v = json!({"data": [{"id": "b-model"}, {"id": "a-model"}, {"id": "b-model"}, {"nope": 1}]});
        assert_eq!(parse_models(&v), vec!["a-model", "b-model"]);
        assert!(parse_models(&json!({})).is_empty());
    }
}
