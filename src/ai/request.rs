//! A question to a model, as the HTTP request that asks it.

use anyhow::{Context as _, Result};
use gpui_kit::http_client::{AsyncBody, HttpRequestExt as _, Method, RedirectPolicy, Request};
use serde_json::{Value, json};

use super::{Config, Message, Protocol, Role};

/// The version of Anthropic's API these requests are written for.
const ANTHROPIC_VERSION: &str = "2026-10-21";

/// The most an answer from Anthropic's API may run to, which that API wants
/// said. Reasoning counts towards it, so it is generous: an answer cut off
/// in the middle is worth less than none.
const ANTHROPIC_MAX_TOKENS: u32 = 64_000;

/// Lets Anthropic's API hand a request one model declines to another.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// The models that can decline a request on grounds another model does not
/// share, by how their names begin. For these the API is asked to pass a
/// declined request on by itself.
const MODELS_WITH_FALLBACK: [&str; 4] = [
    "claude-fable-5",
    "claude-mythos-5",
    "claude-opus-5",
    "claude-sonnet-5-5",
];

/// Anthropic's own service, the only one known to take [`FALLBACK_BETA`].
const ANTHROPIC_HOST: &str = "api.anthropic.com";

/// The base address as the calls are appended to it. A whole call pasted
/// from a service's documentation is taken back to its base.
fn base(base_url: &str) -> &str {
    let mut base = base_url.trim().trim_end_matches('/');
    for call in ["/chat/completions", "/messages", "/models"] {
        if let Some(stripped) = base.strip_suffix(call) {
            base = stripped.trim_end_matches('/');
        }
    }
    base
}

/// Where the model is asked.
fn chat_url(config: &Config) -> String {
    let base = base(&config.base_url);
    match config.protocol {
        Protocol::OpenAi => format!("{base}/chat/completions"),
        Protocol::Anthropic => format!("{}/messages", anthropic_root(base)),
    }
}

/// Where the service lists its models.
fn models_url(config: &Config) -> String {
    let base = base(&config.base_url);
    match config.protocol {
        Protocol::OpenAi => format!("{base}/models"),
        Protocol::Anthropic => format!("{}/models", anthropic_root(base)),
    }
}

/// Anthropic's calls live under `/v1`, which its base address is given
/// without; one given with it is taken as it is.
fn anthropic_root(base: &str) -> String {
    if base.ends_with("/v1") {
        base.to_string()
    } else {
        format!("{base}/v1")
    }
}

/// Whether the API is asked to pass a declined request on to another model.
fn asks_for_fallback(config: &Config) -> bool {
    config.protocol == Protocol::Anthropic
        && base(&config.base_url).contains(ANTHROPIC_HOST)
        && MODELS_WITH_FALLBACK
            .iter()
            .any(|name| config.model.trim().starts_with(name))
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
    }
}

/// What is sent to ask for an answer to `messages`, to arrive in parts.
///
/// Nothing is said about how the model should sample or how long it may
/// answer beyond what a protocol insists on: services differ in what they
/// take, and several refuse a request over a setting they do not know.
fn chat_body(config: &Config, messages: &[Message]) -> Value {
    let model = config.model.trim();
    let turn =
        |message: &Message| json!({ "role": role_name(message.role), "content": message.content });
    match config.protocol {
        Protocol::OpenAi => json!({
            "model": model,
            "stream": true,
            "messages": messages.iter().map(turn).collect::<Vec<_>>(),
        }),
        Protocol::Anthropic => {
            // The instructions are not a turn of the conversation here.
            let system = messages
                .iter()
                .filter(|message| message.role == Role::System)
                .map(|message| message.content.as_str())
                .collect::<Vec<_>>()
                .join("\n\n");
            let mut body = json!({
                "model": model,
                "max_tokens": ANTHROPIC_MAX_TOKENS,
                "stream": true,
                "messages": messages
                    .iter()
                    .filter(|message| message.role != Role::System)
                    .map(turn)
                    .collect::<Vec<_>>(),
            });
            if !system.is_empty() {
                body["system"] = Value::String(system);
            }
            if asks_for_fallback(config) {
                body["fallbacks"] = Value::String("default".into());
            }
            body
        }
    }
}

