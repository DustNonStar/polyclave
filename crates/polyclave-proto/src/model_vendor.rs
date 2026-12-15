use crate::Vendor;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ModelVendor {
    Openai,
    Anthropic,
    Google,
    Deepseek,
    Minimax,
    Other,
}

pub fn model_vendor(cli: Vendor, model: &str) -> ModelVendor {
    let model = model.trim().to_ascii_lowercase();
    if model.is_empty() || model == "default" {
        return match cli {
            Vendor::Codex => ModelVendor::Openai,
            Vendor::Claude => ModelVendor::Anthropic,
            Vendor::Agy => ModelVendor::Google,
            Vendor::Dsh => ModelVendor::Deepseek,
            Vendor::Mcode => ModelVendor::Minimax,
        };
    }
    if ["gpt-", "o1", "o3", "o4", "sol"]
        .iter()
        .any(|p| model.starts_with(p))
    {
        ModelVendor::Openai
    } else if model.starts_with("claude-")
        || ["opus", "sonnet", "haiku"]
            .iter()
            .any(|p| model.contains(p))
    {
        ModelVendor::Anthropic
    } else if model.starts_with("gemini-") {
        ModelVendor::Google
    } else if model.starts_with("deepseek") {
        ModelVendor::Deepseek
    } else if model.starts_with("minimax") {
        ModelVendor::Minimax
    } else {
        ModelVendor::Other
    }
}

pub fn is_heterogeneous(a: ModelVendor, b: ModelVendor) -> bool {
    a != b && a != ModelVendor::Other && b != ModelVendor::Other
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_vendor_maps_known_models() {
        for (cli, model, expected) in [
            (Vendor::Agy, "claude-opus-5.5", ModelVendor::Anthropic),
            (Vendor::Agy, "gemini-4-neon-medium", ModelVendor::Google),
            (Vendor::Agy, "default", ModelVendor::Google),
            (Vendor::Codex, "gpt-6.1-terra", ModelVendor::Openai),
            (Vendor::Claude, "default", ModelVendor::Anthropic),
            (Vendor::Dsh, "deepseek-v4.1-flash", ModelVendor::Deepseek),
            (Vendor::Codex, "mystery-1", ModelVendor::Other),
            (Vendor::Codex, "  CLAUDE-OPUS  ", ModelVendor::Anthropic),
            (Vendor::Codex, "", ModelVendor::Openai),
            (Vendor::Agy, "MiniMax-M2", ModelVendor::Minimax),
            (Vendor::Mcode, "MiniMax-M4", ModelVendor::Minimax),
            (Vendor::Mcode, "default", ModelVendor::Minimax),
            (Vendor::Mcode, "", ModelVendor::Minimax),
        ] {
            assert_eq!(model_vendor(cli, model), expected);
        }
    }
    #[test]
    fn other_is_never_heterogeneous() {
        assert!(!is_heterogeneous(ModelVendor::Other, ModelVendor::Other));
        assert!(!is_heterogeneous(ModelVendor::Other, ModelVendor::Google));
        assert!(!is_heterogeneous(ModelVendor::Google, ModelVendor::Other));
    }
}
