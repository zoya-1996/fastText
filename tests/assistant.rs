//! UI integration tests of the assistant: the real workspace in a headless
//! window, asking a service that is played by the test.

mod common;

use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use common::*;
use fasttext::{
    actions::*,
    ai::{self, Protocol},
    keys::KeyStore,
    live::Caret,
    settings::Settings,
    workspace::{AiCheck, AiSetup, Answer, AssistantTurn, ModelList, ViewMode, Workspace},
};
use futures::AsyncReadExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, TestAppContext,
    http_client::{AsyncBody, FakeHttpClient, Method, Response},
    test::TestWindowExt as _,
};
use serde_json::{Value, json};

/// What the service was asked.
#[derive(Debug, Clone)]
struct Asked {
    method: Method,
    address: String,
    /// The header that says who is asking, whichever the protocol has.
    key: Option<String>,
    body: Value,
}

impl Asked {
    /// The conversation it was sent, as who said what.
    fn conversation(&self) -> Vec<(String, String)> {
        self.body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|message| {
                (
                    message["role"].as_str().unwrap().to_string(),
                    message["content"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }
}

/// What the service says back: a status and a body, or nothing, ever.
#[derive(Clone)]
enum Reply {
    Says(u16, String),
    Silent,
}

/// A service played by the test. It answers every request with the reply
/// it was last given, and keeps what it was asked.
#[derive(Clone)]
struct Service {
    asked: Arc<Mutex<Vec<Asked>>>,
    reply: Arc<Mutex<Reply>>,
}

impl Service {
    /// Puts the service in the place of the network.
    fn start(reply: Reply, cx: &mut TestAppContext) -> Self {
        let service = Self {
            asked: Arc::default(),
            reply: Arc::new(Mutex::new(reply)),
        };
        let (asked, reply) = (service.asked.clone(), service.reply.clone());
        let client = FakeHttpClient::create(move |request| {
            let (asked, reply) = (asked.clone(), reply.clone());
            async move {
                let (parts, mut body) = request.into_parts();
                let mut sent = String::new();
                body.read_to_string(&mut sent).await?;
                let header = |name: &str| {
                    parts
                        .headers
                        .get(name)
                        .map(|value| value.to_str().unwrap().to_string())
                };
                asked.lock().unwrap().push(Asked {
                    method: parts.method.clone(),
                    address: parts.uri.to_string(),
                    key: header("Authorization").or_else(|| header("x-api-key")),
                    body: serde_json::from_str(&sent).unwrap_or(Value::Null),
                });
                let reply = reply.lock().unwrap().clone();
                match reply {
                    Reply::Says(status, body) => Ok(Response::builder()
                        .status(status)
                        .body(AsyncBody::from(body))
                        .unwrap()),
                    Reply::Silent => futures::future::pending().await,
                }
            }
        });
        cx.update(|cx| cx.set_http_client(client));
        service
    }

    fn reply_with(&self, reply: Reply) {
        *self.reply.lock().unwrap() = reply;
    }

    fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }
}

/// A chat completion that arrives in `parts`.
fn completion(parts: &[&str]) -> Reply {
    let mut body: String = parts
        .iter()
        .map(|part| {
            format!(
                "data: {}\n\n",
                json!({"choices": [{"delta": {"content": part}}]})
            )
        })
        .collect();
    body.push_str("data: [DONE]\n\n");
    Reply::Says(200, body)
}

/// Sets the assistant up with DeepSeek and a key, as the settings would.
fn set_up(workspace: &Entity<Workspace>, window: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.choose_ai_provider("deepseek", Protocol::OpenAi, window, cx);
            workspace.set_ai_key("sk-test", window, cx);
        });
    })
    .unwrap();
    settle(window, cx);
}

fn turns(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> Vec<AssistantTurn> {
    cx.update(|cx| workspace.read(cx).assistant_turns())
}

fn is_open(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> bool {
    cx.update(|cx| workspace.read(cx).assistant_is_open())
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

fn keys_in(directory: &Path, base_url: &str) -> Option<String> {
    KeyStore::open(directory).get(base_url).map(str::to_string)
}

const DEEPSEEK: &str = "https://api.deepseek.com";

#[gpui_kit::test]
fn the_assistant_is_out_of_sight_until_it_is_asked_for(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    type_text("正文", window, cx);
    assert!(!is_open(&workspace, cx));
    assert!(!has("assistant", window, cx));

    // It has no button in the title bar: ⌘J opens it.
    assert!(!has("assistant-button", window, cx));
    cx.update_window(window, |_, window, cx| window.press("cmd-j", cx))
        .unwrap();
    settle(window, cx);
    assert!(is_open(&workspace, cx));
    assert!(has("assistant", window, cx));

    // With no service set up it says so, and takes nothing to send.
    assert!(has("assistant-setup", window, cx));
    assert!(!has("assistant-composer", window, cx));
    // What is typed now is not typed into the document behind.
    type_text("lost", window, cx);
    assert_eq!(text(&workspace, cx), "正文");

    // It leads to where a service is set up.
    click("assistant-set-up", window, cx);
    assert!(cx.update(|cx| workspace.read(cx).settings_are_open()));
    assert!(has("ai-provider", window, cx) && has("ai-key", window, cx));
    dispatch(ToggleSettings, window, cx);

    dispatch(ToggleAssistant, window, cx);
    assert!(!is_open(&workspace, cx));
    assert!(!has("assistant", window, cx));
    // The keyboard is the document's again.
    type_text("。", window, cx);
    assert_eq!(text(&workspace, cx), "正文。");
}

#[gpui_kit::test]
fn a_service_is_set_up_in_the_settings_and_remembered(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let directory = Settings::directory().unwrap();
    assert!(!update(&workspace, window, cx, |workspace, _, _| {
        workspace.ai_is_set_up()
    }));

    click("settings-button", window, cx);
    click("settings-assistant", window, cx);
    for field in [
        "ai-provider",
        "ai-address",
        "ai-key",
        "ai-model",
        "ai-list-models",
    ] {
        assert!(has(field, window, cx), "{field}");
    }

    // Choosing a service fills in where it is and a model to start with.
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.choose_ai_provider("deepseek", Protocol::OpenAi, window, cx);
    });
    let config = cx.update(|cx| workspace.read(cx).ai_config().clone());
    assert_eq!(config.base_url, DEEPSEEK);
    assert_eq!(config.model, "deepseek-flash");
    assert_eq!(Settings::load().ai, config);
    // A key is still wanting.
    assert!(!update(&workspace, window, cx, |workspace, _, _| {
        workspace.ai_is_set_up()
    }));

    // The key is typed into its field, and kept when the field is left: by
    // closing the settings here.
    click("ai-key", window, cx);
    type_text("sk-typed", window, cx);
    assert_eq!(keys_in(&directory, DEEPSEEK), None);
    dispatch(ToggleSettings, window, cx);
    assert_eq!(keys_in(&directory, DEEPSEEK).as_deref(), Some("sk-typed"));
    assert!(update(&workspace, window, cx, |workspace, _, _| {
        workspace.ai_is_set_up()
    }));
    // It is not in the settings, which may be shown to anyone.
    let settings = std::fs::read_to_string(directory.join("settings.json")).unwrap();
    assert!(!settings.contains("sk-typed"), "{settings}");
    // And nothing of it went into the document.
    assert_eq!(text(&workspace, cx), "");

    // Another model is typed the same way. Escape closes the settings from
    // inside a field too, and what the field held is kept.
    click("settings-button", window, cx);
    click("ai-model", window, cx);
    cx.update_window(window, |_, window, cx| window.press("cmd-a", cx))
        .unwrap();
    type_text("deepseek-v4-pro", window, cx);
    cx.update_window(window, |_, window, cx| window.press("escape", cx))
        .unwrap();
    settle(window, cx);
    assert!(!cx.update(|cx| workspace.read(cx).settings_are_open()));
    assert_eq!(Settings::load().ai.model, "deepseek-v4-pro");
    // The keyboard is the document's again.
    type_text("字", window, cx);
    assert_eq!(text(&workspace, cx), "字");

    // A service of the user's own keeps what they give it, and its own key.
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.choose_ai_provider(ai::CUSTOM_PROVIDER, Protocol::Anthropic, window, cx);
        workspace.set_ai_config(
            ai::Config {
                base_url: "https://relay.example.com".into(),
                model: "claude-opus-5-5".into(),
                ..workspace.ai_config().clone()
            },
            window,
            cx,
        );
        workspace.set_ai_key("sk-relay", window, cx);
    });
    let saved = Settings::load().ai;
    assert_eq!(saved.provider, ai::CUSTOM_PROVIDER);
    assert_eq!(saved.protocol, Protocol::Anthropic);
    assert_eq!(
        keys_in(&directory, "https://relay.example.com").as_deref(),
        Some("sk-relay")
    );
    // Going back to the first finds its key where it was left.
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.choose_ai_provider("deepseek", Protocol::OpenAi, window, cx);
    });
    assert!(update(&workspace, window, cx, |workspace, _, _| {
        workspace.ai_is_set_up()
    }));
    assert_eq!(keys_in(&directory, DEEPSEEK).as_deref(), Some("sk-typed"));
}

