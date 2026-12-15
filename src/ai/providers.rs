//! The services the app knows the address of.
//!
//! Choosing one fills the address in and nothing more: any other service
//! that speaks one of the two protocols works as well, set up by hand.
//! Which models a service has is asked of the service itself, since a list
//! written here would be out of date within months. A provider names one
//! model to start with only where its own documentation did, as read on
//! 2026-11-30; elsewhere the field is left for the user.

use super::Protocol;

/// Where a service is, which is how they are grouped where they are offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    China,
    Abroad,
    /// On the user's own machine.
    Local,
}

/// A service that can be chosen by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Provider {
    /// What the settings remember it by.
    pub id: &'static str,
    /// What it is called where it is offered.
    pub name: &'static str,
    pub region: Region,
    pub protocol: Protocol,
    pub base_url: &'static str,
    /// A model to start with, or empty where none is a safe guess.
    pub model: &'static str,
    /// Whether it wants a key. One that runs on the user's machine does not.
    pub needs_key: bool,
}

/// The `id` the settings give a service the user set up by hand.
pub const CUSTOM_PROVIDER: &str = "custom";

/// Where the user has a key made for the service called `id`: the page of
/// its console that lists them. `None` for one that takes no key, and for
/// a service of the user's own.
pub fn keys_page(id: &str) -> Option<&'static str> {
    Some(match id {
        "deepseek" => "https://platform.deepseek.com/api_keys",
        "qwen" => "https://bailian.console.aliyun.com/?tab=model#/api-key",
        "zhipu" => "https://open.bigmodel.cn/usercenter/apikeys",
        "moonshot" => "https://platform.kimi.com/console/api-keys",
        "doubao" => "https://console.volcengine.com/ark/region:ark+cn-beijing/apiKey",
        "hunyuan" => "https://console.cloud.tencent.com/hunyuan/api-key",
        "qianfan" => "https://console.bce.baidu.com/iam/#/iam/apikey/list",
        "minimax" => "https://platform.minimaxi.com/console/keys",
        "siliconflow" => "https://cloud.siliconflow.cn/account/ak",
        "openai" => "https://platform.openai.com/api-keys",
        "anthropic" => "https://platform.claude.com/settings/keys",
        "gemini" => "https://aistudio.google.com/apikey",
        "xai" => "https://console.x.ai/",
        "mistral" => "https://console.mistral.ai/api-keys",
        "groq" => "https://console.groq.com/keys",
        "openrouter" => "https://openrouter.ai/settings/keys",
        _ => return None,
    })
}

const fn service(
    id: &'static str,
    name: &'static str,
    region: Region,
    base_url: &'static str,
    model: &'static str,
) -> Provider {
    Provider {
        id,
        name,
        region,
        protocol: Protocol::OpenAi,
        base_url,
        model,
        needs_key: true,
    }
}

const fn local(id: &'static str, name: &'static str, base_url: &'static str) -> Provider {
    Provider {
        id,
        name,
        region: Region::Local,
        protocol: Protocol::OpenAi,
        base_url,
        // Whatever the user has pulled or loaded.
        model: "",
        needs_key: false,
    }
}

