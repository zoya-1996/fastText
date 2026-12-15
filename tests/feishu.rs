//! UI integration tests of pushing to Feishu: the real workspace in a
//! headless window, with Feishu played by the test. The browser the user
//! agrees in is played by the test too, over a real connection to the port
//! the app waits on.

mod common;

use std::{
    collections::VecDeque,
    io::{Read as _, Write as _},
    net::{Ipv4Addr, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use common::*;
use fasttext::{
    actions::*,
    feishu::{self, Session},
    keys::KeyStore,
    settings::Settings,
    workspace::{FeishuPush, FeishuSetup, ViewMode, Workspace},
};
use futures::AsyncReadExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, TestAppContext,
    component::input::{Redo, Undo},
    http_client::{AsyncBody, FakeHttpClient, Method, Response},
};
use serde_json::{Value, json};

const KEYS_FILE: &str = "feishu-keys.json";

/// What Feishu was asked.
#[derive(Debug, Clone)]
struct Asked {
    method: Method,
    address: String,
    /// Who asked, as the header says it.
    token: Option<String>,
    kind: Option<String>,
    body: String,
}

/// What Feishu says to each of the calls, as a status and a body.
struct Replies {
    token: (u16, String),
    upload: (u16, String),
    import: (u16, String),
    /// To the questions about an import, in turn; the last one stays.
    results: VecDeque<String>,
    /// The blocks of the document that was imported.
    blocks: String,
    /// To a picture being put into a block.
    show: (u16, String),
    /// To a picture of a document being asked for: a status, what it is,
    /// and what kind of file the answer says it is.
    picture: (u16, Vec<u8>, &'static str),
    /// The blocks of the document once it was changed by a push, where
    /// they are other than `blocks`.
    blocks_after: Option<String>,
    /// Whether the document was changed by a push.
    changed: bool,
    /// Whether the next listing of the blocks says the document is gone.
    gone_once: bool,
    /// To making blocks of Markdown, where it is not to be done.
    convert: Option<(u16, String)>,
}

/// Feishu, played by the test. It keeps what it was asked.
#[derive(Clone)]
struct Feishu {
    asked: Arc<Mutex<Vec<Asked>>>,
    replies: Arc<Mutex<Replies>>,
}

fn tokens(access: &str, refresh: &str) -> String {
    json!({
        "code": 0,
        "access_token": access,
        "expires_in": 7200,
        "refresh_token": refresh,
        "refresh_token_expires_in": 604_800,
        "scope": feishu::SCOPES.join(" "),
        "token_type": "Bearer",
    })
    .to_string()
}

fn result(result: Value) -> String {
    json!({"code": 0, "msg": "success", "data": {"result": result}}).to_string()
}

fn imported(url: &str) -> String {
    result(json!({
        "ticket": "7369",
        "type": "docx",
        "job_status": 0,
        "job_error_msg": "success",
        "token": "doc1",
        "url": url,
    }))
}

const DOCUMENT_URL: &str = "https://example.feishu.cn/docx/doc1";

/// A block of a document: what it is, what is in it, and for a place for
/// a picture, the picture it has (none for an empty one).
fn block(id: &str, kind: i64, children: &[&str], picture: Option<&str>) -> Value {
    let mut block = json!({
        "block_id": id,
        "block_type": kind,
        "parent_id": "doc1",
        "children": children,
    });
    if let Some(picture) = picture {
        block["image"] = json!({"token": picture, "width": 100, "height": 100});
    }
    block
}

/// What Feishu makes of the Markdown in `asked`, a request to convert it:
/// a paragraph a stretch between blank lines, and a picture for one that is
/// a picture, with the address it was written with.
fn converted(asked: &str) -> String {
    let asked: Value = serde_json::from_str(asked).unwrap();
    let markdown = asked["content"].as_str().unwrap();
    let (mut first, mut made, mut pictures) = (Vec::new(), Vec::new(), Vec::new());
    for (ix, stretch) in markdown.split("\n\n").map(str::trim).filter(|s| !s.is_empty()).enumerate() {
        let id = format!("made{ix}");
        if let Some(address) = stretch
            .strip_prefix("![")
            .and_then(|rest| rest.split_once("]("))
            .and_then(|(_, rest)| rest.strip_suffix(')'))
        {
            made.push(json!({"block_id": id, "parent_id": "", "block_type": 27,
                             "image": {"token": "", "width": 100, "height": 100}}));
            pictures.push(json!({"block_id": id, "image_url": address}));
        } else {
            made.push(json!({"block_id": id, "parent_id": "", "block_type": 2,
                             "text": {"elements": [{"text_run": {"content": stretch}}]}}));
        }
        first.push(id);
    }
    json!({"code": 0, "data": {
        "first_level_block_ids": first,
        "blocks": made,
        "block_id_to_image_urls": pictures,
    }})
    .to_string()
}

/// What Feishu says of the blocks put in by `asked`: each given a name of
/// its own.
fn inserted(asked: &str) -> String {
    let asked: Value = serde_json::from_str(asked).unwrap();
    let relations: Vec<Value> = asked["descendants"]
        .as_array()
        .unwrap()
        .iter()
        .map(|block| {
            let made = block["block_id"].as_str().unwrap();
            json!({"temporary_block_id": made, "block_id": format!("real-{made}")})
        })
        .collect();
    json!({"code": 0, "data": {"block_id_relations": relations}}).to_string()
}

fn blocks(items: Vec<Value>) -> String {
    json!({"code": 0, "msg": "success", "data": {"items": items, "has_more": false}}).to_string()
}

/// What a picture's file holds, which is not text.
const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\n\xff\xfe picture";

impl Feishu {
    /// Puts Feishu in the place of the network, taking everything.
    fn start(cx: &mut TestAppContext) -> Self {
        let feishu = Self {
            asked: Arc::default(),
            replies: Arc::new(Mutex::new(Replies {
                token: (200, tokens("u-1", "r-1")),
                upload: (
                    200,
                    json!({"code": 0, "msg": "success", "data": {"file_token": "box1"}})
                        .to_string(),
                ),
                import: (
                    200,
                    json!({"code": 0, "msg": "success", "data": {"ticket": "7369"}}).to_string(),
                ),
                results: VecDeque::from([
                    result(json!({"job_status": 1})),
                    result(json!({"job_status": 2})),
                    imported(DOCUMENT_URL),
                ]),
                blocks: blocks(vec![
                    block("doc1", 1, &["t1"], None),
                    block("t1", 2, &[], None),
                ]),
                show: (200, json!({"code": 0, "data": {}}).to_string()),
                picture: (200, PICTURE.to_vec(), "image/png"),
                blocks_after: None,
                changed: false,
                gone_once: false,
                convert: None,
            })),
        };
        let (asked, replies) = (feishu.asked.clone(), feishu.replies.clone());
        let client = FakeHttpClient::create(move |request| {
            let (asked, replies) = (asked.clone(), replies.clone());
            async move {
                let (parts, mut body) = request.into_parts();
                // A picture is not text; what of it is, is kept.
                let mut sent = Vec::new();
                body.read_to_end(&mut sent).await?;
                let sent = String::from_utf8_lossy(&sent).into_owned();
                let header = |name: &str| {
                    parts
                        .headers
                        .get(name)
                        .map(|value| value.to_str().unwrap().to_string())
                };
                let address = parts.uri.to_string();
                asked.lock().unwrap().push(Asked {
                    method: parts.method.clone(),
                    address: address.clone(),
                    token: header("Authorization"),
                    kind: header("Content-Type"),
                    body: sent.clone(),
                });
                let mut replies = replies.lock().unwrap();
                if address.contains("/open-apis/drive/v1/medias/") && address.ends_with("/download")
                {
                    let (status, picture, kind) = replies.picture.clone();
                    return Ok(Response::builder()
                        .status(status)
                        .header("Content-Type", kind)
                        .body(AsyncBody::from(picture))
                        .unwrap());
                }
                let (status, body) = if address.ends_with("/oauth/v3/token") {
                    replies.token.clone()
                } else if address.ends_with("/medias/upload_all") {
                    replies.upload.clone()
                } else if address.ends_with("/import_tasks") {
                    replies.import.clone()
                } else if address.contains("/import_tasks/") {
                    let next = if replies.results.len() > 1 {
                        replies.results.pop_front().unwrap()
                    } else {
                        replies.results[0].clone()
                    };
                    (200, next)
                } else if address.ends_with("/docx/v1/documents/blocks/convert") {
                    replies.convert.clone().unwrap_or_else(|| (200, converted(&sent)))
                } else if address.contains("/children/batch_delete") {
                    replies.changed = true;
                    (200, json!({"code": 0, "data": {"document_revision_id": 9}}).to_string())
                } else if address.contains("/descendant") {
                    replies.changed = true;
                    (200, inserted(&sent))
                } else if address.contains("/docx/v1/documents/doc1/blocks?") {
                    if std::mem::take(&mut replies.gone_once) {
                        (404, json!({"code": 1770003, "msg": "resource deleted"}).to_string())
                    } else if replies.changed && replies.blocks_after.is_some() {
                        (200, replies.blocks_after.clone().unwrap())
                    } else {
                        (200, replies.blocks.clone())
                    }
                } else if address.contains("/docx/v1/documents/doc1/blocks/") {
                    replies.show.clone()
                } else {
                    (404, "not found".to_string())
                };
                Ok(Response::builder()
                    .status(status)
                    .body(AsyncBody::from(body))
                    .unwrap())
            }
        });
        cx.update(|cx| cx.set_http_client(client));
        feishu
    }

    fn reply(&self, change: impl FnOnce(&mut Replies)) {
        change(&mut self.replies.lock().unwrap());
    }

    fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }

    /// What was asked of the call whose address ends with `call`.
    fn asked_of(&self, call: &str) -> Vec<Asked> {
        self.asked()
            .into_iter()
            .filter(|asked| asked.address.ends_with(call))
            .collect()
    }

    /// What was asked of the calls whose address has `call` in it.
    fn asked_of_containing(&self, call: &str) -> Vec<Asked> {
        self.asked()
            .into_iter()
            .filter(|asked| asked.address.contains(call))
            .collect()
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// A window on settings that have the user's app in them, and with it the
/// tokens `session` if the user is to be let in already. Returns the
/// directory the settings are kept in as well.
fn open_connected(
    session: Option<Session>,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<Workspace>, PathBuf) {
    // Each test waits for its browser on a port of its own.
    fasttext::feishu::use_callback_port(0);
    let mut kept_in = PathBuf::new();
    let (window, workspace) = open_workspace_with(
        |settings, directory| {
            settings.view_mode = ViewMode::Live;
            settings.feishu.app_id = "cli_a1b2".into();
            let mut keys = KeyStore::open_file(directory, KEYS_FILE);
            keys.set("app-secret", "s3cret").unwrap();
            if let Some(session) = session {
                keys.set("session", &session.to_json()).unwrap();
            }
            kept_in = directory.to_path_buf();
        },
        cx,
    );
    (window, workspace, kept_in)
}

/// Tokens good for a while yet.
fn fresh_session() -> Session {
    Session {
        access_token: "u-kept".into(),
        access_until: now() + 7000,
        refresh_token: Some("r-kept".into()),
        refresh_until: Some(now() + 600_000),
        scope: feishu::SCOPES.join(" "),
    }
}

fn kept_session(directory: &Path) -> Option<Session> {
    Session::from_json(KeyStore::open_file(directory, KEYS_FILE).get("session")?)
}

fn update<R>(
    workspace: &Entity<Workspace>,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    update: impl FnOnce(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>) -> R,
) -> R {
    let result = cx
        .update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| update(workspace, window, cx))
        })
        .unwrap();
    settle(window, cx);
    result
}

