//! The user giving their word, in their browser, that the app may act for
//! them, and the tokens that stand for that word.
//!
//! This is OAuth's authorization code flow as Feishu documents it. The
//! browser is sent to Feishu's page with the app's ID; once the user agrees
//! there, Feishu sends the browser on to an address on this machine with a
//! code in it, which [`listen`] is waiting at; the code and the app's
//! secret are then exchanged for a token to make calls with, good for a
//! couple of hours, and one to have the next such token with, good for
//! days and for one use.

use std::{
    cell::Cell,
    hash::{BuildHasher as _, Hasher as _},
    io::{Read as _, Write as _},
    net::{Ipv4Addr, Ipv6Addr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, anyhow, bail};
use gpui_kit::http_client::{AsyncBody, HttpClient, HttpRequestExt as _, RedirectPolicy, Request};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    ACCOUNTS, SCOPES,
    wire::{self, Pause, Refusal},
};

/// The port the browser is sent back to. It is part of an address the user
/// writes into Feishu's console, so it stays what it is.
const CALLBACK_PORT_AS_SHIPPED: u16 = 14258;
/// The rest of that address.
const CALLBACK_PATH: &str = "/feishu/callback";

/// How long before a token runs out it is taken to have: what is begun
/// with it has to be finished with it, and a document with many pictures
/// takes a while.
const MARGIN: u64 = 600;

/// How long a browser is given to say what it came for.
const BROWSER_PATIENCE: Duration = Duration::from_secs(2);
/// How often it is looked whether a browser came, or the waiting was given
/// up.
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// How often the port is tried before it is taken to be someone else's.
const BIND_TRIES: usize = 5;

thread_local! {
    // Read on the main thread, where a login is begun. Per thread, so that
    // tests running side by side each wait on a port of their own.
    static CALLBACK_PORT: Cell<u16> = const { Cell::new(CALLBACK_PORT_AS_SHIPPED) };
}

/// Waits for the browser on `port` from now on, on this thread; zero for
/// whichever port is free. Tests call this, so that two of them never wait
/// on the same one.
pub fn use_callback_port(port: u16) {
    CALLBACK_PORT.set(port);
}

/// The address Feishu sends the browser back to when it is waited for on
/// `port`; `None` for the port the app waits on as it comes, which is the
/// one to write into Feishu's console.
pub fn redirect_uri(port: Option<u16>) -> String {
    let port = port.unwrap_or(CALLBACK_PORT_AS_SHIPPED);
    format!("http://localhost:{port}{CALLBACK_PATH}")
}

/// The app the user registered with Feishu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub secret: String,
}

/// A word no one else can guess, sent along to Feishu and expected back
/// with its answer: an answer without it was not asked for by this app.
pub fn new_state() -> String {
    let random = std::collections::hash_map::RandomState::new();
    let part = |seed: u64| {
        let mut hasher = random.build_hasher();
        hasher.write_u64(seed);
        hasher.finish()
    };
    format!("{:016x}{:016x}", part(1), part(2))
}

/// The page of Feishu's on which the user says the app may act for them;
/// with `wiki`, for reading knowledge bases as well.
pub fn authorize_url(app_id: &str, redirect_uri: &str, state: &str, wiki: bool) -> String {
    format!(
        "{ACCOUNTS}/open-apis/authen/v1/authorize?{}",
        wire::form(&[
            ("client_id", app_id.trim()),
            ("response_type", "code"),
            ("redirect_uri", redirect_uri),
            ("scope", &super::scopes(wiki).join(" ")),
            ("state", state),
        ])
    )
}

/// What the user said on Feishu's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Callback {
    /// Yes: with the code tokens are had for.
    Granted { code: String },
    /// No.
    Denied,
}

/// What the first line of a browser's request says, if it is Feishu's
/// answer to the question asked with `state`.
fn parse_callback(request_line: &str, state: &str) -> Option<Callback> {
    let mut words = request_line.split_whitespace();
    if words.next()? != "GET" {
        return None;
    }
    let (path, query) = words.next()?.split_once('?')?;
    if path != CALLBACK_PATH {
        return None;
    }
    let value = |name: &str| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| unpercent(value))
    };
    if value("state")? != state {
        return None;
    }
    match value("code") {
        Some(code) if !code.is_empty() => Some(Callback::Granted { code }),
        _ => value("error").map(|_| Callback::Denied),
    }
}