#[gpui_kit::test]
fn a_key_kept_from_before_survives_settings_that_never_showed_it(cx: &mut TestAppContext) {
    let (window, _) = open_workspace_with(
        |settings, directory| {
            settings.ai = ai::Config::of(ai::provider("deepseek").unwrap());
            KeyStore::open(directory).set(DEEPSEEK, "sk-kept").unwrap();
        },
        cx,
    );
    let directory = Settings::directory().unwrap();
    let service = Service::start(completion(&["好"]), cx);
    type_text("正文", window, cx);

    // The settings open on another page and close again: the key's field
    // was empty all along, which is not the user clearing it.
    click("settings-button", window, cx);
    dispatch(ToggleSettings, window, cx);
    assert_eq!(keys_in(&directory, DEEPSEEK).as_deref(), Some("sk-kept"));

    dispatch(SummarizeWithAssistant, window, cx);
    assert_eq!(service.asked()[0].key.as_deref(), Some("Bearer sk-kept"));
    assert_eq!(keys_in(&directory, DEEPSEEK).as_deref(), Some("sk-kept"));

    // On its own page the field holds it, and emptying the field forgets it.
    click("settings-button", window, cx);
    click("settings-assistant", window, cx);
    click("ai-key", window, cx);
    cx.update_window(window, |_, window, cx| {
        window.press("cmd-a", cx);
        window.press("backspace", cx);
    })
    .unwrap();
    dispatch(ToggleSettings, window, cx);
    assert_eq!(keys_in(&directory, DEEPSEEK), None);
}

#[gpui_kit::test]
fn a_ready_made_task_sends_what_is_selected_and_shows_the_answer(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    let service = Service::start(completion(&["熵是", "**无序**的度量。"]), cx);
    set_up(&workspace, window, cx);
    type_text("第一段\n\n熵增原理", window, cx);
    let start = "第一段\n\n".len();
    select(start..start + "熵增原理".len(), &workspace, cx);

    dispatch(ExplainWithAssistant, window, cx);

    assert!(is_open(&workspace, cx));
    let asked = service.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].method, Method::POST);
    assert_eq!(
        asked[0].address,
        "https://api.deepseek.com/chat/completions"
    );
    assert_eq!(asked[0].key.as_deref(), Some("Bearer sk-test"));
    assert_eq!(asked[0].body["model"], "deepseek-flash");
    assert_eq!(asked[0].body["stream"], true);
    let conversation = asked[0].conversation();
    assert_eq!(conversation.len(), 2);
    assert_eq!(conversation[0], ("system".into(), ai::SYSTEM_PROMPT.into()));
    assert_eq!(conversation[1].0, "user");
    // The selection goes, and none of the rest of the document.
    assert!(conversation[1].1.starts_with("解释下面这段文字"));
    assert!(
        conversation[1]
            .1
            .ends_with("<选中的文字>\n熵增原理\n</选中的文字>")
    );
    assert!(!conversation[1].1.contains("第一段"));

    assert_eq!(
        turns(&workspace, cx),
        [
            AssistantTurn::Asked(conversation[1].1.clone()),
            AssistantTurn::Answered("熵是**无序**的度量。".into(), Answer::Complete),
        ]
    );
    assert!(has("assistant-composer", window, cx) && !has("assistant-setup", window, cx));

    // The caret stayed in the document, which the answer did not touch.
    type_text("！", window, cx);
    assert_eq!(text(&workspace, cx), "第一段\n\n！");
    assert_eq!(service.asked().len(), 1);
}