/// Presses a button of the settings, wherever on their page it is.
fn press(id: &'static str, window: AnyWindowHandle, cx: &mut TestAppContext) {
    reveal_in_settings(id, window, cx);
    click(id, window, cx);
}

fn setup(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> FeishuSetup {
    cx.update(|cx| workspace.read(cx).feishu_setup(cx))
}

fn push_state(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> FeishuPush {
    cx.update(|cx| workspace.read(cx).feishu_push().clone())
}

/// Lets the app's clock run on until `done`, as while Feishu is asked how
/// an import is going, and waits for what happens off it, as a browser
/// being heard.
fn wait_until(
    what: &str,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    mut done: impl FnMut(&mut TestAppContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        settle(window, cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "never came: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What is written in the address `url` under `name`.
fn query(url: &str, name: &str) -> String {
    let (_, query) = url.split_once('?').unwrap();
    let value = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
        .unwrap_or_else(|| panic!("{url} has no {name}"));
    // Enough of percent-decoding for what these addresses hold.
    value
        .replace("%3A", ":")
        .replace("%2F", "/")
        .replace("%20", " ")
}

/// The browser coming back from Feishu to `redirect_uri` with `query`.
/// Returns the page it is shown.
fn browser_comes_back(redirect_uri: &str, query: &str) -> String {
    let rest = redirect_uri.strip_prefix("http://localhost:").unwrap();
    let (port, path) = rest.split_once('/').unwrap();
    let mut browser = TcpStream::connect((Ipv4Addr::LOCALHOST, port.parse().unwrap())).unwrap();
    write!(
        browser,
        "GET /{path}?{query} HTTP/1.1\r\nHost: localhost\r\n\r\n"
    )
    .unwrap();
    let mut page = String::new();
    browser.read_to_string(&mut page).unwrap();
    page
}

#[gpui_kit::test]
fn pushing_before_feishu_is_connected_leads_to_where_it_is(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    let feishu = Feishu::start(cx);
    type_text("正文", window, cx);

    dispatch(PushToFeishu, window, cx);
    assert!(cx.update(|cx| workspace.read(cx).settings_are_open()));
    assert!(has("feishu-app-id", window, cx) && has("feishu-secret", window, cx));
    assert_eq!(setup(&workspace, cx), FeishuSetup::NoAppId);
    // Nothing was sent anywhere.
    assert!(feishu.asked().is_empty());
    assert_eq!(push_state(&workspace, cx), FeishuPush::NotYet);

    // The menu's way to these settings is the same place.
    dispatch(ToggleSettings, window, cx);
    assert!(!cx.update(|cx| workspace.read(cx).settings_are_open()));
    dispatch(OpenFeishuSettings, window, cx);
    assert!(has("feishu-log-in", window, cx));
}

#[gpui_kit::test]
fn the_app_is_filled_in_and_the_user_agrees_in_the_browser(cx: &mut TestAppContext) {
    fasttext::feishu::use_callback_port(0);
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    let feishu = Feishu::start(cx);
    let directory = Settings::directory().unwrap();

    dispatch(OpenFeishuSettings, window, cx);
    assert_eq!(setup(&workspace, cx), FeishuSetup::NoAppId);
    // With no app filled in, logging in and pushing cannot be asked for,
    // and the page says what each waits for: a button that is greyed out
    // and says nothing reads as broken.
    let waits = |cx: &mut TestAppContext| {
        let setup = setup(&workspace, cx);
        (setup.keeps_from_logging_in(), setup.keeps_from_pushing())
    };
    let (login, push) = waits(cx);
    assert!(login.is_some_and(|why| why.contains("App ID") && why.contains("App Secret")));
    assert!(push.is_some_and(|why| why.contains("应用") && why.contains("登录")));
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.set_feishu_app("cli_a1b2", "", window, cx);
    });
    assert_eq!(setup(&workspace, cx), FeishuSetup::NoSecret);
    let (login, _) = waits(cx);
    assert!(login.is_some_and(|why| why.contains("App Secret") && !why.contains("App ID")));
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.set_feishu_app("cli_a1b2", "s3cret", window, cx);
    });
    assert_eq!(setup(&workspace, cx), FeishuSetup::LoggedOut);
    // The app is there: logging in waits for nothing, pushing for that.
    let (login, push) = waits(cx);
    assert_eq!(login, None);
    assert!(push.is_some_and(|why| why.contains("登录") && !why.contains("应用")));
    assert_eq!(FeishuSetup::LoggedIn.keeps_from_logging_in(), None);
    assert_eq!(FeishuSetup::LoggedIn.keeps_from_pushing(), None);
    // The ID is in the settings; the secret is not, and has its own file.
    assert_eq!(Settings::load().feishu.app_id, "cli_a1b2");
    let settings = std::fs::read_to_string(directory.join("settings.json")).unwrap();
    assert!(!settings.contains("s3cret"));
    assert_eq!(
        KeyStore::open_file(&directory, KEYS_FILE).get("app-secret"),
        Some("s3cret")
    );

    // Logging in sends the browser to Feishu's page, and waits.
    press("feishu-log-in", window, cx);
    assert_eq!(setup(&workspace, cx), FeishuSetup::Waiting);
    let page = cx.opened_url().expect("the browser was sent somewhere");
    assert!(page.starts_with("https://accounts.feishu.cn/open-apis/authen/v1/authorize?"));
    assert_eq!(query(&page, "client_id"), "cli_a1b2");
    assert_eq!(
        query(&page, "scope"),
        "docs:document:import docs:document.media:upload docx:document \
         docx:document.block:convert docs:document.media:download offline_access"
    );
    let (redirect_uri, state) = (query(&page, "redirect_uri"), query(&page, "state"));
    assert!(redirect_uri.starts_with("http://localhost:"));
    assert!(redirect_uri.ends_with("/feishu/callback"));

    // An answer nobody asked for is turned away, and the waiting goes on.
    let forged = browser_comes_back(&redirect_uri, "code=evil&state=guessed");
    assert!(forged.starts_with("HTTP/1.1 400"));
    settle(window, cx);
    assert_eq!(setup(&workspace, cx), FeishuSetup::Waiting);
    assert!(feishu.asked().is_empty());

    // The user agreed: the browser comes back with a code, and the code is
    // exchanged for tokens.
    let agreed = browser_comes_back(&redirect_uri, &format!("code=c0de&state={state}"));
    assert!(agreed.starts_with("HTTP/1.1 200") && agreed.contains("已授权"));
    wait_until("the login", window, cx, |cx| {
        setup(&workspace, cx) == FeishuSetup::LoggedIn
    });
    let asked = feishu.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].method, Method::POST);
    assert_eq!(
        asked[0].address,
        "https://accounts.feishu.cn/oauth/v3/token"
    );
    assert_eq!(
        asked[0].kind.as_deref(),
        Some("application/x-www-form-urlencoded")
    );
    for field in [
        "grant_type=authorization_code",
        "code=c0de",
        "client_id=cli_a1b2",
        "client_secret=s3cret",
    ] {
        assert!(asked[0].body.contains(field), "{}", asked[0].body);
    }
    assert!(cx.update(|cx| workspace.read(cx).feishu_login_trouble().is_none()));

    // The tokens are kept beside the secret, for the next launch.
    let kept = kept_session(&directory).expect("the tokens are kept");
    assert_eq!(kept.access_token, "u-1");
    assert_eq!(kept.refresh_token.as_deref(), Some("r-1"));
    assert!(has("feishu-log-out", window, cx));

    // Logging out forgets them, and the secret stays.
    press("feishu-log-out", window, cx);
    assert_eq!(setup(&workspace, cx), FeishuSetup::LoggedOut);
    assert_eq!(kept_session(&directory), None);
    assert_eq!(
        KeyStore::open_file(&directory, KEYS_FILE).get("app-secret"),
        Some("s3cret")
    );
}

