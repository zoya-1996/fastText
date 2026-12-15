//! Bringing back to a document what was done to it in Feishu after it was
//! pushed there.
//!
//! A push keeps what Feishu made of the document beside the text it was
//! made of: a [`feishu::Counterpart`], in a file of its own beside the
//! settings, named after the document's path (and for a document with no
//! file, in memory while the app runs). Bringing back lists the blocks of
//! the document in Feishu as they are now, writes those and the kept ones
//! as Markdown in the same way, and takes into the user's text only the
//! lines that differ between the two: what was written in Feishu. All the
//! rest stays as the user wrote it, however Feishu would write it.
//!
//! Nothing is saved: what comes back is a change to the document like any
//! other, which undo takes back whole.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result};
use gpui_kit::component::{
    Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    notification::Notification,
};
use gpui_kit::http_client::HttpClient;
use gpui_kit::*;
use serde::{Deserialize, Serialize};

use super::{
    Workspace,
    feishu::{explain, fresh_session, pause, title_of},
    pictures::{Picture, Plan},
};
use crate::{document::Document, feishu, markdown, settings::Settings};

/// The folder beside the settings the counterparts of pushed documents are
/// kept in, a file each.
const COUNTERPARTS: &str = "feishu-documents";

/// What undoing is done with, as the note says it.
#[cfg(target_os = "macos")]
const UNDO_KEY: &str = "⌘Z";
#[cfg(not(target_os = "macos"))]
const UNDO_KEY: &str = "Ctrl+Z";

/// Marks the note about bringing back, so that the next one takes its
/// place.
struct PullNote;

/// A counterpart as it is kept on disk: with the file it is the counterpart
/// of, which the name of its own file stands for.
#[derive(Serialize, Deserialize)]
struct Kept {
    file: PathBuf,
    counterpart: feishu::Counterpart,
}

/// What was found in Feishu.
enum Brought {
    /// The document there is as it was.
    Nothing,
    /// It was changed there.
    Changes {
        /// The user's text as it was when the counterpart was kept.
        was: String,
        /// That text with what was done in Feishu in it.
        text: String,
        /// In how many places it was changed.
        places: usize,
        /// The counterpart as it is now.
        counterpart: feishu::Counterpart,
        /// What did not come back as it is in Feishu.
        notes: Vec<String>,
    },
}

/// The folder counterparts are kept in. Found on the main thread; see
/// `settings::use_file`.
pub(super) fn counterparts_folder() -> Option<PathBuf> {
    Some(Settings::directory()?.join(COUNTERPARTS))
}

/// The file the counterpart of the document at `file` is kept in, in
/// `folder`: named by a hash of the document's path, which is the same on
/// every run.
fn counterpart_path(folder: &Path, file: &Path) -> PathBuf {
    // FNV-1a.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in file.as_os_str().as_encoded_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    folder.join(format!("{hash:016x}.json"))
}

pub(super) fn read_counterpart(folder: &Path, file: &Path) -> Result<feishu::Counterpart> {
    let read = std::fs::read(counterpart_path(folder, file)).context("推送时记下的内容找不到了")?;
    let kept: Kept = serde_json::from_slice(&read).context("推送时记下的内容读不懂")?;
    anyhow::ensure!(kept.file == file, "推送时记下的内容是另一篇文档的");
    Ok(kept.counterpart)
}

fn write_counterpart(folder: &Path, file: &Path, counterpart: feishu::Counterpart) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    let path = counterpart_path(folder, file);
    let kept = Kept {
        file: file.to_path_buf(),
        counterpart,
    };
    // Written whole beside it first: a file cut short by a crash would be
    // no counterpart at all.
    let fresh = path.with_extension("json.new");
    std::fs::write(&fresh, serde_json::to_vec(&kept)?)?;
    std::fs::rename(&fresh, &path)?;
    Ok(())
}

/// The first part of a token, which names a picture fetched by it.
fn short(token: &str) -> &str {
    token.get(..12).unwrap_or(token)
}

/// What there is to say about what Feishu has now that cannot be written
/// in Markdown.
fn what_was_left_out(before: &feishu::Converted, after: &feishu::Converted) -> Vec<String> {
    let mut notes = Vec::new();
    let added: Vec<String> = after
        .left_out
        .iter()
        .filter_map(|(name, count)| {
            let added = count.saturating_sub(before.left_out.get(name).copied().unwrap_or(0));
            (added > 0).then(|| format!("{added} 个{name}"))
        })
        .collect();
    if !added.is_empty() {
        notes.push(format!(
            "飞书里新加的 {}没法写成 Markdown，没有带回来",
            added.join("、")
        ));
    }
    let mentions = after.mentions.saturating_sub(before.mentions);
    if mentions > 0 {
        notes.push(format!(
            "{mentions} 处 @ 的人写成了“@某人”：飞书只给编号，不给名字"
        ));
    }
    notes
}

