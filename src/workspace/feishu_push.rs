//! Pushing the document showing to Feishu.
//!
//! The first time, Feishu imports the Markdown as a new document of the
//! user's, and the pictures of this machine are sent after it, each to the
//! place Feishu left for it. After that, the same file is pushed to the
//! document it became: only what was changed here since is changed there
//! ([`feishu::plan_update`]), and a new one is made only where that one was
//! deleted. What was changed there in the meantime is not pushed over
//! unasked: the user is asked whether to bring it back first.
//!
//! The YAML frontmatter that may open the document is the user's alone: it
//! is never sent, and what is kept of a push is the text after it.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::component::{
    Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    notification::Notification,
};
use gpui_kit::http_client::HttpClient;
use gpui_kit::*;
use serde_json::Value;

use super::{
    FeishuPush, Workspace,
    feishu::{explain, fresh_session, pause, title_of},
    feishu_pull::{counterparts_folder, read_counterpart},
};
use crate::{
    feishu,
    markdown::{self, FoundPicture},
    preview,
};

/// Marks the note about a push, so that the next one takes its place.
struct PushNote;

/// A document to push as a new one: what Feishu is sent, the files of the
/// pictures of this machine in it, and what is kept of it after.
struct NewDocument {
    document: feishu::Document,
    files: Vec<(usize, PathBuf)>,
    /// How many pictures the text has, these among them.
    total: usize,
}

/// How a push ended.
enum Pushed {
    /// A new document was made: the first time, or with `instead` true,
    /// because the one pushed before was deleted in Feishu.
    Made {
        pushed: feishu::Pushed,
        sent: Pictures,
        blocks: Option<Vec<Value>>,
        instead: bool,
    },
    /// The document pushed before was changed to say what this one says.
    Changed {
        url: String,
        updated: feishu::Updated,
        /// What is kept of it from now on, where Feishu said what it is.
        counterpart: Option<feishu::Counterpart>,
    },
    /// It was changed in Feishu since the last time, and nothing was done.
    ChangedThere,
}

