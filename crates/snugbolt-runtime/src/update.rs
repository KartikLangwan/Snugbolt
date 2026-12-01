//! Update check: asks GitHub for the latest release of Snugbolt and compares versions. Nothing is
//! downloaded or installed unless the user presses "Update now".

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub newer: bool,
    pub url: String,
    /// The Windows installer of that release (`*-setup.exe`), if it has one.
    pub installer: Option<String>,
    pub installer_size: u64,
    /// GitHub's checksum of the installer ("sha256:<hex>"), checked after the download.
    pub installer_digest: Option<String>,
    /// The release notes, shortened.
    pub notes: String,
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
    let asset = v.get("assets").and_then(Value::as_array).and_then(|a| a.iter().find(|x| x.get("name").and_then(Value::as_str).map(|n| n.to_lowercase().ends_with("-setup.exe")).unwrap_or(false)));
    let installer = asset.and_then(|a| a.get("browser_download_url")).and_then(Value::as_str).filter(|u| u.starts_with("https://github.com/")).map(String::from);
    let installer_size = asset.and_then(|a| a.get("size")).and_then(Value::as_u64).unwrap_or(0);
    let installer_digest = asset.and_then(|a| a.get("digest")).and_then(Value::as_str).map(String::from);
    let notes: String = v.get("body").and_then(Value::as_str).unwrap_or("").chars().take(1500).collect();
    Some(UpdateInfo { current: current.into(), newer: is_newer(current, &tag), latest: tag, url, installer, installer_size, installer_digest, notes })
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
        let r = parse_release("1.4.0", &json!({"tag_name": "v1.5.0", "body": "notes", "assets": [
            {"name": "Snugbolt-portable.zip", "browser_download_url": "https://github.com/a/b/z.zip", "size": 1},
            {"name": "Snugbolt_1.5.0_x64-setup.exe", "browser_download_url": "https://github.com/a/b/s.exe", "size": 9}]})).unwrap();
        assert_eq!((r.installer.as_deref(), r.installer_size, r.notes.as_str()), (Some("https://github.com/a/b/s.exe"), 9, "notes"));
        let evil = parse_release("1.4.0", &json!({"tag_name": "v9", "assets": [{"name": "x-setup.exe", "browser_download_url": "https://evil.example/x.exe"}]})).unwrap();
        assert!(evil.installer.is_none(), "only GitHub download links are used");
    }
}
