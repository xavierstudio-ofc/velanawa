// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Preset endpoint yang sudah dikenal.
//!
//! Paritas dengan `src/provider/presets.ts`. Preset hanya menyimpan endpoint,
//! bukan model: id model tetap diambil dari endpoint nyata (`/models`) supaya
//! tidak ada id yang dikarang.

use crate::config::Protocol;

/// Dipakai `/connect` (F6) dan dropdown model di UI.
#[allow(dead_code)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub protocol: Protocol,
    pub base_url: &'static str,
    /// Nama variabel environment; kosong berarti endpoint tanpa auth.
    pub env: &'static str,
    pub allow_insecure_http: bool,
}

pub const PRESETS: &[Preset] = &[
    Preset {
        id: "deepseek",
        name: "DeepSeek",
        protocol: Protocol::OpenAiChat,
        base_url: "https://api.deepseek.com/v1",
        env: "DEEPSEEK_API_KEY",
        allow_insecure_http: false,
    },
    Preset {
        id: "claude",
        name: "Claude (Anthropic)",
        protocol: Protocol::AnthropicMessages,
        base_url: "https://api.anthropic.com/v1",
        env: "ANTHROPIC_API_KEY",
        allow_insecure_http: false,
    },
    Preset {
        id: "openai",
        name: "OpenAI",
        protocol: Protocol::OpenAiChat,
        base_url: "https://api.openai.com/v1",
        env: "OPENAI_API_KEY",
        allow_insecure_http: false,
    },
    Preset {
        id: "9router",
        name: "9Router (gateway lokal)",
        protocol: Protocol::OpenAiChat,
        base_url: "http://localhost:20128/v1",
        env: "NINE_ROUTER_API_KEY",
        allow_insecure_http: true,
    },
    Preset {
        id: "openrouter",
        name: "OpenRouter",
        protocol: Protocol::OpenAiChat,
        base_url: "https://openrouter.ai/api/v1",
        env: "OPENROUTER_API_KEY",
        allow_insecure_http: false,
    },
    Preset {
        id: "groq",
        name: "Groq",
        protocol: Protocol::OpenAiChat,
        base_url: "https://api.groq.com/openai/v1",
        env: "GROQ_API_KEY",
        allow_insecure_http: false,
    },
    Preset {
        id: "mistral",
        name: "Mistral",
        protocol: Protocol::OpenAiChat,
        base_url: "https://api.mistral.ai/v1",
        env: "MISTRAL_API_KEY",
        allow_insecure_http: false,
    },
    Preset {
        id: "xai",
        name: "xAI",
        protocol: Protocol::OpenAiChat,
        base_url: "https://api.x.ai/v1",
        env: "XAI_API_KEY",
        allow_insecure_http: false,
    },
    Preset {
        id: "gemini",
        name: "Gemini (OpenAI-compatible)",
        protocol: Protocol::OpenAiChat,
        base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
        env: "GEMINI_API_KEY",
        allow_insecure_http: false,
    },
    Preset {
        id: "ollama",
        name: "Ollama (lokal, tanpa auth)",
        protocol: Protocol::OpenAiChat,
        base_url: "http://127.0.0.1:11434/v1",
        env: "",
        allow_insecure_http: true,
    },
    Preset {
        id: "lmstudio",
        name: "LM Studio (lokal, tanpa auth)",
        protocol: Protocol::OpenAiChat,
        base_url: "http://127.0.0.1:1234/v1",
        env: "",
        allow_insecure_http: true,
    },
];

#[allow(dead_code)]
pub fn find(id: &str) -> Option<&'static Preset> {
    let key = id.trim().to_ascii_lowercase();
    PRESETS.iter().find(|preset| preset.id == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cari_preset_tidak_peka_huruf() {
        assert_eq!(
            find("  DeepSeek ").map(|preset| preset.id),
            Some("deepseek")
        );
        assert!(find("tidak-ada").is_none());
    }

    #[test]
    fn endpoint_lokal_mengizinkan_http() {
        for preset in PRESETS
            .iter()
            .filter(|preset| preset.base_url.starts_with("http://"))
        {
            assert!(preset.allow_insecure_http, "{}", preset.id);
        }
    }
}
