//! Reading a model's answer while it arrives.
//!
//! Both protocols send the answer as server-sent events: lines of text, of
//! which those that begin with `data:` each carry a piece of JSON. What the
//! JSON looks like is where they differ.

use std::{future::Future, pin::pin, sync::Arc};

use futures::{
    AsyncReadExt as _,
    future::{Either, select},
};
use gpui_kit::http_client::{AsyncBody, HttpClient, Request, StatusCode};
use serde_json::Value;

use super::Protocol;

/// How much of a refusal's body is read to find out what went wrong.
const ERROR_BODY_LIMIT: usize = 64 * 1024;

/// How much of what a service says went wrong is shown.
const ERROR_TEXT_LIMIT: usize = 400;

/// What a service is being waited for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// To begin answering at all.
    ToBegin,
    /// For more of an answer it has begun.
    ForMore,
}

/// What happened to an answer since the last time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delta {
    /// More of its text.
    Text(String),
    /// The model is reasoning, and has nothing to show for it yet.
    Thinking,
    /// Another model has taken the answer over: what came so far is void.
    Restart,
    /// It is over. Nothing follows this.
    End(End),
}

/// How an answer ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// As the model meant it to.
    Complete,
    /// Cut off at the length the service allows.
    Truncated,
    /// The model, or the service in front of it, declined to answer.
    Refused,
    /// It could not be asked, or stopped arriving; with what to tell the
    /// user about it.
    Failed(String),
}

/// Takes a stream of bytes apart into the payloads of its `data:` lines.
#[derive(Default)]
struct EventDecoder {
    /// The line not yet ended. Kept as bytes: a character may arrive in two
    /// pieces.
    line: Vec<u8>,
    /// What was not an event at all, in case the whole answer turns out to
    /// be one piece of JSON.
    other: String,
}

impl EventDecoder {
    fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut payloads = Vec::new();
        for &byte in bytes {
            if byte == b'\n' {
                let line = std::mem::take(&mut self.line);
                payloads.extend(self.read_line(&line));
            } else {
                self.line.push(byte);
            }
        }
        payloads
    }

    /// The last line, if the stream ended without ending it.
    fn finish(&mut self) -> Option<String> {
        let line = std::mem::take(&mut self.line);
        self.read_line(&line)
    }

    fn read_line(&mut self, line: &[u8]) -> Option<String> {
        let line = String::from_utf8_lossy(line);
        let line = line.trim_end_matches('\r');
        if let Some(payload) = line.strip_prefix("data:") {
            return Some(payload.trim_start().to_string());
        }
        // The other fields of an event, and comments sent to keep the
        // connection open, say nothing about the answer.
        let is_field = ["event:", "id:", "retry:", ":"]
            .iter()
            .any(|field| line.starts_with(field));
        if !is_field && self.other.len() < ERROR_BODY_LIMIT {
            self.other.push_str(line);
            self.other.push('\n');
        }
        None
    }
}

const ASIDE_OPENS: &str = "<think>";
const ASIDE_CLOSES: &str = "</think>";

/// The reasoning some models write at the head of the answer itself,
/// between `<think>` and `</think>`, where the service does not set it
/// apart. It is not part of the answer, and is left out of it.
enum Aside {
    /// Too little of the answer has come to tell whether it opens with one.
    /// Holds what has come.
    Undecided(String),
    /// In one. Holds the end of what has come, in case the closing mark
    /// arrives in two pieces.
    Open(String),
    /// Past it, or there was none: the rest is the answer.
    Over,
}