#[gpui_kit::test]
fn a_user_who_says_no_is_not_logged_in(cx: &mut TestAppContext) {
    let (window, workspace, directory) = open_connected(None, cx);
    let feishu = Feishu::start(cx);
    dispatch(OpenFeishuSettings, window, cx);

    press("feishu-log-in", window, cx);
    let page = cx.opened_url().unwrap();
    let (redirect_uri, state) = (query(&page, "redirect_uri"), query(&page, "state"));
    let shown = browser_comes_back(&redirect_uri, &format!("error=access_denied&state={state}"));
    assert!(shown.contains("没有授权"));
    wait_until("the answer", window, cx, |cx| {
        setup(&workspace, cx) == FeishuSetup::LoggedOut
    });
    assert!(has("feishu-login-trouble", window, cx));
    assert!(feishu.asked().is_empty());
    assert_eq!(kept_session(&directory), None);

    // Waiting can be given up, and begun again.
    press("feishu-log-in", window, cx);
    assert_eq!(setup(&workspace, cx), FeishuSetup::Waiting);
    assert!(!has("feishu-login-trouble", window, cx));
    press("feishu-cancel-login", window, cx);
    assert_eq!(setup(&workspace, cx), FeishuSetup::LoggedOut);

    // Tokens Feishu refuses to give leave the user out, with why.
    feishu.reply(|replies| {
        replies.token = (
            400,
            json!({"code": 20002, "error": "invalid_client",
                   "error_description": "The client secret is invalid."})
            .to_string(),
        );
    });
    press("feishu-log-in", window, cx);
    let page = cx.opened_url().unwrap();
    let (redirect_uri, state) = (query(&page, "redirect_uri"), query(&page, "state"));
    browser_comes_back(&redirect_uri, &format!("code=c0de&state={state}"));
    wait_until("the refusal", window, cx, |cx| {
        cx.update(|cx| workspace.read(cx).feishu_login_trouble().is_some())
    });
    let trouble = cx.update(|cx| {
        workspace
            .read(cx)
            .feishu_login_trouble()
            .unwrap()
            .to_string()
    });
    assert!(
        trouble.contains("20002") && trouble.contains("App Secret"),
        "{trouble}"
    );
    assert_eq!(setup(&workspace, cx), FeishuSetup::LoggedOut);
    assert_eq!(kept_session(&directory), None);
}

#[gpui_kit::test]
fn the_document_showing_is_pushed_and_where_it_went_is_said(cx: &mut TestAppContext) {
    let (window, workspace, _) = open_connected(Some(fresh_session()), cx);
    let feishu = Feishu::start(cx);
    let scratch = Scratch::new("feishu-push");
    std::fs::create_dir_all(scratch.dir().join("assets")).unwrap();
    std::fs::write(scratch.dir().join("assets/a.png"), PICTURE).unwrap();
    let note = scratch.file(
        "周报.md",
        "# 本周\n\n正文 **重点**\n\n![本机](assets/a.png)\n\n![网上](https://example.com/b.png)\n",
    );
    open(&note, &workspace, window, cx);
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.set_feishu_folder(
            "https://example.feishu.cn/drive/folder/fldr1?from=space",
            window,
            cx,
        );
    });
    // What is on the page goes, saved or not.
    update(&workspace, window, cx, |workspace, window, cx| {
        let end = workspace.active_document().read(cx).text(cx).len();
        workspace.active_document().update(cx, |document, cx| {
            document.editor().update(cx, |editor, cx| {
                editor.set_selected_range(end..end, cx);
                editor.insert("\n没存的一行\n", window, cx);
            });
        });
    });
    assert!(is_dirty(&workspace, cx));
    // Feishu makes a place for each picture: the one on the network it
    // fetched, the one on this machine it could not.
    feishu.reply(|replies| {
        replies.blocks = blocks(vec![
            block("doc1", 1, &["t1", "local", "web"], None),
            block("t1", 2, &[], None),
            block("web", 27, &[], Some("fetched")),
            block("local", 27, &[], Some("")),
        ]);
    });

    dispatch(PushToFeishu, window, cx);
    assert_eq!(
        push_state(&workspace, cx),
        FeishuPush::Pushing("周报".into())
    );
    wait_until("the push", window, cx, |cx| {
        matches!(push_state(&workspace, cx), FeishuPush::Done { .. })
    });
    assert_eq!(
        push_state(&workspace, cx),
        FeishuPush::Done {
            title: "周报".into(),
            url: DOCUMENT_URL.into(),
            updated: false,
            pictures: 1,
            notes: Vec::new(),
        }
    );

    // The file went up as it is written, under the user's token; the
    // picture from this machine under a name any reader takes.
    let uploads = feishu.asked_of("/open-apis/drive/v1/medias/upload_all");
    assert_eq!(uploads.len(), 2);
    assert_eq!(uploads[0].token.as_deref(), Some("Bearer u-kept"));
    assert!(
        uploads[0]
            .kind
            .as_deref()
            .unwrap()
            .starts_with("multipart/form-data; boundary=")
    );
    for part in [
        "name=\"file_name\"\r\n\r\n周报.md\r\n",
        "name=\"parent_type\"\r\n\r\nccm_import_open\r\n",
        "name=\"extra\"\r\n\r\n{\"obj_type\":\"docx\",\"file_extension\":\"md\"}\r\n",
        "# 本周\n\n正文 **重点**\n\n![本机](fasttext-picture-1.png)\n\n",
        "![网上](https://example.com/b.png)\n",
        "没存的一行",
    ] {
        assert!(
            uploads[0].body.contains(part),
            "{part:?} is not in the upload"
        );
    }

    // It was imported as a document into the folder the settings name.
    let imports = feishu.asked_of("/open-apis/drive/v1/import_tasks");
    assert_eq!(imports.len(), 1);
    assert_eq!(imports[0].token.as_deref(), Some("Bearer u-kept"));
    assert_eq!(
        serde_json::from_str::<Value>(&imports[0].body).unwrap(),
        json!({
            "file_extension": "md",
            "file_token": "box1",
            "type": "docx",
            "file_name": "周报",
            "point": {"mount_type": 1, "mount_key": "fldr1"},
        })
    );
    // And Feishu was asked how it went until it was done: twice it was
    // still at it.
    let questions = feishu.asked_of("/open-apis/drive/v1/import_tasks/7369");
    assert_eq!(questions.len(), 3);
    assert!(questions.iter().all(|asked| asked.method == Method::GET));

    // Then the picture from this machine: the document's blocks were
    // listed, and it went up to the place that was empty, the first
    // picture's, though that was listed last. Once it was there, they were
    // listed again: what Feishu made of the document is kept, to bring
    // back what is done to it there.
    let listed =
        feishu.asked_of("/docx/v1/documents/doc1/blocks?page_size=500&document_revision_id=-1");
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|asked| asked.method == Method::GET));
    assert!(
        listed
            .iter()
            .all(|asked| asked.token.as_deref() == Some("Bearer u-kept"))
    );
    let size = format!("name=\"size\"\r\n\r\n{}\r\n", PICTURE.len());
    for part in [
        "name=\"file_name\"\r\n\r\na.png\r\n",
        "name=\"parent_type\"\r\n\r\ndocx_image\r\n",
        "name=\"parent_node\"\r\n\r\nlocal\r\n",
        size.as_str(),
        "name=\"extra\"\r\n\r\n{\"drive_route_token\":\"doc1\"}\r\n",
        "\u{fffd}PNG\r\n",
    ] {
        assert!(
            uploads[1].body.contains(part),
            "{part:?} is not with the picture"
        );
    }
    let shown = feishu.asked_of("/docx/v1/documents/doc1/blocks/local?document_revision_id=-1");
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].method.as_str(), "PATCH");
    assert_eq!(shown[0].token.as_deref(), Some("Bearer u-kept"));
    assert_eq!(
        serde_json::from_str::<Value>(&shown[0].body).unwrap(),
        json!({"replace_image": {"token": "box1"}})
    );
    // The place Feishu filled itself was left alone.
    assert!(
        feishu
            .asked_of("/blocks/web?document_revision_id=-1")
            .is_empty()
    );

    // Tokens that are good are not had anew.
    assert!(feishu.asked_of("/oauth/v3/token").is_empty());
    // Nothing of this changed the document.
    assert!(text(&workspace, cx).ends_with("没存的一行\n"));
    assert!(text(&workspace, cx).contains("![本机](assets/a.png)"));

    // Where it went can be opened from the settings as well.
    dispatch(OpenFeishuSettings, window, cx);
    press("feishu-open-pushed", window, cx);
    assert_eq!(cx.opened_url().as_deref(), Some(DOCUMENT_URL));
}