#[gpui_kit::test]
fn with_nothing_selected_the_whole_document_is_what_is_asked_about(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    let service = Service::start(completion(&["要点。"]), cx);
    set_up(&workspace, window, cx);

    // An empty document is nothing to ask about.
    dispatch(SummarizeWithAssistant, window, cx);
    assert!(service.asked().is_empty());
    assert!(turns(&workspace, cx).is_empty());
    assert_eq!(
        cx.update(|cx| workspace.read(cx).assistant_excerpt(cx)),
        None
    );

    type_text("# 标题\n\n正文", window, cx);
    let excerpt = cx
        .update(|cx| workspace.read(cx).assistant_excerpt(cx))
        .unwrap();
    assert!(excerpt.whole);
    assert_eq!(excerpt.summary(), "全文“未命名1.md”· 8 字");

    dispatch(SummarizeWithAssistant, window, cx);
    let asked = service.asked();
    let question = &asked[0].conversation()[1].1;
    assert!(question.starts_with("总结下面这篇文档"));
    assert!(question.ends_with("<文档 标题=\"未命名1.md\">\n# 标题\n\n正文\n</文档>"));

    dispatch(TranslateWithAssistant, window, cx);
    let asked = service.asked();
    assert_eq!(asked.len(), 2);
    // The second request carries the first and its answer.
    let roles: Vec<String> = asked[1]
        .conversation()
        .into_iter()
        .map(|(role, _)| role)
        .collect();
    assert_eq!(roles, ["system", "user", "assistant", "user"]);
    assert_eq!(asked[1].conversation()[2].1, "要点。");
    assert!(asked[1].conversation()[3].1.starts_with("翻译下面的内容"));
}

#[gpui_kit::test]
fn the_live_view_asks_about_what_is_selected_in_the_block_that_is_open(cx: &mut TestAppContext) {
    let scratch = Scratch::new("assistant-live");
    let path = scratch.file("笔记.md", "# 标题\n\n第一段文字\n\n第二段文字\n");
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    open(&path, &workspace, window, cx);
    let excerpt =
        |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).assistant_excerpt(cx));

    // Nothing is open: the whole document, by its name.
    let whole = excerpt(cx).unwrap();
    assert!(whole.whole);
    assert_eq!(whole.title, "笔记.md");

    // A block open with nothing selected in it is still the whole document.
    let at = "# 标题\n\n".len();
    update(&workspace, window, cx, |workspace, window, cx| {
        let live = workspace.active_live().clone();
        live.update(cx, |live, cx| {
            live.edit_at(at, Caret::Document(at), window, cx)
        });
    });
    assert!(excerpt(cx).unwrap().whole);

    let editor = cx.update(|cx| {
        workspace
            .read(cx)
            .active_live()
            .read(cx)
            .region_editor()
            .cloned()
            .unwrap()
    });
    cx.update(|cx| {
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(0.."第一段".len(), cx)
        })
    });
    let selected = excerpt(cx).unwrap();
    assert!(!selected.whole);
    assert_eq!(selected.text, "第一段");
    assert_eq!(selected.summary(), "选中的 3 字");
}

#[gpui_kit::test]
fn a_question_typed_in_the_panel_goes_on_with_the_conversation(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    let service = Service::start(completion(&["是一篇笔记。"]), cx);
    set_up(&workspace, window, cx);
    type_text("笔记的正文", window, cx);

    // ⌘J puts the caret in the panel's field.
    dispatch(ToggleAssistant, window, cx);
    assert!(has("assistant-welcome", window, cx));
    type_text("这是什么？", window, cx);
    assert_eq!(text(&workspace, cx), "笔记的正文");
    assert!(service.asked().is_empty());
    cx.update_window(window, |_, window, cx| window.press("enter", cx))
        .unwrap();
    settle(window, cx);

    // The first question takes the document along.
    let asked = service.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0].conversation()[1].1,
        "这是什么？\n\n<文档 标题=\"未命名1.md\">\n笔记的正文\n</文档>"
    );
    assert_eq!(
        turns(&workspace, cx)[1],
        AssistantTurn::Answered("是一篇笔记。".into(), Answer::Complete)
    );

    // The field is empty again, and the next question does not send the
    // same document a second time.
    service.reply_with(completion(&["关于笔记。"]));
    type_text("再说说", window, cx);
    click("assistant-send", window, cx);
    let asked = service.asked();
    assert_eq!(asked.len(), 2);
    let conversation = asked[1].conversation();
    assert_eq!(conversation.len(), 4);
    assert_eq!(conversation[2], ("assistant".into(), "是一篇笔记。".into()));
    assert_eq!(conversation[3], ("user".into(), "再说说".into()));

    // Changed since, it is sent again.
    select(0..0, &workspace, cx);
    update(&workspace, window, cx, |workspace, window, cx| {
        let document = workspace.active_document().clone();
        document.update(cx, |document, cx| {
            document.apply_edit(
                fasttext::markdown::TextEdit {
                    range: 0..0,
                    replacement: "新的".into(),
                    selection: 0..0,
                },
                window,
                cx,
            )
        });
        workspace.ask_question("现在呢", window, cx);
    });
    let asked = service.asked();
    assert!(
        asked[2].conversation()[5]
            .1
            .ends_with("新的笔记的正文\n</文档>")
    );

    // Switched off, a question goes alone.
    click("assistant-attach", window, cx);
    update(&workspace, window, cx, |workspace, window, cx| {
        let document = workspace.active_document().clone();
        document.update(cx, |document, cx| {
            document.apply_edit(
                fasttext::markdown::TextEdit {
                    range: 0..0,
                    replacement: "又".into(),
                    selection: 0..0,
                },
                window,
                cx,
            )
        });
        workspace.ask_question("不带文档", window, cx);
    });
    assert_eq!(service.asked()[3].conversation()[7].1, "不带文档");

    // A new conversation forgets all of it.
    click("assistant-new", window, cx);
    assert!(turns(&workspace, cx).is_empty());
    assert!(has("assistant-welcome", window, cx));
    click("assistant-attach", window, cx);
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.ask_question("重新开始", window, cx);
    });
    let conversation = service.asked()[4].conversation();
    assert_eq!(conversation.len(), 2);
    assert!(conversation[1].1.starts_with("重新开始\n\n<文档"));
}