impl Aside {
    fn read(&mut self, text: &str) -> Vec<Delta> {
        match self {
            Aside::Over => vec![Delta::Text(text.to_string())],
            Aside::Undecided(head) => {
                head.push_str(text);
                let begun = head.trim_start();
                if let Some(inside) = begun.strip_prefix(ASIDE_OPENS) {
                    let inside = inside.to_string();
                    *self = Aside::Open(String::new());
                    let mut deltas = vec![Delta::Thinking];
                    deltas.extend(self.read(&inside));
                    deltas
                } else if ASIDE_OPENS.starts_with(begun) {
                    Vec::new()
                } else {
                    let head = std::mem::take(head);
                    *self = Aside::Over;
                    vec![Delta::Text(head)]
                }
            }
            Aside::Open(tail) => {
                tail.push_str(text);
                if let Some(at) = tail.find(ASIDE_CLOSES) {
                    let answer = tail[at + ASIDE_CLOSES.len()..].trim_start().to_string();
                    *self = Aside::Over;
                    return if answer.is_empty() {
                        Vec::new()
                    } else {
                        vec![Delta::Text(answer)]
                    };
                }
                // Only enough is kept to know the closing mark by.
                let mut keep = tail.len().saturating_sub(ASIDE_CLOSES.len() - 1);
                while !tail.is_char_boundary(keep) {
                    keep += 1;
                }
                tail.drain(..keep);
                Vec::new()
            }
        }
    }

    /// What was held back while it could still have opened an aside.
    fn finish(&mut self) -> Option<Delta> {
        match std::mem::replace(self, Aside::Over) {
            Aside::Undecided(head) if !head.is_empty() => Some(Delta::Text(head)),
            _ => None,
        }
    }
}

/// Reads the payloads of one answer for what they say about it.
struct Reader {
    protocol: Protocol,
    /// How the answer will have ended, once the service has said so and
    /// before it says that it is done.
    ending: Option<End>,
    aside: Aside,
    /// Whether the answer has come past the white space it may open with,
    /// which an aside cut from its head leaves behind.
    begun: bool,
    /// Whether any payload was understood.
    seen: bool,
}

impl Reader {
    fn new(protocol: Protocol) -> Self {
        Self {
            protocol,
            ending: None,
            aside: Aside::Undecided(String::new()),
            begun: false,
            seen: false,
        }
    }

    /// The text of a chat completion, less the reasoning it may open with.
    fn answer_text(&mut self, text: &str) -> Vec<Delta> {
        let deltas = self.aside.read(text);
        self.without_leading_space(deltas)
    }

    fn without_leading_space(&mut self, deltas: Vec<Delta>) -> Vec<Delta> {
        deltas
            .into_iter()
            .filter_map(|delta| match delta {
                Delta::Text(text) if !self.begun => {
                    let text = text.trim_start();
                    self.begun = !text.is_empty();
                    self.begun.then(|| Delta::Text(text.to_string()))
                }
                delta => Some(delta),
            })
            .collect()
    }

    /// What is left to say of the answer now that it is over: anything held
    /// back, and how it ended.
    fn finish(&mut self) -> Vec<Delta> {
        let held = self.aside.finish().into_iter().collect();
        let mut deltas = self.without_leading_space(held);
        deltas.push(Delta::End(self.ending.take().unwrap_or(End::Complete)));
        deltas
    }

    fn read(&mut self, payload: &str) -> Vec<Delta> {
        if payload == "[DONE]" {
            self.seen = true;
            return self.finish();
        }
        let Ok(event) = serde_json::from_str::<Value>(payload) else {
            return Vec::new();
        };
        self.seen = true;
        if let Some(problem) = problem_in(&event) {
            return vec![Delta::End(End::Failed(problem))];
        }
        match self.protocol {
            Protocol::OpenAi => self.read_completion_chunk(&event),
            Protocol::Anthropic => self.read_message_event(&event),
        }
    }

    fn read_completion_chunk(&mut self, chunk: &Value) -> Vec<Delta> {
        let Some(choice) = chunk.pointer("/choices/0") else {
            return Vec::new();
        };
        let mut deltas = Vec::new();
        let said = |field: &str| {
            choice
                .pointer(&format!("/delta/{field}"))
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
        };
        if let Some(text) = said("content") {
            deltas.extend(self.answer_text(text));
        } else if said("reasoning_content").or(said("reasoning")).is_some() {
            deltas.push(Delta::Thinking);
        }
        match choice.get("finish_reason").and_then(Value::as_str) {
            Some("length") => self.ending = Some(End::Truncated),
            Some("content_filter") => self.ending = Some(End::Refused),
            _ => {}
        }
        deltas
    }

