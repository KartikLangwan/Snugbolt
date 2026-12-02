//! Snugbolt's three own model tiers: Lite, Mid and High. Each one is an open model chosen from the app's real task checks
//! (docs/MODELS.md), run with Snugbolt's own start-up prompt line for that model and shown under Snugbolt's name.
//! "Tuned" means exactly that: the prompt and the settings are tuned for the app. The weights are not changed (no fine-tune),
//! and the app always says which open model a tier is based on.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tier {
    /// "lite" | "mid" | "high": also the key of its texts in the app (`tier.<id>.*`).
    pub id: &'static str,
    pub name: &'static str,
    /// The Hugging Face repo the file comes from (a catalog entry in `recommend`).
    pub repo: &'static str,
    /// Lower-case start of the saved file name that belongs to this tier (never an uncensored build: those start with "huihui").
    pub file_prefix: &'static str,
    /// The open model it is based on, shown in the description (credit).
    pub base: &'static str,
    /// One short line added to the start-up prompt for this model only.
    pub profile: &'static str,
}

pub const TIERS: [Tier; 3] = [
    // Under 5B, dense: the most dependable small model in the real tasks (3/3) and one of the fastest of those.
    Tier {
        id: "lite", name: "Snugbolt Lite", repo: "mistralai/Ministral-3-3B-Instruct-2512-GGUF", file_prefix: "ministral-3-3b-instruct",
        base: "Ministral 3 3B (Mistral AI)",
        profile: "Style: short and direct. Once a tool has given you the result, answer in words at once.",
    },
    // Up to about 10B, dense.
    Tier {
        id: "mid", name: "Snugbolt Mid", repo: "unsloth/Qwen3.5-9B-GGUF", file_prefix: "qwen3.5-9b-",
        base: "Qwen3.5 9B (Alibaba Qwen)",
        profile: "Style: clear and well organised. Think a hard question through first, then give the answer before the details.",
    },
    // Mixture of experts: answers like a big model, runs about as fast as a 3B.
    Tier {
        id: "high", name: "Snugbolt High", repo: "ggml-org/gpt-oss-20b-GGUF", file_prefix: "gpt-oss-20b",
        base: "gpt-oss 20B (OpenAI, open weights)",
        profile: "Style: thorough but not long. Plan a multi-step task, use the tools one at a time, and check numbers before the final answer.",
    },
];

/// The tier a model file belongs to (a name with or without `.gguf`).
pub fn tier_for_file(file: &str) -> Option<&'static Tier> {
    let l = file.trim().to_lowercase();
    TIERS.iter().find(|t| l.starts_with(t.file_prefix))
}

pub fn tier_by_id(id: &str) -> Option<&'static Tier> { TIERS.iter().find(|t| t.id == id) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_map_to_their_tier_and_uncensored_builds_do_not() {
        assert_eq!(tier_for_file("Ministral-3-3B-Instruct-2512-Q4_K_M.gguf").map(|t| t.id), Some("lite"));
        assert_eq!(tier_for_file("Qwen3.5-9B-Q4_K_M").map(|t| t.id), Some("mid"));
        assert_eq!(tier_for_file("gpt-oss-20b-mxfp4.gguf").map(|t| t.id), Some("high"));
        for other in ["Huihui-Qwen3.5-9B-abliterated.Q4_K_M.gguf", "huihui-ai_Huihui-gpt-oss-20b-BF16-abliterated-MXFP4.gguf", "Qwen3.5-4B-Q4_K_M.gguf", "Ministral-3-8B-Instruct-2512-Q4_K_M.gguf"] {
            assert!(tier_for_file(other).is_none(), "{other}");
        }
    }

    #[test]
    fn every_tier_is_a_catalog_model_and_names_are_unique() {
        for t in TIERS {
            assert!(crate::recommend::CANDIDATES.iter().any(|c| c.repo == t.repo), "{} is not in the catalog", t.repo);
            assert!(t.profile.len() < 160, "the profile line must stay tiny");
        }
        assert!(TIERS.iter().map(|t| t.name).collect::<std::collections::HashSet<_>>().len() == 3);
    }
}