/// The field a question is written in is as high as what is written in
/// it. It was one line high when empty, and the user, on seeing it, took
/// it for a field of a fixed size and asked for one that can be made
/// larger: it is two lines high from the start, and grows to twelve.
#[gpui_kit::test]
fn the_field_for_a_question_is_as_high_as_what_is_written_in_it(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    let _service = Service::start(completion(&["好。"]), cx);
    set_up(&workspace, window, cx);
    dispatch(ToggleAssistant, window, cx);
    let height = |cx: &mut TestAppContext| {
        settle(window, cx);
        cx.update_window(window, |_, window, _| {
            window
                .try_find("assistant-composer")
                .expect("the field is there")
                .bounds()
                .size
                .height
        })
        .unwrap()
    };
    let another_line = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press("shift-enter", cx))
            .unwrap();
        type_text("又一行", window, cx);
    };

    // Room for two lines, with nothing written and with two.
    let empty = height(cx);
    type_text("第一行", window, cx);
    assert_eq!(height(cx), empty);
    another_line(cx);
    assert_eq!(height(cx), empty);
    // A third line makes it a line higher, and so does each one after it.
    another_line(cx);
    let three = height(cx);
    let line = three - empty;
    assert!(line > gpui_kit::px(10.), "a third line made it {line:?} higher");
    another_line(cx);
    assert!((height(cx) - three - line).abs() < gpui_kit::px(0.5));
    // To twelve lines, and no further: what is past them is scrolled to.
    for _ in 4..12 {
        another_line(cx);
    }
    let twelve = height(cx);
    assert!(
        (twelve - empty - line * 10.).abs() < gpui_kit::px(1.),
        "twelve lines are {twelve:?} high, two {empty:?} and a line {line:?}"
    );
    another_line(cx);
    another_line(cx);
    assert_eq!(height(cx), twelve);
    // Nothing was sent by all that.
    assert!(turns(&workspace, cx).is_empty());
}

#[gpui_kit::test]
fn an_answer_that_fails_says_why_and_can_be_asked_for_again(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    let service = Service::start(
        Reply::Says(
            401,
            r#"{"error":{"message":"Authentication Fails","type":"authentication_error"}}"#.into(),
        ),
        cx,
    );
    set_up(&workspace, window, cx);
    type_text("正文", window, cx);

    dispatch(ExplainWithAssistant, window, cx);
    let after_failure = turns(&workspace, cx);
    assert_eq!(after_failure.len(), 2);
    assert_eq!(
        after_failure[1],
        AssistantTurn::Answered(
            String::new(),
            Answer::Failed(
                "密钥不对，或者没有用这个模型的权限（HTTP 401）：Authentication Fails".into()
            )
        )
    );

    // Asked again, the same question is sent, once.
    service.reply_with(completion(&["这回好了。"]));
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.retry_answer(window, cx);
    });
    let asked = service.asked();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].conversation(), asked[0].conversation());
    assert_eq!(
        turns(&workspace, cx),
        [
            after_failure[0].clone(),
            AssistantTurn::Answered("这回好了。".into(), Answer::Complete),
        ]
    );

    // A question that got no answer is not sent along with the next.
    service.reply_with(Reply::Says(500, String::new()));
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.ask_question("没人回答的问题", window, cx);
    });
    service.reply_with(completion(&["好。"]));
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.ask_question("下一个问题", window, cx);
    });
    let roles_and_text = service.asked().last().unwrap().conversation();
    assert_eq!(roles_and_text.len(), 4);
    assert_eq!(roles_and_text[3], ("user".into(), "下一个问题".into()));
    assert!(
        !roles_and_text
            .iter()
            .any(|(_, text)| text.contains("没人回答"))
    );
}

#[gpui_kit::test]
fn an_answer_can_be_stopped_and_a_silent_service_is_given_up_on(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    let service = Service::start(Reply::Silent, cx);
    set_up(&workspace, window, cx);
    type_text("正文", window, cx);

    dispatch(SummarizeWithAssistant, window, cx);
    assert_eq!(
        turns(&workspace, cx)[1],
        AssistantTurn::Answered(String::new(), Answer::Waiting)
    );
    // While one answer is awaited another is not asked for.
    assert!(has("assistant-stop", window, cx) && !has("assistant-send", window, cx));
    dispatch(ExplainWithAssistant, window, cx);
    assert_eq!(service.asked().len(), 1);
    assert_eq!(turns(&workspace, cx).len(), 2);

    click("assistant-stop", window, cx);
    assert_eq!(
        turns(&workspace, cx)[1],
        AssistantTurn::Answered(String::new(), Answer::Stopped)
    );
    assert!(has("assistant-send", window, cx));

    // Left alone, a service that never answers is given up on by itself.
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.retry_answer(window, cx);
    });
    assert_eq!(service.asked().len(), 2);
    cx.executor().advance_clock(Duration::from_secs(61));
    settle(window, cx);
    assert_eq!(
        turns(&workspace, cx)[1],
        AssistantTurn::Answered(String::new(), Answer::Failed("服务一直没有回应".into()))
    );
}

#[gpui_kit::test]
fn a_service_that_speaks_anthropics_protocol_is_asked_in_it(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    let message = concat!(
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"这是\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"要点。\"}}\n\n",
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\n",
        "event: message_stop\n",
        "data: {\"type\":\"message_stop\"}\n\n",
    );
    let service = Service::start(Reply::Says(200, message.into()), cx);
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.choose_ai_provider("anthropic", Protocol::Anthropic, window, cx);
        workspace.set_ai_key("sk-ant-test", window, cx);
    });
    type_text("正文", window, cx);

    dispatch(SummarizeWithAssistant, window, cx);

    let asked = service.asked();
    assert_eq!(asked[0].address, "https://api.anthropic.com/v1/messages");
    assert_eq!(asked[0].key.as_deref(), Some("sk-ant-test"));
    assert_eq!(asked[0].body["model"], "claude-opus-5-5");
    // The instructions are set apart from the turns.
    assert_eq!(asked[0].body["system"], ai::SYSTEM_PROMPT);
    assert_eq!(asked[0].conversation().len(), 1);
    assert_eq!(
        turns(&workspace, cx)[1],
        AssistantTurn::Answered("这是要点。".into(), Answer::Complete)
    );

    // A request the model declines is said to be that.
    let declined = concat!(
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"refusal\"}}\n\n",
        "data: {\"type\":\"message_stop\"}\n\n",
    );
    service.reply_with(Reply::Says(200, declined.into()));
    dispatch(ExplainWithAssistant, window, cx);
    assert_eq!(
        turns(&workspace, cx)[3],
        AssistantTurn::Answered(String::new(), Answer::Refused)
    );
}