/// A request with the headers that say who is asking, in the way of the
/// protocol. A service on the user's own machine is asked without a key.
fn authorized(
    config: &Config,
    key: Option<&str>,
    method: Method,
    url: &str,
) -> Result<Request<()>> {
    let key = key.map(str::trim).filter(|key| !key.is_empty());
    // The request is for the address the user gave, and is not taken
    // anywhere else: followed to where a service redirects it, the key
    // would go along, and with some redirects the conversation too.
    let mut request = Request::builder()
        .method(method)
        .uri(url)
        .follow_redirects(RedirectPolicy::NoFollow);
    match config.protocol {
        Protocol::OpenAi => {
            if let Some(key) = key {
                request = request.header("Authorization", format!("Bearer {key}"));
            }
        }
        Protocol::Anthropic => {
            request = request.header("anthropic-version", ANTHROPIC_VERSION);
            if let Some(key) = key {
                request = request.header("x-api-key", key);
            }
            if asks_for_fallback(config) {
                request = request.header("anthropic-beta", FALLBACK_BETA);
            }
        }
    }
    request
        .body(())
        .with_context(|| format!("“{url}”不是一个能请求的地址"))
}

/// The request that asks the model for an answer to `messages`.
pub fn chat_request(
    config: &Config,
    key: Option<&str>,
    messages: &[Message],
) -> Result<Request<AsyncBody>> {
    let request = authorized(config, key, Method::POST, &chat_url(config))?;
    let (mut parts, ()) = request.into_parts();
    parts.headers.insert(
        "Content-Type",
        "application/json".parse().expect("a valid header value"),
    );
    // Without this some services send the whole answer at once.
    parts.headers.insert(
        "Accept",
        "text/event-stream".parse().expect("a valid header value"),
    );
    let body = chat_body(config, messages).to_string();
    Ok(Request::from_parts(parts, AsyncBody::from(body)))
}

/// The request that asks the service which models it has.
pub fn models_request(config: &Config, key: Option<&str>) -> Result<Request<AsyncBody>> {
    let request = authorized(config, key, Method::GET, &models_url(config))?;
    let (parts, ()) = request.into_parts();
    Ok(Request::from_parts(parts, AsyncBody::empty()))
}