/// What a picture of the text is called in what Feishu is sent, if not
/// what the text calls it, and the file it is where it is one of this
/// machine's.
///
/// Feishu is sent text. The pictures that text names on the network it
/// fetches itself; the ones that are files on this machine it cannot
/// reach, and those are sent after, each to the place Feishu left for it.
/// For that every picture has to be one to Feishu too, so the ones only
/// this app reads as pictures are written the way all readers of Markdown
/// take, and the ones on this machine under a name without spaces in it:
/// what the name is makes no difference to what cannot be fetched.
fn name_for_feishu(
    picture: &FoundPicture,
    number: usize,
    base_dir: Option<&Path>,
) -> (Option<String>, Option<PathBuf>) {
    if let Some(file) = preview::local_path(&picture.address, base_dir) {
        let name = format!("fasttext-picture-{number}.{}", ending_of(&file));
        return (Some(name), Some(file));
    }
    let on_the_network = ["http://", "https://"].iter().any(|scheme| {
        picture
            .address
            .get(..scheme.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
    });
    let rewritten = (!picture.plain && on_the_network && !picture.address.contains(char::is_whitespace))
        .then(|| picture.address.clone());
    (rewritten, None)
}

/// The edits made ready to send: each with its pictures of this machine
/// under names of their own, and those pictures read. Run off the main
/// thread.
fn prepare(edits: &[feishu::Edit], base_dir: Option<&Path>) -> Vec<feishu::Prepared> {
    let mut number = 0;
    edits
        .iter()
        .map(|edit| {
            let pictures = markdown::find_pictures(&edit.markdown);
            let mut files = Vec::new();
            let markdown = markdown::rewrite_pictures(&edit.markdown, &pictures, |_, picture| {
                number += 1;
                let (name, file) = name_for_feishu(picture, number, base_dir);
                if let (Some(name), Some(file)) = (&name, file)
                    && let Ok(bytes) = std::fs::read(&file)
                    && !bytes.is_empty()
                    && bytes.len() <= feishu::LARGEST_PICTURE
                {
                    files.push((name.clone(), bytes));
                }
                name
            });
            feishu::Prepared {
                remove: edit.remove.clone(),
                markdown,
                files,
            }
        })
        .collect()
}

/// The pictures of `text` known by their tokens in `blocks`, which Feishu
/// made of it: by their order, where the counts are the same, and where
/// not, as they were known before.
fn pictures_of(
    blocks: &[Value],
    text: &str,
    before: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let tokens = feishu::picture_tokens(blocks);
    let addresses: Vec<String> = markdown::find_pictures(text)
        .iter()
        .map(|picture| feishu::link_destination(&picture.address))
        .collect();
    if tokens.len() != addresses.len() {
        return before.clone();
    }
    tokens
        .into_iter()
        .zip(addresses)
        .filter(|(token, _)| !token.is_empty())
        .collect()
}

/// Makes `fresh` a new document in Feishu, with its pictures, and lists
/// what Feishu made of it. Run off the main thread.
async fn make_new(
    client: &Arc<dyn HttpClient>,
    token: &str,
    fresh: NewDocument,
    pause: &feishu::Pause,
) -> anyhow::Result<(feishu::Pushed, Pictures, Option<Vec<Value>>)> {
    let mut sent = Pictures::read(fresh.files);
    let pushed = feishu::push(client.clone(), token, &fresh.document, pause).await?;
    if !sent.files.is_empty() {
        sent.attached = Some(
            feishu::attach_pictures(
                client.clone(),
                token,
                &pushed.document,
                fresh.total,
                &sent.files,
                pause,
            )
            .await
            .map_err(|error| explain(&error)),
        );
    }
    // The pictures themselves are not carried further.
    sent.wanted = sent.files.len();
    sent.files = Vec::new();
    // What Feishu made of the document, pictures and all, to tell later
    // what is done to it there. Without it the push is no less done; it is
    // only that nothing can be brought back from it, or pushed to it.
    let blocks = if pushed.document.is_empty() {
        None
    } else {
        feishu::list_blocks(client, token, &pushed.document, pause)
            .await
            .ok()
    };
    Ok((pushed, sent, blocks))
}

/// Changes the document of `counterpart` to say `text`, in the places
/// changed here since it was last the same as this one. With `over`, it is
/// done though the document was changed in Feishu since: its own text, as
/// it is now, is what is changed from. Run off the main thread.
///
/// Answers as well what is to be kept of the document where it was
/// changed and then something failed: what it is now, standing for the
/// text it was changed from, so that the next push goes on from there.
async fn change_in_place(
    client: &Arc<dyn HttpClient>,
    token: &str,
    counterpart: feishu::Counterpart,
    text: &str,
    base_dir: Option<&Path>,
    over: bool,
    may_convert: bool,
    pause: &feishu::Pause,
) -> (anyhow::Result<Pushed>, Option<feishu::Counterpart>) {
    let now = match feishu::list_blocks(client, token, &counterpart.document, pause).await {
        Ok(now) => now,
        Err(error) => return (Err(error), None),
    };
    let known = |token: &str| counterpart.pictures.get(token).cloned();
    // Kept before the frontmatter was left out, the text may have it.
    let stood_for = if feishu::is_unchanged(&now, &counterpart.blocks, &known) {
        markdown::split_frontmatter(&counterpart.text).1.to_string()
    } else if over {
        feishu::to_markdown(&now, &known).text
    } else {
        return (Ok(Pushed::ChangedThere), None);
    };
    let edits = feishu::plan_update(&now, &known, &stood_for, text);
    if edits.is_empty() {
        let pictures = pictures_of(&now, text, &counterpart.pictures);
        let same = feishu::Counterpart {
            text: text.to_string(),
            blocks: now,
            pictures,
            ..counterpart.clone()
        };
        return (
            Ok(Pushed::Changed {
                url: counterpart.url,
                updated: feishu::Updated::default(),
                counterpart: Some(same),
            }),
            None,
        );
    }
    // Without leave to have Feishu make blocks of what changed, nothing
    // is begun: the document stays as it is.
    if !may_convert && edits.iter().any(|edit| !edit.markdown.trim().is_empty()) {
        return (
            Err(anyhow::anyhow!(
                "推送更新要用到一项新的权限 {}（把改过的段落转成飞书的格式），现在的登录里还没有。在开发者后台的“权限管理”里开通它并发布一个新版本，再在设置里退出登录、重新登录一次。飞书上的文档没有动。",
                feishu::CONVERT_SCOPE
            )),
            None,
        );
    }
    let prepared = prepare(&edits, base_dir);
    let (outcome, changed) =
        feishu::update(client, token, &counterpart.document, &now, &prepared, pause).await;
    let listed = if changed {
        feishu::list_blocks(client, token, &counterpart.document, pause)
            .await
            .ok()
    } else {
        None
    };
    match outcome {
        Ok(updated) => {
            let kept = listed.map(|blocks| feishu::Counterpart {
                text: text.to_string(),
                pictures: pictures_of(&blocks, text, &counterpart.pictures),
                blocks,
                ..counterpart.clone()
            });
            (
                Ok(Pushed::Changed {
                    url: counterpart.url,
                    updated,
                    counterpart: kept,
                }),
                None,
            )
        }
        Err(error) => {
            let kept = listed.map(|blocks| feishu::Counterpart {
                text: stood_for,
                blocks,
                ..counterpart
            });
            (Err(error), kept)
        }
    }
}

impl Workspace {
    /// Pushes the document showing to Feishu: as a new document of the
    /// user's there the first time, and after that by changing the one it
    /// became, unless that was deleted.
    pub fn push_to_feishu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.push_to_feishu_over(false, window, cx);
    }

    /// As [`Self::push_to_feishu`]; with `over`, what was changed in Feishu
    /// since the last time is pushed over, where the user said to.
    fn push_to_feishu_over(&mut self, over: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.feishu.is_busy() {
            window.push_notification(
                Notification::info("上一次和飞书之间的推送或拉回还没完成，等它完成。"),
                cx,
            );
            return;
        }
        self.commit_feishu_fields(window, cx);
        let (Some(app), Some(session)) = (self.feishu_app(), self.feishu_session()) else {
            // Nothing can be pushed yet; where that is put right is shown.
            self.show_feishu_settings(window, cx);
            window.push_notification(
                Notification::info("先在这里填好飞书的应用并登录，再推送。"),
                cx,
            );
            return;
        };
        let pushed_document = self.active_document().clone();
        let has_counterpart = self.can_pull_from_feishu(cx);
        let document = pushed_document.read(cx);
        // The frontmatter stays here; Feishu only made a heading of it.
        let text = markdown::split_frontmatter(&document.text(cx)).1.to_string();
        if text.trim().is_empty() {
            window.push_notification(Notification::info("文档是空的，没有可以推送的内容。"), cx);
            return;
        }
        let title = title_of(&document.suggested_file_name());
        let base_dir = document.base_dir().map(Path::to_path_buf);
        let file = document.path().map(Path::to_path_buf);

        // As a new document, for the first time or in place of one deleted.
        let pictures = markdown::find_pictures(&text);
        let mut files = Vec::new();
        let rewritten = markdown::rewrite_pictures(&text, &pictures, |position, picture| {
            let (name, file) = name_for_feishu(picture, position + 1, base_dir.as_deref());
            if let Some(file) = file {
                files.push((position, file));
            }
            name
        });
        let fresh = NewDocument {
            document: feishu::Document {
                title: title.clone(),
                text: rewritten,
                folder: self.feishu.config.folder_token().to_string(),
            },
            files,
            total: pictures.len(),
        };
        let known = self
            .feishu
            .counterparts
            .get(&pushed_document.entity_id())
            .cloned();
        let kept_in = (known.is_none() && has_counterpart)
            .then(|| counterparts_folder().zip(file))
            .flatten();

        let client = cx.http_client();
        let pause = pause(cx);
        self.feishu.push = FeishuPush::Pushing(title.clone());
        window.push_notification(
            Notification::info(format!("正在把“{title}”推送到飞书…"))
                .id::<PushNote>()
                .autohide(false),
            cx,
        );
        self.feishu.pushing = Some(cx.spawn_in(window, async move |this, cx| {
            let session =
                fresh_session(&this, session, app, client.clone(), pause.clone(), cx).await;
            let pushed_text = text.clone();
            let (outcome, kept) = match session {
                Ok(session) => {
                    // A login from before that leave was asked for has not
                    // got it; one that says nothing of what it has may.
                    let may_convert = !session.missing_scopes().contains(&feishu::CONVERT_SCOPE);
                    cx.background_spawn(async move {
                        let text = pushed_text;
                        let token = session.access_token.as_str();
                        let counterpart = match (known, kept_in) {
                            (Some(known), _) => Some((*known).clone()),
                            (None, Some((folder, file))) => read_counterpart(&folder, &file).ok(),
                            _ => None,
                        };
                        let mut instead = false;
                        if let Some(counterpart) = counterpart {
                            let (outcome, kept) = change_in_place(
                                &client,
                                token,
                                counterpart,
                                &text,
                                base_dir.as_deref(),
                                over,
                                may_convert,
                                &pause,
                            )
                            .await;
                            match outcome {
                                // Deleted in Feishu: a new one is made.
                                Err(error) if feishu::is_gone(&error) => instead = true,
                                outcome => return (outcome, kept),
                            }
                        }
                        let made = make_new(&client, token, fresh, &pause).await;
                        let made = made.map(|(pushed, sent, blocks)| Pushed::Made {
                            pushed,
                            sent,
                            blocks,
                            instead,
                        });
                        (made, None)
                    })
                    .await
                }
                Err(error) => (Err(error), None),
            };
            _ = this.update_in(cx, |this, window, cx| {
                if let Some(kept) = kept {
                    this.keep_counterpart(&pushed_document, kept, cx);
                }
                this.feishu_pushed(&pushed_document, title, text, outcome, window, cx);
            });
        }));
        cx.notify();
    }

    /// Takes note of how a push ended, and tells the user.
    fn feishu_pushed(
        &mut self,
        document: &Entity<crate::document::Document>,
        title: String,
        text: String,
        outcome: anyhow::Result<Pushed>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.feishu.pushing = None;
        window.remove_notification::<PushNote>(cx);
        cx.notify();
        let pushed = match outcome {
            Ok(pushed) => pushed,
            Err(error) => {
                let mut why = explain(&error);
                if feishu::is_login_over(&error) {
                    // The tokens are no good: the user has to give their
                    // word again, and is taken to where that is done.
                    self.keep_feishu_session(None, window, cx);
                    why = "飞书的登录过期了，重新登录之后再推送。".into();
                    self.show_feishu_settings(window, cx);
                }
                window.push_notification(
                    Notification::error(format!("“{title}”没有推送成功：{why}"))
                        .id::<PushNote>()
                        .autohide(false),
                    cx,
                );
                self.feishu.push = FeishuPush::Failed(why);
                return;
            }
        };
        match pushed {
            Pushed::Made {
                pushed,
                sent,
                blocks,
                instead,
            } => {
                if let Some(blocks) = blocks {
                    let counterpart = feishu::Counterpart {
                        document: pushed.document.clone(),
                        url: pushed.url.clone(),
                        pictures: pictures_of(&blocks, &text, &BTreeMap::new()),
                        text,
                        blocks,
                    };
                    self.keep_counterpart(document, counterpart, cx);
                }
                let attached = sent.attached_count();
                let mut notes = sent.notes();
                notes.extend(pushed.notes);
                let mut message = if attached > 0 {
                    format!("“{title}”已推送到飞书，{attached} 张本机的图片也传上去了。")
                } else {
                    format!("“{title}”已推送到飞书。")
                };
                if instead {
                    message.push_str("\n飞书上原来那篇已经删掉了，这次新建了一篇。");
                }
                for note in &notes {
                    message.push('\n');
                    message.push_str(note);
                }
                self.feishu_push_done(&title, &pushed.url, message, false, attached, notes, window, cx);
            }
            Pushed::Changed {
                url,
                updated,
                counterpart,
            } => {
                if let Some(counterpart) = counterpart {
                    self.keep_counterpart(document, counterpart, cx);
                }
                let attached = updated.pictures.attached;
                let mut notes = Vec::new();
                if updated.pictures.failed > 0 {
                    notes.push(format!(
                        "{} 张图片没有传上去：{}",
                        updated.pictures.failed,
                        updated.pictures.trouble.as_deref().unwrap_or_default()
                    ));
                }
                let mut message = if updated.places == 0 {
                    format!("飞书上的“{title}”已经和这里一样了。")
                } else {
                    format!(
                        "已把改动推送到飞书上的“{title}”，改了 {} 处。",
                        updated.places
                    )
                };
                for note in &notes {
                    message.push('\n');
                    message.push_str(note);
                }
                self.feishu_push_done(&title, &url, message, true, attached, notes, window, cx);
            }
            Pushed::ChangedThere => {
                self.feishu.push = FeishuPush::NotYet;
                self.ask_about_changes_in_feishu(title, window, cx);
            }
        }
    }

    /// Tells the user a push went through, with the way to the document.
    #[allow(clippy::too_many_arguments)]
    fn feishu_push_done(
        &mut self,
        title: &str,
        url: &str,
        message: String,
        updated: bool,
        pictures: usize,
        notes: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let link = url.to_string();
        window.push_notification(
            Notification::success(message)
                .id::<PushNote>()
                .action(move |_, _, _| {
                    let link = link.clone();
                    Button::new("open-in-feishu")
                        .primary()
                        .small()
                        .label("在飞书里打开")
                        .on_click(move |_, _, cx| cx.open_url(&link))
                }),
            cx,
        );
        self.feishu.push = FeishuPush::Done {
            title: title.to_string(),
            url: url.to_string(),
            updated,
            pictures,
            notes,
        };
    }

    /// Asks what to do with a document changed in Feishu since the last
    /// time, which a push would change back where it was changed here too.
    fn ask_about_changes_in_feishu(
        &mut self,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        const FIRST_BRING_BACK: &str = "先拉回";
        const PUSH_ALL_THE_SAME: &str = "仍然推送";
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("飞书上的“{title}”有还没拉回的改动"),
            Some(
                "直接推送会用这里的内容盖掉飞书上改过的地方。先拉回，两边的改动都能留下，之后再推送。",
            ),
            &[FIRST_BRING_BACK, PUSH_ALL_THE_SAME, "取消"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await.ok();
            this.update_in(cx, |this, window, cx| match answer {
                Some(0) => this.pull_from_feishu(window, cx),
                Some(1) => this.push_to_feishu_over(true, window, cx),
                _ => {}
            })
        })
        .detach_and_log_err(cx);
    }
}