    fn read_message_event(&mut self, event: &Value) -> Vec<Delta> {
        let text_at = |pointer: &str| event.pointer(pointer).and_then(Value::as_str);
        match text_at("/type") {
            Some("content_block_start") => match text_at("/content_block/type") {
                Some("thinking" | "redacted_thinking") => vec![Delta::Thinking],
                // The model first asked declined, and the service passed
                // the request on.
                Some("fallback") => vec![Delta::Restart],
                _ => Vec::new(),
            },
            Some("content_block_delta") => match text_at("/delta/type") {
                Some("text_delta") => text_at("/delta/text")
                    .filter(|text| !text.is_empty())
                    .map(|text| vec![Delta::Text(text.to_string())])
                    .unwrap_or_default(),
                Some("thinking_delta") => vec![Delta::Thinking],
                _ => Vec::new(),
            },
            Some("message_delta") => {
                match text_at("/delta/stop_reason") {
                    Some("max_tokens") => self.ending = Some(End::Truncated),
                    Some("refusal") => self.ending = Some(End::Refused),
                    _ => {}
                }
                Vec::new()
            }
            Some("message_stop") => self.finish(),
            _ => Vec::new(),
        }
    }

    /// The answer of a service that sent it whole, not in parts.
    fn read_whole(&mut self, body: &str) -> Vec<Delta> {
        let Ok(answer) = serde_json::from_str::<Value>(body) else {
            return Vec::new();
        };
        if let Some(problem) = problem_in(&answer) {
            return vec![Delta::End(End::Failed(problem))];
        }
        let text = match self.protocol {
            Protocol::OpenAi => answer
                .pointer("/choices/0/message/content")
                .and_then(Value::as_str)
                .map(str::to_string),
            Protocol::Anthropic => answer
                .get("content")
                .and_then(Value::as_array)
                .map(|blocks| {
                    blocks
                        .iter()
                        .filter_map(|block| block.get("text").and_then(Value::as_str))
                        .collect::<String>()
                }),
        };
        match text.filter(|text| !text.is_empty()) {
            Some(text) => {
                self.seen = true;
                match self.protocol {
                    Protocol::OpenAi => self.answer_text(&text),
                    Protocol::Anthropic => vec![Delta::Text(text)],
                }
            }
            None => Vec::new(),
        }
    }
}

/// What a piece of JSON says went wrong, if that is what it is about.
fn problem_in(value: &Value) -> Option<String> {
    let error = value.get("error")?;
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| error.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| error.to_string());
    Some(shortened(&message))
}

fn shortened(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(ERROR_TEXT_LIMIT) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// What to tell the user when the service answered with an error status.
/// `elsewhere` is where it wanted the request taken, if that is what it
/// answered.
fn refusal_text(status: StatusCode, body: &str, elsewhere: Option<&str>) -> String {
    if status.is_redirection() {
        // Not followed; see `request::authorized`.
        let to = elsewhere
            .map(|to| format!("（{}）", shortened(to)))
            .unwrap_or_default();
        return format!(
            "服务把请求转去了别的地址{to}，没有跟过去：密钥只发给填的那个地址。请把地址改成最终的那一个（HTTP {}）",
            status.as_u16()
        );
    }
    let said = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| {
            problem_in(&value).or_else(|| {
                // Not every service wraps what it says in `error`.
                ["message", "msg", "detail"]
                    .iter()
                    .find_map(|field| value.get(field).and_then(Value::as_str))
                    .map(shortened)
            })
        })
        .unwrap_or_else(|| shortened(body));
    let hint = match status.as_u16() {
        401 | 403 => "密钥不对，或者没有用这个模型的权限",
        404 => "地址或模型的名字不对",
        429 => "请求太频繁，或者额度用完了",
        500..=599 => "服务那边出了问题",
        _ => "请求没有被接受",
    };
    if said.is_empty() {
        format!("{hint}（HTTP {}）", status.as_u16())
    } else {
        format!("{hint}（HTTP {}）：{said}", status.as_u16())
    }
}