/// The names of the models in a service's answer to [`models_request`], in
/// the order it gave them.
pub fn parse_models(body: &str) -> Result<Vec<String>> {
    let value: Value = serde_json::from_str(body).context("服务返回的不是模型列表")?;
    // Both protocols list them as `{"data": [{"id": …}]}`; a bare list is
    // what a few lesser services give.
    let list = value
        .get("data")
        .or_else(|| value.get("models"))
        .unwrap_or(&value);
    let models: Vec<String> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| {
            model
                .get("id")
                .or_else(|| model.get("name"))
                .and_then(Value::as_str)
                .or_else(|| model.as_str())
        })
        .map(str::to_string)
        .collect();
    anyhow::ensure!(!models.is_empty(), "服务没有列出任何模型");
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(protocol: Protocol, base_url: &str, model: &str) -> Config {
        Config {
            provider: String::new(),
            protocol,
            base_url: base_url.to_string(),
            model: model.to_string(),
        }
    }

    fn body_of(request: Request<AsyncBody>) -> Value {
        use futures::AsyncReadExt as _;
        let mut body = String::new();
        futures::executor::block_on(request.into_body().read_to_string(&mut body)).unwrap();
        serde_json::from_str(&body).unwrap()
    }

    #[test]
    fn the_address_is_taken_with_or_without_the_call_on_it() {
        for base_url in [
            "https://api.deepseek.com/v1",
            " https://api.deepseek.com/v1/ ",
            "https://api.deepseek.com/v1/chat/completions",
            "https://api.deepseek.com/v1/models/",
        ] {
            let config = config(Protocol::OpenAi, base_url, "m");
            assert_eq!(
                chat_url(&config),
                "https://api.deepseek.com/v1/chat/completions"
            );
            assert_eq!(models_url(&config), "https://api.deepseek.com/v1/models");
        }
        for base_url in [
            "https://api.anthropic.com",
            "https://api.anthropic.com/",
            "https://api.anthropic.com/v1",
            "https://api.anthropic.com/v1/messages",
        ] {
            let config = config(Protocol::Anthropic, base_url, "m");
            assert_eq!(chat_url(&config), "https://api.anthropic.com/v1/messages");
            assert_eq!(models_url(&config), "https://api.anthropic.com/v1/models");
        }
    }

    #[test]
    fn a_chat_completion_carries_the_conversation_and_the_key() {
        let config = config(
            Protocol::OpenAi,
            "https://api.deepseek.com/v1",
            " deepseek-chat ",
        );
        let messages = [
            Message::new(Role::System, "规矩"),
            Message::new(Role::User, "问"),
            Message::new(Role::Assistant, "答"),
            Message::new(Role::User, "再问"),
        ];
        let request = chat_request(&config, Some(" sk-1 "), &messages).unwrap();
        assert_eq!(request.method(), Method::POST);
        assert_eq!(
            request.uri().to_string(),
            "https://api.deepseek.com/v1/chat/completions"
        );
        assert_eq!(request.headers()["Authorization"], "Bearer sk-1");
        assert_eq!(request.headers()["Content-Type"], "application/json");
        assert_eq!(
            body_of(request),
            json!({
                "model": "deepseek-chat",
                "stream": true,
                "messages": [
                    {"role": "system", "content": "规矩"},
                    {"role": "user", "content": "问"},
                    {"role": "assistant", "content": "答"},
                    {"role": "user", "content": "再问"},
                ],
            })
        );
    }

    #[test]
    fn a_service_on_this_machine_is_asked_without_a_key() {
        let config = config(Protocol::OpenAi, "http://localhost:11434/v1", "qwen3");
        for key in [None, Some(""), Some("  ")] {
            let request = chat_request(&config, key, &[]).unwrap();
            assert!(!request.headers().contains_key("Authorization"));
        }
    }

    #[test]
    fn a_message_to_anthropic_sets_the_instructions_apart() {
        let config = config(
            Protocol::Anthropic,
            "https://api.anthropic.com",
            "claude-haiku-5-5",
        );
        let messages = [
            Message::new(Role::System, "规矩"),
            Message::new(Role::User, "问"),
        ];
        let request = chat_request(&config, Some("sk-ant"), &messages).unwrap();
        assert_eq!(
            request.uri().to_string(),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(request.headers()["x-api-key"], "sk-ant");
        assert_eq!(request.headers()["anthropic-version"], ANTHROPIC_VERSION);
        assert!(!request.headers().contains_key("Authorization"));
        // This model has no other to pass a declined request to.
        assert!(!request.headers().contains_key("anthropic-beta"));
        assert_eq!(
            body_of(request),
            json!({
                "model": "claude-haiku-5-5",
                "max_tokens": ANTHROPIC_MAX_TOKENS,
                "stream": true,
                "system": "规矩",
                "messages": [{"role": "user", "content": "问"}],
            })
        );
    }

    #[test]
    fn a_declined_request_is_passed_on_only_where_that_is_known_to_work() {
        let asks = |base_url: &str, model: &str| {
            let config = config(Protocol::Anthropic, base_url, model);
            let request = chat_request(&config, Some("k"), &[]).unwrap();
            let header = request.headers().contains_key("anthropic-beta");
            let body = body_of(request);
            assert_eq!(header, body.get("fallbacks").is_some());
            header
        };
        assert!(asks("https://api.anthropic.com", "claude-opus-5-5"));
        assert!(asks("https://api.anthropic.com/v1", "claude-sonnet-5-5"));
        assert!(asks("https://api.anthropic.com", "claude-fable-5-2"));
        assert!(!asks("https://api.anthropic.com", "claude-sonnet-5"));
        assert!(!asks("https://api.anthropic.com", "claude-haiku-5-5"));
        // Another service that speaks the protocol may not know the field.
        assert!(!asks("https://relay.example.com", "claude-opus-5-5"));
    }

    #[test]
    fn the_models_of_a_service_are_asked_for_and_read() {
        let openai = config(Protocol::OpenAi, "https://api.openai.com/v1", "");
        let request = models_request(&openai, Some("sk-1")).unwrap();
        assert_eq!(request.method(), Method::GET);
        assert_eq!(
            request.uri().to_string(),
            "https://api.openai.com/v1/models"
        );
        assert_eq!(request.headers()["Authorization"], "Bearer sk-1");

        let listed = r#"{"object":"list","data":[{"id":"b-model"},{"id":"a-model"}]}"#;
        assert_eq!(parse_models(listed).unwrap(), ["b-model", "a-model"]);
        assert_eq!(parse_models(r#"["one","two"]"#).unwrap(), ["one", "two"]);
        assert!(parse_models(r#"{"data":[]}"#).is_err());
        assert!(parse_models("<html>").is_err());
    }

    #[test]
    fn no_request_is_followed_to_another_address() {
        for protocol in [Protocol::OpenAi, Protocol::Anthropic] {
            let config = config(protocol, "https://service.example/v1", "m");
            let chat = chat_request(&config, Some("key"), &[]).unwrap();
            let models = models_request(&config, Some("key")).unwrap();
            for request in [chat, models] {
                assert_eq!(
                    request.extensions().get::<RedirectPolicy>(),
                    Some(&RedirectPolicy::NoFollow)
                );
            }
        }
    }

    #[test]
    fn an_address_that_is_none_is_refused_before_anything_is_sent() {
        let config = config(Protocol::OpenAi, "not an address", "m");
        assert!(chat_request(&config, None, &[]).is_err());
    }
}