#[gpui_kit::test]
fn pictures_that_cannot_be_placed_are_said_and_the_document_still_goes(cx: &mut TestAppContext) {
    let (window, workspace, _) = open_connected(Some(fresh_session()), cx);
    let feishu = Feishu::start(cx);
    let scratch = Scratch::new("feishu-pictures");
    std::fs::create_dir_all(scratch.dir().join("pics dir")).unwrap();
    std::fs::write(scratch.dir().join("pics dir/d e.png"), PICTURE).unwrap();
    std::fs::write(scratch.dir().join("c.png"), PICTURE).unwrap();
    // Two that only this app reads as pictures, one whose file is gone.
    let written = "![空格](pics dir/d e.png)\n\n<img src=\"c.png\" width=\"300\">\n\n![没了](gone.png)\n";
    let note = scratch.file("图.md", written);
    open(&note, &workspace, window, cx);

    // Feishu made three places and filled none; the two pictures that
    // have a file go to the first two.
    let three_places = || {
        blocks(vec![
            block("doc1", 1, &["p1", "p2", "p3"], None),
            block("p1", 27, &[], Some("")),
            block("p2", 27, &[], Some("")),
            block("p3", 27, &[], Some("")),
        ])
    };
    feishu.reply(|replies| replies.blocks = three_places());
    dispatch(PushToFeishu, window, cx);
    wait_until("the push", window, cx, |cx| {
        matches!(push_state(&workspace, cx), FeishuPush::Done { .. })
    });
    assert_eq!(
        push_state(&workspace, cx),
        FeishuPush::Done {
            title: "图".into(),
            url: DOCUMENT_URL.into(),
            updated: false,
            pictures: 2,
            notes: vec!["1 张图片在这台电脑上找不到文件，没有带过去".into()],
        }
    );
    // All three were written for Feishu the way every reader takes.
    let uploads = feishu.asked_of("/medias/upload_all");
    assert_eq!(uploads.len(), 3);
    assert!(uploads[0].body.contains(
        "![空格](fasttext-picture-1.png)\n\n![](fasttext-picture-2.png)\n\n![没了](fasttext-picture-3.png)\n"
    ));
    assert!(
        uploads[1]
            .body
            .contains("name=\"parent_node\"\r\n\r\np1\r\n")
    );
    assert!(
        uploads[1]
            .body
            .contains("name=\"file_name\"\r\n\r\nd e.png\r\n")
    );
    assert!(
        uploads[2]
            .body
            .contains("name=\"parent_node\"\r\n\r\np2\r\n")
    );
    assert!(
        feishu
            .asked_of("/blocks/p3?document_revision_id=-1")
            .is_empty()
    );

    // Places that do not match the pictures: none is put where it may not
    // belong, and that is said. The document is there all the same. (A
    // file of its own: the same one pushed again would change the document
    // it became, and make none.)
    open(&scratch.file("图二.md", written), &workspace, window, cx);
    feishu.reply(|replies| {
        replies.blocks = blocks(vec![
            block("doc1", 1, &["p1"], None),
            block("p1", 27, &[], Some("")),
        ]);
    });
    let before = feishu.asked_of("/medias/upload_all").len();
    dispatch(PushToFeishu, window, cx);
    wait_until("the second push", window, cx, |cx| {
        matches!(
            push_state(&workspace, cx),
            FeishuPush::Done { pictures: 0, .. }
        )
    });
    let FeishuPush::Done { notes, .. } = push_state(&workspace, cx) else {
        unreachable!()
    };
    assert_eq!(notes.len(), 2);
    assert!(notes[0].starts_with("2 张本机的图片没有带过去：") && notes[0].contains("对不上"));
    // Only the document itself went up this time.
    assert_eq!(feishu.asked_of("/medias/upload_all").len(), before + 1);

    // Pictures Feishu will not take are counted, with what it said.
    open(&scratch.file("图三.md", written), &workspace, window, cx);
    feishu.reply(|replies| {
        replies.blocks = three_places();
        replies.show = (
            403,
            json!({"code": 99991679, "msg": "Unauthorized. required: [docx:document]"}).to_string(),
        );
    });
    dispatch(PushToFeishu, window, cx);
    wait_until("the third push", window, cx, |cx| {
        matches!(
            push_state(&workspace, cx),
            FeishuPush::Done { notes, .. } if notes[0].starts_with("2 张本机的图片没有传上去")
        )
    });
    let FeishuPush::Done {
        notes, pictures, ..
    } = push_state(&workspace, cx)
    else {
        unreachable!()
    };
    assert_eq!(pictures, 0);
    assert!(notes[0].contains("99991679"), "{}", notes[0]);
}

#[gpui_kit::test]
fn tokens_that_ran_out_are_had_anew_and_kept(cx: &mut TestAppContext) {
    let stale = Session {
        access_until: now() - 10,
        ..fresh_session()
    };
    let (window, workspace, directory) = open_connected(Some(stale), cx);
    let feishu = Feishu::start(cx);
    feishu.reply(|replies| replies.token = (200, tokens("u-2", "r-2")));
    type_text("# 标题\n\n正文", window, cx);

    dispatch(PushToFeishu, window, cx);
    wait_until("the push", window, cx, |cx| {
        matches!(push_state(&workspace, cx), FeishuPush::Done { .. })
    });

    // The token kept for it was used, once.
    let renewals = feishu.asked_of("/oauth/v3/token");
    assert_eq!(renewals.len(), 1);
    assert!(renewals[0].body.contains("grant_type=refresh_token"));
    assert!(renewals[0].body.contains("refresh_token=r-kept"));
    // What came back is what is kept now: the old one is used up.
    let kept = kept_session(&directory).unwrap();
    assert_eq!(kept.access_token, "u-2");
    assert_eq!(kept.refresh_token.as_deref(), Some("r-2"));
    // And the calls were made with the new token. A document never saved
    // is called by its first heading.
    let uploads = feishu.asked_of("/medias/upload_all");
    assert_eq!(uploads[0].token.as_deref(), Some("Bearer u-2"));
    assert!(
        uploads[0]
            .body
            .contains("name=\"file_name\"\r\n\r\n标题.md\r\n")
    );
    // Without a folder named, it goes to the top of the user's space.
    let import: Value = serde_json::from_str(&feishu.asked_of("/import_tasks")[0].body).unwrap();
    assert_eq!(import["point"]["mount_key"], "");
    // A document without pictures of this machine's has none put in its
    // blocks; they are only listed, once, to keep what Feishu made of it.
    let in_the_document: Vec<Asked> = feishu
        .asked()
        .into_iter()
        .filter(|asked| asked.address.contains("/docx/v1/"))
        .collect();
    assert_eq!(in_the_document.len(), 1);
    assert_eq!(in_the_document[0].method, Method::GET);
    assert!(in_the_document[0].address.contains("/blocks?"));
    assert_eq!(uploads.len(), 1);
}