/// `text` with every `%XX` in it read as the byte it stands for.
fn unpercent(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut ix = 0;
    while ix < bytes.len() {
        let hex = (bytes[ix] == b'%')
            .then(|| text.get(ix + 1..ix + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match hex {
            Some(byte) => {
                decoded.push(byte);
                ix += 3;
            }
            None => {
                decoded.push(if bytes[ix] == b'+' { b' ' } else { bytes[ix] });
                ix += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// The browser being waited for. Dropped, the waiting ends and the port is
/// free again.
pub struct Listening {
    /// The port it is waited for on.
    pub port: u16,
    answer: Arc<Mutex<Option<Result<Callback>>>>,
    stop: Arc<AtomicBool>,
}

impl Listening {
    /// What the user said, once the browser came with it, or that it never
    /// did; `None` while it is still waited for. This is looked at now and
    /// again by whoever waits, on their own clock: the waiting itself is
    /// on a thread of its own, which wakes nobody.
    pub fn answer(&self) -> Option<Result<Callback>> {
        self.answer.lock().ok()?.take()
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Waits on this machine for the browser to come back from Feishu with the
/// answer to the question asked with `state`, for as long as `patience`.
///
/// Nothing but this machine can reach the port, and nothing but that
/// answer is taken: a request for anything else, or with another `state`,
/// is turned away and the waiting goes on.
pub fn listen(state: String, patience: Duration) -> Result<Listening> {
    let wanted = CALLBACK_PORT.get();
    // A wait given up a moment ago may not have let go of the port yet.
    let mut tries = 0;
    let v4 = loop {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, wanted)) {
            Ok(listener) => break listener,
            Err(_) if tries < BIND_TRIES => {
                tries += 1;
                std::thread::sleep(LOOK_EVERY);
            }
            Err(error) => {
                return Err(error).with_context(|| {
                    format!(
                        "本机的 {wanted} 端口被别的程序占着，接不到飞书的回应；关掉占用它的程序再试"
                    )
                });
            }
        }
    };
    let port = v4.local_addr()?.port();
    // To some browsers `localhost` is ::1 before it is 127.0.0.1.
    let v6 = TcpListener::bind((Ipv6Addr::LOCALHOST, port)).ok();
    let listeners: Vec<TcpListener> = [Some(v4), v6].into_iter().flatten().collect();
    for listener in &listeners {
        listener.set_nonblocking(true)?;
    }

    let answer = Arc::new(Mutex::new(None));
    let stop = Arc::new(AtomicBool::new(false));
    let (tell, stopped) = (answer.clone(), stop.clone());
    std::thread::Builder::new()
        .name("feishu-login".into())
        .spawn(move || {
            let deadline = Instant::now() + patience;
            let outcome = 'waiting: loop {
                if stopped.load(Ordering::Relaxed) {
                    return;
                }
                if Instant::now() >= deadline {
                    break Err(anyhow!(
                        "等了很久也没有等到你在浏览器里同意，这次登录取消了"
                    ));
                }
                let mut came = false;
                for listener in &listeners {
                    if let Ok((browser, _)) = listener.accept() {
                        came = true;
                        if let Some(callback) = answer_browser(browser, &state) {
                            break 'waiting Ok(callback);
                        }
                    }
                }
                if !came {
                    std::thread::sleep(LOOK_EVERY);
                }
            };
            if let Ok(mut answer) = tell.lock() {
                *answer = Some(outcome);
            }
        })
        .context("没能开始等待飞书的回应")?;
    Ok(Listening { port, answer, stop })
}

/// Reads what `browser` asks for and answers it with a page. Returns what
/// the user said, if this was Feishu's answer.
fn answer_browser(mut browser: TcpStream, state: &str) -> Option<Callback> {
    // On some systems it takes after the listener, which does not wait.
    browser.set_nonblocking(false).ok()?;
    browser.set_read_timeout(Some(BROWSER_PATIENCE)).ok()?;
    browser.set_write_timeout(Some(BROWSER_PATIENCE)).ok()?;
    let mut head = Vec::new();
    let mut chunk = [0u8; 1024];
    // The first line is all that is wanted.
    while !head.contains(&b'\n') && head.len() < 8192 {
        match browser.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => head.extend_from_slice(&chunk[..read]),
        }
    }
    let head = String::from_utf8_lossy(&head);
    let request_line = head.lines().next().unwrap_or_default();
    let callback = parse_callback(request_line, state);
    let page = match &callback {
        Some(Callback::Granted { .. }) => {
            page("200 OK", "已授权", "可以关掉这个页面，回到 fastText 了。")
        }
        Some(Callback::Denied) => page(
            "200 OK",
            "没有授权",
            "fastText 不会往你的飞书里放任何东西。可以关掉这个页面了。",
        ),
        None if request_line.contains(CALLBACK_PATH) => page(
            "400 Bad Request",
            "这不是 fastText 在等的回应",
            "回到 fastText，在设置里重新点一次“登录飞书”。",
        ),
        None => page("404 Not Found", "这里什么也没有", ""),
    };
    _ = browser.write_all(page.as_bytes());
    _ = browser.flush();
    callback
}

/// A page for the browser, as the whole answer to its request.
fn page(status: &str, heading: &str, line: &str) -> String {
    let body = format!(
        "<!doctype html><html lang=\"zh\"><head><meta charset=\"utf-8\">\
         <meta name=\"color-scheme\" content=\"light dark\"><title>fastText</title></head>\
         <body style=\"font: 16px/1.6 -apple-system, 'Segoe UI', sans-serif; \
         text-align: center; padding-top: 22vh\"><h2>{heading}</h2><p>{line}</p></body></html>"
    );
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// The tokens that stand for the user's word, and until when each is good,
/// in seconds since 1970.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// The token calls are made with.
    pub access_token: String,
    pub access_until: u64,
    /// The token the next ones are had with, once. There is none where the
    /// app was not allowed to stay let in.
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub refresh_until: Option<u64>,
    /// What the user allowed, as Feishu says it, set apart by spaces.
    #[serde(default)]
    pub scope: String,
}

impl Session {
    /// Whether calls can be made with it as it is.
    pub fn is_fresh(&self, now: u64) -> bool {
        now + MARGIN < self.access_until
    }

    /// Whether new tokens can be had for it without asking the user.
    pub fn can_be_renewed(&self, now: u64) -> bool {
        self.refresh_token.is_some() && self.refresh_until.is_none_or(|until| now + MARGIN < until)
    }

    /// Whether anything can still be done with it.
    pub fn is_over(&self, now: u64) -> bool {
        !self.is_fresh(now) && !self.can_be_renewed(now)
    }

    /// What pushing needs and the user was not asked for, or did not
    /// allow. Nothing where Feishu did not say what was allowed.
    pub fn missing_scopes(&self) -> Vec<&'static str> {
        let allowed: Vec<&str> = self.scope.split_whitespace().collect();
        if allowed.is_empty() {
            return Vec::new();
        }
        SCOPES
            .into_iter()
            .filter(|scope| !allowed.contains(scope))
            .collect()
    }

    /// Whether it may be let read knowledge bases: it was allowed to, or
    /// Feishu did not say what was allowed.
    pub fn may_read_wikis(&self) -> bool {
        let allowed: Vec<&str> = self.scope.split_whitespace().collect();
        allowed.is_empty()
            || ["wiki:wiki:readonly", "wiki:wiki", "wiki:node:read"]
                .iter()
                .any(|scope| allowed.contains(scope))
    }

    /// As it is kept between launches.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// One that was kept, if `json` is one.
    pub fn from_json(json: &str) -> Option<Self> {
        serde_json::from_str(json).ok()
    }
}

/// The tokens in Feishu's answer to a request for them, made at `now`.
///
/// Unlike the answers to calls, this one is not in an envelope: the tokens
/// are beside the code, as OAuth has them, and a refusal says why under
/// `error_description`.
fn parse_session(body: &str, now: u64) -> Result<Session> {
    let answer: Value = serde_json::from_str(body)
        .with_context(|| format!("飞书的回答读不懂：{}", wire::excerpt(body)))?;
    let code = answer.get("code").and_then(Value::as_i64).unwrap_or(0);
    let text = |name: &str| answer.get(name).and_then(Value::as_str);
    if code != 0 || text("error").is_some() {
        let message = text("error_description")
            .or_else(|| text("msg"))
            .or_else(|| text("error"))
            .unwrap_or_default()
            .to_string();
        return Err(Refusal { code, message }.into());
    }
    let seconds = |name: &str| answer.get(name).and_then(Value::as_u64);
    let Some(access_token) = text("access_token").filter(|token| !token.is_empty()) else {
        bail!("飞书的回答里没有令牌：{}", wire::excerpt(body));
    };
    let refresh_token = text("refresh_token")
        .filter(|token| !token.is_empty())
        .map(str::to_string);
    Ok(Session {
        access_token: access_token.to_string(),
        // Two hours is what Feishu gives where it does not say.
        access_until: now + seconds("expires_in").unwrap_or(7200),
        refresh_until: refresh_token
            .as_ref()
            .and_then(|_| seconds("refresh_token_expires_in"))
            .map(|seconds| now + seconds),
        refresh_token,
        scope: text("scope").unwrap_or_default().to_string(),
    })
}

/// A request for tokens, with `fields` saying what they are had for.
fn token_request(app: &App, fields: &[(&str, &str)]) -> Result<Request<AsyncBody>> {
    let mut all = vec![
        ("client_id", app.id.trim()),
        ("client_secret", app.secret.trim()),
    ];
    all.splice(0..0, fields.iter().copied());
    Request::builder()
        .method("POST")
        .uri(format!("{ACCOUNTS}/oauth/v3/token"))
        // The secret goes to Feishu and nowhere it might point to.
        .follow_redirects(RedirectPolicy::NoFollow)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(AsyncBody::from(wire::form(&all)))
        .context("没能写出向飞书要令牌的请求")
}

/// The request that has tokens for the `code` the browser came back with.
fn code_request(app: &App, code: &str, redirect_uri: &str) -> Result<Request<AsyncBody>> {
    token_request(
        app,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri),
        ],
    )
}

/// The request that has the next tokens for the one kept to have them with.
fn renewal_request(app: &App, refresh_token: &str) -> Result<Request<AsyncBody>> {
    token_request(
        app,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ],
    )
}

