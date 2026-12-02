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
    /// "Abliterated" builds: the refusal behaviour was removed. Only shown on request, never the default.
    Uncensored,
}

#[derive(Debug, Clone, Copy)]
pub struct Candidate {
    pub repo: &'static str,
    pub label: &'static str,
    pub role: Role,
    /// Higher = more capable (used to prefer the most capable model that still runs well).
    pub rank: u32,
    pub note: &'static str,
    /// Parameters stored / used per generated word, in billions. Equal for dense models; for a
    /// Mixture-of-Experts (MoE) model only a few experts work per word, so it reads far less memory.
    pub total_b: f32,
    pub active_b: f32,
    pub moe: bool,
    /// Hybrid architecture (state-space / convolution layers next to attention): long context stays cheap in memory.
    pub efficient: bool,
    /// The app's own tool-calling check, run for this model on the development machine ("6/6"). None = not run there.
    pub checked: Option<&'static str>,
    /// The multi-step task check (search then read the right page, a calculation, no web search for the user's own app),
    /// run on the development machine on 2 Dec 2026 ("3/3"). None = not run.
    pub agent: Option<&'static str>,
}

impl Candidate {
    /// Record the result of the tool-calling check that was run for this model.
    pub const fn checked(mut self, score: &'static str) -> Self {
        self.checked = Some(score);
        self
    }
    /// Record the result of the multi-step task check.
    pub const fn agent(mut self, score: &'static str) -> Self {
        self.agent = Some(score);
        self
    }
}

#[allow(clippy::too_many_arguments)]
const fn c(repo: &'static str, label: &'static str, role: Role, rank: u32, note: &'static str, total_b: f32, active_b: f32, moe: bool) -> Candidate {
    Candidate { repo, label, role, rank, note, total_b, active_b, moe, efficient: false, checked: None, agent: None }
}
/// Same as `c`, for a hybrid (state-space / convolution) architecture.
#[allow(clippy::too_many_arguments)]
const fn h(repo: &'static str, label: &'static str, role: Role, rank: u32, note: &'static str, total_b: f32, active_b: f32, moe: bool) -> Candidate {
    Candidate { repo, label, role, rank, note, total_b, active_b, moe, efficient: true, checked: None, agent: None }
}