#[gpui_kit::test]
fn a_login_that_is_over_is_asked_for_again(cx: &mut TestAppContext) {
    let stale = Session {
        access_until: now() - 10,
        ..fresh_session()
    };
    let (window, workspace, directory) = open_connected(Some(stale), cx);
    let feishu = Feishu::start(cx);
    feishu.reply(|replies| {
        replies.token = (
            400,
            json!({"code": 20037, "error": "invalid_grant",
                   "error_description": "The refresh token passed has expired."})
            .to_string(),
        );
    });
    type_text("正文", window, cx);

    dispatch(PushToFeishu, window, cx);
    wait_until("the refusal", window, cx, |cx| {
        matches!(push_state(&workspace, cx), FeishuPush::Failed(_))
    });
    let FeishuPush::Failed(why) = push_state(&workspace, cx) else {
        unreachable!()
    };
    assert!(why.contains("重新登录"), "{why}");
    // Nothing went up, the tokens are forgotten, and the user is where
    // they can log in again.
    assert!(feishu.asked_of("/medias/upload_all").is_empty());
    assert_eq!(kept_session(&directory), None);
    assert!(cx.update(|cx| workspace.read(cx).settings_are_open()));
    assert_eq!(setup(&workspace, cx), FeishuSetup::LoggedOut);
    assert!(has("feishu-log-in", window, cx));

    // Tokens that are past renewing are not tried at all.
    let (window, workspace, _) = open_connected(
        Some(Session {
            access_until: now() - 10,
            refresh_until: Some(now() - 5),
            ..fresh_session()
        }),
        cx,
    );
    type_text("正文", window, cx);
    let asked_before = feishu.asked().len();
    dispatch(PushToFeishu, window, cx);
    assert!(cx.update(|cx| workspace.read(cx).settings_are_open()));
    assert_eq!(feishu.asked().len(), asked_before);
}

#[gpui_kit::test]
fn what_feishu_refuses_is_said_with_what_to_do_about_it(cx: &mut TestAppContext) {
    let (window, workspace, directory) = open_connected(Some(fresh_session()), cx);
    let feishu = Feishu::start(cx);
    type_text("正文", window, cx);

    // The folder is not one the user may put documents into.
    feishu.reply(|replies| {
        replies.import = (
            403,
            json!({"code": 1069908, "msg": "mount point not found or no permission"}).to_string(),
        );
    });
    dispatch(PushToFeishu, window, cx);
    wait_until("the refusal", window, cx, |cx| {
        matches!(push_state(&workspace, cx), FeishuPush::Failed(_))
    });
    let FeishuPush::Failed(why) = push_state(&workspace, cx) else {
        unreachable!()
    };
    assert!(why.contains("1069908") && why.contains("文件夹"), "{why}");
    // The user stays let in: this was not about who they are.
    assert!(kept_session(&directory).is_some());
    assert!(!cx.update(|cx| workspace.read(cx).settings_are_open()));

    // An import that fails after it began says why too.
    feishu.reply(|replies| {
        replies.import = (
            200,
            json!({"code": 0, "data": {"ticket": "7369"}}).to_string(),
        );
        replies.results = VecDeque::from([result(
            json!({"job_status": 104, "job_error_msg": "tenant quota"}),
        )]);
    });
    dispatch(PushToFeishu, window, cx);
    wait_until(
        "the failure",
        window,
        cx,
        |cx| matches!(push_state(&workspace, cx), FeishuPush::Failed(why) if why.contains("104")),
    );

    // Something between here and Feishu answering in its place is told
    // from Feishu.
    feishu.reply(|replies| replies.upload = (502, "<html>Bad Gateway</html>".into()));
    dispatch(PushToFeishu, window, cx);
    wait_until(
        "the bad gateway",
        window,
        cx,
        |cx| matches!(push_state(&workspace, cx), FeishuPush::Failed(why) if why.contains("502")),
    );

    // And an empty document is not sent at all.
    let (window, workspace, _) = open_connected(Some(fresh_session()), cx);
    let asked_before = feishu.asked().len();
    dispatch(PushToFeishu, window, cx);
    assert_eq!(push_state(&workspace, cx), FeishuPush::NotYet);
    assert_eq!(feishu.asked().len(), asked_before);
}

#[gpui_kit::test]
fn another_app_is_not_let_in_on_the_word_given_to_the_first(cx: &mut TestAppContext) {
    let (window, workspace, directory) = open_connected(Some(fresh_session()), cx);
    Feishu::start(cx);
    dispatch(OpenFeishuSettings, window, cx);
    assert_eq!(setup(&workspace, cx), FeishuSetup::LoggedIn);

    // The folder is not what the user gave their word to.
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.set_feishu_folder("fldr2", window, cx);
    });
    assert_eq!(setup(&workspace, cx), FeishuSetup::LoggedIn);
    assert_eq!(Settings::load().feishu.folder, "fldr2");

    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.set_feishu_app("cli_other", "s3cret", window, cx);
    });
    assert_eq!(setup(&workspace, cx), FeishuSetup::LoggedOut);
    assert_eq!(kept_session(&directory), None);
}

/// The title bar has one button for Feishu, once the user's app is set up,
/// with what can be done in a small menu under it: the user asked for
/// pushing and bringing back in one place. To someone without an app it is
/// not there.
#[gpui_kit::test]
fn the_title_bar_has_one_button_for_feishu_with_a_menu(cx: &mut TestAppContext) {
    let (window, workspace, _) = open_connected(Some(fresh_session()), cx);
    let feishu = Feishu::start(cx);
    let scratch = Scratch::new("feishu-title-bar");
    let note = scratch.file("周报.md", "# 本周\n\n正文\n");
    open(&note, &workspace, window, cx);
    feishu.reply(|replies| {
        replies.blocks = blocks(vec![
            block("doc1", 1, &["t1"], None),
            block("t1", 2, &[], None),
        ]);
    });

    assert!(has("feishu-button", window, cx));
    assert!(!has("popup-menu", window, cx));
    click("feishu-button", window, cx);
    assert!(has("popup-menu", window, cx));
    // What its first item does.
    cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(PushToFeishu), cx))
        .unwrap();
    assert_eq!(
        push_state(&workspace, cx),
        FeishuPush::Pushing("周报".into())
    );
    wait_until("the push", window, cx, |cx| {
        matches!(push_state(&workspace, cx), FeishuPush::Done { .. })
    });
    assert!(matches!(
        push_state(&workspace, cx),
        FeishuPush::Done { url, .. } if url == DOCUMENT_URL
    ));
}

#[gpui_kit::test]
fn without_an_app_the_title_bar_has_no_feishu_button(cx: &mut TestAppContext) {
    let (window, _) = open_workspace_in(ViewMode::Live, cx);
    assert!(!has("feishu-button", window, cx));
    assert!(has("mode-live", window, cx));
}

// Bringing back what was done in Feishu.

/// A block that says `text`: a paragraph, a heading or an item of a list,
/// by `kind`.
fn saying(id: &str, kind: i64, text: &str) -> Value {
    let field = match kind {
        2 => "text",
        3 => "heading1",
        12 => "bullet",
        _ => unreachable!("no such kind here"),
    };
    let mut block = block(id, kind, &[], None);
    block[field] = json!({"elements": [{"text_run": {"content": text}}], "style": {}});
    block
}

/// The document every test of bringing back starts from, with what is
/// written in it in ways Feishu writes otherwise: list items after `*`, and
/// bold between underscores.
const NOTE: &str = "# 本周\n\n* 一\n* 二\n\n这是 __重点__ 的一段\n\n第二段\n";

/// What Feishu made of [`NOTE`], with its last paragraph saying `last`,
/// and after it `more`.
fn note_in_feishu(last: &str, more: Vec<Value>) -> String {
    let mut children = vec!["h", "b1", "b2", "p1", "p2"];
    let ids: Vec<String> = more
        .iter()
        .map(|block| block["block_id"].as_str().unwrap().to_string())
        .collect();
    children.extend(ids.iter().map(String::as_str));
    let mut bold = saying("p1", 2, "");
    bold["text"]["elements"] = json!([
        {"text_run": {"content": "这是 "}},
        {"text_run": {"content": "重点", "text_element_style": {"bold": true}}},
        {"text_run": {"content": " 的一段"}},
    ]);
    let mut items = vec![
        block("doc1", 1, &children, None),
        saying("h", 3, "本周"),
        saying("b1", 12, "一"),
        saying("b2", 12, "二"),
        bold,
        saying("p2", 2, last),
    ];
    items.extend(more);
    blocks(items)
}

