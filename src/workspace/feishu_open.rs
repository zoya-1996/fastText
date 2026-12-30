//! Opening a document of Feishu's from its link: it is written as Markdown
//! into a file the user names, its pictures and files beside it, and the
//! file then stands for it as a pushed one does, so that what is changed
//! here is pushed to it and what is changed there brought back.
//!
//! It is a pull into nothing: what was kept of the document is empty, and
//! all of it is what was done in Feishu since.

use std::path::PathBuf;

use anyhow::Result;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    notification::{Notification, NotificationType},
    v_flex,
};
use gpui_kit::*;

use super::{
    Workspace,
    feishu::{explain, fresh_session, pause},
    feishu_pull::{
        Brought, Held, bring_back, counterparts_folder, file_name, files_of, write_held,
    },
    file_to_write,
};
use crate::feishu::{self, Link};

/// Marks the note about opening from a link, so that the next one takes
/// its place.
struct OpenNote;

/// What a document of Feishu's came to here.
struct Opened {
    file: PathBuf,
    notes: Vec<String>,
    /// Whether it was here already, as this file, and was only opened.
    already: bool,
}

impl Workspace {
    /// Asks for the link of a document of Feishu's to open. A link already
    /// copied is there to begin with.
    pub fn ask_for_feishu_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.feishu.is_busy() {
            window.push_notification(
                Notification::info("上一次和飞书之间的推送或拉回还没完成，等它完成。"),
                cx,
            );
            return;
        }
        let copied = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .filter(|text| feishu::read_link(text) != Link::Other)
            .map(|text| text.trim().to_string())
            .unwrap_or_default();
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://….feishu.cn/docx/…")
                .default_value(copied)
        });
        cx.subscribe_in(
            &field,
            window,
            |this, field, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let link = field.read(cx).value().to_string();
                    window.remove_notification::<OpenNote>(cx);
                    this.open_feishu_link(&link, window, cx);
                }
            },
        )
        .detach();
        let workspace = cx.entity().downgrade();
        let typed_in = field.clone();
        // Asked where everything else about Feishu is said, and as it is
        // said, under the button it was asked from.
        let asking = Notification::new()
            .title("从飞书链接打开")
            .id::<OpenNote>()
            .autohide(false)
            .content(move |_, _, cx| {
                let muted = cx.theme().muted_foreground;
                let (field, workspace) = (field.clone(), workspace.clone());
                v_flex()
                    .gap_2()
                    .pt_1()
                    .child(Input::new(&field))
                    .child(div().text_sm().text_color(muted).child(
                        "飞书云文档的链接。下载下来存成一篇 Markdown，图片和视频放在它旁边；之后在这里改了可以推送回这一篇，飞书上改了可以拉回。",
                    ))
                    .child(
                        h_flex()
                            .pt_1()
                            .gap_2()
                            .justify_end()
                            .child(
                                Button::new("feishu-link-cancel")
                                    .ghost()
                                    .small()
                                    .label("取消")
                                    .on_click(|_, window, cx| {
                                        window.remove_notification::<OpenNote>(cx)
                                    }),
                            )
                            .child(
                                Button::new("feishu-link-open")
                                    .primary()
                                    .small()
                                    .label("打开")
                                    .on_click(move |_, window, cx| {
                                        let link = field.read(cx).value().to_string();
                                        window.remove_notification::<OpenNote>(cx);
                                        _ = workspace.update(cx, |this, cx| {
                                            this.open_feishu_link(&link, window, cx);
                                        });
                                    }),
                            ),
                    )
                    .into_any_element()
            });
        window.push_notification(asking, cx);
        typed_in.update(cx, |field, cx| field.focus(window, cx));
    }

    /// Opens the document of Feishu's that `link` is the link of: asks
    /// where to keep it, and writes it there, its pictures and files beside
    /// it. One that is kept here as a file already is opened as that file:
    /// written again, the same document would be two files here, each
    /// pushed over what the other pushed.
    pub fn open_feishu_link(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_feishu_link_as(link, false, window, cx);
    }

    /// As [`Self::open_feishu_link`]; with `anew`, written as a file of
    /// its own though the document is kept as one already, where the user
    /// asked for another.
    fn open_feishu_link_as(
        &mut self,
        link: &str,
        anew: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A page of a knowledge base stands for a document, which Feishu is
        // asked for by the page's own name.
        let (token, url, of_wiki) = match feishu::read_link(link) {
            Link::Document { token, url } => (token, url, false),
            Link::Wiki { token, url } => (token, url, true),
            Link::Other => {
                window.push_notification(
                    Notification::info(
                        "这不是飞书云文档的链接。能打开的是 https://….feishu.cn/docx/… 这样的链接，在飞书文档右上角“分享”里可以复制。",
                    )
                    .id::<OpenNote>(),
                    cx,
                );
                return;
            }
        };
        if self.feishu.is_busy() {
            window.push_notification(
                Notification::info("上一次和飞书之间的推送或拉回还没完成，等它完成。"),
                cx,
            );
            return;
        }
        self.commit_feishu_fields(window, cx);
        let (Some(app), Some(session)) = (self.feishu_app(), self.feishu_session()) else {
            self.show_feishu_settings(window, cx);
            window.push_notification(
                Notification::info("先在这里填好飞书的应用并登录，再从飞书链接打开。"),
                cx,
            );
            return;
        };
        if of_wiki && !session.may_read_wikis() {
            self.ask_for_leave_to_read_wikis(window, cx);
            return;
        }
        let directory = self
            .sidebar
            .folder
            .clone()
            .or_else(|| std::env::home_dir().map(|home| home.join("Documents")))
            .unwrap_or_else(|| PathBuf::from("/"));
        let folder = counterparts_folder();
        let client = cx.http_client();
        let pause = pause(cx);
        let link = link.to_string();
        // Going on, it turns the button, as a pull does.
        self.feishu.pulling = Some(cx.spawn_in(window, async move |this, cx| {
            let opened: Result<Option<Opened>> =
                async {
                    let (mut token, mut session) = (token, session);
                    let mut asked = false;
                    if of_wiki {
                        session = fresh_session(
                            &this,
                            session,
                            app.clone(),
                            client.clone(),
                            pause.clone(),
                            cx,
                        )
                        .await?;
                        asked = true;
                        let (client, access, page, pause) = (
                            client.clone(),
                            session.access_token.clone(),
                            token.clone(),
                            pause.clone(),
                        );
                        token = cx
                            .background_spawn(async move {
                                feishu::document_of_wiki(&client, &access, &page, &pause).await
                            })
                            .await
                            // Refused: for want of the leave, or of the
                            // page being one the user may read.
                            .map_err(|error| {
                                if error.downcast_ref::<feishu::Refusal>().is_none() {
                                    return error;
                                }
                                error.context(
                                    "没能从知识库的链接找到文档。要读知识库，登录里得有 wiki:wiki:readonly 这项权限（设置 → 飞书 →“也从知识库的链接打开”），而且你得能看这一页",
                                )
                            })?;
                    }
                    if let Some(folder) = folder.clone().filter(|_| !anew) {
                        let document = token.clone();
                        let here = cx
                            .background_spawn(async move { files_of(&folder, &document) })
                            .await;
                        if let Some(file) = here.into_iter().next() {
                            return Ok(Some(Opened {
                                file,
                                notes: Vec::new(),
                                already: true,
                            }));
                        }
                    }
                    let session = if asked {
                        session
                    } else {
                        fresh_session(&this, session, app, client.clone(), pause.clone(), cx)
                            .await?
                    };
                    let access = session.access_token.clone();
                    // Named as it is named in Feishu.
                    let blocks = cx
                    .background_spawn({
                        let (client, token, pause) = (client.clone(), token.clone(), pause.clone());
                        async move { feishu::list_blocks(&client, &access, &token, &pause).await }
                    })
                    .await?;
                    let title = feishu::title_of_document(&blocks);
                    let title = if title.is_empty() {
                        "飞书文档"
                    } else {
                        &title
                    };
                    let name = file_name(&format!("{title}.md"), &token);
                    let chosen =
                        cx.update(|_, cx| cx.prompt_for_new_path(&directory, Some(&name)))?;
                    let Some(named) = chosen.await??.filter(|path| !path.as_os_str().is_empty())
                    else {
                        return Ok(None);
                    };
                    let file = file_to_write(&named);
                    let plan =
                        this.update(cx, |this, cx| this.picture_plan_at(Some(file.clone()), cx))?;
                    let nothing_kept = feishu::Counterpart {
                        document: token.clone(),
                        url: url.clone(),
                        ..Default::default()
                    };
                    let access = session.access_token.clone();
                    let file_written = file.clone();
                    cx.background_spawn(async move {
                        let (text, counterpart, notes) =
                            match bring_back(client, access, nothing_kept.clone(), plan, pause)
                                .await?
                            {
                                Brought::Changes {
                                    text,
                                    counterpart,
                                    notes,
                                    ..
                                } => (text, counterpart, notes),
                                // Nothing in it.
                                Brought::Nothing { counterpart } => (
                                    String::new(),
                                    counterpart.unwrap_or(nothing_kept),
                                    Vec::new(),
                                ),
                            };
                        std::fs::write(&file_written, &text)?;
                        // Kept under the name the file is opened by.
                        let file =
                            crate::paths::canonical(&file_written).unwrap_or(file_written);
                        if let Some(folder) = folder {
                            write_held(&folder, &file, Held::of(counterpart))?;
                        }
                        anyhow::Ok(Some(Opened {
                            file,
                            notes,
                            already: false,
                        }))
                    })
                    .await
                }
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                this.feishu_opened(opened, link, window, cx);
            });
        }));
        cx.notify();
    }

    /// Says what opening the link of a page of a knowledge base takes that
    /// the login has not got, with the way to have it: logging in again,
    /// asking for it too.
    fn ask_for_leave_to_read_wikis(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = cx.entity().downgrade();
        let button: crate::ui::NoticeButton = std::rc::Rc::new(move || {
            let workspace = workspace.clone();
            Button::new("feishu-wiki-log-in")
                .small()
                .label("已开通，重新登录")
                .on_click(move |_, window, cx| {
                    window.remove_notification::<OpenNote>(cx);
                    _ = workspace.update(cx, |this, cx| {
                        this.set_feishu_wikis(true, cx);
                        this.log_in_to_feishu(window, cx);
                    });
                })
        });
        window.push_notification(
            crate::ui::notice(
                NotificationType::Info,
                "知识库（/wiki/）的链接要多一项权限：wiki:wiki:readonly（查看知识库）。",
                vec![
                    "先在飞书开发者后台的“权限管理”里开通这一项，并发布一个新版本。".to_string(),
                    "再点“已开通，重新登录”，在浏览器里同意一次；之后再从这个链接打开。".to_string(),
                    "没开通就重新登录的话，飞书的授权页会报错：到 设置 → 飞书 把“也从知识库的链接打开”关掉，就和原来一样。".to_string(),
                ],
                Some(button),
            )
            .id::<OpenNote>()
            .autohide(false),
            cx,
        );
    }

    /// Opens what was written of a document of Feishu's, and tells how it
    /// went.
    fn feishu_opened(
        &mut self,
        opened: Result<Option<Opened>>,
        link: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.feishu.pulling = None;
        cx.notify();
        let Opened {
            file,
            notes,
            already,
        } = match opened {
            Ok(Some(opened)) => opened,
            // The place to keep it was not chosen.
            Ok(None) => return,
            Err(error) => {
                let mut why = explain(&error);
                if feishu::is_login_over(&error) {
                    self.keep_feishu_session(None, window, cx);
                    why = "飞书的登录过期了，重新登录之后再打开。".into();
                    self.show_feishu_settings(window, cx);
                }
                window.push_notification(
                    crate::ui::notice(
                        NotificationType::Error,
                        format!("没能从飞书打开这篇文档：{why}"),
                        Vec::new(),
                        None,
                    )
                    .id::<OpenNote>()
                    .autohide(false),
                    cx,
                );
                return;
            }
        };
        self.feishu.kept_for.insert(file.clone(), true);
        let name = file
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.open_file(file, window, cx);
        if already {
            // Said, with the way to have another all the same.
            let workspace = cx.entity().downgrade();
            let button: crate::ui::NoticeButton = std::rc::Rc::new(move || {
                let (workspace, link) = (workspace.clone(), link.clone());
                Button::new("feishu-link-anew")
                    .small()
                    .label("另存一份")
                    .on_click(move |_, window, cx| {
                        window.remove_notification::<OpenNote>(cx);
                        _ = workspace.update(cx, |this, cx| {
                            this.open_feishu_link_as(&link, true, window, cx);
                        });
                    })
            });
            window.push_notification(
                crate::ui::notice(
                    NotificationType::Info,
                    format!("这篇飞书文档已经存成了“{name}”，打开的就是它。推送、拉回都对着飞书上这一篇。"),
                    Vec::new(),
                    Some(button),
                )
                .id::<OpenNote>()
                .autohide(false),
                cx,
            );
            return;
        }
        let stays = !notes.is_empty();
        window.push_notification(
            crate::ui::notice(
                NotificationType::Success,
                format!("已从飞书下载，存成了“{name}”。在这里改了可以推送回飞书上这一篇，飞书上改了可以拉回。"),
                notes,
                None,
            )
            .id::<OpenNote>()
            .autohide(!stays),
            cx,
        );
    }
}
