//! How things are written to Feishu and read back from it: the forms its
//! calls take, and the envelope its answers come in.

use std::{
    hash::{BuildHasher as _, Hasher as _},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context as _, Result, anyhow, bail};
use futures::{AsyncReadExt as _, future::BoxFuture};
use gpui_kit::http_client::{AsyncBody, HttpClient, HttpRequestExt as _, RedirectPolicy, Request};
use serde_json::Value;

/// How long Feishu is given to answer one request.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long it is given where the request carries a file, which has to get
/// there first.
const PATIENCE_WITH_A_FILE: Duration = Duration::from_secs(180);

/// Something that is done after a while: how this module waits, given to
/// it by whoever has a clock.
pub type Pause = Arc<dyn Fn(Duration) -> BoxFuture<'static, ()> + Send + Sync>;

/// A request with the user's token on it, which goes to Feishu and nowhere
/// Feishu might point to.
pub fn authorized(
    method: &str,
    url: String,
    token: &str,
) -> gpui_kit::http_client::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(url)
        .follow_redirects(RedirectPolicy::NoFollow)
        .header("Authorization", format!("Bearer {token}"))
}

/// Sends `request` for a file and reads all of it, with what kind of file
/// the answer says it is. Feishu says no in a body of its JSON, which is
/// read as such.
pub async fn fetch(
    client: &Arc<dyn HttpClient>,
    request: Request<AsyncBody>,
    pause: &Pause,
) -> Result<(Vec<u8>, Option<String>)> {
    let read = async {
        let mut response = client.send(request).await.context("没有连上飞书")?;
        let kind = response
            .headers()
            .get("content-type")
            .and_then(|kind| kind.to_str().ok())
            .map(str::to_string);
        let mut body = Vec::new();
        response
            .body_mut()
            .read_to_end(&mut body)
            .await
            .context("飞书的回答没有读完")?;
        anyhow::Ok((response.status(), kind, body))
    };
    let (status, kind, body) =
        match futures::future::select(Box::pin(read), pause(PATIENCE_WITH_A_FILE)).await {
            futures::future::Either::Left((answer, _)) => answer?,
            futures::future::Either::Right(_) => bail!("飞书一直没有回应"),
        };
    let said_in_json = kind.as_deref().is_some_and(|kind| kind.contains("json"));
    if !status.is_success() || said_in_json {
        let said = String::from_utf8_lossy(&body);
        if serde_json::from_str::<Value>(&said).is_ok() {
            data(&said)?;
        }
        bail!("飞书回了 HTTP {}：{}", status.as_u16(), excerpt(&said));
    }
    Ok((body, kind))
}

/// Sends `request` and reads all of the answer. An answer that is not
/// Feishu's, as from something between here and there, is an error; one of
/// Feishu's is returned whatever it says, to be read by what asked.
pub async fn ask(
    client: &Arc<dyn HttpClient>,
    request: Request<AsyncBody>,
    pause: &Pause,
) -> Result<String> {
    ask_for(client, request, pause, PATIENCE).await
}

/// As [`ask`], for a request that carries a file.
pub async fn ask_slowly(
    client: &Arc<dyn HttpClient>,
    request: Request<AsyncBody>,
    pause: &Pause,
) -> Result<String> {
    ask_for(client, request, pause, PATIENCE_WITH_A_FILE).await
}

async fn ask_for(
    client: &Arc<dyn HttpClient>,
    request: Request<AsyncBody>,
    pause: &Pause,
    patience: Duration,
) -> Result<String> {
    let read = async {
        let mut response = client.send(request).await.context("没有连上飞书")?;
        let mut body = String::new();
        response
            .body_mut()
            .read_to_string(&mut body)
            .await
            .context("飞书的回答没有读完")?;
        anyhow::Ok((response.status(), body))
    };
    let (status, body) = match futures::future::select(Box::pin(read), pause(patience)).await {
        futures::future::Either::Left((answer, _)) => answer?,
        futures::future::Either::Right(_) => bail!("飞书一直没有回应"),
    };
    // Feishu says no in the body, with a status that says so too.
    if !status.is_success() && serde_json::from_str::<Value>(&body).is_err() {
        bail!("飞书回了 HTTP {}：{}", status.as_u16(), excerpt(&body));
    }
    Ok(body)
}

/// One field of a form sent as `multipart/form-data`.
pub enum Part<'a> {
    Text(&'a str, &'a str),
    /// A file: the name of its field, what the file is called, and what it
    /// holds. The name is one any server reads the same way, of letters
    /// and digits alone; what the document is called is said in a field of
    /// its own.
    File(&'a str, &'a str, &'a [u8]),
}

