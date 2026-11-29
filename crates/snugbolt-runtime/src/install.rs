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
        .filter(|a| a.name.to_lowercase().contains(keyword))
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

pub fn latest_release() -> Result<(String, Vec<Asset>), String> {
    crate::netlog::record("Engine update check", "https://api.github.com/repos/ggml-org/llama.cpp/releases/latest");
    let v: serde_json::Value = crate::http()
        .get("https://api.github.com/repos/ggml-org/llama.cpp/releases/latest")
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("could not check llama.cpp releases: {e}"))?
        .into_json()
        .map_err(|e| e.to_string())?;
    let tag = v.get("tag_name").and_then(|t| t.as_str()).unwrap_or("unknown").to_string();
    let assets = v
        .get("assets")
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter_map(|x| Some(Asset { name: x.get("name")?.as_str()?.to_string(), url: x.get("browser_download_url")?.as_str()?.to_string(), size: x.get("size")?.as_u64()? })).collect())
        .unwrap_or_default();
    Ok((tag, assets))
}

pub fn download_to(url: &str, dest: &Path, cancel: &AtomicBool, on_progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
    crate::netlog::record("Engine download", url);
    let resp = crate::http().get(url).call().map_err(|e| format!("download failed: {e}"))?;
    let total: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut out = fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut r = resp.into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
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
    Ok(())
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
pub fn find_server_binary(dir: &Path) -> Option<PathBuf> {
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

    fn a(n: &str) -> Asset {
        Asset { name: n.into(), url: format!("https://x/{n}"), size: 1 }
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