/// The pictures of a pushed document that are files on this machine, and
/// what became of them.
#[derive(Default)]
struct Pictures {
    /// The ones that were read, to be sent.
    files: Vec<feishu::LocalPicture>,
    /// How many were read.
    wanted: usize,
    /// How many have no file where the document says, and how many are
    /// larger than Feishu takes.
    missing: usize,
    too_large: usize,
    /// How sending went, once it was tried; or why none could be placed.
    attached: Option<Result<feishu::Attached, String>>,
}

impl Pictures {
    /// Reads the pictures at `files`, each with which of the document's
    /// pictures it is. Run off the main thread.
    fn read(files: Vec<(usize, PathBuf)>) -> Self {
        let mut pictures = Self::default();
        for (position, file) in files {
            match std::fs::read(&file) {
                Ok(bytes) if bytes.len() > feishu::LARGEST_PICTURE => pictures.too_large += 1,
                Ok(bytes) if !bytes.is_empty() => pictures.files.push(feishu::LocalPicture {
                    position,
                    name: file
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "picture".into()),
                    bytes,
                }),
                _ => pictures.missing += 1,
            }
        }
        pictures
    }

    /// How many are in the document in Feishu now.
    fn attached_count(&self) -> usize {
        match &self.attached {
            Some(Ok(attached)) => attached.attached,
            _ => 0,
        }
    }

    /// What there is to tell the user about the ones that are not.
    fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        match &self.attached {
            Some(Ok(attached)) if attached.failed > 0 => notes.push(format!(
                "{} 张本机的图片没有传上去：{}",
                attached.failed,
                attached.trouble.as_deref().unwrap_or_default()
            )),
            Some(Err(why)) => notes.push(format!("{} 张本机的图片没有带过去：{why}", self.wanted)),
            _ => {}
        }
        if self.missing > 0 {
            notes.push(format!(
                "{} 张图片在这台电脑上找不到文件，没有带过去",
                self.missing
            ));
        }
        if self.too_large > 0 {
            notes.push(format!("{} 张图片超过 20 MB，飞书不收", self.too_large));
        }
        notes
    }
}