#[gpui_kit::test]
fn one_picker_offers_every_service_and_how_far_the_setup_has_come_is_said(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let config = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).ai_config().clone());
    let setup = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).ai_setup(cx));
    click("settings-button", window, cx);
    click("settings-assistant", window, cx);
    assert_eq!(setup(cx), AiSetup::NoService);
    assert!(has("ai-state", window, cx));

    // One picker offers every service, by where it runs, and the two
    // kinds of one's own.
    assert!(has("ai-provider", window, cx));
    let offered = fasttext::workspace::offered_services();
    let places: Vec<_> = offered.iter().map(|(place, _)| *place).collect();
    assert_eq!(places, ["国内", "国外", "本机", "自定义"]);
    let ids: Vec<_> = offered
        .iter()
        .flat_map(|(_, services)| services.iter().map(|(id, _)| *id))
        .collect();
    for provider in ai::PROVIDERS {
        assert!(
            ids.contains(&(provider.id, provider.protocol)),
            "{}",
            provider.id
        );
    }
    assert!(ids.contains(&(ai::CUSTOM_PROVIDER, Protocol::OpenAi)));
    assert!(ids.contains(&(ai::CUSTOM_PROVIDER, Protocol::Anthropic)));
    assert_eq!(ids.len(), ai::PROVIDERS.len() + 2);
    // What is picked there is what the picker says was picked; the list
    // itself is the kit's, and opens over the window where no test sees.
    let pick = |id: &'static str, protocol: Protocol, cx: &mut TestAppContext| {
        cx.update_window(window, |_, _, cx| {
            let picker = workspace.read(cx).ai_service_picker().clone();
            picker.update(cx, |_, cx| {
                cx.emit(gpui_kit::component::select::SelectEvent::Confirm(Some((
                    id, protocol,
                ))));
            });
        })
        .unwrap();
        settle(window, cx);
    };
    let picked = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let picker = workspace.read(cx).ai_service_picker().read(cx);
            picker.selected_value().copied()
        })
    };
    assert_eq!(picked(cx), None);

    // Picking one fills in its address and model, and what is still
    // wanting is its key. They are filled in from the top in that order:
    // where the service is, the key it handed out, which of its models.
    pick("deepseek", Protocol::OpenAi, cx);
    let top = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.find(id).bounds().top())
            .unwrap()
    };
    let (address, key, model) = (
        top("ai-address", cx),
        top("ai-key", cx),
        top("ai-model", cx),
    );
    assert!(
        address < key && key < model,
        "address {address:?}, key {key:?}, model {model:?}"
    );
    // Where its keys are handed out is one press away.
    click("ai-get-key", window, cx);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://platform.deepseek.com/api_keys")
    );
    assert_eq!(config(cx).provider, "deepseek");
    assert_eq!(config(cx).base_url, DEEPSEEK);
    assert_eq!(setup(cx), AiSetup::NoKey);
    click("ai-key", window, cx);
    type_text("sk-typed", window, cx);
    assert_eq!(setup(cx), AiSetup::Filled);

    // One that names no model to start with wants that next.
    pick("openai", Protocol::OpenAi, cx);
    assert_eq!(config(cx).base_url, "https://api.openai.com/v1");
    assert_eq!(setup(cx), AiSetup::NoKey);
    click("ai-key", window, cx);
    type_text("sk-other", window, cx);
    assert_eq!(setup(cx), AiSetup::NoModel);

    // One on this machine wants no key, and has nowhere to get one.
    pick("ollama", Protocol::OpenAi, cx);
    assert_eq!(config(cx).provider, "ollama");
    assert!(!has("ai-get-key", window, cx));
    assert_eq!(setup(cx), AiSetup::NoModel);
    click("ai-model", window, cx);
    type_text("qwen3", window, cx);
    assert_eq!(setup(cx), AiSetup::Filled);

    // One's own begins with nothing but the way it is spoken to, and its
    // address is there to fill in without being asked for.
    pick(ai::CUSTOM_PROVIDER, Protocol::Anthropic, cx);
    assert_eq!(config(cx).provider, ai::CUSTOM_PROVIDER);
    assert_eq!(config(cx).protocol, Protocol::Anthropic);
    assert_eq!(setup(cx), AiSetup::NoAddress);
    pick(ai::CUSTOM_PROVIDER, Protocol::OpenAi, cx);
    assert_eq!(config(cx).protocol, Protocol::OpenAi);
    assert!(has("ai-address", window, cx));
    click("ai-address", window, cx);
    type_text("https://example.com/v1", window, cx);
    assert_eq!(setup(cx), AiSetup::NoKey);

    // The picker follows a service chosen by other means, and what is
    // typed is kept by the button that says so, without leaving the field.
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.choose_ai_provider("moonshot", Protocol::OpenAi, window, cx);
    });
    assert_eq!(picked(cx), Some(("moonshot", Protocol::OpenAi)));
    click("ai-model", window, cx);
    cx.update_window(window, |_, window, cx| window.press("cmd-a", cx))
        .unwrap();
    type_text("kimi-typed", window, cx);
    reveal_in_settings("ai-save", window, cx);
    click("ai-save", window, cx);
    assert_eq!(Settings::load().ai.model, "kimi-typed");
}

#[gpui_kit::test]
fn the_model_is_tried_from_the_settings_with_a_greeting(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let service = Service::start(completion(&["你好", "，有什么可以帮你"]), cx);
    let check = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).ai_check().clone());
    let setup = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).ai_setup(cx));
    click("settings-button", window, cx);
    click("settings-assistant", window, cx);

    // With nothing to try, the button does nothing.
    assert!(has("ai-check", window, cx) && has("ai-check-result", window, cx));
    click("ai-check", window, cx);
    assert_eq!(check(cx), AiCheck::NotRun);
    assert!(service.asked().is_empty());

    // Set up, it asks the model as a question would: the address, the key
    // and the model's name are all in the one request.
    set_up(&workspace, window, cx);
    assert_eq!(setup(cx), AiSetup::Filled);
    click("ai-check", window, cx);
    let asked = service.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].method, Method::POST);
    assert_eq!(
        asked[0].address,
        "https://api.deepseek.com/chat/completions"
    );
    assert_eq!(asked[0].key.as_deref(), Some("Bearer sk-test"));
    assert_eq!(asked[0].body["model"], "deepseek-flash");
    assert_eq!(
        asked[0].body["messages"],
        json!([{"role": "user", "content": "你好"}])
    );
    // The model began to answer, which is all that was asked.
    assert_eq!(check(cx), AiCheck::Passed);
    assert_eq!(setup(cx), AiSetup::Connected);
    // Nothing of it is a conversation in the panel.
    assert!(turns(&workspace, cx).is_empty());

    // It was this model that answered: another is untried...
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.set_ai_model("deepseek-v4-pro", window, cx);
    });
    assert_eq!(check(cx), AiCheck::NotRun);
    assert_eq!(setup(cx), AiSetup::Filled);
    click("ai-check", window, cx);
    assert_eq!(service.asked()[1].body["model"], "deepseek-v4-pro");
    assert_eq!(check(cx), AiCheck::Passed);
    // ...and so is another key. One the service will not take is said to
    // have failed, with what the service said about it.
    service.reply_with(Reply::Says(
        401,
        r#"{"error":{"message":"Authentication Fails, Your api key is invalid"}}"#.into(),
    ));
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.set_ai_key("sk-wrong", window, cx);
    });
    assert_eq!(check(cx), AiCheck::NotRun);
    click("ai-check", window, cx);
    assert_eq!(service.asked()[2].key.as_deref(), Some("Bearer sk-wrong"));
    let AiCheck::Failed(why) = check(cx) else {
        panic!("a refused key passed: {:?}", check(cx));
    };
    assert!(
        why.contains("401") && why.contains("api key is invalid"),
        "{why}"
    );
    assert_eq!(setup(cx), AiSetup::Failed);

    // Another service is untried as well.
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.choose_ai_provider("moonshot", Protocol::OpenAi, window, cx);
    });
    assert_eq!(check(cx), AiCheck::NotRun);
}

