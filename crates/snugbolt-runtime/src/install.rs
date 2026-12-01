//! Get `llama-server` onto the PC. The installer stays small because the engine (and its GPU
//! libraries) is downloaded on demand from the official llama.cpp releases, matched to the PC.
//! NOTE: asset names are matched by keywords, not exact names, because llama.cpp renames them over
//! time. This selection logic is unit-tested on sample names; the live download is verified on Windows.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Cuda,
    Vulkan,
    Cpu,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// GitHub's checksum of the file ("sha256:<hex>"), when the release API gave one. The download must match it.
    #[serde(default)]
    pub digest: Option<String>,
}

pub fn choose_backend(has_nvidia: bool, has_other_gpu: bool) -> Backend {
    if has_nvidia {
        Backend::Cuda
    } else if has_other_gpu {
        Backend::Vulkan
    } else {
        Backend::Cpu
    }
}

fn is_zip_for_windows(n: &str) -> bool {
    n.ends_with(".zip") && n.contains("win") && (n.contains("x64") || n.contains("amd64"))
}

/// Pick the main engine zip, and for CUDA the matching runtime zip (cudart) that carries the CUDA DLLs.
pub fn pick_windows_assets(assets: &[Asset], backend: Backend) -> Option<(Asset, Option<Asset>)> {
    let keyword = match backend {
        Backend::Cuda => "cuda",
        Backend::Vulkan => "vulkan",
        Backend::Cpu => "cpu",
    };
    let engine = assets
        .iter()
        .filter(|a| is_zip_for_windows(&a.name.to_lowercase()) && !a.name.to_lowercase().starts_with("cudart"))
        .filter(|a| { let n = a.name.to_lowercase(); n.contains(keyword) || (backend == Backend::Cpu && n.contains("-avx2-")) })
        // Prefer the newest CUDA 12.x build (works with a wide range of drivers).
        .max_by_key(|a| (a.name.contains("12."), a.name.clone()))?
        .clone();
    let cudart = if backend == Backend::Cuda {
        let ver = ["13.", "12.", "11."].iter().find(|v| engine.name.contains(*v)).copied();
        assets.iter().find(|a| a.name.to_lowercase().starts_with("cudart") && is_zip_for_windows(&a.name.to_lowercase()) && ver.map(|v| a.name.contains(v)).unwrap_or(true)).cloned()
    } else {
        None
    };
    Some((engine, cudart))
}

pub const REPO: &str = "ggml-org/llama.cpp";

/// The newest llama.cpp release and its files. Uses the GitHub API; if that is refused (its limit is
/// 60 requests an hour per IP, and some networks block it), the release page's redirect gives the tag
/// and the Windows file names are built from llama.cpp's fixed naming scheme.
pub fn latest_release() -> Result<(String, Vec<Asset>), String> {
    match latest_release_api() {
        Ok(r) if !r.1.is_empty() => Ok(r),
        api => {
            let why = api.err().unwrap_or_else(|| "the release lists no files".into());
            crate::applog::log("WARN", &format!("llama.cpp release API: {why}; using the release page instead"));
            let tag = latest_tag_via_redirect().map_err(|e| format!("could not check llama.cpp releases ({why}; {e})"))?;
            Ok((tag.clone(), assets_from_scheme(&tag)))
        }
    }
}

fn parse_assets(v: &serde_json::Value) -> Vec<Asset> {
    v.get("assets")
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter_map(|x| Some(Asset { name: x.get("name")?.as_str()?.to_string(), url: x.get("browser_download_url")?.as_str()?.to_string(), size: x.get("size")?.as_u64()?, digest: x.get("digest").and_then(|d| d.as_str()).map(String::from) })).collect())
        .unwrap_or_default()
}