/// A form of `parts`, as its body and the `Content-Type` that goes with it.
pub fn multipart(parts: &[Part]) -> (Vec<u8>, String) {
    let boundary = boundary(parts);
    let mut body = Vec::new();
    for part in parts {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        match part {
            Part::Text(name, value) => {
                body.extend_from_slice(
                    format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
                );
                body.extend_from_slice(value.as_bytes());
            }
            Part::File(name, file_name, bytes) => {
                body.extend_from_slice(
                    format!(
                        "Content-Disposition: form-data; name=\"{name}\"; \
                         filename=\"{file_name}\"\r\n\
                         Content-Type: application/octet-stream\r\n\r\n"
                    )
                    .as_bytes(),
                );
                body.extend_from_slice(bytes);
            }
        }
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (body, format!("multipart/form-data; boundary={boundary}"))
}

/// A line that sets the parts of a form apart, and is in none of them.
fn boundary(parts: &[Part]) -> String {
    let random = std::collections::hash_map::RandomState::new();
    let mut seed = 0u64;
    loop {
        let mut hasher = random.build_hasher();
        hasher.write_u64(seed);
        let boundary = format!("fasttext-{:016x}", hasher.finish());
        let taken = parts.iter().any(|part| {
            let held = match part {
                Part::Text(_, value) => value.as_bytes(),
                Part::File(_, _, bytes) => bytes,
            };
            held.windows(boundary.len())
                .any(|window| window == boundary.as_bytes())
        });
        if !taken {
            return boundary;
        }
        seed += 1;
    }
}

/// `fields` as a form sent as `application/x-www-form-urlencoded`.
pub fn form(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(name, value)| format!("{}={}", percent(name), percent(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// `text` with everything but letters, digits and `-._~` written as `%XX`.
pub fn percent(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// Feishu saying no: the number it gives the reason, and its own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: i64,
    pub message: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "飞书没有接受（{}）：{}", self.code, self.message)
    }
}

impl std::error::Error for Refusal {}

/// What an answer of Feishu's carries, out of the envelope it comes in:
/// `{"code": 0, "msg": "success", "data": {…}}`. A code other than zero is
/// a [`Refusal`], whatever the HTTP status was.
pub fn data(body: &str) -> Result<Value> {
    let mut answer: Value = serde_json::from_str(body)
        .with_context(|| format!("飞书的回答读不懂：{}", excerpt(body)))?;
    let code = answer
        .get("code")
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow!("飞书的回答读不懂：{}", excerpt(body)))?;
    if code != 0 {
        let message = answer
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        return Err(Refusal { code, message }.into());
    }
    Ok(answer
        .get_mut("data")
        .map(Value::take)
        .unwrap_or(Value::Null))
}

/// The beginning of `body`, short enough to show.
pub fn excerpt(body: &str) -> String {
    let body = body.trim();
    match body.char_indices().nth(160) {
        Some((end, _)) => format!("{}…", &body[..end]),
        None => body.to_string(),
    }
}

/// The text called `name` in `value`, which has to be there.
pub fn text_of<'a>(value: &'a Value, name: &str) -> Result<&'a str> {
    value
        .get(name)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| anyhow!("飞书的回答里没有 {name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_of_parts_sets_them_apart_by_a_line_none_of_them_has() {
        let (body, kind) = multipart(&[
            Part::Text("file_name", "笔记.md"),
            Part::File("file", "document.md", "# 标题\n".as_bytes()),
        ]);
        let boundary = kind.strip_prefix("multipart/form-data; boundary=").unwrap();
        let body = String::from_utf8(body).unwrap();
        assert_eq!(
            body,
            format!(
                "--{boundary}\r\n\
                 Content-Disposition: form-data; name=\"file_name\"\r\n\r\n\
                 笔记.md\r\n\
                 --{boundary}\r\n\
                 Content-Disposition: form-data; name=\"file\"; filename=\"document.md\"\r\n\
                 Content-Type: application/octet-stream\r\n\r\n\
                 # 标题\n\r\n\
                 --{boundary}--\r\n"
            )
        );
        assert_eq!(body.matches(boundary).count(), 3);
    }

    #[test]
    fn a_form_of_fields_is_written_so_that_nothing_in_it_is_read_as_its_own() {
        assert_eq!(
            form(&[("scope", "a:b c"), ("名", "值&=")]),
            "scope=a%3Ab%20c&%E5%90%8D=%E5%80%BC%26%3D"
        );
    }

    #[test]
    fn an_answer_is_taken_out_of_its_envelope() {
        let answer = data(r#"{"code":0,"msg":"success","data":{"ticket":"t1"}}"#).unwrap();
        assert_eq!(text_of(&answer, "ticket").unwrap(), "t1");
        assert!(text_of(&answer, "token").is_err());
        // Some calls answer with nothing beside the code.
        assert_eq!(data(r#"{"code":0}"#).unwrap(), Value::Null);
    }

    #[test]
    fn a_refusal_keeps_feishus_number_and_words() {
        let error = data(r#"{"code":99991672,"msg":"Access denied"}"#).unwrap_err();
        assert_eq!(
            error.downcast_ref::<Refusal>(),
            Some(&Refusal {
                code: 99991672,
                message: "Access denied".into()
            })
        );
        assert!(data("<html>502</html>").is_err());
        assert!(data(r#"{"msg":"no code"}"#).is_err());
    }
}