#[gpui_kit::test]
fn the_models_of_a_service_are_listed_for_choosing(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let service = Service::start(
        Reply::Says(
            200,
            r#"{"object":"list","data":[{"id":"deepseek-flash"},{"id":"deepseek-v4-pro"}]}"#.into(),
        ),
        cx,
    );
    set_up(&workspace, window, cx);
    let models = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).ai_models().clone());
    assert_eq!(models(cx), ModelList::NotAsked);

    click("settings-button", window, cx);
    click("settings-assistant", window, cx);
    click("ai-list-models", window, cx);

    let asked = service.asked();
    assert_eq!(asked[0].method, Method::GET);
    assert_eq!(asked[0].address, "https://api.deepseek.com/models");
    assert_eq!(asked[0].key.as_deref(), Some("Bearer sk-test"));
    assert_eq!(
        models(cx),
        ModelList::Listed(vec!["deepseek-flash".into(), "deepseek-v4-pro".into()])
    );
    // The list is at the end of the field, and the button asks anew.
    assert!(has("ai-models", window, cx) && has("ai-list-models", window, cx));

    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.set_ai_model("deepseek-v4-pro", window, cx);
    });
    assert_eq!(Settings::load().ai.model, "deepseek-v4-pro");
    // Choosing among them keeps the list. That the service gave one does
    // not say the model answers: only trying it does.
    let setup = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).ai_setup(cx));
    assert!(matches!(models(cx), ModelList::Listed(_)));
    assert_eq!(setup(cx), AiSetup::Filled);
    // The list goes with the key it was given to.
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.set_ai_key("sk-another", window, cx);
    });
    assert_eq!(models(cx), ModelList::NotAsked);
    assert!(has("ai-list-models", window, cx) && !has("ai-models", window, cx));

    // Another service's models are another list, and a service that will
    // not give one leaves the name to be typed.
    service.reply_with(Reply::Says(404, "not found".into()));
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.choose_ai_provider("moonshot", Protocol::OpenAi, window, cx);
    });
    assert_eq!(models(cx), ModelList::NotAsked);
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.set_ai_key("sk-moon", window, cx);
        workspace.list_ai_models(window, cx);
    });
    assert_eq!(models(cx), ModelList::Failed("HTTP 404".into()));
    assert!(has("ai-list-models", window, cx));
}

#[gpui_kit::test]
fn a_service_on_this_machine_is_asked_without_a_key(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    let service = Service::start(completion(&["<think>想一想</think>", "本机的回答"]), cx);
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.choose_ai_provider("ollama", Protocol::OpenAi, window, cx);
        // It names no model of its own; the user says which they pulled.
        assert!(!workspace.ai_is_set_up());
        workspace.set_ai_model("qwen3", window, cx);
        assert!(workspace.ai_is_set_up());
    });
    type_text("正文", window, cx);

    dispatch(ExplainWithAssistant, window, cx);

    let asked = service.asked();
    assert_eq!(
        asked[0].address,
        "http://localhost:11434/v1/chat/completions"
    );
    assert_eq!(asked[0].key, None);
    // The model's reasoning is not part of what it answered.
    assert_eq!(
        turns(&workspace, cx)[1],
        AssistantTurn::Answered("本机的回答".into(), Answer::Complete)
    );
}