/// Choose from a list of releases (newest first): the newest one that has a Windows build for this backend.
/// llama.cpp publishes a release first and uploads its Windows files minutes later, so the very newest
/// release can have none yet. If no release has the wanted GPU build, the CPU build is used.
pub fn choose_from_releases(releases: &[(String, Vec<Asset>)], wanted: Backend) -> Option<(String, Asset, Option<Asset>, Backend)> {
    for b in [wanted, Backend::Cpu] {
        for (tag, assets) in releases {
            if let Some((m, rt)) = pick_windows_assets(assets, b) {
                if b != Backend::Cuda || rt.is_some() {
                    return Some((tag.clone(), m, rt, b));
                }
            }
        }
    }
    None
}

/// The build to install: from the recent releases list, else from the newest tag's fixed file names.
pub fn find_build(wanted: Backend) -> Result<(String, Asset, Option<Asset>, Backend), String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=15");
    crate::netlog::record("Engine update check", &url);
    let listed: Result<Vec<(String, Vec<Asset>)>, String> = crate::http()
        .get(&url)
        .timeout(std::time::Duration::from_secs(20))
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())
        .and_then(|r| r.into_json::<serde_json::Value>().map_err(|e| e.to_string()))
        .map(|v| v.as_array().map(|a| a.iter()
            // llama.cpp ships its Windows builds in "pre-release" nightly releases (b12774...); the
            // "latest" release (v1.1.0...) has source code only. So pre-releases are included.
            .filter(|r| !r.get("draft").and_then(|d| d.as_bool()).unwrap_or(false))
            .filter_map(|r| Some((r.get("tag_name")?.as_str()?.to_string(), parse_assets(r)))).collect()).unwrap_or_default());
    match listed {
        Ok(list) if !list.is_empty() => {
            if let Some(found) = choose_from_releases(&list, wanted) { return Ok(found); }
            crate::applog::log("WARN", &format!("no Windows build in the last {} llama.cpp releases", list.len()));
        }
        Ok(_) => crate::applog::log("WARN", "llama.cpp releases list was empty"),
        Err(e) => crate::applog::log("WARN", &format!("llama.cpp releases list: {e}")),
    }
    // No API: the latest release names its nightly build in nightly-tag.txt; the file names follow a fixed scheme.
    let mut tried: Vec<(String, Vec<Asset>)> = Vec::new();
    if let Some(tag) = nightly_tag() { tried.push((tag.clone(), assets_from_scheme(&tag))); }
    if let Ok(r) = latest_release() { tried.push(r); }
    choose_from_releases(&tried, wanted).ok_or_else(|| "No llama.cpp build for Windows was found in the recent releases. Try again in a few minutes, or choose CPU in Models > Engine.".to_string())
}

/// The nightly build the latest release points to (`nightly-tag.txt`, e.g. "b12774").
pub fn nightly_tag() -> Option<String> {
    let url = format!("https://github.com/{REPO}/releases/latest/download/nightly-tag.txt");
    crate::netlog::record("Engine update check", &url);
    let t = crate::http().get(&url).timeout(std::time::Duration::from_secs(20)).call().ok()?.into_string().ok()?;
    let t = t.trim().to_string();
    (!t.is_empty() && t.len() < 40 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')).then_some(t)
}

fn latest_release_api() -> Result<(String, Vec<Asset>), String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    crate::netlog::record("Engine update check", &url);
    let v: serde_json::Value = crate::http()
        .get(&url)
        .timeout(std::time::Duration::from_secs(20))
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(403, _) | ureq::Error::Status(429, _) => "GitHub's request limit was reached".to_string(),
            other => other.to_string(),
        })?
        .into_json()
        .map_err(|e| e.to_string())?;
    let tag = v.get("tag_name").and_then(|t| t.as_str()).ok_or("no tag in the answer")?.to_string();
    let assets = v
        .get("assets")
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter_map(|x| Some(Asset { name: x.get("name")?.as_str()?.to_string(), url: x.get("browser_download_url")?.as_str()?.to_string(), size: x.get("size")?.as_u64()?, digest: x.get("digest").and_then(|d| d.as_str()).map(String::from) })).collect())
        .unwrap_or_default();
    Ok((tag, assets))
}