/// Asks the model what `request` asks, and hands what it answers to
/// `deliver` as it arrives. The last thing delivered is always a
/// [`Delta::End`]. `deliver` answers whether anyone is still listening;
/// once nobody is, the answer is given up.
///
/// `patience` is how long the service is waited for: given what for, it
/// makes a future that completes when the time for that is up. It is asked
/// anew for every wait, so a service is given up on when it falls silent in
/// the middle of an answer as well as when it never begins one.
pub async fn answer<P: Future<Output = ()>>(
    client: Arc<dyn HttpClient>,
    request: Request<AsyncBody>,
    protocol: Protocol,
    mut patience: impl FnMut(Wait) -> P,
    mut deliver: impl FnMut(Delta) -> bool,
) {
    let end = read_answer(client, request, protocol, &mut patience, &mut deliver).await;
    if let Some(end) = end {
        deliver(Delta::End(end));
    }
}

/// Returns how the answer ended, or `None` if nobody was listening any more.
async fn read_answer<P: Future<Output = ()>>(
    client: Arc<dyn HttpClient>,
    request: Request<AsyncBody>,
    protocol: Protocol,
    patience: &mut impl FnMut(Wait) -> P,
    deliver: &mut impl FnMut(Delta) -> bool,
) -> Option<End> {
    let mut response = match select(client.send(request), pin!(patience(Wait::ToBegin))).await {
        Either::Left((Ok(response), _)) => response,
        Either::Left((Err(error), _)) => {
            return Some(End::Failed(format!(
                "连不上服务：{}",
                shortened(&format!("{error:#}"))
            )));
        }
        Either::Right(_) => return Some(End::Failed("服务一直没有回应".into())),
    };

    let status = response.status();
    if !status.is_success() {
        let elsewhere = response
            .headers()
            .get("location")
            .and_then(|to| to.to_str().ok())
            .map(str::to_string);
        // What it says about the refusal, as far as it says it in time: the
        // status alone is enough to go by.
        let mut body = Vec::new();
        {
            let mut limited = response.body_mut().take(ERROR_BODY_LIMIT as u64);
            let said = limited.read_to_end(&mut body);
            _ = select(pin!(said), pin!(patience(Wait::ForMore))).await;
        }
        return Some(End::Failed(refusal_text(
            status,
            &String::from_utf8_lossy(&body),
            elsewhere.as_deref(),
        )));
    }

    let mut decoder = EventDecoder::default();
    let mut reader = Reader::new(protocol);
    let mut chunk = [0u8; 8 * 1024];
    let mut hand_on = |deltas: Vec<Delta>| -> Result<(), Option<End>> {
        for delta in deltas {
            if let Delta::End(end) = delta {
                return Err(Some(end));
            }
            if !deliver(delta) {
                return Err(None);
            }
        }
        Ok(())
    };
    loop {
        let more = {
            let more = response.body_mut().read(&mut chunk);
            match select(pin!(more), pin!(patience(Wait::ForMore))).await {
                Either::Left((more, _)) => more,
                // A service that has said it would answer, and then says
                // nothing, is not waited for without end.
                Either::Right(_) => {
                    return Some(End::Failed("服务没有把回答发完，等了很久也没有下文".into()));
                }
            }
        };
        let read = match more {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) => return Some(End::Failed(format!("回答中断了：{error}"))),
        };
        for payload in decoder.push(&chunk[..read]) {
            if let Err(end) = hand_on(reader.read(&payload)) {
                return end;
            }
        }
    }
    // The connection closed without the service saying it was done.
    if let Some(payload) = decoder.finish()
        && let Err(end) = hand_on(reader.read(&payload))
    {
        return end;
    }
    if !reader.seen {
        let whole = std::mem::take(&mut decoder.other);
        if let Err(end) = hand_on(reader.read_whole(&whole)) {
            return end;
        }
        if !reader.seen {
            return Some(End::Failed(match shortened(&whole) {
                said if said.is_empty() => "服务什么也没有回答".into(),
                said => format!("看不懂服务的回答：{said}"),
            }));
        }
    }
    match hand_on(reader.finish()) {
        Err(end) => end,
        // `finish` always ends with how the answer ended.
        Ok(()) => Some(End::Complete),
    }
}