/// Opens [`NOTE`] in a window connected to Feishu and pushes it. Returns
/// where the file is as well.
fn pushed_note(
    name: &str,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<Workspace>, Feishu, Scratch, PathBuf) {
    let (window, workspace, _) = open_connected(Some(fresh_session()), cx);
    let feishu = Feishu::start(cx);
    let scratch = Scratch::new(name);
    let note = scratch.file("周报.md", NOTE);
    open(&note, &workspace, window, cx);
    feishu.reply(|replies| replies.blocks = note_in_feishu("第二段", Vec::new()));
    assert!(!can_pull(&workspace, cx));
    dispatch(PushToFeishu, window, cx);
    wait_until("the push", window, cx, |cx| {
        matches!(push_state(&workspace, cx), FeishuPush::Done { .. })
    });
    (window, workspace, feishu, scratch, note)
}

fn can_pull(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> bool {
    cx.update(|cx| workspace.update(cx, |workspace, cx| workspace.can_pull_from_feishu(cx)))
}

fn pull(workspace: &Entity<Workspace>, window: AnyWindowHandle, cx: &mut TestAppContext) {
    dispatch(PullFromFeishu, window, cx);
    wait_until("bringing back", window, cx, |cx| {
        !cx.update(|cx| workspace.read(cx).is_pulling_from_feishu())
    });
}

fn edit_here(
    from: &str,
    to: &str,
    workspace: &Entity<Workspace>,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
) {
    update(workspace, window, cx, |workspace, window, cx| {
        let document = workspace.active_document().clone();
        let text = document.read(cx).text(cx).to_string();
        let at = text.find(from).expect("the text to change is there");
        document.update(cx, |document, cx| {
            document.editor().update(cx, |editor, cx| {
                editor.set_selected_range(at..at + from.len(), cx);
                editor.replace(to, window, cx);
            });
        });
    });
}

#[gpui_kit::test]
fn what_was_changed_in_feishu_comes_back_and_the_rest_stays_as_written(cx: &mut TestAppContext) {
    let (window, workspace, feishu, _scratch, note) = pushed_note("feishu-pull", cx);
    // Once pushed, it can be brought back, from the menu of Feishu's button.
    assert!(can_pull(&workspace, cx));

    // In Feishu, the last paragraph is changed and one is added.
    feishu.reply(|replies| {
        replies.blocks = note_in_feishu(
            "第二段，在飞书里改过",
            vec![saying("p3", 2, "飞书里加的一段")],
        );
    });
    let listed_before = feishu.asked_of_containing("/docx/v1/documents/doc1/blocks?").len();
    dispatch(PullFromFeishu, window, cx);
    wait_until("bringing back", window, cx, |cx| {
        !cx.update(|cx| workspace.read(cx).is_pulling_from_feishu())
    });
    let listed = feishu.asked_of_containing("/docx/v1/documents/doc1/blocks?");
    assert_eq!(listed.len(), listed_before + 1);
    assert_eq!(listed.last().unwrap().token.as_deref(), Some("Bearer u-kept"));

    // Only what was changed there changed here: the list stays after `*`
    // and the bold between underscores, as the user wrote them.
    assert_eq!(
        text(&workspace, cx),
        "# 本周\n\n* 一\n* 二\n\n这是 __重点__ 的一段\n\n第二段，在飞书里改过\n\n飞书里加的一段\n"
    );
    // Not saved: the file is as it was, and undo takes it all back.
    assert!(is_dirty(&workspace, cx));
    assert_eq!(std::fs::read_to_string(&note).unwrap(), NOTE);
    dispatch(Undo, window, cx);
    assert_eq!(text(&workspace, cx), NOTE);
    dispatch(Redo, window, cx);
    assert!(text(&workspace, cx).contains("飞书里加的一段"));

    // Brought back again with nothing new in Feishu, nothing changes.
    let before = text(&workspace, cx);
    pull(&workspace, window, cx);
    assert_eq!(text(&workspace, cx), before);

    // What is done in Feishu next is measured from what was brought back,
    // not from what was pushed.
    feishu.reply(|replies| {
        replies.blocks = note_in_feishu(
            "第二段，在飞书里改过",
            vec![saying("p3", 2, "飞书里加的一段，又改了")],
        );
    });
    pull(&workspace, window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# 本周\n\n* 一\n* 二\n\n这是 __重点__ 的一段\n\n第二段，在飞书里改过\n\n飞书里加的一段，又改了\n"
    );
}

#[gpui_kit::test]
fn lines_changed_here_since_the_push_are_kept(cx: &mut TestAppContext) {
    let (window, workspace, feishu, _scratch, _note) = pushed_note("feishu-pull-here", cx);
    edit_here("的一段", "的一段（这里补的）", &workspace, window, cx);
    let here = text(&workspace, cx);
    feishu.reply(|replies| replies.blocks = note_in_feishu("第二段，在飞书里改过", Vec::new()));
    pull(&workspace, window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# 本周\n\n* 一\n* 二\n\n这是 __重点__ 的一段（这里补的）\n\n第二段，在飞书里改过\n"
    );
    // Undo takes back what came from Feishu, and not with it what was
    // typed here a moment before.
    dispatch(Undo, window, cx);
    assert_eq!(text(&workspace, cx), here);
}

#[gpui_kit::test]
fn a_change_of_one_character_for_another_shows_in_the_live_view(cx: &mut TestAppContext) {
    let (window, workspace, feishu, _scratch, _note) = pushed_note("feishu-pull-same-length", cx);
    // A change that leaves the text as long as it was.
    feishu.reply(|replies| {
        let changed = note_in_feishu("第二段", Vec::new()).replace("\"二\"", "\"三\"");
        replies.blocks = changed;
    });
    pull(&workspace, window, cx);
    assert_eq!(text(&workspace, cx).len(), NOTE.len());
    assert!(text(&workspace, cx).contains("- 三\n"));
    let live = cx.update(|cx| workspace.read(cx).active_live().clone());
    assert!(cx.update(|cx| live.read(cx).shows_the_document(cx)));
}

#[gpui_kit::test]
fn where_both_changed_the_same_line_this_side_stays_and_feishus_can_be_seen(
    cx: &mut TestAppContext,
) {
    let (window, workspace, feishu, _scratch, _note) = pushed_note("feishu-pull-both", cx);
    edit_here("第二段", "第二段（这里改的）", &workspace, window, cx);
    let here = text(&workspace, cx);
    feishu.reply(|replies| replies.blocks = note_in_feishu("第二段，在飞书里改过", Vec::new()));
    pull(&workspace, window, cx);
    assert_eq!(text(&workspace, cx), here);

    // Feishu's way of it opens in a tab of its own.
    click("feishu-version", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# 本周\n\n* 一\n* 二\n\n这是 __重点__ 的一段\n\n第二段，在飞书里改过\n"
    );
    let title = cx.update(|cx| workspace.read(cx).active_document().read(cx).title());
    assert_eq!(title.as_ref(), "周报（飞书）");
}

#[gpui_kit::test]
fn pictures_put_in_in_feishu_are_fetched_beside_the_document(cx: &mut TestAppContext) {
    let (window, workspace, _) = open_connected(Some(fresh_session()), cx);
    let feishu = Feishu::start(cx);
    let scratch = Scratch::new("feishu-pull-pictures");
    std::fs::create_dir_all(scratch.dir().join("assets")).unwrap();
    std::fs::write(scratch.dir().join("assets/a.png"), PICTURE).unwrap();
    let written = "# 图\n\n![本机](assets/a.png)\n\n说明\n";
    let note = scratch.file("图.md", written);
    open(&note, &workspace, window, cx);
    // The picture from this machine went to its place, which now shows it.
    let in_feishu = |more: Vec<Value>| {
        let mut children = vec!["h", "img", "p"];
        let ids: Vec<String> = more
            .iter()
            .map(|block| block["block_id"].as_str().unwrap().to_string())
            .collect();
        children.extend(ids.iter().map(String::as_str));
        let mut items = vec![
            block("doc1", 1, &children, None),
            saying("h", 3, "图"),
            block("img", 27, &[], Some("box1")),
            saying("p", 2, "说明"),
        ];
        items.extend(more);
        blocks(items)
    };
    feishu.reply(|replies| replies.blocks = in_feishu(Vec::new()));
    dispatch(PushToFeishu, window, cx);
    wait_until("the push", window, cx, |cx| {
        matches!(push_state(&workspace, cx), FeishuPush::Done { .. })
    });

    // In Feishu a new picture is put in, and the one pushed once more.
    feishu.reply(|replies| {
        replies.blocks = in_feishu(vec![
            block("new", 27, &[], Some("newpic")),
            block("again", 27, &[], Some("box1")),
        ]);
    });
    pull(&workspace, window, cx);

    // The new one is fetched, under the user's token, and kept where a
    // picture put into the document is; the one pushed is known by its
    // own address and not fetched.
    let fetched = feishu.asked_of_containing("/open-apis/drive/v1/medias/");
    let fetched: Vec<&Asked> = fetched
        .iter()
        .filter(|asked| asked.address.ends_with("/download"))
        .collect();
    assert_eq!(fetched.len(), 1);
    assert!(fetched[0].address.ends_with("/medias/newpic/download"));
    assert_eq!(fetched[0].token.as_deref(), Some("Bearer u-kept"));
    assert_eq!(
        std::fs::read(scratch.dir().join("assets/feishu-newpic.png")).unwrap(),
        PICTURE
    );
    assert_eq!(
        text(&workspace, cx),
        format!("{written}\n![](assets/feishu-newpic.png)\n\n![](assets/a.png)\n")
    );

    // One that cannot be fetched is left out, and the rest still comes.
    feishu.reply(|replies| {
        replies.picture = (
            403,
            json!({"code": 99991679, "msg": "Unauthorized"}).to_string().into_bytes(),
            "application/json",
        );
        replies.blocks = in_feishu(vec![
            block("new", 27, &[], Some("newpic")),
            block("again", 27, &[], Some("box1")),
            block("other", 27, &[], Some("otherpic")),
            saying("last", 2, "最后一句"),
        ]);
    });
    pull(&workspace, window, cx);
    assert!(text(&workspace, cx).ends_with("![](assets/a.png)\n\n\n\n最后一句\n"));
    assert!(!text(&workspace, cx).contains("feishu-picture:"));
}

#[gpui_kit::test]
fn what_is_kept_of_a_push_outlasts_the_document_being_closed(cx: &mut TestAppContext) {
    let (window, workspace, feishu, _scratch, note) = pushed_note("feishu-pull-kept", cx);
    // Closed and opened again, the document is another to the app; what
    // was kept of the push is found by its file.
    dispatch(CloseDocument, window, cx);
    open(&note, &workspace, window, cx);
    assert!(can_pull(&workspace, cx));
    feishu.reply(|replies| replies.blocks = note_in_feishu("第二段，在飞书里改过", Vec::new()));
    pull(&workspace, window, cx);
    assert!(text(&workspace, cx).ends_with("\n第二段，在飞书里改过\n"));
}

#[gpui_kit::test]
fn a_document_never_pushed_is_not_brought_back(cx: &mut TestAppContext) {
    let (window, workspace, _) = open_connected(Some(fresh_session()), cx);
    let feishu = Feishu::start(cx);
    let scratch = Scratch::new("feishu-pull-never");
    let note = scratch.file("周报.md", NOTE);
    open(&note, &workspace, window, cx);
    assert!(has("feishu-button", window, cx));
    assert!(!can_pull(&workspace, cx));
    dispatch(PullFromFeishu, window, cx);
    assert!(feishu.asked().is_empty());
    assert_eq!(text(&workspace, cx), NOTE);
}

// Pushing a document pushed before.

fn pushed(workspace: &Entity<Workspace>, window: AnyWindowHandle, cx: &mut TestAppContext) {
    dispatch(PushToFeishu, window, cx);
    wait_until("the push", window, cx, |cx| {
        !matches!(push_state(workspace, cx), FeishuPush::Pushing(_))
    });
}

/// What was asked of the calls whose address has `call` in it, read as
/// JSON.
fn bodies(feishu: &Feishu, call: &str) -> Vec<Value> {
    feishu
        .asked_of_containing(call)
        .iter()
        .map(|asked| serde_json::from_str(&asked.body).unwrap())
        .collect()
}

#[gpui_kit::test]
fn pushing_again_changes_the_document_it_became(cx: &mut TestAppContext) {
    let (window, workspace, feishu, _scratch, _note) = pushed_note("feishu-update", cx);
    edit_here("第二段", "第二段，这里改过", &workspace, window, cx);
    feishu.reply(|replies| {
        replies.blocks_after = Some(note_in_feishu("第二段，这里改过", Vec::new()));
    });
    pushed(&workspace, window, cx);
    assert_eq!(
        push_state(&workspace, cx),
        FeishuPush::Done {
            title: "周报".into(),
            url: DOCUMENT_URL.into(),
            updated: true,
            pictures: 0,
            notes: Vec::new(),
        }
    );
    // No other document: the one import was the first push's.
    assert_eq!(feishu.asked_of("/open-apis/drive/v1/import_tasks").len(), 1);
    // The paragraph changed alone: Feishu made blocks of it as it is now,
    // theirs went in where it was, the fifth, and then its own block, now
    // the sixth, went. In that order: what goes is gone only once what
    // takes its place is there.
    let converted = bodies(&feishu, "/blocks/convert");
    assert_eq!(converted.len(), 1);
    assert_eq!(converted[0]["content"], "第二段，这里改过\n");
    assert_eq!(converted[0]["content_type"], "markdown");
    assert_eq!(
        bodies(&feishu, "/children/batch_delete"),
        [json!({"start_index": 5, "end_index": 6})]
    );
    let order: Vec<&str> = feishu
        .asked()
        .iter()
        .filter_map(|asked| {
            ["/blocks/convert", "/descendant", "/batch_delete"]
                .into_iter()
                .find(|call| asked.address.contains(call))
        })
        .collect();
    assert_eq!(order, ["/blocks/convert", "/descendant", "/batch_delete"]);
    let inserted = bodies(&feishu, "/descendant");
    assert_eq!(inserted.len(), 1);
    assert_eq!(inserted[0]["index"], 4);
    assert_eq!(inserted[0]["children_id"], json!(["made0"]));
    // What Feishu said a block was made from is not sent back to it.
    assert!(inserted[0]["descendants"][0].get("parent_id").is_none());
    assert!(
        feishu
            .asked_of_containing("/descendant")
            .iter()
            .all(|asked| asked.token.as_deref() == Some("Bearer u-kept"))
    );

    // Pushed again with nothing changed here, nothing is changed there.
    let asked_before = feishu.asked().len();
    pushed(&workspace, window, cx);
    let since: Vec<Asked> = feishu.asked().into_iter().skip(asked_before).collect();
    assert!(since.iter().all(|asked| asked.method == Method::GET), "{since:?}");
    assert!(matches!(
        push_state(&workspace, cx),
        FeishuPush::Done { updated: true, .. }
    ));
}

#[gpui_kit::test]
fn a_document_deleted_in_feishu_is_pushed_as_a_new_one(cx: &mut TestAppContext) {
    let (window, workspace, feishu, _scratch, _note) = pushed_note("feishu-update-gone", cx);
    edit_here("第二段", "第二段，这里改过", &workspace, window, cx);
    feishu.reply(|replies| replies.gone_once = true);
    pushed(&workspace, window, cx);
    // Only then is another made.
    assert_eq!(feishu.asked_of("/open-apis/drive/v1/import_tasks").len(), 2);
    assert!(feishu.asked_of_containing("/descendant").is_empty());
    assert!(matches!(
        push_state(&workspace, cx),
        FeishuPush::Done { updated: false, .. }
    ));
    // And it is the one pushed to from then on.
    edit_here("这里改过", "这里又改了", &workspace, window, cx);
    pushed(&workspace, window, cx);
    assert_eq!(feishu.asked_of("/open-apis/drive/v1/import_tasks").len(), 2);
    assert_eq!(feishu.asked_of_containing("/descendant").len(), 1);
}

#[gpui_kit::test]
fn changes_made_in_feishu_are_not_pushed_over_unasked(cx: &mut TestAppContext) {
    let (window, workspace, feishu, _scratch, _note) = pushed_note("feishu-update-both", cx);
    edit_here("的一段", "的一段（这里补的）", &workspace, window, cx);
    feishu.reply(|replies| replies.blocks = note_in_feishu("第二段，飞书里改的", Vec::new()));
    let changing = |feishu: &Feishu| {
        feishu.asked_of_containing("/descendant").len()
            + feishu.asked_of_containing("/batch_delete").len()
    };

    // Asked first; called off, nothing happens.
    pushed(&workspace, window, cx);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("取消");
    settle(window, cx);
    assert_eq!(changing(&feishu), 0);
    assert_eq!(push_state(&workspace, cx), FeishuPush::NotYet);

    // Brought back first, both changes are kept, and the push then
    // changes there only what was changed here.
    pushed(&workspace, window, cx);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("先拉回");
    wait_until("bringing back", window, cx, |cx| {
        !cx.update(|cx| workspace.read(cx).is_pulling_from_feishu())
    });
    assert_eq!(
        text(&workspace, cx),
        "# 本周\n\n* 一\n* 二\n\n这是 __重点__ 的一段（这里补的）\n\n第二段，飞书里改的\n"
    );
    pushed(&workspace, window, cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(
        bodies(&feishu, "/children/batch_delete"),
        [json!({"start_index": 4, "end_index": 5})]
    );
    assert_eq!(
        bodies(&feishu, "/blocks/convert")[0]["content"],
        "这是 __重点__ 的一段（这里补的）\n"
    );

    // Changed in Feishu again, and pushed over all the same where the
    // user says so.
    feishu.reply(|replies| replies.blocks = note_in_feishu("第二段，又在飞书里改了", Vec::new()));
    pushed(&workspace, window, cx);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("仍然推送");
    wait_until("the push", window, cx, |cx| {
        matches!(push_state(&workspace, cx), FeishuPush::Done { .. })
    });
    let converted = bodies(&feishu, "/blocks/convert");
    assert!(
        converted
            .iter()
            .any(|asked| asked["content"].as_str().unwrap().contains("第二段，飞书里改的"))
    );
}

#[gpui_kit::test]
fn pictures_in_what_was_changed_go_to_their_places(cx: &mut TestAppContext) {
    let (window, workspace, feishu, scratch, _note) = pushed_note("feishu-update-pictures", cx);
    std::fs::create_dir_all(scratch.dir().join("assets")).unwrap();
    std::fs::write(scratch.dir().join("assets/b.png"), PICTURE).unwrap();
    edit_here("第二段", "第二段\n\n![新图](assets/b.png)", &workspace, window, cx);
    pushed(&workspace, window, cx);

    // Added after the last block: Feishu made a place for the picture,
    // under the name it was sent with, which got the picture itself.
    let converted = bodies(&feishu, "/blocks/convert");
    assert_eq!(converted[0]["content"], "![新图](fasttext-picture-1.png)\n");
    assert!(feishu.asked_of_containing("/batch_delete").is_empty());
    let inserted = bodies(&feishu, "/descendant");
    assert_eq!(inserted[0]["index"], 5);
    assert_eq!(inserted[0]["descendants"][0]["image"], json!({}));
    let uploads = feishu.asked_of("/open-apis/drive/v1/medias/upload_all");
    assert_eq!(uploads.len(), 2, "the file pushed, and the picture");
    assert!(uploads[1].body.contains("name=\"parent_node\"\r\n\r\nreal-made0\r\n"));
    let shown = feishu.asked_of_containing("/docx/v1/documents/doc1/blocks/real-made0");
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].method, Method::PATCH);
    assert!(matches!(
        push_state(&workspace, cx),
        FeishuPush::Done { updated: true, pictures: 1, .. }
    ));
}