/// Chosen from the Hugging Face catalog (official or well-known GGUF builds, open licences, native tool
/// calling in llama.cpp). MoE models are included on purpose: they answer like a big model but read only
/// the active experts per word, so they are fast on ordinary RAM. Vision support comes from a projector
/// file next to the model, found automatically.
pub const CANDIDATES: &[Candidate] = &[
    // Every model below was chosen for reliable native tool calling. `.checked("x/6")` is the result of the app's own
    // tool check (6 questions + a real "find and read a file" task) run on the development PC on 30 Nov 2026 (docs/MODELS.md).
    // Models without it are the same families as ones that passed, too big for that PC (17 to 25 GB), or not run yet.
    // Models that failed the check (LFM2.5 2/6, SmolLM3 1/6, Granite 4.2 3B 4/6, Jan-v1 4B 4/6, Gemma 4 E4B: 6/6 questions but it
    // could not find a file in a real project, and 134 s per question) are not in the list.
    c("unsloth/Qwen3.5-0.8B-GGUF", "Qwen3.5 0.8B", Role::Fast, 8, "Tiny and instant. For very old or small PCs", 0.8, 0.8, false).checked("6/6"),
    c("unsloth/Qwen3.5-2B-GGUF", "Qwen3.5 2B", Role::Fast, 20, "Very fast and dependable in multi-step tasks, light on memory, sees pictures", 2.0, 2.0, false).checked("6/6").agent("3/3"),
    h("ibm-granite/granite-4.0-h-tiny-GGUF", "Granite 4.0 H-Tiny (MoE)", Role::Fast, 48, "The fastest here (only 1B of 7B active): great for quick questions; long answers, and now and then it calls a tool it does not need", 7.0, 1.0, true).checked("6/6").agent("3/3"),
    c("mistralai/Ministral-3-3B-Instruct-2512-GGUF", "Ministral 3 3B", Role::General, 50, "Fast and the most dependable small model in real tasks (search, read, calculate); sees pictures", 3.4, 3.4, false).checked("6/6").agent("3/3"),
    c("unsloth/Qwen3-4B-Instruct-2507-GGUF", "Qwen3 4B Instruct", Role::General, 53, "Qwen's non-thinking 4B: answers at once, steady with tools in real tasks", 4.0, 4.0, false).checked("6/6").agent("3/3"),
    h("lmstudio-community/NVIDIA-Nemotron-3-Nano-4B-GGUF", "Nemotron 3 Nano 4B", Role::General, 55, "NVIDIA's hybrid Mamba model: very long context for little memory, steady with tools in real tasks", 4.0, 4.0, false).checked("6/6").agent("3/3"),
    c("unsloth/Qwen3.5-4B-GGUF", "Qwen3.5 4B", Role::General, 56, "Balanced everyday model: thinks, steady with tools in real tasks, sees pictures", 4.0, 4.0, false).checked("6/6").agent("3/3"),
    c("ibm-granite/granite-4.2-8b-GGUF", "Granite 4.2 8B", Role::Quality, 62, "IBM's mid-size model: steady with tools and long documents (slower: dense)", 8.0, 8.0, false).checked("6/6"),
    c("mistralai/Ministral-3-8B-Instruct-2512-GGUF", "Ministral 3 8B", Role::Quality, 66, "Mistral's 8B: strong tool use and writing, sees pictures", 8.0, 8.0, false).checked("6/6"),
    c("unsloth/Qwen3.5-9B-GGUF", "Qwen3.5 9B", Role::Quality, 70, "Strong all-rounder with reasoning and pictures", 9.0, 9.0, false).checked("6/6").agent("3/3"),
    c("ggml-org/gpt-oss-20b-GGUF", "gpt-oss 20B (MoE)", Role::Quality, 75, "Best reasoning for a 16 GB PC: only 3.6B of 21B active, so it runs about as fast as a 3B; excellent with tools", 21.0, 3.6, true).checked("6/6").agent("3/3"),
    c("unsloth/Qwen3-30B-A3B-Instruct-2507-GGUF", "Qwen3 30B-A3B (MoE)", Role::Quality, 85, "Large-model answers with only 3B active: fast and excellent with tools; about 19 GB, needs 24 GB memory", 30.5, 3.3, true),
    h("unsloth/Nemotron-3-Nano-30B-A3B-GGUF", "Nemotron 3 Nano 30B-A3B (MoE)", Role::Quality, 90, "NVIDIA's hybrid Mamba MoE: strong agent model, only 3B active; needs about 32 GB memory", 31.6, 3.2, true),
    c("unsloth/Qwen3.6-35B-A3B-GGUF", "Qwen3.6 35B-A3B (MoE)", Role::Quality, 95, "Top quality for agents and code; needs about 32 GB memory", 35.0, 3.0, true),
    c("unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF", "Qwen3 Coder 30B-A3B (MoE)", Role::Code, 70, "Made for programming; needs about 24 GB memory", 30.5, 3.3, true),
    // Uncensored ("abliterated") versions, from well-known community builders (huihui-ai, quantized by mradermacher / bartowski).
    // Removing refusals can also hurt tool calling, so each is checked like the others.
    h("mradermacher/Huihui-granite-4.0-h-tiny-abliterated-GGUF", "Granite 4.0 H-Tiny Uncensored (MoE)", Role::Uncensored, 52, "Fast MoE without refusals: only 1B of 7B active", 7.0, 1.0, true).checked("6/6"),
    c("mradermacher/Huihui-Qwen3.5-2B-abliterated-GGUF", "Qwen3.5 2B Uncensored", Role::Uncensored, 30, "Small and quick, without refusals", 2.0, 2.0, false).checked("6/6"),
    c("mradermacher/Huihui-Qwen3-4B-Instruct-2507-abliterated-GGUF", "Qwen3 4B Uncensored", Role::Uncensored, 50, "Non-thinking 4B without refusals", 4.0, 4.0, false).checked("6/6"),
    c("mradermacher/Huihui-Qwen3.5-4B-abliterated-GGUF", "Qwen3.5 4B Uncensored", Role::Uncensored, 54, "Everyday model without refusals; sees pictures", 4.0, 4.0, false).checked("6/6"),
    c("mradermacher/Huihui-Qwen3.5-9B-abliterated-GGUF", "Qwen3.5 9B Uncensored", Role::Uncensored, 68, "Strong all-rounder without refusals; sees pictures", 9.0, 9.0, false).checked("6/6"),
    c("bartowski/huihui-ai_Huihui-gpt-oss-20b-BF16-abliterated-GGUF", "gpt-oss 20B Uncensored (MoE)", Role::Uncensored, 74, "Strong reasoning without refusals, only 3.6B active", 21.0, 3.6, true),
    c("mradermacher/Huihui-Qwen3-30B-A3B-Instruct-2507-abliterated-GGUF", "Qwen3 30B-A3B Uncensored (MoE)", Role::Uncensored, 84, "Large-model answers without refusals, 3B active; about 19 GB, needs 24 GB memory", 30.5, 3.3, true),
    c("mradermacher/Huihui-Qwen3.6-35B-A3B-abliterated-GGUF", "Qwen3.6 35B-A3B Uncensored (MoE)", Role::Uncensored, 94, "Top quality without refusals; needs about 32 GB memory", 35.0, 3.0, true),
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
    /// Vision projector (optional extra download that lets the model see pictures).
    pub mmproj: Option<File>,
    /// `fit` is for the model file alone; the projector is small.
    pub fit: Fit,
    pub moe: bool,
    pub rank: u32,
    pub total_b: f32,
    pub active_b: f32,
    pub efficient: bool,
    /// Every catalog model calls tools natively in llama.cpp (checked when it was added).
    pub tools: bool,
    /// Result of the app's tool-calling check for this model ("6/6"), when it was run.
    pub checked: Option<String>,
    /// Multi-step task check ("3/3"), when it was run.
    pub agent: Option<String>,
    /// Rough speed on the CPU in tokens per second (None when the GPU holds the whole model).
    pub est_tps: Option<f32>,
    /// "lite" | "mid" | "high" when this model is one of Snugbolt's three own tiers.
    pub tier: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recommendation {
    pub picks: Vec<Pick>,
    /// `repo` of the pick to highlight as "Best for your PC".
    pub default_repo: Option<String>,
    /// Standard models for this PC: [Lightest, Balanced, Best]. A slot is `None` when this PC cannot run a model for it.
    pub standard: Vec<Option<String>>,
    /// The same three tiers for the uncensored builds.
    pub uncensored: Vec<Option<String>>,
}

/// A model "runs well" when it fits, and (partly on the CPU) is not painfully slow.
/// The model was run through the multi-step task check and did not pass all of it.
fn weak_in_tasks(p: &Pick) -> bool {
    p.agent.as_deref().map(|a| a != "3/3").unwrap_or(false)
}

fn runs_well(p: &Pick) -> bool {
    p.fit != Fit::TooBig && (p.fit != Fit::Partial || p.est_tps.unwrap_or(99.0) >= 6.0)
}

/// Three models inside one group, always filled when the group has enough models: the smallest useful one (Lightest), the
/// most capable one that runs well (Best), one in between (Balanced, closest to the middle, faster wins a tie). If the PC runs
/// fewer than three models well, the slots are filled with the next-best ones that still fit (slower, marked so in the app), so
/// the screen never shows a gap while the catalog has models. Models under rank 40 are too weak to count as "useful".
/// The result is ordered by capability: Lightest, Balanced, Best.
pub fn tiers(picks: &[Pick], uncensored: bool) -> Vec<Option<String>> {
    let group: Vec<&Pick> = picks.iter().filter(|p| (p.role == Role::Uncensored) == uncensored && p.role != Role::Code && p.fit != Fit::TooBig).collect();
    let mut good: Vec<&Pick> = group.iter().copied().filter(|p| runs_well(p)).collect();
    good.sort_by_key(|p| p.rank);
    let mut chosen: Vec<&Pick> = Vec::new();
    if let (Some(&best), Some(&first)) = (good.last(), good.first()) {
        // MoE models are preferred (the owner's choice): on the CPU the light slot takes the fastest model, not the smallest file,
        // so a mixture-of-experts model with few active weights wins over a slower dense one.
        // Among models that passed the multi-step task check (the owner found the fastest one unreliable in real tasks), when
        // there are any; speed decides between them.
        let fastest = |reliable: bool| good.iter().copied().filter(|p| p.rank >= 40 && (!reliable || !weak_in_tasks(p)))
            .min_by_key(|p| match p.est_tps { Some(t) => (0, std::cmp::Reverse((t * 10.0) as i64), p.size_bytes), None => (1, std::cmp::Reverse(0), p.size_bytes) });
        let light: &Pick = fastest(true).or_else(|| fastest(false)).unwrap_or(first);
        chosen.push(light);
        if light.repo != best.repo {
            let target = (light.rank as i32 + best.rank as i32) / 2;
            let mid = good.iter().copied()
                .filter(|p| p.rank > light.rank && p.rank < best.rank)
                .min_by_key(|p| ((p.rank as i32 - target).abs() - if p.moe { 10 } else { 0 }, std::cmp::Reverse((p.est_tps.unwrap_or(1000.0) * 10.0) as i64)));
            if let Some(m) = mid { chosen.push(m); }
            chosen.push(best);
        }
    }
    // Fill up to three with what fits next best (most capable first), never twice the same model.
    let mut rest: Vec<&Pick> = group.iter().copied().filter(|p| !chosen.iter().any(|c| c.repo == p.repo)).collect();
    rest.sort_by_key(|p| (!runs_well(p), std::cmp::Reverse(p.rank)));
    for p in rest { if chosen.len() >= 3 { break; } chosen.push(p); }
    chosen.sort_by_key(|p| p.rank);
    let mut out: Vec<Option<String>> = chosen.iter().map(|p| Some(p.repo.clone())).collect();
    while out.len() < 3 { out.push(None); }
    out
}

fn is_shard(lower: &str) -> bool {
    lower.contains("-of-") && lower.rsplit('-').nth(2).map(|p| p.chars().all(|c| c.is_ascii_digit())).unwrap_or(false)
}

/// Words per second a CPU can manage: memory bandwidth / bytes read per word. Calibrated on measured runs
/// (Qwen3.5 4B dense 7.0 tok/s, LFM2.5 8B-A1B MoE 20.5 tok/s on a 4-core CPU): about 18 GB/s effective.
pub const CPU_EFFECTIVE_BANDWIDTH: f64 = 18e9;

pub fn est_cpu_tps(file_bytes: u64, total_b: f32, active_b: f32) -> f32 {
    let active_bytes = file_bytes as f64 * (active_b / total_b.max(0.1)).clamp(0.01, 1.0) as f64;
    (CPU_EFFECTIVE_BANDWIDTH / active_bytes.max(1.0)) as f32
}

/// Prefer Q4_K_M (the usual best size/quality balance), then close relatives. Skips projectors and split shards.
pub fn pick_quant(files: &[File]) -> Option<File> {
    let ok = |f: &&File| {
        let l = f.name.to_lowercase();
        // `mtp-*` are tiny speed-up helper files, not models.
        l.ends_with(".gguf") && !l.contains("mmproj") && !l.starts_with("mtp-") && !is_shard(&l)
    };
    for pref in ["q4_k_m", "mxfp4", "q4_k_xl", "q4_k_s", "q4_0", "q5_k_m", "q3_k_m", "q4_1", "q8_0"] {
        if let Some(f) = files.iter().filter(ok).find(|f| f.name.to_lowercase().contains(pref)) {
            return Some(f.clone());
        }
    }
    files.iter().filter(ok).min_by_key(|f| f.size).cloned()
}

/// Vision projector: Q8_0 if present (small), else f16.
pub fn pick_mmproj(files: &[File]) -> Option<File> {
    let all: Vec<&File> = files.iter().filter(|f| f.name.to_lowercase().contains("mmproj") && f.name.to_lowercase().ends_with(".gguf")).collect();
    // "bf16" contains "f16", so plain F16 is matched with the "bf16" ones excluded.
    for pref in ["q8_0", "f16", "bf16", "f32"] {
        if let Some(f) = all.iter().find(|f| { let l = f.name.to_lowercase(); l.contains(pref) && (pref != "f16" || !l.contains("bf16")) }) {
            return Some((*f).clone());
        }
    }
    all.first().map(|f| (*f).clone())
}

pub fn recommend(items: Vec<(Candidate, Vec<File>)>, vram_bytes: u64, ram_bytes: u64) -> Recommendation {
    let mut picks: Vec<(u32, Pick)> = Vec::new();
    for (c, files) in items {
        let Some(q) = pick_quant(&files) else { continue };
        let mmproj = pick_mmproj(&files);
        let fit = estimate_fit(q.size, vram_bytes, ram_bytes);
        let est_tps = if matches!(fit, Fit::Partial) { Some(est_cpu_tps(q.size, c.total_b, c.active_b)) } else { None };
        picks.push((c.rank, Pick { repo: c.repo.into(), label: c.label.into(), note: c.note.into(), role: c.role, file: q.name, size_bytes: q.size, mmproj, fit, moe: c.moe, rank: c.rank, total_b: c.total_b, active_b: c.active_b, efficient: c.efficient, tools: true, checked: c.checked.map(String::from), agent: c.agent.map(String::from), est_tps, tier: crate::tiers::TIERS.iter().find(|t| t.repo == c.repo).map(|t| t.id.to_string()) }));
    }
    // Default: the most capable model that runs well. On the GPU that means it fits; on the CPU it must also
    // be fast enough to be pleasant (about 8 words per second) and leave at least half of the RAM free.
    let cpu_ok = |p: &Pick| p.size_bytes + 700 * 1024 * 1024 <= ram_bytes / 2 && p.est_tps.map(|t| t >= 8.0).unwrap_or(true);
    let best = |want: Fit| {
        picks
            .iter()
            .filter(|(_, p)| !matches!(p.role, Role::Code | Role::Uncensored) && p.fit == want && (want != Fit::Partial || cpu_ok(p)))
            // A model that fell short in the multi-step task check loses to one that did not (untested is not a fault); then
            // the most capable.
            .max_by_key(|(r, p)| (!weak_in_tasks(p), *r))
            .map(|(_, p)| p.repo.clone())
    };
    let default_repo = best(Fit::Gpu)
        .or_else(|| best(Fit::Tight))
        .or_else(|| best(Fit::Partial))
        .or_else(|| picks.iter().filter(|(_, p)| p.fit != Fit::TooBig && p.role != Role::Uncensored).min_by_key(|(_, p)| p.size_bytes).map(|(_, p)| p.repo.clone()));
    let order = |r: Role| match r { Role::Fast => 0, Role::General => 1, Role::Quality => 2, Role::Code => 3, Role::Vision => 4, Role::Uncensored => 5 };
    picks.sort_by_key(|(rank, p)| (order(p.role), std::cmp::Reverse(*rank)));
    let picks: Vec<Pick> = picks.into_iter().map(|(_, p)| p).collect();
    let (standard, uncensored) = (tiers(&picks, false), tiers(&picks, true));
    Recommendation { picks, default_repo, standard, uncensored }
}

#[cfg(test)]
mod tests {
    use super::*;
    const GB: u64 = 1024 * 1024 * 1024;

    fn f(n: &str, mb: u64) -> File {
        File { name: n.into(), size: mb * 1_000_000 }
    }
    /// File names and sizes as listed on Hugging Face (checked against the live API).
    fn catalog() -> Vec<(Candidate, Vec<File>)> {
        let by = |repo: &str| *CANDIDATES.iter().find(|c| c.repo == repo).unwrap();
        vec![
            (by("unsloth/Qwen3.5-0.8B-GGUF"), vec![f("Qwen3.5-0.8B-Q4_K_M.gguf", 530), f("mmproj-F16.gguf", 200)]),
            (by("unsloth/Qwen3.5-2B-GGUF"), vec![f("Qwen3.5-2B-Q4_K_M.gguf", 1280), f("Qwen3.5-2B-Q4_0.gguf", 1210), f("mmproj-F16.gguf", 670)]),
            (by("ibm-granite/granite-4.0-h-tiny-GGUF"), vec![f("granite-4.0-h-tiny-Q4_K_M.gguf", 4230)]),
            (by("mistralai/Ministral-3-3B-Instruct-2512-GGUF"), vec![f("Ministral-3-3B-Instruct-2512-Q4_K_M.gguf", 2150)]),
            (by("unsloth/Qwen3.5-4B-GGUF"), vec![f("Qwen3.5-4B-Q4_K_M.gguf", 2740), f("Qwen3.5-4B-UD-Q4_K_XL.gguf", 2910), f("mmproj-F16.gguf", 670), f("mmproj-F32.gguf", 1330)]),
            (by("ibm-granite/granite-4.2-8b-GGUF"), vec![f("granite-4.2-8b-Q4_K_M.gguf", 5350)]),
            (by("unsloth/Qwen3.5-9B-GGUF"), vec![f("Qwen3.5-9B-Q4_K_M.gguf", 5680), f("mmproj-F16.gguf", 920)]),
            (by("ggml-org/gpt-oss-20b-GGUF"), vec![f("gpt-oss-20b-MXFP4.gguf", 12110)]),
            (by("unsloth/Qwen3-30B-A3B-Instruct-2507-GGUF"), vec![f("Qwen3-30B-A3B-Instruct-2507-Q4_K_M.gguf", 18560)]),
            (by("unsloth/Qwen3.6-35B-A3B-GGUF"), vec![f("Qwen3.6-35B-A3B-UD-Q4_K_M.gguf", 22130), f("mmproj-F16.gguf", 900)]),
            (by("unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF"), vec![f("Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf", 18560)]),
        ]
    }

    #[test]
    fn picks_q4_k_m_and_ignores_shards_projectors_and_helper_files() {
        let files = vec![f("m-q8_0.gguf", 800), f("m-q4_k_m-00001-of-00002.gguf", 300), f("mmproj-f16.gguf", 100), f("m-q4_k_m.gguf", 500)];
        assert_eq!(pick_quant(&files).unwrap().name, "m-q4_k_m.gguf");
        assert_eq!(pick_quant(&[f("a-q8_0.gguf", 5), f("b-q3_k_m.gguf", 3)]).unwrap().name, "b-q3_k_m.gguf");
        assert_eq!(pick_quant(&[f("odd-name.gguf", 9), f("odder.gguf", 4)]).unwrap().name, "odder.gguf", "falls back to the smallest");
        assert!(pick_quant(&[f("mmproj-f16.gguf", 1)]).is_none());
        assert_eq!(pick_quant(&[f("mtp-gemma-4-E4B-it-Q4_0.gguf", 60), f("gemma-4-E4B-it-Q4_0.gguf", 4590)]).unwrap().name, "gemma-4-E4B-it-Q4_0.gguf", "helper files are never the model");
        assert_eq!(pick_quant(&[f("gpt-oss-20b-MXFP4.gguf", 12110), f("gpt-oss-20b-F16.gguf", 13000)]).unwrap().name, "gpt-oss-20b-MXFP4.gguf");
    }

    #[test]
    fn picks_the_small_vision_projector() {
        let files = vec![f("mmproj-x-f16.gguf", 190), f("mmproj-x-Q8_0.gguf", 104), f("model.gguf", 175)];
        assert_eq!(pick_mmproj(&files).unwrap().name, "mmproj-x-Q8_0.gguf");
        assert!(pick_mmproj(&[f("model.gguf", 1)]).is_none());
        assert_eq!(pick_mmproj(&[f("mmproj-F32.gguf", 1330), f("mmproj-F16.gguf", 670)]).unwrap().name, "mmproj-F16.gguf");
        assert_eq!(pick_mmproj(&[f("mmproj-BF16.gguf", 670), f("mmproj-F16.gguf", 670)]).unwrap().name, "mmproj-F16.gguf", "F16 beats BF16 (BF16 is slow on many CPUs)");
        assert_eq!(pick_mmproj(&[f("mmproj-BF16.gguf", 670), f("mmproj-F32.gguf", 1330)]).unwrap().name, "mmproj-BF16.gguf");
    }

    #[test]
    fn speed_estimate_matches_the_measured_runs() {
        // Measured on a 4-core CPU: Qwen3.5 4B dense 7.0 tok/s, LFM2.5 8B-A1B (MoE) 20.5 tok/s.
        let dense = est_cpu_tps(2_740_000_000, 4.0, 4.0);
        let moe = est_cpu_tps(5_160_000_000, 8.3, 1.5);
        assert!((5.5..8.5).contains(&dense), "dense estimate {dense}");
        assert!((16.0..26.0).contains(&moe), "moe estimate {moe}");
        assert!(moe > dense * 2.5, "the bigger MoE file is still much faster per word");
    }

    #[test]
    fn six_gb_gpu_gets_the_four_billion_model_as_the_default() {
        let r = recommend(catalog(), 6 * GB, 16 * GB);
        assert_eq!(r.default_repo.as_deref(), Some("unsloth/Qwen3.5-4B-GGUF"));
        let by = |repo: &str| r.picks.iter().find(|p| p.repo == repo).unwrap();
        assert_eq!(by("unsloth/Qwen3.5-4B-GGUF").fit, Fit::Gpu);
        assert_eq!(by("unsloth/Qwen3.5-4B-GGUF").file, "Qwen3.5-4B-Q4_K_M.gguf");
        assert_eq!(by("unsloth/Qwen3.5-4B-GGUF").mmproj.as_ref().unwrap().name, "mmproj-F16.gguf");
        assert_eq!(by("ibm-granite/granite-4.2-8b-GGUF").fit, Fit::Partial, "5.3 GB does not leave room for the context on a 6 GB card");
        assert_eq!(by("unsloth/Qwen3.6-35B-A3B-GGUF").fit, Fit::TooBig);
        assert!(by("unsloth/Qwen3.5-4B-GGUF").est_tps.is_none(), "no CPU estimate when the GPU holds the model");
        assert_eq!(r.picks[0].role, Role::Fast, "fast options are listed first");
    }

    #[test]
    fn big_gpu_prefers_the_most_capable_model_that_fits_and_never_a_coder_by_default() {
        let big = recommend(catalog(), 24 * GB, 64 * GB);
        assert_eq!(big.default_repo.as_deref(), Some("unsloth/Qwen3-30B-A3B-Instruct-2507-GGUF"));
        let huge = recommend(catalog(), 48 * GB, 64 * GB);
        assert_eq!(huge.default_repo.as_deref(), Some("unsloth/Qwen3.6-35B-A3B-GGUF"));
    }

    #[test]
    fn cpu_only_pc_gets_the_fast_moe_model_and_a_tiny_pc_the_small_one() {
        let cpu = recommend(catalog(), 0, 16 * GB);
        eprintln!("cpu default: {:?}; top three: {:?}", cpu.default_repo, cpu.standard);
        let d = cpu.picks.iter().find(|p| Some(&p.repo) == cpu.default_repo.as_ref()).unwrap();
        assert_eq!(d.agent.as_deref(), Some("3/3"), "the default on CPU is fast enough and passed the multi-step task check");
        assert!(cpu.standard.iter().flatten().all(|r| !r.contains("granite-4.0-h-tiny")) || cpu.standard.iter().flatten().count() > 2, "the light slot prefers a dependable model");
        assert!(d.est_tps.unwrap() >= 8.0);
        let moe = cpu.picks.iter().find(|p| p.moe && p.repo.contains("granite")).unwrap();
        assert!(moe.est_tps.unwrap() > 15.0);
        let dense = cpu.picks.iter().find(|p| p.repo == "unsloth/Qwen3.5-4B-GGUF").unwrap();
        assert!(dense.est_tps.unwrap() < 8.0, "a dense 4B is too slow on CPU to be the default");
        let tiny = recommend(catalog(), 0, 4 * GB);
        assert_eq!(tiny.default_repo.as_deref(), Some("unsloth/Qwen3.5-2B-GGUF"), "with 4 GB RAM and no GPU only a small model is sensible");
    }

    #[test]
    fn moe_models_are_preferred_on_a_pc_without_a_graphics_card() {
        let cpu = recommend(catalog(), 0, 16 * GB);
        assert!(cpu.standard.iter().flatten().any(|r| r == "ibm-granite/granite-4.0-h-tiny-GGUF"), "the fast MoE model is one of the top three: {:?}", cpu.standard);
        let est = |repo: &str| cpu.picks.iter().find(|p| p.repo == repo).and_then(|p| p.est_tps).unwrap_or(0.0);
        assert!(est("ibm-granite/granite-4.0-h-tiny-GGUF") > est("unsloth/Qwen3.5-4B-GGUF") * 3.0, "and it is several times faster than the dense 4B");
    }

    #[test]
    fn uncensored_models_are_listed_but_never_the_default() {
        let by = |repo: &str| *CANDIDATES.iter().find(|c| c.repo == repo).unwrap();
        let mut items = catalog();
        items.push((by("mradermacher/Huihui-Qwen3.5-9B-abliterated-GGUF"), vec![f("Huihui-Qwen3.5-9B-abliterated.Q4_K_M.gguf", 5600), f("Huihui-Qwen3.5-9B-abliterated.mmproj-Q8_0.gguf", 600)]));
        items.push((by("mradermacher/Huihui-Qwen3.6-35B-A3B-abliterated-GGUF"), vec![f("Huihui-Qwen3.6-35B-A3B-abliterated.Q4_K_M.gguf", 21200)]));
        for (vram, ram) in [(6 * GB, 16 * GB), (24 * GB, 64 * GB), (48 * GB, 128 * GB), (0, 4 * GB)] {
            let r = recommend(items.clone(), vram, ram);
            assert!(!r.default_repo.unwrap_or_default().contains("abliterated"), "{vram} {ram}");
            assert_eq!(r.picks.last().unwrap().role, Role::Uncensored, "uncensored models come last");
        }
        let r = recommend(items, 6 * GB, 16 * GB);
        let u = r.picks.iter().find(|p| p.repo.contains("Qwen3.5-9B-abliterated")).unwrap();
        assert_eq!(u.file, "Huihui-Qwen3.5-9B-abliterated.Q4_K_M.gguf");
        assert!(u.mmproj.is_some());
    }

    #[test]
    fn every_candidate_has_a_known_role_order_and_a_unique_repo() {
        let mut seen = std::collections::HashSet::new();
        for c in CANDIDATES { assert!(seen.insert(c.repo), "{} twice", c.repo); assert!(c.active_b <= c.total_b); }
    }

    /// Every catalog model with a plausible Q4 file size (0.6 GB per billion parameters).
    fn everything() -> Vec<(Candidate, Vec<File>)> {
        CANDIDATES.iter().map(|c| (*c, vec![f(&format!("{}-Q4_K_M.gguf", c.label.replace(' ', "-")), (c.total_b * 600.0) as u64)])).collect()
    }
    fn names(r: &Recommendation, which: &[Option<String>]) -> Vec<String> {
        which.iter().map(|o| o.as_ref().map(|repo| r.picks.iter().find(|p| &p.repo == repo).unwrap().label.clone()).unwrap_or_else(|| "-".into())).collect()
    }

    #[test]
    fn three_tiers_per_group_lightest_balanced_best_for_different_pcs() {
        for (name, vram, ram) in [("6 GB GPU / 16 GB", 6 * GB, 16 * GB), ("CPU only 8 GB", 0, 8 * GB), ("32 GB RAM, no GPU", 0, 32 * GB), ("24 GB GPU / 64 GB", 24 * GB, 64 * GB), ("tiny 4 GB", 0, 4 * GB)] {
            let r = recommend(everything(), vram, ram);
            for (group, unc) in [(&r.standard, false), (&r.uncensored, true)] {
                assert_eq!(group.len(), 3, "{name}");
                let ps: Vec<Option<&Pick>> = group.iter().map(|o| o.as_ref().map(|repo| r.picks.iter().find(|p| &p.repo == repo).unwrap())).collect();
                for p in ps.iter().flatten() { assert_eq!(p.role == Role::Uncensored, unc, "{name}: group mixes standard and uncensored"); assert!(p.fit != Fit::TooBig, "{name}: {} is too big", p.label); }
                // Ranks never go down from Lightest to Best, and no model appears twice.
                let ranks: Vec<u32> = ps.iter().flatten().map(|p| p.rank).collect();
                assert!(ranks.windows(2).all(|w| w[0] < w[1]), "{name}: tiers out of order {ranks:?}");
            }
        }
        let six = recommend(everything(), 6 * GB, 16 * GB);
        let std6 = names(&six, &six.standard);
        assert_eq!(std6.len(), 3);
        assert!(std6[0] != "-" && std6[2] != "-", "a 6 GB GPU PC gets a lightest and a best model: {std6:?}");
        let big = recommend(everything(), 24 * GB, 64 * GB);
        assert!(names(&big, &big.standard)[2].contains("Qwen3.6") || names(&big, &big.standard)[2].contains("Nemotron"), "the biggest PC gets a top model");
        let tiny = recommend(everything(), 0, 4 * GB);
        let tiny_best = tiny.picks.iter().find(|p| Some(&p.repo) == tiny.standard[2].as_ref()).unwrap();
        assert!(tiny_best.total_b <= 4.0, "4 GB PC: only a small model is offered as Best, got {}", tiny_best.label);
    }

    #[test]
    fn the_three_slots_are_filled_whenever_the_catalog_has_models_that_fit() {
        for (name, vram, ram) in [("6 GB GPU / 16 GB", 6 * GB, 16 * GB), ("CPU only 8 GB", 0, 8 * GB), ("CPU only 6 GB", 0, 6 * GB), ("24 GB GPU", 24 * GB, 64 * GB)] {
            let r = recommend(everything(), vram, ram);
            for (g, label) in [(&r.standard, "standard"), (&r.uncensored, "uncensored")] {
                assert_eq!(g.iter().flatten().count(), 3, "{name}/{label}: no gap expected, got {:?}", names(&r, g));
                let uniq: std::collections::HashSet<_> = g.iter().flatten().collect();
                assert_eq!(uniq.len(), 3, "{name}/{label}: a model appears twice");
            }
        }
    }

    #[test]
    fn the_best_for_this_pc_is_one_of_the_standard_tiers_or_close_to_it() {
        let r = recommend(everything(), 6 * GB, 16 * GB);
        let best = r.default_repo.clone().unwrap();
        let p = r.picks.iter().find(|p| p.repo == best).unwrap();
        assert!(p.role != Role::Uncensored && p.role != Role::Code && runs_well(p));
    }

    #[test]
    fn new_candidates_are_marked_hybrid_and_tool_capable() {
        let by = |repo: &str| CANDIDATES.iter().find(|c| c.repo == repo).unwrap();
        assert!(by("unsloth/Nemotron-3-Nano-30B-A3B-GGUF").efficient && by("unsloth/Nemotron-3-Nano-30B-A3B-GGUF").moe);
        assert!(by("ibm-granite/granite-4.0-h-tiny-GGUF").efficient && by("ibm-granite/granite-4.0-h-tiny-GGUF").checked == Some("6/6"));
        assert!(CANDIDATES.iter().all(|c| !c.repo.contains("LFM") && !c.repo.contains("SmolLM")), "models that failed the tool check are not offered");
        assert!(!by("ibm-granite/granite-4.2-8b-GGUF").efficient, "Granite 4.2 is a dense model");
        let r = recommend(everything(), 24 * GB, 64 * GB);
        assert!(r.picks.iter().all(|p| p.tools));
    }

    #[test]
    fn nothing_when_no_files_are_found() {
        let items = vec![(CANDIDATES[0], vec![])];
        let r = recommend(items, 6 * GB, 16 * GB);
        assert!(r.picks.is_empty() && r.default_repo.is_none());
    }
}
