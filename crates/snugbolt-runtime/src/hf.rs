//! Hugging Face: search GGUF models, list their files, and download with resume.
//! Limits (as of writing): unauthenticated requests are rate limited per IP; on HTTP 429 we stop and
//! tell the user instead of hammering. A token is optional and only sent to huggingface.co.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HfModel {
    pub id: String,
    pub downloads: u64,
    pub likes: u64,
    pub updated: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HfFile {
    pub name: String,
    pub size_bytes: u64,
}

fn get_json(url: &str, token: Option<&str>) -> Result<Value, String> {
    crate::netlog::record("Hugging Face (model lists)", url);
    let mut req = crate::http().get(url).timeout(Duration::from_secs(25));
    if let Some(t) = token.filter(|t| !t.is_empty()) {
        req = req.set("Authorization", &format!("Bearer {t}"));
    }
    match req.call() {
        Ok(r) => r.into_json::<Value>().map_err(|e| e.to_string()),
        Err(ureq::Error::Status(429, _)) => Err("Hugging Face is rate limiting requests. Wait a minute and try again, or add a free token in Settings.".into()),
        Err(ureq::Error::Status(c, _)) => Err(format!("Hugging Face returned {c}")),
        Err(e) => Err(format!("could not reach Hugging Face: {e}")),
    }
}

pub fn search(query: &str, token: Option<&str>) -> Result<Vec<HfModel>, String> {
    let q = query.trim();
    let url = format!("https://huggingface.co/api/models?search={}&filter=gguf&sort=downloads&direction=-1&limit=25", url_encode(q));
    Ok(parse_search(&get_json(&url, token)?))
}

pub fn files(repo: &str, token: Option<&str>) -> Result<Vec<HfFile>, String> {
    if !valid_repo(repo) {
        return Err("invalid model name".into());
    }
    let url = format!("https://huggingface.co/api/models/{repo}/tree/main");
    Ok(parse_files(&get_json(&url, token)?))
}

/// Every `.gguf` in the repo, including vision projectors and split shards (for the recommender).
pub fn files_all(repo: &str, token: Option<&str>) -> Result<Vec<HfFile>, String> {
    if !valid_repo(repo) {
        return Err("invalid model name".into());
    }
    let v = get_json(&format!("https://huggingface.co/api/models/{repo}/tree/main"), token)?;
    Ok(parse_files_all(&v))
}