/// The services offered, those in China first.
pub const PROVIDERS: &[Provider] = &[
    service(
        "deepseek",
        "DeepSeek",
        Region::China,
        "https://api.deepseek.com",
        "deepseek-flash",
    ),
    // Alibaba now gives each workspace an address of its own; this one, from
    // before, is still served.
    service(
        "qwen",
        "通义千问（阿里云百炼）",
        Region::China,
        "https://dashscope.aliyuncs.com/compatible-mode/v1",
        "qwen4-max",
    ),
    service(
        "zhipu",
        "智谱 GLM",
        Region::China,
        "https://open.bigmodel.cn/api/paas/v4",
        "glm-5.3",
    ),
    service(
        "moonshot",
        "Kimi（月之暗面）",
        Region::China,
        "https://api.moonshot.cn/v1",
        "kimi-k3.1-pro",
    ),
    service(
        "doubao",
        "豆包（火山方舟）",
        Region::China,
        "https://ark.cn-beijing.volces.com/api/v3",
        "doubao-seed-2-1-pro-260915",
    ),
    // TokenHub, where Tencent's new models are; the address from before it
    // gets none of them.
    service(
        "hunyuan",
        "腾讯混元",
        Region::China,
        "https://tokenhub.tencentmaas.com/v1",
        "hy4",
    ),
    service(
        "qianfan",
        "文心（百度千帆）",
        Region::China,
        "https://qianfan.baidubce.com/v2",
        "",
    ),
    service(
        "minimax",
        "MiniMax",
        Region::China,
        "https://api.minimax.cn/v1",
        "MiniMax-M3",
    ),
    service(
        "siliconflow",
        "硅基流动",
        Region::China,
        "https://api.siliconflow.cn/v1",
        "deepseek-ai/DeepSeek-V4-Flash",
    ),
    service(
        "openai",
        "OpenAI",
        Region::Abroad,
        "https://api.openai.com/v1",
        "",
    ),
    Provider {
        id: "anthropic",
        name: "Anthropic Claude",
        region: Region::Abroad,
        protocol: Protocol::Anthropic,
        base_url: "https://api.anthropic.com",
        model: "claude-opus-5-5",
        needs_key: true,
    },
    service(
        "gemini",
        "Google Gemini",
        Region::Abroad,
        "https://generativelanguage.googleapis.com/v1beta/openai",
        "",
    ),
    service("xai", "xAI Grok", Region::Abroad, "https://api.x.ai/v1", ""),
    service(
        "mistral",
        "Mistral",
        Region::Abroad,
        "https://api.mistral.ai/v1",
        "",
    ),
    service(
        "groq",
        "Groq",
        Region::Abroad,
        "https://api.groq.com/openai/v1",
        "",
    ),
    service(
        "openrouter",
        "OpenRouter",
        Region::Abroad,
        "https://openrouter.ai/api/v1",
        "",
    ),
    local("ollama", "Ollama（本机）", "http://localhost:11434/v1"),
    local("lmstudio", "LM Studio（本机）", "http://localhost:1234/v1"),
];

/// The provider the settings call `id`, if it is one of [`PROVIDERS`].
pub fn provider(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|provider| provider.id == id)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_service_that_wants_a_key_says_where_one_is_had() {
        for provider in PROVIDERS {
            let page = keys_page(provider.id);
            assert_eq!(page.is_some(), provider.needs_key, "{}", provider.id);
            assert!(page.is_none_or(|page| page.starts_with("https://")));
        }
        assert_eq!(keys_page(CUSTOM_PROVIDER), None);
    }

    #[test]
    fn providers_are_told_apart_and_have_addresses_that_can_be_asked() {
        let mut ids = HashSet::new();
        for provider in PROVIDERS {
            assert!(ids.insert(provider.id), "{} is there twice", provider.id);
            assert_ne!(provider.id, CUSTOM_PROVIDER);
            assert!(!provider.name.is_empty());
            // The calls are appended to it as it stands.
            assert!(!provider.base_url.ends_with('/'), "{}", provider.base_url);
            let secure = provider.base_url.starts_with("https://");
            let on_this_machine = provider.base_url.starts_with("http://localhost:");
            assert!(
                secure || (on_this_machine && !provider.needs_key),
                "{} would send a key in the clear",
                provider.id
            );
            assert_eq!(provider.region == Region::Local, on_this_machine);
        }
        assert_eq!(provider("deepseek").map(|p| p.name), Some("DeepSeek"));
        assert_eq!(provider("custom"), None);
        assert_eq!(provider(""), None);
    }

    #[test]
    fn providers_are_listed_by_where_they_are() {
        let regions: Vec<Region> = PROVIDERS.iter().map(|provider| provider.region).collect();
        let mut grouped = regions.clone();
        grouped.dedup();
        assert_eq!(grouped, [Region::China, Region::Abroad, Region::Local]);
    }
}