#[gpui_kit::test]
fn what_only_feishu_has_stays_when_what_is_around_it_is_pushed(cx: &mut TestAppContext) {
    let (window, workspace, _) = open_connected(Some(fresh_session()), cx);
    let feishu = Feishu::start(cx);
    let scratch = Scratch::new("feishu-update-board");
    let note = scratch.file("周报.md", NOTE);
    open(&note, &workspace, window, cx);
    // A board between the two paragraphs, which Markdown cannot say.
    let with_board = {
        let mut items: Value = serde_json::from_str(&note_in_feishu("第二段", Vec::new())).unwrap();
        let blocks = items["data"]["items"].as_array_mut().unwrap();
        blocks[0]["children"] = json!(["h", "b1", "b2", "p1", "board", "p2"]);
        blocks.push(json!({"block_id": "board", "block_type": 43, "board": {"token": "x"}}));
        items.to_string()
    };
    feishu.reply(|replies| replies.blocks = with_board);
    pushed(&workspace, window, cx);

    // Both paragraphs changed, and the line between them taken away: one
    // stretch from the first to the last, the board in it. What it is now
    // goes in first, one block where the first paragraph was; then the
    // old go, one further on, on either side of the board, and not the
    // board.
    edit_here("的一段\n\n第二段", "的一段，改\n第二段，也改", &workspace, window, cx);
    pushed(&workspace, window, cx);
    assert_eq!(bodies(&feishu, "/descendant")[0]["index"], 3);
    assert_eq!(
        bodies(&feishu, "/children/batch_delete"),
        [
            json!({"start_index": 6, "end_index": 7}),
            json!({"start_index": 4, "end_index": 5}),
        ]
    );
}