fn latest_tag_via_redirect() -> Result<String, String> {
    let url = format!("https://github.com/{REPO}/releases/latest");
    crate::netlog::record("Engine update check", &url);
    let agent = ureq::AgentBuilder::new().try_proxy_from_env(true).redirects(0).timeout(std::time::Duration::from_secs(20)).user_agent("Snugbolt").build();
    let resp = match agent.get(&url).call() {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => return Err(e.to_string()),
    };
    let loc = resp.header("location").ok_or("no redirect from the release page")?;
    tag_from_location(loc).ok_or_else(|| format!("unexpected release address {loc}"))
}

pub fn tag_from_location(loc: &str) -> Option<String> {
    let tag = loc.rsplit("/tag/").next().filter(|_| loc.contains("/tag/"))?.trim_end_matches('/');
    (!tag.is_empty() && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_')).then(|| tag.to_string())
}

/// Windows x64 file names as llama.cpp publishes them (release-publish.yml): `llama-<tag>-bin-win-<backend>-x64.zip`,
/// plus `cudart-llama-bin-win-cuda-<ver>-x64.zip` with the CUDA DLLs. Sizes are unknown here (0).
pub fn assets_from_scheme(tag: &str) -> Vec<Asset> {
    let base = format!("https://github.com/{REPO}/releases/download/{tag}");
    ["cpu", "vulkan", "cuda-12.4"]
        .iter()
        .map(|b| format!("llama-{tag}-bin-win-{b}-x64.zip"))
        .chain(std::iter::once("cudart-llama-bin-win-cuda-12.4-x64.zip".to_string()))
        .map(|name| Asset { url: format!("{base}/{name}"), name, size: 0, digest: None })
        .collect()
}

/// Download with resume: a broken connection continues where it stopped (up to 4 tries), and the result
/// must have the size GitHub announced, so a cut-off download is never unpacked.
pub fn download_to(url: &str, dest: &Path, expected: u64, cancel: &AtomicBool, on_progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
    crate::netlog::record("Engine download", url);
    let part = dest.with_extension("part");
    let _ = fs::remove_file(&part);
    let mut last_err = String::new();
    for attempt in 0..4 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_secs(2 * attempt as u64));
        }
        match download_once(url, &part, expected, cancel, on_progress) {
            Ok(()) => {
                fs::rename(&part, dest).map_err(|e| e.to_string())?;
                return Ok(());
            }
            Err(e) if e == "cancelled" => { let _ = fs::remove_file(&part); return Err(e); }
            Err(e) => { crate::applog::log("WARN", &format!("engine download try {}: {e}", attempt + 1)); last_err = e; }
        }
    }
    let _ = fs::remove_file(&part);
    Err(format!("download failed after 4 tries: {last_err}"))
}

fn download_once(url: &str, part: &Path, expected: u64, cancel: &AtomicBool, on_progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
    let have = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    let agent = if crate::is_local_url(url) { crate::http_local() } else { crate::http_download() };
    let mut req = agent.get(url);
    if have > 0 {
        req = req.set("Range", &format!("bytes={have}-"));
    }
    let resp = req.call().map_err(|e| e.to_string())?;
    let resumed = have > 0 && resp.status() == 206;
    let len: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let total = if expected > 0 { expected } else if resumed { have + len } else { len };
    let mut out = fs::OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed).open(part).map_err(|e| e.to_string())?;
    let mut done = if resumed { have } else { 0 };
    let mut r = resp.into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let n = r.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        on_progress(done, total);
    }
    out.flush().map_err(|e| e.to_string())?;
    if total > 0 && done != total {
        return Err(format!("the download stopped early ({done} of {total} bytes)"));
    }
    Ok(())
}

/// Check a downloaded file against GitHub's "sha256:<hex>" digest. No digest (an older release, or the API was not reachable)
/// passes: the size check and HTTPS still apply. A file that does not match is deleted.
pub fn verify_digest(path: &Path, digest: Option<&str>) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let Some(want) = digest.and_then(|d| d.trim().strip_prefix("sha256:")).map(|h| h.to_ascii_lowercase()) else { return Ok(()) };
    let mut f = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 { break; }
        h.update(&buf[..n]);
    }
    let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got == want { Ok(()) } else {
        let _ = fs::remove_file(path);
        Err("The downloaded file is damaged or was changed on the way (its checksum does not match). Try again.".into())
    }
}