pub fn parse_files_all(v: &Value) -> Vec<HfFile> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter(|e| e.get("type").and_then(Value::as_str) == Some("file"))
                .filter_map(|e| {
                    let name = e.get("path")?.as_str()?.to_string();
                    if !name.to_lowercase().ends_with(".gguf") {
                        return None;
                    }
                    let size = e.pointer("/lfs/size").and_then(Value::as_u64).or_else(|| e.get("size").and_then(Value::as_u64)).unwrap_or(0);
                    Some(HfFile { name, size_bytes: size })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_search(v: &Value) -> Vec<HfModel> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| {
                    Some(HfModel {
                        id: m.get("id")?.as_str()?.to_string(),
                        downloads: m.get("downloads").and_then(Value::as_u64).unwrap_or(0),
                        likes: m.get("likes").and_then(Value::as_u64).unwrap_or(0),
                        updated: m.get("lastModified").and_then(Value::as_str).unwrap_or("").chars().take(10).collect(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Only single-file `.gguf` weights. Vision projectors (`mmproj`) and split shards are skipped.
pub fn parse_files(v: &Value) -> Vec<HfFile> {
    let mut out: Vec<HfFile> = v
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|e| e.get("type").and_then(Value::as_str) == Some("file"))
                .filter_map(|e| {
                    let name = e.get("path")?.as_str()?.to_string();
                    let lower = name.to_lowercase();
                    if !lower.ends_with(".gguf") || lower.contains("mmproj") || lower.starts_with("mtp-") || is_split_shard(&lower) {
                        return None;
                    }
                    let size = e.pointer("/lfs/size").and_then(Value::as_u64).or_else(|| e.get("size").and_then(Value::as_u64)).unwrap_or(0);
                    Some(HfFile { name, size_bytes: size })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|f| f.size_bytes);
    out
}

fn is_split_shard(lower: &str) -> bool {
    // e.g. model-00001-of-00003.gguf
    lower.contains("-of-") && lower.rsplit('-').nth(2).map(|p| p.chars().all(|c| c.is_ascii_digit())).unwrap_or(false)
}

pub fn valid_repo(repo: &str) -> bool {
    // No empty parts and nothing starting with '.', so "..", "." and hidden names can't traverse paths.
    let ok = |s: &str| !s.is_empty() && !s.starts_with('.') && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let mut it = repo.split('/');
    matches!((it.next(), it.next(), it.next()), (Some(a), Some(b), None) if ok(a) && ok(b))
}

/// File names from the API are used as local file names: refuse anything with path parts.
pub fn safe_file_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\']) && !name.contains("..") && name.to_lowercase().ends_with(".gguf")
}

fn url_encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[derive(Debug, Clone)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

/// Download `repo/file` into `dir`, resuming from a `.part` file. Calls `on_progress` about 4x/second.
/// Returns the final path. Honors `cancel` (keeps the `.part` file so it can be resumed later).
pub fn download(repo: &str, file: &str, save_as: Option<&str>, dir: &Path, token: Option<&str>, cancel: &AtomicBool, on_progress: &mut dyn FnMut(Progress)) -> Result<PathBuf, String> {
    // A stalled or dropped connection continues from the `.part` file (up to 4 tries); other errors stop at once.
    let mut last = String::new();
    for attempt in 0..4u64 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(2 * attempt));
            if cancel.load(Ordering::Relaxed) { return Err("cancelled".into()); }
        }
        match download_once(repo, file, save_as, dir, token, cancel, on_progress) {
            Ok(p) => return Ok(p),
            Err(e) if e.starts_with("connection lost") || e.starts_with("download ended early") || e.starts_with("download failed: ") && !e.contains("HTTP ") => {
                crate::applog::log("WARN", &format!("model download try {}: {e}", attempt + 1));
                last = e;
            }
            Err(e) => return Err(e),
        }
    }
    Err(format!("{last} (tried 4 times; press Download again to continue where it stopped)"))
}

fn download_once(repo: &str, file: &str, save_as: Option<&str>, dir: &Path, token: Option<&str>, cancel: &AtomicBool, on_progress: &mut dyn FnMut(Progress)) -> Result<PathBuf, String> {
    let local = save_as.unwrap_or(file);
    if !valid_repo(repo) || !safe_file_name(file) || !safe_file_name(local) {
        return Err("invalid model or file name".into());
    }
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let final_path = dir.join(local);
    if final_path.exists() {
        let n = final_path.metadata().map(|m| m.len()).unwrap_or(0);
        on_progress(Progress { done: n, total: n });
        return Ok(final_path);
    }
    let part = dir.join(format!("{local}.part"));
    let have = part.metadata().map(|m| m.len()).unwrap_or(0);
    let url = format!("https://huggingface.co/{repo}/resolve/main/{}", url_encode(file));
    crate::netlog::record("Model download", &url);
    let mut req = crate::http_download().get(&url);
    if let Some(t) = token.filter(|t| !t.is_empty()) {
        req = req.set("Authorization", &format!("Bearer {t}"));
    }
    if have > 0 {
        req = req.set("Range", &format!("bytes={have}-"));
    }
    let resp = match req.call() {
        Ok(r) => r,
        Err(ureq::Error::Status(416, _)) => {
            // Already complete on disk.
            fs::rename(&part, &final_path).map_err(|e| e.to_string())?;
            return Ok(final_path);
        }
        Err(ureq::Error::Status(429, _)) => return Err("Hugging Face is rate limiting downloads. Wait a minute and resume.".into()),
        Err(ureq::Error::Status(c, _)) => return Err(format!("download failed: HTTP {c}")),
        Err(e) => return Err(format!("download failed: {e}")),
    };
    let resumed = resp.status() == 206;
    let remaining: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let start = if resumed { have } else { 0 };
    let total = start + remaining;
    let mut out = OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed).open(&part).map_err(|e| e.to_string())?;
    let mut reader = resp.into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = start;
    let mut last = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            out.flush().ok();
            return Err("cancelled".into());
        }
        let n = reader.read(&mut buf).map_err(|e| format!("connection lost: {e}"))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        if last.elapsed() > Duration::from_millis(250) {
            on_progress(Progress { done, total });
            last = Instant::now();
        }
    }
    out.flush().map_err(|e| e.to_string())?;
    drop(out);
    if total > 0 && done < total {
        return Err("download ended early; resume to continue".into());
    }
    fs::rename(&part, &final_path).map_err(|e| e.to_string())?;
    on_progress(Progress { done, total: done });
    Ok(final_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_search_results() {
        let v = json!([{"id":"Qwen/Qwen2.5-0.5B-Instruct-GGUF","downloads":559146,"likes":173,"lastModified":"2024-09-17T10:00:00.000Z"},{"nope":1}]);
        let r = parse_search(&v);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].id.as_str(), r[0].downloads, r[0].updated.as_str()), ("Qwen/Qwen2.5-0.5B-Instruct-GGUF", 559146, "2024-09-17"));
    }

    #[test]
    fn file_list_keeps_single_gguf_weights_sorted_by_size() {
        let v = json!([
            {"type":"file","path":"README.md","size":10},
            {"type":"file","path":"m-q8_0.gguf","size":8,"lfs":{"size":800}},
            {"type":"file","path":"m-q4_k_m.gguf","size":3,"lfs":{"size":400}},
            {"type":"file","path":"mmproj-f16.gguf","size":1,"lfs":{"size":100}},
            {"type":"file","path":"big-00001-of-00002.gguf","size":1,"lfs":{"size":900}},
            {"type":"directory","path":"sub"}
        ]);
        let f = parse_files(&v);
        assert_eq!(f.iter().map(|x| (x.name.as_str(), x.size_bytes)).collect::<Vec<_>>(), vec![("m-q4_k_m.gguf", 400), ("m-q8_0.gguf", 800)]);
    }

    #[test]
    fn files_all_keeps_projectors_and_shards() {
        let v = json!([{"type":"file","path":"mmproj-f16.gguf","size":1,"lfs":{"size":100}},{"type":"file","path":"m-00001-of-00002.gguf","size":1,"lfs":{"size":900}},{"type":"file","path":"README.md","size":3}]);
        let f = parse_files_all(&v);
        assert_eq!(f.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), vec!["mmproj-f16.gguf", "m-00001-of-00002.gguf"]);
    }

    #[test]
    fn names_are_validated_before_touching_disk_or_network() {
        assert!(valid_repo("Qwen/Qwen2.5-0.5B-Instruct-GGUF"));
        assert!(!valid_repo("a/b/c") && !valid_repo("../x") && !valid_repo("a b/c") && !valid_repo("nolash"));
        assert!(safe_file_name("model-Q4_K_M.gguf"));
        assert!(!safe_file_name("../evil.gguf") && !safe_file_name("a/b.gguf") && !safe_file_name("x.exe") && !safe_file_name("a\\b.gguf"));
    }

    #[test]
    fn url_encoding() {
        assert_eq!(url_encode("qwen 2.5/gguf"), "qwen%202.5%2Fgguf");
    }
}