/// Has tokens for the `code` the browser came back with, at `now`.
pub async fn log_in(
    client: Arc<dyn HttpClient>,
    app: &App,
    code: &str,
    redirect_uri: &str,
    now: u64,
    pause: &Pause,
) -> Result<Session> {
    let body = wire::ask(&client, code_request(app, code, redirect_uri)?, pause).await?;
    parse_session(&body, now)
}

/// Has the next tokens for `refresh_token`, at `now`. The token is used up
/// by this, whatever comes back: what comes back has to be kept.
pub async fn renew(
    client: Arc<dyn HttpClient>,
    app: &App,
    refresh_token: &str,
    now: u64,
    pause: &Pause,
) -> Result<Session> {
    let body = wire::ask(&client, renewal_request(app, refresh_token)?, pause).await?;
    parse_session(&body, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App {
            id: " cli_a1b2 ".into(),
            secret: "s3cret".into(),
        }
    }

    fn body_of(request: Request<AsyncBody>) -> String {
        use futures::AsyncReadExt as _;
        let mut body = String::new();
        futures::executor::block_on(request.into_body().read_to_string(&mut body)).unwrap();
        body
    }

    #[test]
    fn the_user_is_sent_to_feishus_page_with_what_is_asked_of_them() {
        let url = authorize_url(" cli_a1b2 ", &redirect_uri(None), "st4te", false);
        // Knowledge bases are asked for only where the user said to: an
        // app not granted that leave would let no one in.
        assert!(!url.contains("wiki"));
        let with_wiki = authorize_url("cli_a1b2", &redirect_uri(None), "st4te", true);
        assert!(
            with_wiki.contains("%20wiki%3Awiki%3Areadonly&"),
            "{with_wiki}"
        );
        assert_eq!(
            url,
            "https://accounts.feishu.cn/open-apis/authen/v1/authorize\
             ?client_id=cli_a1b2&response_type=code\
             &redirect_uri=http%3A%2F%2Flocalhost%3A14258%2Ffeishu%2Fcallback\
             &scope=docs%3Adocument%3Aimport%20docs%3Adocument.media%3Aupload\
             %20docx%3Adocument%20docx%3Adocument.block%3Aconvert\
             %20docs%3Adocument.media%3Adownload%20offline_access\
             &state=st4te"
        );
    }

    #[test]
    fn only_the_answer_that_was_asked_for_is_taken() {
        let granted = "GET /feishu/callback?code=a-b_c%2D1&state=st4te HTTP/1.1";
        assert_eq!(
            parse_callback(granted, "st4te"),
            Some(Callback::Granted {
                code: "a-b_c-1".into()
            })
        );
        assert_eq!(
            parse_callback(
                "GET /feishu/callback?error=access_denied&state=st4te HTTP/1.1",
                "st4te"
            ),
            Some(Callback::Denied)
        );
        // Another state is another question, or no question of this app's.
        assert_eq!(parse_callback(granted, "other"), None);
        for other in [
            "GET /feishu/callback?code=abc HTTP/1.1",
            "GET /favicon.ico HTTP/1.1",
            "GET /elsewhere?code=abc&state=st4te HTTP/1.1",
            "POST /feishu/callback?code=abc&state=st4te HTTP/1.1",
            "",
        ] {
            assert_eq!(parse_callback(other, "st4te"), None, "{other}");
        }
    }

    #[test]
    fn two_states_are_never_the_same() {
        let (one, other) = (new_state(), new_state());
        assert_eq!(one.len(), 32);
        assert_ne!(one, other);
    }

    /// What a browser sent to `port` with `path` gets back.
    fn browse(port: u16, path: &str) -> String {
        let mut browser = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        write!(browser, "GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        let mut page = String::new();
        browser.read_to_string(&mut page).unwrap();
        page
    }

    /// What the user said, waited for as long as it takes.
    fn answer_of(listening: &Listening) -> Result<Callback> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(answer) = listening.answer() {
                return answer;
            }
            assert!(Instant::now() < deadline, "no answer ever came");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_browser_coming_back_is_heard_on_this_machine() {
        use_callback_port(0);
        let listening = listen("st4te".into(), Duration::from_secs(30)).unwrap();
        assert_eq!(
            redirect_uri(Some(listening.port)),
            format!("http://localhost:{}/feishu/callback", listening.port)
        );

        // What is not the answer is turned away, and the waiting goes on.
        assert!(browse(listening.port, "/favicon.ico").starts_with("HTTP/1.1 404"));
        let forged = browse(listening.port, "/feishu/callback?code=evil&state=guess");
        assert!(forged.starts_with("HTTP/1.1 400"));
        assert!(listening.answer().is_none());

        let page = browse(listening.port, "/feishu/callback?code=c0de&state=st4te");
        assert!(page.starts_with("HTTP/1.1 200 OK"));
        assert!(page.contains("已授权"));
        assert_eq!(
            answer_of(&listening).unwrap(),
            Callback::Granted {
                code: "c0de".into()
            }
        );
        // It is said once.
        assert!(listening.answer().is_none());
    }

    #[test]
    fn waiting_that_is_given_up_frees_the_port() {
        use_callback_port(0);
        let listening = listen("st4te".into(), Duration::from_secs(30)).unwrap();
        let port = listening.port;
        drop(listening);
        // The thread looks up now and again; it is gone well within this.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok() {
                break;
            }
            assert!(Instant::now() < deadline, "the port was never let go");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn waiting_begun_again_at_once_gets_the_port_back() {
        // A port of this test's own, found by asking for any.
        use_callback_port(0);
        let port = listen("one".into(), Duration::from_secs(30)).unwrap().port;
        use_callback_port(port);
        let first = listen("one".into(), Duration::from_secs(30)).unwrap();
        drop(first);
        let second = listen("two".into(), Duration::from_secs(30)).unwrap();
        assert_eq!(second.port, port);
        // While it waits, the port is taken, and that is said.
        let error = listen("three".into(), Duration::from_secs(30))
            .err()
            .unwrap();
        assert!(format!("{error:#}").contains(&port.to_string()));
    }

    #[test]
    fn a_browser_that_never_comes_is_not_waited_for_forever() {
        use_callback_port(0);
        let listening = listen("st4te".into(), Duration::from_millis(60)).unwrap();
        assert!(answer_of(&listening).is_err());
    }

    #[test]
    fn tokens_are_asked_for_with_the_code_and_the_secret() {
        let request = code_request(&app(), "c0de", &redirect_uri(None)).unwrap();
        assert_eq!(request.method(), "POST");
        assert_eq!(
            request.uri().to_string(),
            "https://accounts.feishu.cn/oauth/v3/token"
        );
        assert_eq!(
            request.headers()["Content-Type"],
            "application/x-www-form-urlencoded"
        );
        assert_eq!(
            request.extensions().get::<RedirectPolicy>(),
            Some(&RedirectPolicy::NoFollow)
        );
        assert_eq!(
            body_of(request),
            "grant_type=authorization_code&code=c0de\
             &redirect_uri=http%3A%2F%2Flocalhost%3A14258%2Ffeishu%2Fcallback\
             &client_id=cli_a1b2&client_secret=s3cret"
        );

        let request = renewal_request(&app(), "r3fresh").unwrap();
        assert_eq!(
            body_of(request),
            "grant_type=refresh_token&refresh_token=r3fresh\
             &client_id=cli_a1b2&client_secret=s3cret"
        );
    }

    #[test]
    fn tokens_are_read_with_how_long_they_are_good_for() {
        let session = parse_session(
            r#"{"code":0,"access_token":"u-1","expires_in":7200,
                "refresh_token":"r-1","refresh_token_expires_in":604800,
                "scope":"docs:document:import docs:document.media:upload docx:document docx:document.block:convert docs:document.media:download offline_access",
                "token_type":"Bearer"}"#,
            1000,
        )
        .unwrap();
        assert_eq!(session.access_token, "u-1");
        assert_eq!(session.access_until, 8200);
        assert_eq!(session.refresh_token.as_deref(), Some("r-1"));
        assert_eq!(session.refresh_until, Some(605_800));
        assert!(session.missing_scopes().is_empty());
        assert_eq!(Session::from_json(&session.to_json()), Some(session));
    }

    #[test]
    fn a_session_knows_what_can_still_be_done_with_it() {
        let session = Session {
            access_token: "u-1".into(),
            access_until: 8200,
            refresh_token: Some("r-1".into()),
            refresh_until: Some(605_800),
            scope: "docs:document:import".into(),
        };
        assert!(session.is_fresh(1000));
        // Close to running out counts as run out.
        assert!(!session.is_fresh(8200 - MARGIN));
        assert!(session.can_be_renewed(9000) && !session.is_over(9000));
        assert!(session.is_over(605_800));
        assert_eq!(
            session.missing_scopes(),
            [
                "docs:document.media:upload",
                "docx:document",
                "docx:document.block:convert",
                "docs:document.media:download",
                "offline_access"
            ]
        );

        // Without the token to renew with, it lasts as long as the first.
        let once = Session {
            refresh_token: None,
            refresh_until: None,
            scope: String::new(),
            ..session
        };
        assert!(!once.can_be_renewed(1000) && once.is_over(9000));
        assert!(once.missing_scopes().is_empty());
    }

    #[test]
    fn a_refusal_of_tokens_keeps_why() {
        let error = parse_session(
            r#"{"code":20002,"error":"invalid_client","error_description":"The client secret is invalid."}"#,
            0,
        )
        .unwrap_err();
        assert_eq!(
            error.downcast_ref::<Refusal>(),
            Some(&Refusal {
                code: 20002,
                message: "The client secret is invalid.".into()
            })
        );
        assert!(parse_session(r#"{"code":0}"#, 0).is_err());
        assert!(parse_session("<html>", 0).is_err());
    }
}
