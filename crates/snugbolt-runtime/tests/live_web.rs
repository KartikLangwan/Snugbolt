//! Live network checks. Run on demand: SNUGBOLT_LIVE_WEB=1 cargo test -p snugbolt-runtime --test live_web -- --nocapture
use snugbolt_core::search::SearchProvider;
use snugbolt_runtime::{hf, web};

fn on() -> bool { std::env::var("SNUGBOLT_LIVE_WEB").is_ok() }

#[test]
fn duckduckgo_returns_results() {
    if !on() { return; }
    match web::DuckDuckGo.search("rust programming language", 5) {
        Ok(r) => { eprintln!("DDG results: {}", r.len()); for x in &r { eprintln!("  {} | {}", x.title, x.url); } assert!(!r.is_empty()); }
        Err(e) => eprintln!("DDG error (may be blocked from this network): {e}"),
    }
}

#[test]
fn exa_returns_current_results() {
    if !on() { return; }
    let r = web::ExaHosted.search("latest stable rust version", 4).expect("exa works");
    for x in &r { eprintln!("  EXA: {} | {} | {}", x.title, x.url, x.snippet.chars().take(80).collect::<String>()); }
    assert!(!r.is_empty());
}

#[test]
fn fetch_page_gives_readable_text() {
    if !on() { return; }
    match web::fetch_page_text("https://www.rust-lang.org/", 400) {
        Ok(t) => { eprintln!("PAGE TEXT: {t}"); assert!(t.len() > 50); }
        Err(e) => eprintln!("fetch error: {e}"),
    }
}

#[test]
fn hugging_face_search_and_files() {
    if !on() { return; }
    let m = hf::search("qwen2.5 0.5b instruct", None).expect("search");
    eprintln!("HF models: {:?}", m.iter().take(3).map(|x| &x.id).collect::<Vec<_>>());
    assert!(!m.is_empty());
    let f = hf::files("Qwen/Qwen2.5-0.5B-Instruct-GGUF", None).expect("files");
    eprintln!("HF files: {:?}", f.iter().take(4).map(|x| (&x.name, x.size_bytes / 1_000_000)).collect::<Vec<_>>());
    assert!(f.iter().any(|x| x.name.contains("q4_k_m")));
}

#[test]
fn hugging_face_download_resumes() {
    if !on() { return; }
    use std::sync::atomic::AtomicBool;
    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    // Small file: the repo's .gitattributes is not a gguf, so use the smallest quant of a tiny model.
    let files = hf::files("Qwen/Qwen2.5-0.5B-Instruct-GGUF", None).unwrap();
    let smallest = files.first().unwrap().clone();
    eprintln!("downloading {} ({} MB)", smallest.name, smallest.size_bytes / 1_000_000);
    // Cancel after a little data to leave a .part file, then resume to completion.
    let mut seen = 0u64;
    let c2 = AtomicBool::new(false);
    let r = hf::download("Qwen/Qwen2.5-0.5B-Instruct-GGUF", &smallest.name, None, dir.path(), None, &c2, &mut |p| { seen = p.done; if p.done > 20_000_000 { c2.store(true, std::sync::atomic::Ordering::Relaxed); } });
    eprintln!("first pass: {:?} at {} MB", r.as_ref().err(), seen / 1_000_000);
    let part = dir.path().join(format!("{}.part", smallest.name));
    assert!(part.exists(), "partial file kept for resume");
    let have = part.metadata().unwrap().len();
    let p = hf::download("Qwen/Qwen2.5-0.5B-Instruct-GGUF", &smallest.name, None, dir.path(), None, &cancel, &mut |_| {}).expect("resume completes");
    let size = p.metadata().unwrap().len();
    eprintln!("resumed from {} MB, final {} MB", have / 1_000_000, size / 1_000_000);
    assert_eq!(size, smallest.size_bytes, "final size matches the Hugging Face listing");
}

#[test]
fn recommender_finds_real_files_for_every_candidate() {
    if !on() { return; }
    for c in snugbolt_core::recommend::CANDIDATES {
        let files = hf::files_all(c.repo, None).unwrap_or_else(|e| panic!("{}: {e}", c.repo));
        let core_files: Vec<snugbolt_core::recommend::File> = files.iter().map(|f| snugbolt_core::recommend::File { name: f.name.clone(), size: f.size_bytes }).collect();
        let q = snugbolt_core::recommend::pick_quant(&core_files).unwrap_or_else(|| panic!("{} has no usable GGUF", c.repo));
        eprintln!("  {:<42} -> {} ({} MB)", c.repo, q.name, q.size / 1_000_000);
        if c.role == snugbolt_core::recommend::Role::Vision { assert!(snugbolt_core::recommend::pick_mmproj(&core_files).is_some(), "{} needs a projector", c.repo); }
    }
}