/// Extract a zip into `dest`, refusing entries that would escape it (zip-slip).
pub fn unzip(zip_path: &Path, dest: &Path) -> Result<usize, String> {
    let f = fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut n = 0;
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = e.enclosed_name() else { return Err(format!("unsafe path in archive: {}", e.name())) };
        let out = dest.join(rel);
        if e.is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        } else {
            if let Some(p) = out.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            let mut w = fs::File::create(&out).map_err(|e| e.to_string())?;
            std::io::copy(&mut e, &mut w).map_err(|e| e.to_string())?;
            n += 1;
        }
    }
    Ok(n)
}

/// Find `llama-server(.exe)` anywhere inside an install folder.
/// The engine folder named in `current.txt` wins; older installs without that file fall back to a search.
pub fn find_server_binary(dir: &Path) -> Option<PathBuf> {
    if let Some(cur) = fs::read_to_string(dir.join(CURRENT_FILE)).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && !s.contains(['/', '\\', '.'])) {
        if let Some(f) = search_server_binary(&dir.join(cur)) { return Some(f); }
        // The folder named in current.txt lost its program (antivirus, manual delete): use any other complete install.
    }
    search_server_binary(dir)
}

/// True when an install was made earlier (version.txt or current.txt exists) but no `llama-server` can be found now.
pub fn is_broken(dir: &Path) -> bool {
    (dir.join("version.txt").exists() || dir.join(CURRENT_FILE).exists()) && find_server_binary(dir).is_none()
}

pub const CURRENT_FILE: &str = "current.txt";

/// After an install: remember which folder is current, then delete older engine folders (a CUDA build is
/// hundreds of MB). Folders still in use (locked on Windows) are left and removed at a later start.
pub fn set_current_and_prune(dir: &Path, current: &str) -> std::io::Result<()> {
    fs::write(dir.join(CURRENT_FILE), current)?;
    prune_old(dir);
    Ok(())
}

pub fn prune_old(dir: &Path) {
    let Some(cur) = fs::read_to_string(dir.join(CURRENT_FILE)).ok().map(|s| s.trim().to_string()) else { return };
    if cur.is_empty() || search_server_binary(&dir.join(&cur)).is_none() { return; } // never delete the only working engine
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() && name != cur {
                let _ = fs::remove_dir_all(&p);
            }
        }
    }
}

