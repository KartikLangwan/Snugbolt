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
    let host = url.trim_start_matches("http://").split(['/', ':']).next().unwrap_or("");
    host.starts_with("192.168.") || host.starts_with("10.") || host.ends_with(".local") || (host.starts_with("172.") && host.split('.').nth(1).and_then(|n| n.parse::<u8>().ok()).map(|n| (16..32).contains(&n)).unwrap_or(false))
}

/// Parse the answer of `GET {base}/models` into a sorted list of ids.
pub fn parse_models(v: &Value) -> Vec<String> {
    let mut ids: Vec<String> = v.get("data").and_then(Value::as_array).map(|a| a.iter().filter_map(|m| m.get("id").and_then(Value::as_str).map(String::from)).collect()).unwrap_or_default();
    ids.sort();
    ids.dedup();
    ids
}

pub fn fetch_models(base_url: &str, key: &str) -> Result<Vec<String>, String> {
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    crate::netlog::record("Cloud model list", &url);
    let agent = if crate::is_local_url(&url) { crate::http_local() } else { crate::http() };
    let v: Value = agent.get(&url).set("Authorization", &format!("Bearer {key}")).timeout(std::time::Duration::from_secs(20)).call().map_err(friendly_http)?.into_json().map_err(|e| e.to_string())?;
    let ids = parse_models(&v);
    if ids.is_empty() { Err("The server returned no models. Type a model name yourself.".into()) } else { Ok(ids) }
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
    use super::*;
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