#[gpui_kit::test]
fn what_the_assistant_can_do_is_offered_beside_a_selection(cx: &mut TestAppContext) {
    // The bar is off as the app comes, with all of it in the right-click
    // menu; this is about the bar, for those who switch it on.
    let (window, workspace) = open_workspace_with(
        |settings, _| {
            settings.view_mode = ViewMode::Editor;
            settings.assistant_on_selection = true;
        },
        cx,
    );
    let service = Service::start(completion(&["解释好了。"]), cx);
    type_text("第一段\n\n熵增原理是什么", window, cx);
    let start = "第一段\n\n".len();
    let selection = start..start + "熵增原理".len();
    let bar = "assistant-selection-bar";

    // Not before there is a service to ask: the assistant keeps out of the
    // way of whoever does not use it.
    select(selection.clone(), &workspace, cx);
    settle(window, cx);
    assert!(!has(bar, window, cx));
    select(0..0, &workspace, cx);
    set_up(&workspace, window, cx);

    // Nor with nothing selected.
    settle(window, cx);
    assert!(!has(bar, window, cx));

    // It stands just over where the selection begins.
    select(selection.clone(), &workspace, cx);
    settle(window, cx);
    assert!(has(bar, window, cx));
    let (offer, begins) = cx
        .update_window(window, |_, window, cx| {
            let editor = workspace
                .read(cx)
                .active_document()
                .read(cx)
                .editor()
                .read(cx);
            (
                // It is the last part of the bar over the selection, which
                // begins where the selection does.
                window.find("selection-toolbar").bounds(),
                editor.range_to_bounds(&selection).unwrap().origin,
            )
        })
        .unwrap();
    assert!(offer.bottom() <= begins.y, "{offer:?} over {begins:?}");
    assert!(begins.y - offer.bottom() < gpui_kit::px(12.));
    assert!((offer.left() - begins.x).abs() < gpui_kit::px(1.));

    // A press on it asks about the selection, and leaves the caret and the
    // selection where they are: what is typed next replaces what was
    // selected, as it would have before.
    click("selection-explain", window, cx);
    let asked = service.asked();
    assert_eq!(asked.len(), 1);
    assert!(
        asked[0].conversation()[1]
            .1
            .ends_with("<选中的文字>\n熵增原理\n</选中的文字>")
    );
    assert!(is_open(&workspace, cx));
    assert_eq!(
        turns(&workspace, cx)[1],
        AssistantTurn::Answered("解释好了。".into(), Answer::Complete)
    );
    // Having done what it was for, it is gone until something else is
    // selected.
    assert!(!has(bar, window, cx));
    type_text("它", window, cx);
    assert_eq!(text(&workspace, cx), "第一段\n\n它是什么");
    assert!(!has(bar, window, cx));

    // "提问" puts the caret in the panel's field, with the selection kept
    // for the question to be about.
    select(0.."第一段".len(), &workspace, cx);
    settle(window, cx);
    assert!(has(bar, window, cx));
    click("selection-ask", window, cx);
    assert!(!has(bar, window, cx));
    type_text("这是什么", window, cx);
    assert_eq!(text(&workspace, cx), "第一段\n\n它是什么");
    assert_eq!(
        cx.update(|cx| workspace.read(cx).assistant_excerpt(cx))
            .unwrap()
            .text,
        "第一段"
    );

    // It can be switched off in the settings.
    click("settings-button", window, cx);
    click("settings-assistant", window, cx);
    // The page is longer than this window is high, and the switch is
    // further down it.
    cx.update_window(window, |_, window, cx| {
        let position = window.find("settings-rows").bounds().center();
        window.dispatch_event(
            gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                position,
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                    gpui_kit::px(0.),
                    gpui_kit::px(-600.),
                )),
                ..Default::default()
            }),
            cx,
        );
    })
    .unwrap();
    settle(window, cx);
    click("ai-on-selection", window, cx);
    assert!(!Settings::load().assistant_on_selection);
    dispatch(ToggleSettings, window, cx);
    select(selection.clone(), &workspace, cx);
    settle(window, cx);
    assert!(!has(bar, window, cx));
    update(&workspace, window, cx, |workspace, _, cx| {
        workspace.set_assistant_on_selection(true, cx);
    });
    select(0..3, &workspace, cx);
    settle(window, cx);
    assert!(has(bar, window, cx));
    // Behind the settings it is not shown.
    click("settings-button", window, cx);
    assert!(!has(bar, window, cx));
}

#[gpui_kit::test]
fn the_live_view_offers_the_assistant_beside_a_selection_in_the_open_block(
    cx: &mut TestAppContext,
) {
    let scratch = Scratch::new("assistant-live-bar");
    let path = scratch.file("笔记.md", "# 标题\n\n第一段文字\n\n第二段文字\n");
    let (window, workspace) = open_workspace_with(
        |settings, _| {
            settings.view_mode = ViewMode::Live;
            settings.assistant_on_selection = true;
        },
        cx,
    );
    let service = Service::start(completion(&["总结好了。"]), cx);
    set_up(&workspace, window, cx);
    open(&path, &workspace, window, cx);
    let bar = "assistant-selection-bar";

    let at = "# 标题\n\n".len();
    update(&workspace, window, cx, |workspace, window, cx| {
        let live = workspace.active_live().clone();
        live.update(cx, |live, cx| {
            live.edit_at(at, Caret::Document(at), window, cx)
        });
    });
    assert!(!has(bar, window, cx));

    let editor = cx.update(|cx| {
        workspace
            .read(cx)
            .active_live()
            .read(cx)
            .region_editor()
            .cloned()
            .unwrap()
    });
    cx.update(|cx| {
        editor.update(cx, |editor, cx| {
            editor.set_selected_range("第一段".len().."第一段文字".len(), cx)
        })
    });
    settle(window, cx);
    assert!(has(bar, window, cx));

    // The rows of the live view take presses for themselves; one on the
    // offer is the offer's, and the block stays open with its selection.
    let rows_before = cx.update(|cx| workspace.read(cx).active_live().read(cx).block_count());
    click("selection-summarize", window, cx);
    assert!(
        service.asked()[0].conversation()[1]
            .1
            .ends_with("<选中的文字>\n文字\n</选中的文字>")
    );
    cx.update(|cx| {
        let live = workspace.read(cx).active_live().read(cx);
        assert!(live.is_editing());
        assert_eq!(live.block_count(), rows_before);
        assert_eq!(
            live.region_editor()
                .unwrap()
                .read(cx)
                .selected_text()
                .to_string(),
            "文字"
        );
    });
    assert_eq!(text(&workspace, cx), "# 标题\n\n第一段文字\n\n第二段文字\n");
}

#[gpui_kit::test]
fn changing_the_address_by_hand_leaves_every_service_its_own_key(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let directory = Settings::directory().unwrap();
    let relay = "https://relay.example.com/v1";
    // Two services, each with a key of its own; the second is the one in use.
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.set_ai_config(
            ai::Config {
                provider: ai::CUSTOM_PROVIDER.into(),
                protocol: Protocol::OpenAi,
                base_url: relay.into(),
                model: "m".into(),
            },
            window,
            cx,
        );
        workspace.set_ai_key("sk-relay", window, cx);
        workspace.choose_ai_provider("deepseek", Protocol::OpenAi, window, cx);
        workspace.set_ai_key("sk-deep", window, cx);
    });
    let retype_address = |address: &str, cx: &mut TestAppContext| {
        click("settings-button", window, cx);
        click("settings-assistant", window, cx);
        click("ai-address", window, cx);
        cx.update_window(window, |_, window, cx| window.press("cmd-a", cx))
            .unwrap();
        type_text(address, window, cx);
        dispatch(ToggleSettings, window, cx);
    };

    // The address is typed over with the other service's. The key in the
    // field was the first service's, and stays the first service's.
    retype_address(relay, cx);
    assert_eq!(
        cx.update(|cx| workspace.read(cx).ai_config().base_url.clone()),
        relay
    );
    assert_eq!(keys_in(&directory, relay).as_deref(), Some("sk-relay"));
    assert_eq!(keys_in(&directory, DEEPSEEK).as_deref(), Some("sk-deep"));

    // And what is asked next is asked with the key that belongs there.
    let service = Service::start(completion(&["好"]), cx);
    type_text("正文", window, cx);
    dispatch(SummarizeWithAssistant, window, cx);
    assert_eq!(
        service.asked()[0].address,
        format!("{relay}/chat/completions")
    );
    assert_eq!(service.asked()[0].key.as_deref(), Some("Bearer sk-relay"));

    // An address with no key kept does not take another's, nor does leaving
    // for it with an empty field cost the service left its key.
    retype_address("https://new.example.com/v1", cx);
    assert_eq!(keys_in(&directory, "https://new.example.com/v1"), None);
    assert_eq!(keys_in(&directory, relay).as_deref(), Some("sk-relay"));
    retype_address(relay, cx);
    assert_eq!(keys_in(&directory, relay).as_deref(), Some("sk-relay"));
    assert_eq!(keys_in(&directory, DEEPSEEK).as_deref(), Some("sk-deep"));
}