/// Lists what the document of `counterpart` is in Feishu now, and finds
/// what changed there since. Run off the main thread.
async fn bring_back(
    client: Arc<dyn HttpClient>,
    token: String,
    counterpart: feishu::Counterpart,
    plan: Plan,
    pause: feishu::Pause,
) -> Result<Brought> {
    let blocks = feishu::list_blocks(&client, &token, &counterpart.document, &pause).await?;
    let known = |token: &str| counterpart.pictures.get(token).cloned();
    let before = feishu::to_markdown(&counterpart.blocks, &known);
    let after = feishu::to_markdown(&blocks, &known);
    if before.text == after.text {
        return Ok(Brought::Nothing);
    }
    // Where the two differ is what was done in Feishu. Where the text the
    // user had then differs from Feishu's as it was, it is how each writes
    // the same thing, unless Feishu changed it: then Feishu's is taken. The
    // frontmatter is not Feishu's (a push leaves it out, and one kept from
    // before that may have it): only the text after it is merged.
    let was = markdown::split_frontmatter(&counterpart.text).1.to_string();
    let merged = markdown::merge(&before.text, &was, &after.text, markdown::Prefer::Theirs);
    let mut notes = what_was_left_out(&before, &after);

    // Pictures put in in Feishu: fetched, and kept the way the settings
    // say a picture put into the document is.
    let wanted = feishu::pictures_to_fetch(&merged.text);
    let mut pictures = counterpart.pictures.clone();
    let (mut missing, mut trouble) = (0, None);
    for (file_token, fetched) in feishu::fetch_pictures(&client, &token, &wanted, &pause).await {
        let placed = fetched.map_err(|error| explain(&error)).and_then(|picture| {
            let name = format!("feishu-{}.{}", short(&file_token), picture.ending);
            let placed = plan.place(Picture::Fetched {
                bytes: picture.bytes,
                name,
            });
            if let Some(trouble) = placed.trouble.as_ref().filter(|_| !placed.address.is_empty()) {
                notes.push(trouble.clone());
            }
            if placed.address.is_empty() {
                Err(placed.trouble.unwrap_or_default())
            } else {
                Ok(placed.address)
            }
        });
        match placed {
            Ok(address) => {
                pictures.insert(file_token, address);
            }
            Err(why) => {
                missing += 1;
                trouble.get_or_insert(why);
            }
        }
    }
    if missing > 0 {
        notes.push(format!(
            "飞书里新加的 {missing} 张图片没能下载，没有带回来：{}",
            trouble.unwrap_or_default()
        ));
    }
    let text = feishu::with_pictures(&merged.text, &|token| pictures.get(token).cloned());
    Ok(Brought::Changes {
        was,
        places: merged.taken,
        counterpart: feishu::Counterpart {
            text: text.clone(),
            blocks,
            pictures,
            ..counterpart
        },
        text,
        notes,
    })
}

impl Workspace {
    /// Whether the document showing was pushed to Feishu, so that what is
    /// done to it there can be brought back.
    pub fn can_pull_from_feishu(&mut self, cx: &App) -> bool {
        if self.feishu.config.app_id.trim().is_empty() {
            return false;
        }
        let document = self.active_document();
        if self.feishu.counterparts.contains_key(&document.entity_id()) {
            return true;
        }
        let Some(file) = document.read(cx).path().map(Path::to_path_buf) else {
            return false;
        };
        if let Some(kept) = self.feishu.kept_for.get(&file) {
            return *kept;
        }
        // Looked at once for each file, and known after.
        let kept = counterparts_folder()
            .is_some_and(|folder| counterpart_path(&folder, &file).is_file());
        self.feishu.kept_for.insert(file, kept);
        kept
    }

    /// Takes `counterpart` as what the document showing is in Feishu, as a
    /// push leaves it.
    pub fn take_feishu_counterpart(
        &mut self,
        counterpart: feishu::Counterpart,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document().clone();
        self.keep_counterpart(&document, counterpart, cx);
        cx.notify();
    }

    /// Whether what was done in Feishu is being brought back.
    pub fn is_pulling_from_feishu(&self) -> bool {
        self.feishu.pulling.is_some()
    }

    /// Keeps `counterpart` as what `document` is in Feishu: for the file of
    /// the document, if it has one, and for as long as the app runs.
    pub(super) fn keep_counterpart(
        &mut self,
        document: &Entity<Document>,
        counterpart: feishu::Counterpart,
        cx: &mut Context<Self>,
    ) {
        let file = document.read(cx).path().map(Path::to_path_buf);
        if let (Some(file), Some(folder)) = (file, counterparts_folder()) {
            self.feishu.kept_for.insert(file.clone(), true);
            let kept = counterpart.clone();
            cx.background_spawn(async move { write_counterpart(&folder, &file, kept) })
                .detach_and_log_err(cx);
        }
        self.feishu
            .counterparts
            .insert(document.entity_id(), Arc::new(counterpart));
    }

