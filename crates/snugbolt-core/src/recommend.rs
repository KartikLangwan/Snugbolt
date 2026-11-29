//! Picks models for a PC. A small curated list of well-known instruct models (tool-capable, popular
//! GGUF builds); the app looks up the real files on Hugging Face and this module chooses the right
//! quantization and the best fit. Users can always search for anything else.

use crate::fit::{estimate_fit, Fit};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Fast,
    General,
    Quality,
    Code,
    Vision,
}

#[derive(Debug, Clone, Copy)]
pub struct Candidate {
    pub repo: &'static str,
    pub label: &'static str,
    pub role: Role,
    /// Higher = more capable (used to prefer the biggest model that still fits).
    pub rank: u32,
    pub note: &'static str,
}

pub const CANDIDATES: &[Candidate] = &[
    Candidate { repo: "Qwen/Qwen2.5-1.5B-Instruct-GGUF", label: "Qwen2.5 1.5B", role: Role::Fast, rank: 15, note: "Very fast, good for simple chat" },
    Candidate { repo: "bartowski/Llama-3.2-3B-Instruct-GGUF", label: "Llama 3.2 3B", role: Role::General, rank: 30, note: "Balanced and friendly" },
    Candidate { repo: "Qwen/Qwen3-4B-GGUF", label: "Qwen3 4B", role: Role::General, rank: 40, note: "Smart, uses tools well, can think" },
    Candidate { repo: "Qwen/Qwen3-8B-GGUF", label: "Qwen3 8B", role: Role::Quality, rank: 80, note: "Best answers; needs more memory" },
    Candidate { repo: "Qwen/Qwen2.5-Coder-7B-Instruct-GGUF", label: "Qwen2.5 Coder 7B", role: Role::Code, rank: 70, note: "Made for programming" },
    Candidate { repo: "ggml-org/gemma-3-4b-it-GGUF", label: "Gemma 3 4B (images)", role: Role::Vision, rank: 45, note: "Understands pictures" },
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pick {
    pub repo: String,
    pub label: String,
    pub note: String,
    pub role: Role,
    pub file: String,
    pub size_bytes: u64,
    /// Vision projector, downloaded together with the model.
    pub mmproj: Option<File>,
    pub fit: Fit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recommendation {
    pub picks: Vec<Pick>,
    /// `repo` of the pick to highlight as "Recommended".
    pub default_repo: Option<String>,
}

fn is_shard(lower: &str) -> bool {
    lower.contains("-of-") && lower.rsplit('-').nth(2).map(|p| p.chars().all(|c| c.is_ascii_digit())).unwrap_or(false)
}

/// Prefer Q4_K_M (the usual best size/quality balance), then close relatives. Skips projectors and split shards.
pub fn pick_quant(files: &[File]) -> Option<File> {
    let ok = |f: &&File| {
        let l = f.name.to_lowercase();
        l.ends_with(".gguf") && !l.contains("mmproj") && !is_shard(&l)
    };
    for pref in ["q4_k_m", "q4_k_s", "q4_0", "q5_k_m", "q3_k_m", "q4_1", "q8_0"] {
        if let Some(f) = files.iter().filter(ok).find(|f| f.name.to_lowercase().contains(pref)) {
            return Some(f.clone());
        }
    }
    files.iter().filter(ok).min_by_key(|f| f.size).cloned()
}

/// Vision projector: Q8_0 if present (small), else f16.
pub fn pick_mmproj(files: &[File]) -> Option<File> {
    let all: Vec<&File> = files.iter().filter(|f| f.name.to_lowercase().contains("mmproj") && f.name.to_lowercase().ends_with(".gguf")).collect();
    for pref in ["q8_0", "f16", "bf16", "f32"] {
        if let Some(f) = all.iter().find(|f| f.name.to_lowercase().contains(pref)) {
            return Some((*f).clone());
        }
    }
    all.first().map(|f| (*f).clone())
}

pub fn recommend(items: Vec<(Candidate, Vec<File>)>, vram_bytes: u64, ram_bytes: u64) -> Recommendation {
    let mut picks: Vec<(u32, Pick)> = Vec::new();
    for (c, files) in items {
        let Some(q) = pick_quant(&files) else { continue };
        let mmproj = if c.role == Role::Vision { pick_mmproj(&files) } else { None };
        let total = q.size + mmproj.as_ref().map(|m| m.size).unwrap_or(0);
        picks.push((c.rank, Pick { repo: c.repo.into(), label: c.label.into(), note: c.note.into(), role: c.role, file: q.name, size_bytes: q.size, mmproj, fit: estimate_fit(total, vram_bytes, ram_bytes) }));
    }
    // Default: the most capable General model that fits the GPU, else the best that is Tight, else the smallest that works.
    // A model that runs partly or fully on the CPU must leave at least half of the RAM free for the system.
    let cpu_safe = |p: &Pick| p.size_bytes + p.mmproj.as_ref().map(|m| m.size).unwrap_or(0) + 700 * 1024 * 1024 <= ram_bytes / 2;
    let best = |want: Fit| {
        picks
            .iter()
            .filter(|(_, p)| p.role == Role::General && p.fit == want && (want != Fit::Partial || cpu_safe(p)))
            .max_by_key(|(r, _)| *r)
            .map(|(_, p)| p.repo.clone())
    };
    let default_repo = best(Fit::Gpu)
        .or_else(|| best(Fit::Tight))
        .or_else(|| best(Fit::Partial))
        .or_else(|| picks.iter().filter(|(_, p)| p.fit != Fit::TooBig).min_by_key(|(_, p)| p.size_bytes).map(|(_, p)| p.repo.clone()));
    let order = |r: Role| match r { Role::Fast => 0, Role::General => 1, Role::Quality => 2, Role::Code => 3, Role::Vision => 4 };
    picks.sort_by_key(|(rank, p)| (order(p.role), std::cmp::Reverse(*rank)));
    Recommendation { picks: picks.into_iter().map(|(_, p)| p).collect(), default_repo }
}

#[cfg(test)]
mod tests {
    use super::*;
    const GB: u64 = 1024 * 1024 * 1024;

    fn f(n: &str, mb: u64) -> File {
        File { name: n.into(), size: mb * 1_000_000 }
    }
    fn catalog() -> Vec<(Candidate, Vec<File>)> {
        let by = |repo: &str| *CANDIDATES.iter().find(|c| c.repo == repo).unwrap();
        vec![
            (by("Qwen/Qwen2.5-1.5B-Instruct-GGUF"), vec![f("qwen2.5-1.5b-instruct-q8_0.gguf", 1895), f("qwen2.5-1.5b-instruct-q4_k_m.gguf", 1117)]),
            (by("bartowski/Llama-3.2-3B-Instruct-GGUF"), vec![f("Llama-3.2-3B-Instruct-Q4_K_M.gguf", 2019), f("Llama-3.2-3B-Instruct-f16.gguf", 6434)]),
            (by("Qwen/Qwen3-4B-GGUF"), vec![f("Qwen3-4B-Q8_0.gguf", 4280), f("Qwen3-4B-Q4_K_M.gguf", 2497)]),
            (by("Qwen/Qwen3-8B-GGUF"), vec![f("Qwen3-8B-Q4_K_M.gguf", 5028), f("Qwen3-8B-Q8_0.gguf", 8710)]),
            (by("Qwen/Qwen2.5-Coder-7B-Instruct-GGUF"), vec![f("qwen2.5-coder-7b-instruct-q4_k_m-00001-of-00002.gguf", 3993), f("qwen2.5-coder-7b-instruct-q4_k_m.gguf", 4683)]),
            (by("ggml-org/gemma-3-4b-it-GGUF"), vec![f("mmproj-model-f16.gguf", 851), f("gemma-3-4b-it-Q4_K_M.gguf", 2490), f("gemma-3-4b-it-f16.gguf", 7767)]),
        ]
    }

    #[test]
    fn picks_q4_k_m_and_ignores_shards_and_projectors() {
        let files = vec![f("m-q8_0.gguf", 800), f("m-q4_k_m-00001-of-00002.gguf", 300), f("mmproj-f16.gguf", 100), f("m-q4_k_m.gguf", 500)];
        assert_eq!(pick_quant(&files).unwrap().name, "m-q4_k_m.gguf");
        assert_eq!(pick_quant(&[f("a-q8_0.gguf", 5), f("b-q3_k_m.gguf", 3)]).unwrap().name, "b-q3_k_m.gguf");
        assert_eq!(pick_quant(&[f("odd-name.gguf", 9), f("odder.gguf", 4)]).unwrap().name, "odder.gguf", "falls back to the smallest");
        assert!(pick_quant(&[f("mmproj-f16.gguf", 1)]).is_none());
    }

    #[test]
    fn picks_the_small_vision_projector() {
        let files = vec![f("mmproj-x-f16.gguf", 190), f("mmproj-x-Q8_0.gguf", 104), f("model.gguf", 175)];
        assert_eq!(pick_mmproj(&files).unwrap().name, "mmproj-x-Q8_0.gguf");
        assert!(pick_mmproj(&[f("model.gguf", 1)]).is_none());
    }

    #[test]
    fn six_gb_gpu_gets_the_four_billion_model_as_the_default() {
        let r = recommend(catalog(), 6 * GB, 16 * GB);
        assert_eq!(r.default_repo.as_deref(), Some("Qwen/Qwen3-4B-GGUF"));
        let by = |repo: &str| r.picks.iter().find(|p| p.repo == repo).unwrap();
        assert_eq!(by("Qwen/Qwen3-4B-GGUF").fit, Fit::Gpu);
        assert_eq!(by("Qwen/Qwen3-4B-GGUF").file, "Qwen3-4B-Q4_K_M.gguf");
        assert_eq!(by("Qwen/Qwen3-8B-GGUF").fit, Fit::Tight, "8B just fits a 6 GB card, with little room to spare");
        assert_eq!(by("ggml-org/gemma-3-4b-it-GGUF").mmproj.as_ref().unwrap().name, "mmproj-model-f16.gguf");
        assert_eq!(r.picks[0].role, Role::Fast, "fast option is listed first");
    }

    #[test]
    fn big_gpu_prefers_the_most_capable_general_model_and_small_pc_the_smallest() {
        let big = recommend(catalog(), 24 * GB, 64 * GB);
        assert_eq!(big.default_repo.as_deref(), Some("Qwen/Qwen3-4B-GGUF"), "General role: the 4B is the biggest General candidate");
        let tiny = recommend(catalog(), 0, 4 * GB);
        let d = tiny.default_repo.unwrap();
        assert_eq!(d, "Qwen/Qwen2.5-1.5B-Instruct-GGUF", "with 4 GB RAM and no GPU only the smallest model is sensible, got {d}");
    }

    #[test]
    fn nothing_when_no_files_are_found() {
        let items = vec![(CANDIDATES[0], vec![])];
        let r = recommend(items, 6 * GB, 16 * GB);
        assert!(r.picks.is_empty() && r.default_repo.is_none());
    }
}
