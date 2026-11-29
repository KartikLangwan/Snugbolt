//! Opt-in update check: asks GitHub for the latest release of Snugbolt and compares versions.
//! Never downloads or installs anything by itself.

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub newer: bool,
    pub url: String,
}

fn parts(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches(['v', 'V']).split(['-', '+']).next().unwrap_or("").split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// `true` when `latest` is a higher version than `current` ("v0.3.0" vs "0.2.9").
pub fn is_newer(current: &str, latest: &str) -> bool {
    let (a, b) = (parts(current), parts(latest));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if y != x {
            return y > x;
        }
    }
    false
}

pub fn parse_release(current: &str, v: &Value) -> Option<UpdateInfo> {
    let tag = v.get("tag_name")?.as_str()?.to_string();
    let url = v.get("html_url").and_then(Value::as_str).unwrap_or("https://github.com/KartikLangwan/Snugbolt/releases").to_string();
    Some(UpdateInfo { current: current.into(), newer: is_newer(current, &tag), latest: tag, url })
}

pub fn check(current: &str) -> Result<Option<UpdateInfo>, String> {
    let url = "https://api.github.com/repos/KartikLangwan/Snugbolt/releases/latest";
    crate::netlog::record("Update check", url);
    match crate::http().get(url).set("Accept", "application/vnd.github+json").timeout(std::time::Duration::from_secs(15)).call() {
        Ok(r) => Ok(parse_release(current, &r.into_json::<Value>().map_err(|e| e.to_string())?)),
        Err(ureq::Error::Status(404, _)) => Ok(None), // no release published yet
        Err(e) => Err(format!("could not check for updates: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compares_versions() {
        assert!(is_newer("0.2.0", "v0.3.0"));
        assert!(is_newer("0.2.9", "0.2.10"));
        assert!(!is_newer("0.3.0", "v0.3.0"));
        assert!(!is_newer("1.0.0", "0.9.9"));
        assert!(is_newer("0.2", "0.2.1"));
        assert!(!is_newer("0.3.0", "0.3.0-beta.1"), "a pre-release suffix is ignored, not treated as newer");
    }

    #[test]
    fn parses_a_release() {
        let r = parse_release("0.2.0", &json!({"tag_name": "v0.3.0", "html_url": "https://github.com/x/y/releases/v0.3.0"})).unwrap();
        assert!(r.newer && r.latest == "v0.3.0" && r.url.ends_with("v0.3.0"));
        assert!(parse_release("0.2.0", &json!({"message": "Not Found"})).is_none());
    }
}