#[gpui_kit::test]
fn a_change_feishu_will_not_make_blocks_of_leaves_the_document_as_it_was(cx: &mut TestAppContext) {
    let (window, workspace, feishu, _scratch, _note) = pushed_note("feishu-update-refused", cx);
    edit_here("第二段", "第二段，这里改过", &workspace, window, cx);
    // As a user let in before the leave to convert was asked for found.
    feishu.reply(|replies| {
        replies.convert = Some((
            400,
            json!({"code": 99991679, "msg": "Unauthorized. required one of these privileges under the user identity: [docx:document.block:convert]"})
                .to_string(),
        ));
    });
    pushed(&workspace, window, cx);
    let FeishuPush::Failed(why) = push_state(&workspace, cx) else {
        panic!("the push did not fail: {:?}", push_state(&workspace, cx))
    };
    assert!(why.contains("99991679"), "{why}");
    // Nothing went, and nothing came in: the document is as it was.
    assert!(feishu.asked_of_containing("/batch_delete").is_empty());
    assert!(feishu.asked_of_containing("/descendant").is_empty());
}

#[gpui_kit::test]
fn a_login_without_leave_to_convert_is_told_before_anything_is_changed(cx: &mut TestAppContext) {
    let narrower = Session {
        scope: feishu::SCOPES
            .iter()
            .filter(|scope| **scope != feishu::CONVERT_SCOPE)
            .copied()
            .collect::<Vec<_>>()
            .join(" "),
        ..fresh_session()
    };
    let (window, workspace, _) = open_connected(Some(narrower), cx);
    let feishu = Feishu::start(cx);
    let scratch = Scratch::new("feishu-update-no-leave");
    let note = scratch.file("周报.md", NOTE);
    open(&note, &workspace, window, cx);
    feishu.reply(|replies| replies.blocks = note_in_feishu("第二段", Vec::new()));
    // The first push needs no such leave.
    pushed(&workspace, window, cx);
    assert!(matches!(push_state(&workspace, cx), FeishuPush::Done { updated: false, .. }));

    edit_here("第二段", "第二段，这里改过", &workspace, window, cx);
    pushed(&workspace, window, cx);
    let FeishuPush::Failed(why) = push_state(&workspace, cx) else {
        panic!("the push did not fail: {:?}", push_state(&workspace, cx))
    };
    assert!(why.contains(feishu::CONVERT_SCOPE), "{why}");
    assert!(why.contains("飞书上的文档没有动"), "{why}");
    assert!(feishu.asked_of_containing("/blocks/convert").is_empty());
    assert!(feishu.asked_of_containing("/batch_delete").is_empty());
}

#[gpui_kit::test]
fn the_yaml_at_the_top_stays_here(cx: &mut TestAppContext) {
    let (window, workspace, _) = open_connected(Some(fresh_session()), cx);
    let feishu = Feishu::start(cx);
    let scratch = Scratch::new("feishu-frontmatter");
    let frontmatter = "---\ntitle: 周报\ntags: [a]\n---\n\n";
    let note = scratch.file("周报.md", &format!("{frontmatter}{NOTE}"));
    open(&note, &workspace, window, cx);
    feishu.reply(|replies| replies.blocks = note_in_feishu("第二段", Vec::new()));

    // What goes is the document after it: Feishu made a heading of it.
    pushed(&workspace, window, cx);
    let uploads = feishu.asked_of("/open-apis/drive/v1/medias/upload_all");
    assert!(uploads[0].body.contains("# 本周"));
    assert!(!uploads[0].body.contains("title: 周报"), "{}", uploads[0].body);

    // Changed here, it is nothing to Feishu.
    edit_here("tags: [a]", "tags: [a, b]", &workspace, window, cx);
    pushed(&workspace, window, cx);
    assert!(feishu.asked_of_containing("/blocks/convert").is_empty());
    assert!(feishu.asked_of_containing("/descendant").is_empty());

    // What Feishu did at the top comes back under it, and it stays.
    feishu.reply(|replies| {
        replies.blocks = note_in_feishu("第二段", Vec::new()).replace("\"本周\"", "\"本周，飞书里改的\"");
    });
    pull(&workspace, window, cx);
    assert_eq!(
        text(&workspace, cx),
        "---\ntitle: 周报\ntags: [a, b]\n---\n\n# 本周，飞书里改的\n\n* 一\n* 二\n\n这是 __重点__ 的一段\n\n第二段\n"
    );
}