/// The ending of the name of `file`, as the name it is pushed under ends:
/// of letters and digits alone.
fn ending_of(file: &Path) -> String {
    let ending: String = file
        .extension()
        .map(|ending| ending.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    if ending.is_empty() {
        "png".into()
    } else {
        ending
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn what_became_of_the_pictures_is_said_for_each_way_it_can_go() {
        let attached = |attached, failed, trouble: Option<&str>| {
            Some(Ok(feishu::Attached {
                attached,
                failed,
                trouble: trouble.map(str::to_string),
            }))
        };
        let all = Pictures {
            wanted: 2,
            attached: attached(2, 0, None),
            ..Pictures::default()
        };
        assert_eq!(all.attached_count(), 2);
        assert!(all.notes().is_empty());

        let some = Pictures {
            wanted: 3,
            missing: 1,
            too_large: 1,
            attached: attached(2, 1, Some("“a.svg”：不认")),
            ..Pictures::default()
        };
        assert_eq!(some.attached_count(), 2);
        assert_eq!(
            some.notes(),
            [
                "1 张本机的图片没有传上去：“a.svg”：不认",
                "1 张图片在这台电脑上找不到文件，没有带过去",
                "1 张图片超过 20 MB，飞书不收",
            ]
        );

        let none = Pictures {
            wanted: 2,
            attached: Some(Err("对不上".into())),
            ..Pictures::default()
        };
        assert_eq!(none.attached_count(), 0);
        assert_eq!(none.notes(), ["2 张本机的图片没有带过去：对不上"]);
        assert_eq!(ending_of(Path::new("/a/截屏 1.PNG")), "png");
        assert_eq!(ending_of(Path::new("/a/没有后缀")), "png");
    }

    #[test]
    fn the_pictures_of_a_change_go_under_names_of_their_own() {
        let folder = std::env::temp_dir().join(format!("fasttext-prepare-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("assets")).unwrap();
        std::fs::write(folder.join("assets/a.png"), b"\x89PNG a").unwrap();
        let edits = [
            feishu::Edit {
                remove: 1..2,
                markdown: "![本机](assets/a.png)\n\n![网上](https://example.com/b.png)\n".into(),
            },
            feishu::Edit {
                remove: 4..4,
                markdown: "<img src=\"assets/a.png\" width=\"100\">\n".into(),
            },
        ];
        let prepared = prepare(&edits, Some(&folder));
        assert_eq!(
            prepared[0].markdown,
            "![本机](fasttext-picture-1.png)\n\n![网上](https://example.com/b.png)\n"
        );
        assert_eq!(prepared[0].files, [("fasttext-picture-1.png".to_string(), b"\x89PNG a".to_vec())]);
        // Numbered on from the edit before, so no two have the same name.
        assert!(prepared[1].markdown.contains("](fasttext-picture-3.png)"));
        assert_eq!(prepared[1].files.len(), 1);
        assert_eq!(prepared[1].remove, 4..4);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