fn search_server_binary(dir: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
    fn rec(d: &Path, name: &str, depth: usize) -> Option<PathBuf> {
        for e in fs::read_dir(d).ok()?.flatten() {
            let p = e.path();
            if p.is_file() && p.file_name().map(|n| n == name).unwrap_or(false) {
                return Some(p);
            }
            if p.is_dir() && depth < 3 {
                if let Some(f) = rec(&p, name, depth + 1) {
                    return Some(f);
                }
            }
        }
        None
    }
    rec(dir, name, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_llama_cpp_layout_source_only_latest_and_nightly_binaries() {
        // Checked on GitHub (26 Nov 2026): v1.1.0 has only nightly-tag.txt; b12774 (pre-release) has the builds.
        let latest = ("v1.1.0".to_string(), vec![a("nightly-tag.txt")]);
        let nightly = ("b12774".to_string(), ["cudart-llama-bin-win-cuda-12.4-x64.zip", "cudart-llama-bin-win-cuda-13.5-x64.zip", "llama-b12774-bin-win-cpu-arm64.zip", "llama-b12774-bin-win-cpu-x64.zip",
            "llama-b12774-bin-win-cuda-12.4-x64.zip", "llama-b12774-bin-win-cuda-13.5-x64.zip", "llama-b12774-bin-win-vulkan-x64.zip", "llama-b12774-bin-win-vulkan-arm64.zip", "llama-b12774-bin-ubuntu-x64.tar.gz"].iter().map(|n| a(n)).collect());
        let (tag, m, rt, b) = choose_from_releases(&[latest, nightly], Backend::Cuda).unwrap();
        assert_eq!((tag.as_str(), m.name.as_str(), rt.unwrap().name.as_str(), b), ("b12774", "llama-b12774-bin-win-cuda-12.4-x64.zip", "cudart-llama-bin-win-cuda-12.4-x64.zip", Backend::Cuda));
        let s = assets_from_scheme("b12774");
        assert_eq!(pick_windows_assets(&s, Backend::Vulkan).unwrap().0.url, "https://github.com/ggml-org/llama.cpp/releases/download/b12774/llama-b12774-bin-win-vulkan-x64.zip");
    }

    #[test]
    fn a_newest_release_without_windows_files_is_skipped() {
        let newest = ("b7400".to_string(), vec![a("llama-b7400-bin-ubuntu-x64.tar.gz"), a("llama-b7400-xcframework.zip")]);
        let older = ("b7399".to_string(), ["llama-b7399-bin-win-cpu-x64.zip", "llama-b7399-bin-win-cuda-12.4-x64.zip", "cudart-llama-bin-win-cuda-12.4-x64.zip", "llama-b7399-bin-win-vulkan-x64.zip"].iter().map(|n| a(n)).collect());
        let (tag, m, rt, b) = choose_from_releases(&[newest.clone(), older.clone()], Backend::Cuda).unwrap();
        assert_eq!((tag.as_str(), m.name.as_str(), b), ("b7399", "llama-b7399-bin-win-cuda-12.4-x64.zip", Backend::Cuda));
        assert!(rt.is_some());
        // a GPU build missing everywhere: fall back to the CPU build instead of failing
        let cpu_only = ("b7398".to_string(), vec![a("llama-b7398-bin-win-cpu-x64.zip")]);
        let (_, m, _, b) = choose_from_releases(&[newest, cpu_only], Backend::Vulkan).unwrap();
        assert_eq!((m.name.as_str(), b), ("llama-b7398-bin-win-cpu-x64.zip", Backend::Cpu));
        assert_eq!(pick_windows_assets(&[a("llama-b5000-bin-win-avx2-x64.zip")], Backend::Cpu).unwrap().0.name, "llama-b5000-bin-win-avx2-x64.zip", "older CPU naming");
    }

    #[test]
    fn release_page_fallback_builds_the_real_windows_names() {
        assert_eq!(tag_from_location("https://github.com/ggml-org/llama.cpp/releases/tag/b7310"), Some("b7310".into()));
        assert_eq!(tag_from_location("https://github.com/ggml-org/llama.cpp/releases"), None);
        let a = assets_from_scheme("b7310");
        let (main, rt) = pick_windows_assets(&a, Backend::Cuda).unwrap();
        assert_eq!(main.name, "llama-b7310-bin-win-cuda-12.4-x64.zip");
        assert_eq!(main.url, "https://github.com/ggml-org/llama.cpp/releases/download/b7310/llama-b7310-bin-win-cuda-12.4-x64.zip");
        assert_eq!(rt.unwrap().name, "cudart-llama-bin-win-cuda-12.4-x64.zip");
        assert_eq!(pick_windows_assets(&a, Backend::Vulkan).unwrap().0.name, "llama-b7310-bin-win-vulkan-x64.zip");
        assert_eq!(pick_windows_assets(&a, Backend::Cpu).unwrap().0.name, "llama-b7310-bin-win-cpu-x64.zip");
    }

    #[test]
    fn current_release_names_with_arm64_and_cuda13_pick_x64_cuda12() {
        let names = ["llama-b7310-bin-win-cpu-arm64.zip", "llama-b7310-bin-win-cpu-x64.zip", "llama-b7310-bin-win-cuda-12.4-x64.zip", "llama-b7310-bin-win-cuda-13.5-x64.zip",
            "llama-b7310-bin-win-cuda-13.5-arm64.zip", "cudart-llama-bin-win-cuda-12.4-x64.zip", "cudart-llama-bin-win-cuda-13.5-x64.zip", "llama-b7310-bin-win-vulkan-x64.zip",
            "llama-b7310-bin-win-vulkan-arm64.zip", "llama-b7310-bin-win-openvino-2026.4.1-x64.zip", "llama-b7310-bin-ubuntu-x64.tar.gz"];
        let a: Vec<Asset> = names.iter().map(|n| a(n)).collect();
        let (m, rt) = pick_windows_assets(&a, Backend::Cuda).unwrap();
        assert_eq!(m.name, "llama-b7310-bin-win-cuda-12.4-x64.zip");
        assert_eq!(rt.unwrap().name, "cudart-llama-bin-win-cuda-12.4-x64.zip");
        assert_eq!(pick_windows_assets(&a, Backend::Vulkan).unwrap().0.name, "llama-b7310-bin-win-vulkan-x64.zip");
    }

    #[test]
    fn downloads_resume_after_a_broken_connection_and_check_the_size() {
        use std::io::{BufRead, BufReader};
        let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/f.zip", l.local_addr().unwrap().port());
        let b2 = body.clone();
        std::thread::spawn(move || {
            for (i, s) in l.incoming().enumerate().take(2) {
                let mut s = s.unwrap();
                let mut start = 0usize;
                let mut r = BufReader::new(s.try_clone().unwrap());
                loop { let mut line = String::new(); r.read_line(&mut line).unwrap(); if line.trim().is_empty() { break; }
                    if let Some(v) = line.to_lowercase().strip_prefix("range: bytes=") { start = v.trim().trim_end_matches('-').parse().unwrap(); } }
                if i == 0 {
                    // first try: announce everything, send half, hang up
                    let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", b2.len()).as_bytes());
                    let _ = s.write_all(&b2[..100_000]);
                } else {
                    let _ = s.write_all(format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\n\r\n", b2.len() - start).as_bytes());
                    let _ = s.write_all(&b2[start..]);
                }
            }
        });
        let d = tempfile::tempdir().unwrap();
        let dest = d.path().join("f.zip");
        download_to(&url, &dest, body.len() as u64, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), body);
        assert!(!d.path().join("f.part").exists());
    }

    #[test]
    fn the_current_engine_folder_wins_and_old_ones_are_pruned() {
        let d = tempfile::tempdir().unwrap();
        let exe = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
        for v in ["b100-cuda", "b200-cuda"] { fs::create_dir_all(d.path().join(v)).unwrap(); fs::write(d.path().join(v).join(exe), "x").unwrap(); }
        fs::create_dir_all(d.path().join("download")).unwrap();
        set_current_and_prune(d.path(), "b200-cuda").unwrap();
        assert_eq!(find_server_binary(d.path()).unwrap(), d.path().join("b200-cuda").join(exe));
        assert!(!d.path().join("b100-cuda").exists());
        assert!(!d.path().join("download").exists());
    }

    #[test]
    fn a_missing_current_folder_falls_back_to_any_complete_install() {
        let d = tempfile::tempdir().unwrap();
        let exe = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
        fs::create_dir_all(d.path().join("b1-cpu")).unwrap();
        fs::write(d.path().join("b1-cpu").join(exe), "x").unwrap();
        fs::create_dir_all(d.path().join("b2-cuda")).unwrap(); // current, but its program is gone
        fs::write(d.path().join(CURRENT_FILE), "b2-cuda").unwrap();
        assert_eq!(find_server_binary(d.path()).unwrap(), d.path().join("b1-cpu").join(exe));
        assert!(!is_broken(d.path()));
        fs::remove_dir_all(d.path().join("b1-cpu")).unwrap();
        assert!(find_server_binary(d.path()).is_none());
        assert!(is_broken(d.path()), "an install was made but its program is gone");
        assert!(!is_broken(&d.path().join("never-installed")));
    }

    fn a(n: &str) -> Asset {
        Asset { name: n.into(), url: format!("https://x/{n}"), size: 1, digest: None }
    }
    fn sample() -> Vec<Asset> {
        ["llama-b9000-bin-win-cuda-12.4-x64.zip", "llama-b9000-bin-win-cuda-13.1-x64.zip", "cudart-llama-bin-win-cuda-12.4-x64.zip", "cudart-llama-bin-win-cuda-13.1-x64.zip",
         "llama-b9000-bin-win-vulkan-x64.zip", "llama-b9000-bin-win-cpu-x64.zip", "llama-b9000-bin-win-cpu-arm64.zip", "llama-b9000-bin-ubuntu-x64.tar.gz"].iter().map(|n| a(n)).collect()
    }

    #[test]
    fn picks_matching_windows_zip_per_backend() {
        let s = sample();
        assert_eq!(pick_windows_assets(&s, Backend::Vulkan).unwrap().0.name, "llama-b9000-bin-win-vulkan-x64.zip");
        assert_eq!(pick_windows_assets(&s, Backend::Cpu).unwrap().0.name, "llama-b9000-bin-win-cpu-x64.zip");
        let (cuda, rt) = pick_windows_assets(&s, Backend::Cuda).unwrap();
        assert!(cuda.name.contains("cuda-12.4"), "prefers the widely compatible 12.x build: {}", cuda.name);
        assert!(rt.unwrap().name.contains("12.4"), "runtime zip matches the CUDA version");
    }

    #[test]
    fn no_match_gives_none_instead_of_a_wrong_download() {
        assert!(pick_windows_assets(&[a("llama-bin-macos-arm64.zip")], Backend::Cuda).is_none());
    }

    #[test]
    fn backend_choice() {
        assert_eq!(choose_backend(true, true), Backend::Cuda);
        assert_eq!(choose_backend(false, true), Backend::Vulkan);
        assert_eq!(choose_backend(false, false), Backend::Cpu);
    }

    #[test]
    fn unzip_extracts_files_and_finds_the_binary() {
        let d = tempfile::tempdir().unwrap();
        let zp = d.path().join("t.zip");
        {
            let f = fs::File::create(&zp).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let o = zip::write::SimpleFileOptions::default();
            w.start_file(if cfg!(windows) { "bin/llama-server.exe" } else { "bin/llama-server" }, o).unwrap();
            w.write_all(b"x").unwrap();
            w.start_file("bin/ggml.dll", o).unwrap();
            w.write_all(b"y").unwrap();
            w.finish().unwrap();
        }
        let out = d.path().join("engine");
        assert_eq!(unzip(&zp, &out).unwrap(), 2);
        assert!(find_server_binary(&out).is_some());
    }

    #[test]
    fn downloads_must_match_githubs_checksum() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x.zip");
        fs::write(&f, b"hello").unwrap();
        // sha256("hello")
        assert!(verify_digest(&f, Some("sha256:2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824")).is_ok());
        assert!(verify_digest(&f, None).is_ok(), "no digest published: size and HTTPS checks only");
        assert!(verify_digest(&f, Some("sha256:00")).is_err());
        assert!(!f.exists(), "a damaged file is deleted");
        let v = serde_json::json!({"assets": [{"name": "a.zip", "browser_download_url": "https://x/a.zip", "size": 3, "digest": "sha256:ab"}]});
        assert_eq!(parse_assets(&v)[0].digest.as_deref(), Some("sha256:ab"));
    }

    #[test]
    fn unzip_refuses_path_traversal() {
        let d = tempfile::tempdir().unwrap();
        let zp = d.path().join("evil.zip");
        {
            let f = fs::File::create(&zp).unwrap();
            let mut w = zip::ZipWriter::new(f);
            w.start_file("../escape.txt", zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(b"x").unwrap();
            w.finish().unwrap();
        }
        assert!(unzip(&zp, &d.path().join("out")).is_err());
        assert!(!d.path().join("escape.txt").exists());
    }
}