#[gpui_kit::test]
fn a_picture_in_an_answer_is_not_fetched(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    // The model answers with a picture at another address, which could carry
    // anything of the document in its name.
    let service = Service::start(
        completion(&["看这张图：\n\n![图](https://other.example/x.png?text=sample)\n"]),
        cx,
    );
    set_up(&workspace, window, cx);
    type_text("正文", window, cx);
    assert!(Settings::load().remote_images);

    dispatch(ExplainWithAssistant, window, cx);
    for _ in 0..5 {
        settle(window, cx);
    }

    assert!(matches!(
        turns(&workspace, cx)[1],
        AssistantTurn::Answered(_, Answer::Complete)
    ));
    let asked: Vec<String> = service
        .asked()
        .iter()
        .map(|asked| format!("{} {}", asked.method, asked.address))
        .collect();
    assert_eq!(asked, ["POST https://api.deepseek.com/chat/completions"]);
}

#[gpui_kit::test]
fn a_question_after_one_that_got_no_answer_takes_the_document_along(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    let service = Service::start(Reply::Says(500, String::new()), cx);
    set_up(&workspace, window, cx);
    type_text("笔记的正文", window, cx);

    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.ask_question("第一问", window, cx);
    });
    assert!(matches!(
        turns(&workspace, cx)[1],
        AssistantTurn::Answered(_, Answer::Failed(_))
    ));
    assert!(
        service.asked()[0].conversation()[1]
            .1
            .contains("笔记的正文")
    );

    // The first question is not part of what is sent now, so neither is the
    // document that went with it: it goes with this one.
    service.reply_with(completion(&["好"]));
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.ask_question("第二问", window, cx);
    });
    let conversation = service.asked()[1].conversation();
    assert_eq!(conversation.len(), 2);
    assert!(
        conversation[1].1.starts_with("第二问\n\n<文档"),
        "{}",
        conversation[1].1
    );
    assert!(conversation[1].1.contains("笔记的正文"));

    // Answered, it is in the conversation, and is not sent a second time.
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.ask_question("第三问", window, cx);
    });
    assert_eq!(
        service.asked()[2].conversation().last().unwrap().1,
        "第三问"
    );

    // The same when the answer was stopped before anything came.
    click("assistant-new", window, cx);
    service.reply_with(Reply::Silent);
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.ask_question("没等到", window, cx);
    });
    click("assistant-stop", window, cx);
    service.reply_with(completion(&["好"]));
    update(&workspace, window, cx, |workspace, window, cx| {
        workspace.ask_question("再问", window, cx);
    });
    assert!(
        service.asked().last().unwrap().conversation()[1]
            .1
            .contains("笔记的正文")
    );
}

#[gpui_kit::test]
fn beside_each_other_the_view_selected_in_last_is_what_is_asked_about(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Split, cx);
    type_text("alpha beta gamma", window, cx);
    let excerpt = |cx: &mut TestAppContext| {
        cx.update(|cx| workspace.read(cx).assistant_excerpt(cx))
            .map(|excerpt| (excerpt.text, excerpt.whole))
    };
    let preview = cx.update(|cx| {
        workspace
            .read(cx)
            .active_document()
            .read(cx)
            .preview()
            .clone()
    });

    select(0..5, &workspace, cx);
    settle(window, cx);
    assert_eq!(excerpt(cx), Some(("alpha".into(), false)));

    // Then all of the preview is selected: that is the later selection.
    cx.update(|cx| preview.update(cx, |preview, cx| preview.select_all(cx)));
    settle(window, cx);
    let selected = cx.update(|cx| preview.read(cx).selected_text());
    assert!(selected.contains("gamma"), "{selected:?}");
    assert_eq!(excerpt(cx), Some((selected.clone(), false)));

    // And back in the source.
    select(6..10, &workspace, cx);
    settle(window, cx);
    assert_eq!(excerpt(cx), Some(("beta".into(), false)));

    // A selection given up leaves the one in the other view.
    select(0..0, &workspace, cx);
    settle(window, cx);
    assert_eq!(excerpt(cx), Some((selected, false)));
    cx.update(|cx| preview.update(cx, |preview, cx| preview.clear_selection(cx)));
    settle(window, cx);
    assert_eq!(excerpt(cx), Some(("alpha beta gamma".into(), true)));
}

#[gpui_kit::test]
fn the_service_and_its_key_are_cleared_when_the_user_says_so(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let directory = Settings::directory().unwrap();
    set_up(&workspace, window, cx);
    assert_eq!(keys_in(&directory, DEEPSEEK).as_deref(), Some("sk-test"));
    click("settings-button", window, cx);
    click("settings-assistant", window, cx);

    // Asked first; kept when the user says no.
    reveal_in_settings("ai-clear", window, cx);
    click("ai-clear", window, cx);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("取消");
    settle(window, cx);
    assert!(update(&workspace, window, cx, |workspace, _, _| workspace.ai_is_set_up()));

    // Cleared: no service, no address, no model, and no key kept.
    click("ai-clear", window, cx);
    cx.simulate_prompt_answer("清除");
    settle(window, cx);
    assert!(!update(&workspace, window, cx, |workspace, _, _| workspace.ai_is_set_up()));
    assert_eq!(Settings::load().ai, ai::Config::default());
    assert_eq!(keys_in(&directory, DEEPSEEK), None);
    assert!(!directory.join("ai-keys.json").exists());
    let picked = cx.update(|cx| {
        workspace
            .read(cx)
            .ai_service_picker()
            .read(cx)
            .selected_value()
            .cloned()
    });
    assert_eq!(picked, None);
}
