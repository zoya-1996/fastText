//! Asking a language model about the document.
//!
//! The app brings no model and no account of its own. The user names a
//! service, by its address and a key for it, and what they ask is sent
//! there and nowhere else. Nearly every service speaks one of two protocols,
//! so those two are all that is written here: the chat completions that
//! OpenAI introduced and most others took over, and Anthropic's messages.
//!
//! Nothing here knows of windows or documents. [`request`] words a question
//! as an HTTP request, [`stream`] reads the answer while it arrives,
//! [`prompts`] holds what the app itself says to the model, and
//! [`providers`] the services it knows the address of. Where keys are kept
//! is [`crate::keys`].

mod prompts;
mod providers;
mod request;
mod stream;

use serde::{Deserialize, Serialize};

pub use prompts::{Excerpt, SYSTEM_PROMPT, Task, user_message};
pub use providers::{CUSTOM_PROVIDER, PROVIDERS, Provider, Region, keys_page, provider};
pub use request::{chat_request, models_request, parse_models};
pub use stream::{Delta, End, Wait, answer};

/// How a service is spoken to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protocol {
    /// `POST {base}/chat/completions`, as OpenAI has it and most services
    /// took it over.
    #[default]
    OpenAi,
    /// `POST {base}/v1/messages`, as Anthropic has it.
    Anthropic,
}

/// The service the user chose, as the settings remember it. The key is not
/// part of it; see [`crate::keys::KeyStore`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Which of [`PROVIDERS`] this is, by its `id`; [`CUSTOM_PROVIDER`] for
    /// a service of the user's own, and empty while none was chosen.
    pub provider: String,
    pub protocol: Protocol,
    /// Where the service is, up to but not including the name of the call:
    /// `https://api.openai.com/v1`, `https://api.anthropic.com`.
    pub base_url: String,
    /// The model to ask, by the name the service gives it.
    pub model: String,
}

impl Config {
    /// The settings for a provider as chosen afresh: its address, and the
    /// model it suggests.
    pub fn of(provider: &Provider) -> Self {
        Self {
            provider: provider.id.to_string(),
            protocol: provider.protocol,
            base_url: provider.base_url.to_string(),
            model: provider.model.to_string(),
        }
    }

    /// Whether there is enough here to send a request to.
    pub fn is_complete(&self) -> bool {
        !self.base_url.trim().is_empty() && !self.model.trim().is_empty()
    }

    /// Whether the service wants a key. Only the ones known to run on the
    /// user's own machine do not.
    pub fn needs_key(&self) -> bool {
        provider(&self.provider).is_none_or(|provider| provider.needs_key)
    }
}

/// Who said a part of a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The app's own standing instructions to the model.
    System,
    User,
    Assistant,
}

/// One part of a conversation, as it is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

impl Message {
    pub fn new(role: Role, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
        }
    }
}