    /// Moves what is kept for the file at `old` to its new name.
    pub(super) fn move_feishu_counterpart(
        &mut self,
        old: &Path,
        new: &Path,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = counterparts_folder() else {
            return;
        };
        if self.feishu.kept_for.remove(old) == Some(false) {
            return;
        }
        let (old, new) = (old.to_path_buf(), new.to_path_buf());
        self.feishu.kept_for.remove(&new);
        let moving = cx.background_spawn({
            let new = new.clone();
            async move {
                // A file never pushed has nothing kept to move.
                let counterpart = read_counterpart(&folder, &old).ok()?;
                write_counterpart(&folder, &new, counterpart).ok()?;
                std::fs::remove_file(counterpart_path(&folder, &old)).ok();
                Some(())
            }
        });
        cx.spawn(async move |this, cx| {
            let moved = moving.await.is_some();
            this.update(cx, |this, cx| {
                this.feishu.kept_for.insert(new, moved);
                cx.notify();
            })
        })
        .detach_and_log_err(cx);
    }

    /// Brings back to the document showing what was done to it in Feishu
    /// since it was pushed, or since it was last brought back. Lines the
    /// user changed here since are kept as they are here.
    pub fn pull_from_feishu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                Notification::info("先在这里填好飞书的应用并登录，再从飞书拉回。"),
                cx,
            );
            return;
        };
        let document = self.active_document().clone();
        let title = title_of(&document.read(cx).suggested_file_name());
        let known = self.feishu.counterparts.get(&document.entity_id()).cloned();
        let file = document.read(cx).path().map(Path::to_path_buf);
        if known.is_none() && !self.can_pull_from_feishu(cx) {
            window.push_notification(
                Notification::info(format!(
                    "“{title}”还没有推送到飞书过，没有可以拉回的。先推送一次，之后在飞书里改了，再拉回来。"
                )),
                cx,
            );
            return;
        }
        let folder = counterparts_folder();
        let plan = self.picture_plan(&document, cx);
        let client = cx.http_client();
        let pause = pause(cx);
        window.push_notification(
            Notification::info(format!("正在从飞书拉回“{title}”的改动…"))
                .id::<PullNote>()
                .autohide(false),
            cx,
        );
        self.feishu.pulling = Some(cx.spawn_in(window, async move |this, cx| {
            let session =
                fresh_session(&this, session, app, client.clone(), pause.clone(), cx).await;
            let outcome = match session {
                Ok(session) => {
                    cx.background_spawn(async move {
                        let counterpart = match (known, folder, file) {
                            (Some(known), _, _) => (*known).clone(),
                            (None, Some(folder), Some(file)) => read_counterpart(&folder, &file)?,
                            _ => anyhow::bail!("推送时记下的内容找不到了"),
                        };
                        bring_back(client, session.access_token, counterpart, plan, pause).await
                    })
                    .await
                }
                Err(error) => Err(error),
            };
            _ = this.update_in(cx, |this, window, cx| {
                this.feishu_pulled(document, title, outcome, window, cx);
            });
        }));
        cx.notify();
    }

    /// Takes in what was brought back, and tells the user.
    fn feishu_pulled(
        &mut self,
        document: Entity<Document>,
        title: String,
        outcome: Result<Brought>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.feishu.pulling = None;
        window.remove_notification::<PullNote>(cx);
        cx.notify();
        let brought = match outcome {
            Ok(brought) => brought,
            Err(error) => {
                let mut why = explain(&error);
                if feishu::is_login_over(&error) {
                    // As with pushing: the user gives their word again,
                    // and is taken to where that is done.
                    self.keep_feishu_session(None, window, cx);
                    why = "飞书的登录过期了，重新登录之后再拉回。".into();
                    self.show_feishu_settings(window, cx);
                }
                window.push_notification(
                    Notification::error(format!("没能从飞书拉回“{title}”：{why}"))
                        .id::<PullNote>()
                        .autohide(false),
                    cx,
                );
                return;
            }
        };
        let Brought::Changes {
            was,
            text,
            places,
            counterpart,
            notes,
        } = brought
        else {
            window.push_notification(
                Notification::info(format!("飞书上的“{title}”没有新的改动。")).id::<PullNote>(),
                cx,
            );
            return;
        };
        let Some(open) = self
            .documents
            .iter()
            .find(|open| open.document == document)
        else {
            // Closed meanwhile: there is nothing to bring it back to, and
            // what is kept stays as it was, for the next time.
            return;
        };
        let live = open.live.clone();

        // What was written here since the last time is kept: what was done
        // in Feishu goes where nothing was changed here. The frontmatter is
        // this document's, whatever Feishu has.
        let now = document.read(cx).text(cx).to_string();
        let (frontmatter, body) = markdown::split_frontmatter(&now);
        let (result, places, conflicts) = if body == was {
            (text.clone(), places, 0)
        } else {
            let merged = markdown::merge(&was, body, &text, markdown::Prefer::Ours);
            (merged.text, merged.taken, merged.conflicts)
        };
        let result = format!("{frontmatter}{result}");
        let changed = result != now;
        if changed {
            document.update(cx, |document, cx| document.take_text(&result, window, cx));
            // The live view notices other views' changes by the length of
            // the text, which a change of a word for one as long keeps.
            live.update(cx, |live, cx| live.reset(window, cx));
        }
        self.keep_counterpart(&document, counterpart, cx);

        let mut message = if changed {
            format!("已把飞书上的改动拉回“{title}”，改了 {places} 处。还没有保存，可以撤销（{UNDO_KEY}）。")
        } else {
            format!("飞书上对“{title}”的改动，这里已经都有了。")
        };
        if conflicts > 0 {
            message.push_str(&format!(
                "\n有 {conflicts} 处这里和飞书都改了，留下了这里的写法。"
            ));
        }
        for note in &notes {
            message.push('\n');
            message.push_str(note);
        }
        let mut notification = Notification::success(message).id::<PullNote>();
        if conflicts > 0 {
            // Feishu's way of the places both changed is a tab away.
            let workspace = cx.entity().downgrade();
            notification = notification.autohide(false).action(move |_, _, _| {
                let (workspace, text, title) = (workspace.clone(), text.clone(), title.clone());
                Button::new("feishu-version")
                    .primary()
                    .small()
                    .label("看飞书上的写法")
                    .on_click(move |_, window, cx| {
                        _ = workspace.update(cx, |this, cx| {
                            this.open_feishu_version(&title, text.clone(), window, cx);
                        });
                    })
            });
        } else if !notes.is_empty() {
            notification = notification.autohide(false);
        }
        window.push_notification(notification, cx);
    }

    /// Opens `text`, the document as Feishu has it, in a tab of its own.
    pub fn open_feishu_version(
        &mut self,
        title: &str,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_document(None, text, window, cx);
        let name = format!("{title}（飞书）");
        self.active_document()
            .update(cx, |document, _| document.set_untitled_name(name));
        self.update_window_title(window, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_counterpart_is_kept_under_its_files_name_and_read_back_for_it_alone() {
        let folder = std::env::temp_dir().join(format!(
            "fasttext-counterparts-{}",
            std::process::id()
        ));
        let file = Path::new("/notes/周报.md");
        assert_eq!(counterpart_path(&folder, file), counterpart_path(&folder, file));
        assert_ne!(
            counterpart_path(&folder, file),
            counterpart_path(&folder, Path::new("/notes/月报.md"))
        );
        let counterpart = feishu::Counterpart {
            document: "doc1".into(),
            text: "# 周报\n".into(),
            ..Default::default()
        };
        write_counterpart(&folder, file, counterpart.clone()).unwrap();
        assert_eq!(read_counterpart(&folder, file).unwrap(), counterpart);
        // A file whose name is the same hash is not taken for this one's.
        std::fs::copy(
            counterpart_path(&folder, file),
            counterpart_path(&folder, Path::new("/elsewhere.md")),
        )
        .unwrap();
        assert!(read_counterpart(&folder, Path::new("/elsewhere.md")).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_cannot_come_back_is_said_only_where_it_was_added() {
        let converted = |left_out: &[(&'static str, usize)], mentions| feishu::Converted {
            text: String::new(),
            left_out: left_out.iter().copied().collect(),
            mentions,
        };
        let before = converted(&[("画板", 1)], 0);
        let after = converted(&[("画板", 3), ("电子表格", 1)], 2);
        assert_eq!(
            what_was_left_out(&before, &after),
            [
                "飞书里新加的 1 个电子表格、2 个画板没法写成 Markdown，没有带回来",
                "2 处 @ 的人写成了“@某人”：飞书只给编号，不给名字",
            ]
        );
        assert!(what_was_left_out(&after, &after).is_empty());
    }

    #[test]
    fn the_colors_behind_text_in_feishu_are_the_apps_own_highlights() {
        for color in feishu::HIGHLIGHT_COLORS {
            assert!(super::super::HIGHLIGHTS.iter().any(|(_, kept, _, _)| *kept == color));
        }
    }
}