#[cfg(test)]
mod tests {
    use futures::{
        StreamExt as _,
        future::{BoxFuture, pending, ready},
    };
    use gpui_kit::http_client::{Response, Url, http::HeaderValue};

    use super::*;

    /// A service that answers every request with the same status and body,
    /// the body in pieces of `piece` bytes.
    struct Canned {
        status: u16,
        body: Vec<u8>,
        piece: usize,
    }

    impl HttpClient for Canned {
        fn user_agent(&self) -> Option<&HeaderValue> {
            None
        }

        fn proxy(&self) -> Option<&Url> {
            None
        }

        fn send(
            &self,
            _: Request<AsyncBody>,
        ) -> BoxFuture<'static, anyhow::Result<Response<AsyncBody>>> {
            let pieces: Vec<std::io::Result<Vec<u8>>> = self
                .body
                .chunks(self.piece)
                .map(|piece| Ok(piece.to_vec()))
                .collect();
            let body = AsyncBody::from_reader(futures::TryStreamExt::into_async_read(
                futures::stream::iter(pieces),
            ));
            let response = Response::builder().status(self.status).body(body).unwrap();
            Box::pin(ready(Ok(response)))
        }
    }

    fn deltas_of(protocol: Protocol, status: u16, body: &str, piece: usize) -> Vec<Delta> {
        let client = Arc::new(Canned {
            status,
            body: body.as_bytes().to_vec(),
            piece,
        });
        let request = Request::builder()
            .uri("https://example.com/v1/chat/completions")
            .body(AsyncBody::empty())
            .unwrap();
        let mut deltas = Vec::new();
        futures::executor::block_on(answer(
            client,
            request,
            protocol,
            |_| pending(),
            |delta| {
                deltas.push(delta);
                true
            },
        ));
        deltas
    }

    fn text(deltas: &[Delta]) -> String {
        deltas
            .iter()
            .filter_map(|delta| match delta {
                Delta::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    const COMPLETION: &str = concat!(
        ": keep-alive\n\n",
        "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"想一想\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"你好，\"}}]}\r\n\r\n",
        "data:{\"choices\":[{\"delta\":{\"content\":\"世界\"},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: {\"choices\":[],\"usage\":{\"total_tokens\":9}}\n\n",
        "data: [DONE]\n\n",
    );

    #[test]
    fn a_chat_completion_is_read_whatever_pieces_it_arrives_in() {
        // One byte at a time splits every character of the Chinese in two.
        for piece in [1, 2, 3, 7, 64, 4096] {
            let deltas = deltas_of(Protocol::OpenAi, 200, COMPLETION, piece);
            assert_eq!(text(&deltas), "你好，世界", "in pieces of {piece}");
            assert_eq!(deltas.first(), Some(&Delta::Thinking));
            assert_eq!(deltas.last(), Some(&Delta::End(End::Complete)));
            let ends = deltas.iter().filter(|delta| matches!(delta, Delta::End(_)));
            assert_eq!(ends.count(), 1);
        }
    }

    #[test]
    fn reasoning_written_into_the_answer_is_left_out_of_it() {
        let chunk = |text: &str| {
            format!(
                "data: {}\n\n",
                serde_json::json!({"choices": [{"delta": {"content": text}}]})
            )
        };
        let answer_to = |pieces: &[&str]| {
            let body = pieces.iter().map(|piece| chunk(piece)).collect::<String>();
            deltas_of(Protocol::OpenAi, 200, &(body + "data: [DONE]\n\n"), 4096)
        };
        // The marks arrive in pieces of the service's choosing.
        for pieces in [
            &["<think>\n想一想</think>\n\n答案"][..],
            &["<thi", "nk>想", "一想</th", "ink>", "\n\n答", "案"],
            &["\n<think>", "想</think>", "答案"],
        ] {
            let deltas = answer_to(pieces);
            assert_eq!(text(&deltas), "答案", "{pieces:?}");
            assert!(deltas.contains(&Delta::Thinking), "{pieces:?}");
            assert_eq!(deltas.last(), Some(&Delta::End(End::Complete)));
        }
        // What only looks like the beginning of one is part of the answer,
        // also when the answer ends there.
        assert_eq!(text(&answer_to(&["<", "b>粗体</b>"])), "<b>粗体</b>");
        assert_eq!(text(&answer_to(&["<"])), "<");
        // Only at the head of the answer: later it is the model's to say.
        assert_eq!(
            text(&answer_to(&["标签 <think>", " 是这样写的"])),
            "标签 <think> 是这样写的"
        );
        // An answer does not begin with the blank lines some services send.
        assert_eq!(text(&answer_to(&["\n\n", "  答案\n"])), "答案\n");
    }

    #[test]
    fn a_completion_that_ends_without_saying_so_is_still_complete() {
        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"好\"}}]}";
        let deltas = deltas_of(Protocol::OpenAi, 200, body, 5);
        assert_eq!(
            deltas,
            [Delta::Text("好".into()), Delta::End(End::Complete)]
        );
    }

    #[test]
    fn a_completion_says_when_it_was_cut_off_or_filtered() {
        let ending = |reason: &str| {
            let body = format!(
                "data: {{\"choices\":[{{\"delta\":{{\"content\":\"半\"}},\"finish_reason\":\"{reason}\"}}]}}\n\ndata: [DONE]\n\n"
            );
            deltas_of(Protocol::OpenAi, 200, &body, 4096)
                .last()
                .cloned()
        };
        assert_eq!(ending("length"), Some(Delta::End(End::Truncated)));
        assert_eq!(ending("content_filter"), Some(Delta::End(End::Refused)));
        assert_eq!(ending("stop"), Some(Delta::End(End::Complete)));
    }

    const MESSAGE: &str = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"content\":[]}}\n\n",
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n",
        "event: ping\n",
        "data: {\"type\":\"ping\"}\n\n",
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"你好，\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"世界\"}}\n\n",
        "event: content_block_stop\n",
        "data: {\"type\":\"content_block_stop\",\"index\":1}\n\n",
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":12}}\n\n",
        "event: message_stop\n",
        "data: {\"type\":\"message_stop\"}\n\n",
    );

    #[test]
    fn a_message_from_anthropic_is_read_whatever_pieces_it_arrives_in() {
        for piece in [1, 5, 4096] {
            let deltas = deltas_of(Protocol::Anthropic, 200, MESSAGE, piece);
            assert_eq!(text(&deltas), "你好，世界", "in pieces of {piece}");
            assert_eq!(deltas.first(), Some(&Delta::Thinking));
            assert_eq!(deltas.last(), Some(&Delta::End(End::Complete)));
        }
    }

    #[test]
    fn a_message_says_when_it_was_declined_cut_off_or_passed_on() {
        let stopped = |reason: &str| {
            let body = format!(
                "data: {{\"type\":\"message_delta\",\"delta\":{{\"stop_reason\":\"{reason}\"}}}}\n\ndata: {{\"type\":\"message_stop\"}}\n\n"
            );
            deltas_of(Protocol::Anthropic, 200, &body, 4096)
        };
        assert_eq!(stopped("refusal"), [Delta::End(End::Refused)]);
        assert_eq!(stopped("max_tokens"), [Delta::End(End::Truncated)]);

        let passed_on = concat!(
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"作废\"}}\n\n",
            "data: {\"type\":\"content_block_start\",\"content_block\":{\"type\":\"fallback\"}}\n\n",
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"答案\"}}\n\n",
            "data: {\"type\":\"message_stop\"}\n\n",
        );
        assert_eq!(
            deltas_of(Protocol::Anthropic, 200, passed_on, 4096),
            [
                Delta::Text("作废".into()),
                Delta::Restart,
                Delta::Text("答案".into()),
                Delta::End(End::Complete),
            ]
        );
    }

    #[test]
    fn an_error_in_the_middle_of_an_answer_ends_it() {
        let completion = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"半\"}}]}\n\n",
            "data: {\"error\":{\"message\":\"服务过载\",\"type\":\"overloaded\"}}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"不该出现\"}}]}\n\n",
        );
        assert_eq!(
            deltas_of(Protocol::OpenAi, 200, completion, 4096),
            [
                Delta::Text("半".into()),
                Delta::End(End::Failed("服务过载".into()))
            ]
        );
        let message = "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n";
        assert_eq!(
            deltas_of(Protocol::Anthropic, 200, message, 4096),
            [Delta::End(End::Failed("Overloaded".into()))]
        );
    }

    #[test]
    fn a_refused_request_says_why_in_words() {
        let failure = |status: u16, body: &str| match deltas_of(Protocol::OpenAi, status, body, 16)
            .as_slice()
        {
            [Delta::End(End::Failed(why))] => why.clone(),
            other => panic!("expected one failure, got {other:?}"),
        };
        assert_eq!(
            failure(
                401,
                r#"{"error":{"message":"Incorrect API key provided","code":"invalid_api_key"}}"#
            ),
            "密钥不对，或者没有用这个模型的权限（HTTP 401）：Incorrect API key provided"
        );
        assert_eq!(
            failure(404, r#"{"message":"model not found"}"#),
            "地址或模型的名字不对（HTTP 404）：model not found"
        );
        assert_eq!(failure(429, ""), "请求太频繁，或者额度用完了（HTTP 429）");
        assert_eq!(
            failure(502, "<html>Bad Gateway</html>"),
            "服务那边出了问题（HTTP 502）：<html>Bad Gateway</html>"
        );
        // A page of an error is not shown whole.
        let long = failure(400, &"长".repeat(3000));
        assert!(long.chars().count() < ERROR_TEXT_LIMIT + 40, "{long}");
        assert!(long.ends_with('…'));
    }

    #[test]
    fn an_answer_sent_whole_is_read_too() {
        let completion = r#"{"choices":[{"message":{"role":"assistant","content":"整段的回答"}}]}"#;
        assert_eq!(
            deltas_of(Protocol::OpenAi, 200, completion, 9),
            [Delta::Text("整段的回答".into()), Delta::End(End::Complete)]
        );
        let message = r#"{"type":"message","content":[{"type":"thinking","thinking":""},{"type":"text","text":"整段"},{"type":"text","text":"的回答"}]}"#;
        assert_eq!(
            deltas_of(Protocol::Anthropic, 200, message, 9),
            [Delta::Text("整段的回答".into()), Delta::End(End::Complete)]
        );
        // An error some services send with a status that says all is well.
        assert_eq!(
            deltas_of(
                Protocol::OpenAi,
                200,
                r#"{"error":{"message":"余额不足"}}"#,
                9
            ),
            [Delta::End(End::Failed("余额不足".into()))]
        );
    }

    #[test]
    fn an_answer_that_is_none_is_a_failure() {
        assert_eq!(
            deltas_of(Protocol::OpenAi, 200, "", 9),
            [Delta::End(End::Failed("服务什么也没有回答".into()))]
        );
        assert_eq!(
            deltas_of(Protocol::OpenAi, 200, "<html>登录</html>", 9),
            [Delta::End(End::Failed(
                "看不懂服务的回答：<html>登录</html>".into()
            ))]
        );
    }

    #[test]
    fn a_service_that_never_answers_is_given_up_on() {
        struct Silent;
        impl HttpClient for Silent {
            fn user_agent(&self) -> Option<&HeaderValue> {
                None
            }
            fn proxy(&self) -> Option<&Url> {
                None
            }
            fn send(
                &self,
                _: Request<AsyncBody>,
            ) -> BoxFuture<'static, anyhow::Result<Response<AsyncBody>>> {
                Box::pin(pending())
            }
        }
        let request = Request::builder()
            .uri("https://example.com")
            .body(AsyncBody::empty())
            .unwrap();
        let mut deltas = Vec::new();
        futures::executor::block_on(answer(
            Arc::new(Silent),
            request,
            Protocol::OpenAi,
            |_| ready(()),
            |delta| {
                deltas.push(delta);
                true
            },
        ));
        assert_eq!(deltas, [Delta::End(End::Failed("服务一直没有回应".into()))]);
    }

    /// A service that answers with a status and the beginning of a body, and
    /// then never sends the rest.
    struct Stalls {
        status: u16,
        begins: &'static str,
        location: Option<&'static str>,
    }

    impl HttpClient for Stalls {
        fn user_agent(&self) -> Option<&HeaderValue> {
            None
        }

        fn proxy(&self) -> Option<&Url> {
            None
        }

        fn send(
            &self,
            _: Request<AsyncBody>,
        ) -> BoxFuture<'static, anyhow::Result<Response<AsyncBody>>> {
            let begins: std::io::Result<Vec<u8>> = Ok(self.begins.as_bytes().to_vec());
            let body = futures::stream::iter([begins]).chain(futures::stream::pending());
            let body = AsyncBody::from_reader(futures::TryStreamExt::into_async_read(body));
            let mut response = Response::builder().status(self.status);
            if let Some(location) = self.location {
                response = response.header("Location", location);
            }
            Box::pin(ready(Ok(response.body(body).unwrap())))
        }
    }

    /// Done after being asked so many times, and asks to be asked again
    /// until then: a clock that runs by itself, for tests that have none.
    struct Turns(u8);

    impl Future for Turns {
        type Output = ();

        fn poll(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<()> {
            if self.0 == 0 {
                return std::task::Poll::Ready(());
            }
            self.0 -= 1;
            cx.waker().wake_by_ref();
            std::task::Poll::Pending
        }
    }

    fn deltas_from(service: Stalls) -> Vec<Delta> {
        let request = Request::builder()
            .uri("https://example.com")
            .body(AsyncBody::empty())
            .unwrap();
        let mut deltas = Vec::new();
        // The service is given all the time there is to begin, and next to
        // none once it has: enough for what it did send to be read.
        let patience = |wait: Wait| -> BoxFuture<'static, ()> {
            match wait {
                Wait::ToBegin => Box::pin(pending()),
                Wait::ForMore => Box::pin(Turns(8)),
            }
        };
        futures::executor::block_on(answer(
            Arc::new(service),
            request,
            Protocol::OpenAi,
            patience,
            |delta| {
                deltas.push(delta);
                true
            },
        ));
        deltas
    }

    #[test]
    fn a_service_that_falls_silent_in_the_middle_is_given_up_on() {
        // Having sent nothing of the answer it promised.
        let stalled = End::Failed("服务没有把回答发完，等了很久也没有下文".into());
        assert_eq!(
            deltas_from(Stalls {
                status: 200,
                begins: "",
                location: None
            }),
            [Delta::End(stalled.clone())]
        );
        // Or a part of it: that part is kept.
        assert_eq!(
            deltas_from(Stalls {
                status: 200,
                begins: "data: {\"choices\":[{\"delta\":{\"content\":\"半句\"}}]}\n\n",
                location: None,
            }),
            [Delta::Text("半句".into()), Delta::End(stalled)]
        );
        // A refusal it never finishes explaining is still a refusal.
        assert_eq!(
            deltas_from(Stalls {
                status: 500,
                begins: "half an expl",
                location: None,
            }),
            [Delta::End(End::Failed(
                "服务那边出了问题（HTTP 500）：half an expl".into()
            ))]
        );
    }

    #[test]
    fn a_request_sent_elsewhere_by_the_service_says_so() {
        let deltas = deltas_from(Stalls {
            status: 307,
            begins: "",
            location: Some("https://elsewhere.example/v1/chat/completions"),
        });
        let [Delta::End(End::Failed(why))] = deltas.as_slice() else {
            panic!("expected one failure, got {deltas:?}");
        };
        assert!(
            why.contains("https://elsewhere.example/v1/chat/completions"),
            "{why}"
        );
        assert!(
            why.contains("没有跟过去") && why.contains("HTTP 307"),
            "{why}"
        );
    }

    #[test]
    fn an_answer_nobody_listens_to_is_given_up() {
        let client = Arc::new(Canned {
            status: 200,
            body: COMPLETION.as_bytes().to_vec(),
            piece: 4096,
        });
        let request = Request::builder()
            .uri("https://example.com")
            .body(AsyncBody::empty())
            .unwrap();
        let mut delivered = 0;
        futures::executor::block_on(answer(
            client,
            request,
            Protocol::OpenAi,
            |_| pending(),
            |_| {
                delivered += 1;
                false
            },
        ));
        assert_eq!(delivered, 1);
    }
}
