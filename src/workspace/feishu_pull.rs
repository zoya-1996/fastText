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
//! other, which undo takes back whole. The counterpart the document had
//! before is kept with the new one for that ([`Held`]): a document that
//! has nothing of what was brought back is pushed and brought back by the
//! one before, as if it had not been.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use anyhow::{Context as _, Result};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    notification::{Notification, NotificationType},
    v_flex,
};
use gpui_kit::http_client::HttpClient;
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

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

/// How many of the counterparts a document had before are kept with the
/// one it has.
const EARLIER_KEPT: usize = 3;

/// What is kept of a document that is in Feishu too: its counterpart, and
/// the ones it had before each time what was done in Feishu was brought
/// back to it, the oldest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Held {
    pub counterpart: feishu::Counterpart,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier: Vec<Earlier>,
}

/// A counterpart a document had before what was done in Feishu was brought
/// back to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Earlier {
    pub counterpart: feishu::Counterpart,
    /// The document's text, after its frontmatter, as it was brought into.
    pub text: String,
}

impl Held {
    /// A counterpart with none before it, as a document new in Feishu, or
    /// new here, has it.
    pub(super) fn of(counterpart: feishu::Counterpart) -> Self {
        Self {
            counterpart,
            earlier: Vec::new(),
        }
    }

    /// What a document whose text, after its frontmatter, is `body` is to
    /// be pushed and brought back by. What was brought back is not saved,
    /// and may have been undone, or left behind with the document closed:
    /// a text that has nothing of it goes by the counterpart from before.
    /// Going by the new one, a push would take all that was done in Feishu
    /// for taken back here, and take it back there, unasked.
    pub(super) fn settled(mut self, body: &str) -> Self {
        while self
            .earlier
            .last()
            .is_some_and(|earlier| earlier.was_left(&self.counterpart, body))
        {
            self.counterpart = self.earlier.pop().unwrap().counterpart;
        }
        self
    }

    /// This with `counterpart` in place of its own, which is kept as the
    /// one before: for what was done in Feishu having been brought into
    /// `body`.
    fn brought_into(mut self, body: &str, counterpart: feishu::Counterpart) -> Self {
        self.earlier.push(Earlier {
            counterpart: std::mem::replace(&mut self.counterpart, counterpart),
            text: body.to_string(),
        });
        let over = self.earlier.len().saturating_sub(EARLIER_KEPT);
        self.earlier.drain(..over);
        self
    }
}

impl Earlier {
    /// Whether `body` has nothing of what was brought back when this became
    /// `after`: it is the text that was brought into, or all that was
    /// brought can still be, and none of it is there.
    fn was_left(&self, after: &feishu::Counterpart, body: &str) -> bool {
        let was = markdown::split_frontmatter(&self.counterpart.text).1;
        let brought = markdown::split_frontmatter(&after.text).1;
        if was == brought {
            return false;
        }
        if body == self.text {
            return true;
        }
        let merged = markdown::merge(was, body, brought, markdown::Prefer::Ours);
        // What was brought and written over since is there all the same;
        // what is not there at all, or is as it was with something else
        // done to it, is not.
        let there = merged.same
            + merged
                .conflicted
                .iter()
                .filter(|conflict| conflict.ours_is_of_theirs())
                .count();
        there == 0 && merged.taken + merged.conflicts > 0
    }
}

/// What is held of a document as it is kept on disk: with the file it is
/// of, which the name of its own file stands for.
#[derive(Serialize, Deserialize)]
struct Kept {
    file: PathBuf,
    #[serde(flatten)]
    held: Held,
}

/// What was found in Feishu.
pub(super) enum Brought {
    /// The document there says what it said. Its blocks may not be what
    /// they were, where what was taken away or put in is written as
    /// nothing (a board, a file not known): then the counterpart with them,
    /// which a push is checked against.
    Nothing {
        counterpart: Option<feishu::Counterpart>,
    },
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

pub(super) fn read_held(folder: &Path, file: &Path) -> Result<Held> {
    let read = std::fs::read(counterpart_path(folder, file)).context("推送时记下的内容找不到了")?;
    let kept: Kept = serde_json::from_slice(&read).context("推送时记下的内容读不懂")?;
    anyhow::ensure!(kept.file == file, "推送时记下的内容是另一篇文档的");
    Ok(kept.held)
}

pub(super) fn write_held(folder: &Path, file: &Path, held: Held) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    let path = counterpart_path(folder, file);
    let kept = Kept {
        file: file.to_path_buf(),
        held,
    };
    // Written whole beside it first: a file cut short by a crash would be
    // no counterpart at all.
    let fresh = path.with_extension("json.new");
    std::fs::write(&fresh, serde_json::to_vec(&kept)?)?;
    std::fs::rename(&fresh, &path)?;
    Ok(())
}

/// The files the document `document` of Feishu's is kept as here, going by
/// what is kept in `folder`: those that are there, the one last pushed or
/// brought back first. What is kept for a file that is gone from a folder
/// still there is taken away with it; where the folder is not there
/// either, it may be on a disk that is not plugged in, and is left.
pub(super) fn files_of(folder: &Path, document: &str) -> Vec<PathBuf> {
    #[derive(Deserialize)]
    struct Of {
        file: PathBuf,
        counterpart: Named,
    }
    #[derive(Deserialize)]
    struct Named {
        document: String,
    }
    let Ok(kept) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for entry in kept.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ending| ending.to_str()) != Some("json") {
            continue;
        }
        let Some(of) = std::fs::read(&path)
            .ok()
            .and_then(|read| serde_json::from_slice::<Of>(&read).ok())
        else {
            continue;
        };
        if of.counterpart.document != document {
            continue;
        }
        if of.file.is_file() {
            let when = entry.metadata().and_then(|about| about.modified()).ok();
            files.push((when, of.file));
        } else if of.file.parent().is_some_and(Path::is_dir) {
            std::fs::remove_file(&path).ok();
        }
    }
    files.sort_by_key(|(when, _)| std::cmp::Reverse(*when));
    files.into_iter().map(|(_, file)| file).collect()
}

/// The first part of a token, which names a picture fetched by it.
fn short(token: &str) -> &str {
    token.get(..12).unwrap_or(token)
}

/// What a file from Feishu named `name` is kept as: its name, with what
/// a name of a file cannot hold taken out, or one made of its token.
pub(super) fn file_name(name: &str, token: &str) -> String {
    let name: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let name = name.trim_start_matches('.');
    if name.is_empty() {
        format!("feishu-{}", short(token))
    } else {
        name.to_string()
    }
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
            "{mentions} 处 @ 的人写成了“@某人”：飞书没给出他们的名字"
        ));
    }
    notes
}

/// Lists what the document of `counterpart` is in Feishu now, and finds
/// what changed there since. Run off the main thread.
pub(super) async fn bring_back(
    client: Arc<dyn HttpClient>,
    token: String,
    counterpart: feishu::Counterpart,
    plan: Plan,
    pause: feishu::Pause,
) -> Result<Brought> {
    let blocks = feishu::list_blocks(&client, &token, &counterpart.document, &pause).await?;
    let people = people_named(
        &client,
        &token,
        &counterpart.document,
        &blocks,
        &counterpart.people,
        &pause,
    )
    .await;
    let known = |token: &str| counterpart.pictures.get(token).cloned();
    // Written with the names known then, the user's own taken into it now
    // shows as Feishu having changed: it is brought in, as any change.
    let before = feishu::to_markdown(&counterpart.blocks, &known, &counterpart.people);
    // A file put in in Feishu (a video, say) is written to be fetched.
    let after = feishu::to_markdown_fetching_files(&blocks, &known, &people);
    if before.text == after.text {
        let same = feishu::is_unchanged(&blocks, &counterpart.blocks, &known);
        return Ok(Brought::Nothing {
            counterpart: (!same || people != counterpart.people).then(|| feishu::Counterpart {
                blocks,
                people,
                ..counterpart.clone()
            }),
        });
    }
    // Where the two differ is what was done in Feishu. Where the text the
    // user had then differs from Feishu's as it was, it is how each writes
    // the same thing, unless Feishu changed it: then Feishu's is taken. The
    // frontmatter is not Feishu's (a push leaves it out, and one kept from
    // before that may have it): only the text after it is merged.
    let was = markdown::split_frontmatter(&counterpart.text).1.to_string();
    let merged =
        markdown::merge_within_lines(&before.text, &was, &after.text, markdown::Prefer::Theirs);
    let mut notes = what_was_left_out(&before, &after);

    // Pictures put in in Feishu: fetched, and kept the way the settings
    // say a picture put into the document is.
    let wanted = feishu::pictures_to_fetch(&merged.text);
    let mut pictures = counterpart.pictures.clone();
    let (mut missing, mut trouble) = (0, None);
    for (file_token, fetched) in feishu::fetch_pictures(&client, &token, &wanted, &pause).await {
        let placed = fetched
            .map_err(|error| explain(&error))
            .and_then(|picture| {
                let name = format!("feishu-{}.{}", short(&file_token), picture.ending);
                let placed = plan.place(Picture::Fetched {
                    bytes: picture.bytes,
                    name,
                });
                if let Some(trouble) = placed
                    .trouble
                    .as_ref()
                    .filter(|_| !placed.address.is_empty())
                {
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
    // Files put in in Feishu, a video among them: fetched, and kept beside
    // the document as pictures are, never uploaded.
    let wanted: Vec<(String, String)> = feishu::files_to_fetch(&merged.text);
    let tokens: Vec<String> = wanted.iter().map(|(token, _)| token.clone()).collect();
    let (mut missing, mut trouble) = (0, None);
    for (file_token, fetched) in feishu::fetch_files(&client, &token, &tokens, &pause).await {
        let name = wanted
            .iter()
            .find(|(token, _)| *token == file_token)
            .map(|(_, name)| file_name(name, &file_token))
            .unwrap_or_default();
        let kept = fetched
            .map_err(|error| explain(&error))
            .and_then(|bytes| plan.keep_file(&bytes, &name));
        match kept {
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
            "飞书里新加的 {missing} 个文件（视频、附件）没能下载，没有带回来：{}",
            trouble.unwrap_or_default()
        ));
    }
    let text = feishu::with_pictures(&merged.text, &|token| pictures.get(token).cloned());
    let text = feishu::with_files(&text, &|token| pictures.get(token).cloned());
    // A group's card brought back is known, as a file is: written as it was
    // the next time, not taken for one new in Feishu.
    for (chat, link) in feishu::chats_written(&text) {
        pictures.entry(chat).or_insert(link);
    }
    Ok(Brought::Changes {
        was,
        places: merged.taken,
        counterpart: feishu::Counterpart {
            text: text.clone(),
            blocks,
            pictures,
            people,
            ..counterpart
        },
        text,
        notes,
    })
}

/// The names of the people mentioned in `blocks`, the blocks of
/// `document`, that are known: those `known` has, and where someone in
/// them is not known yet, those the document's plain text writes, and the
/// user's own, asked of Feishu. Where Feishu does not say, they are as
/// they were.
async fn people_named(
    client: &Arc<dyn HttpClient>,
    token: &str,
    document: &str,
    blocks: &[Value],
    known: &BTreeMap<String, String>,
    pause: &feishu::Pause,
) -> BTreeMap<String, String> {
    let mut people = known.clone();
    let mentioned = feishu::people_mentioned(blocks);
    let all_known = |people: &BTreeMap<String, String>| {
        mentioned.iter().all(|person| people.contains_key(person))
    };
    if all_known(&people) {
        return people;
    }
    match feishu::plain_text(client, token, document, pause).await {
        Ok(plain) => people.extend(
            feishu::names_in_plain_text(blocks, &plain)
                .into_iter()
                .filter(|(person, _)| mentioned.contains(person)),
        ),
        Err(error) => eprintln!("fastText: 没能取到文档的纯文本：{error:#}"),
    }
    if all_known(&people) {
        return people;
    }
    match feishu::logged_in(client, token, pause).await {
        Ok(me) if mentioned.contains(&me.id) => {
            people.insert(me.id, me.name);
        }
        Ok(_) => {}
        Err(error) => eprintln!("fastText: 没能问到登录飞书的是谁：{error:#}"),
    }
    people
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
        let kept =
            counterparts_folder().is_some_and(|folder| counterpart_path(&folder, &file).is_file());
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

    /// Keeps `counterpart` as what `document` is in Feishu, with none from
    /// before it: as a document new in Feishu has it.
    pub(super) fn keep_counterpart(
        &mut self,
        document: &Entity<Document>,
        counterpart: feishu::Counterpart,
        cx: &mut Context<Self>,
    ) {
        self.keep_held(document, Held::of(counterpart), cx);
    }

    /// Keeps `held` as what `document` is in Feishu: for the file of the
    /// document, if it has one, and for as long as the app runs.
    pub(super) fn keep_held(
        &mut self,
        document: &Entity<Document>,
        held: Held,
        cx: &mut Context<Self>,
    ) {
        let file = document.read(cx).path().map(Path::to_path_buf);
        if let (Some(file), Some(folder)) = (file, counterparts_folder()) {
            self.feishu.kept_for.insert(file.clone(), true);
            let kept = held.clone();
            cx.background_spawn(async move { write_held(&folder, &file, kept) })
                .detach_and_log_err(cx);
        }
        self.feishu
            .counterparts
            .insert(document.entity_id(), Arc::new(held));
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
                let held = read_held(&folder, &old).ok()?;
                write_held(&folder, &new, held).ok()?;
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
        let body = markdown::split_frontmatter(&document.read(cx).text(cx))
            .1
            .to_string();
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
        // That it is going on is shown by the button turning; a notice of
        // it, taken over by the one of how it went, came in twice.
        self.feishu.pulling = Some(cx.spawn_in(window, async move |this, cx| {
            let session =
                fresh_session(&this, session, app, client.clone(), pause.clone(), cx).await;
            let outcome = match session {
                Ok(session) => {
                    cx.background_spawn(async move {
                        let held = match (known, folder, file) {
                            (Some(known), _, _) => (*known).clone(),
                            (None, Some(folder), Some(file)) => read_held(&folder, &file)?,
                            _ => anyhow::bail!("推送时记下的内容找不到了"),
                        };
                        // What was brought back before and undone since is
                        // brought back again.
                        let held = held.settled(&body);
                        let counterpart = held.counterpart.clone();
                        let brought =
                            bring_back(client, session.access_token, counterpart, plan, pause)
                                .await?;
                        Ok((brought, held))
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
        outcome: Result<(Brought, Held)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.feishu.pulling = None;
        window.remove_notification::<PullNote>(cx);
        cx.notify();
        let (brought, from) = match outcome {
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
                    crate::ui::notice(
                        NotificationType::Error,
                        format!("没能从飞书拉回“{title}”：{why}"),
                        Vec::new(),
                        None,
                    )
                    .id::<PullNote>()
                    .autohide(false),
                    cx,
                );
                return;
            }
        };
        let pulled = match brought {
            Brought::Changes {
                was,
                text,
                places,
                counterpart,
                notes,
            } => Pulled {
                was,
                text,
                places,
                counterpart,
                notes,
                from,
            },
            Brought::Nothing { counterpart } => {
                // Nothing to bring, and nothing either that a push would
                // then take for a change not brought.
                if let Some(counterpart) = counterpart {
                    let held = Held {
                        counterpart,
                        earlier: from.earlier,
                    };
                    self.keep_held(&document, held, cx);
                }
                window.push_notification(
                    Notification::info(format!("飞书上的“{title}”没有新的改动。")).id::<PullNote>(),
                    cx,
                );
                return;
            }
        };
        self.bring_in(document, title, pulled, None, window, cx);
    }

    /// Puts what was done in Feishu into the document. What was written
    /// here since the last time is kept: what was done in Feishu goes where
    /// nothing was changed here. Where both changed the same lines, the
    /// user says whose stays: `prefer`, or when that is not said yet, they
    /// are asked first.
    fn bring_in(
        &mut self,
        document: Entity<Document>,
        title: String,
        pulled: Pulled,
        prefer: Option<markdown::Prefer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.documents.iter().find(|open| open.document == document) else {
            // Closed meanwhile: there is nothing to bring it back to, and
            // what is kept stays as it was, for the next time.
            return;
        };
        let live = open.live.clone();

        // The frontmatter is this document's, whatever Feishu has.
        let now = document.read(cx).text(cx).to_string();
        let (frontmatter, body) = markdown::split_frontmatter(&now);
        let (result, places, conflicts) = if body == pulled.was {
            (pulled.text.clone(), pulled.places, 0)
        } else {
            let merged = markdown::merge(
                &pulled.was,
                body,
                &pulled.text,
                prefer.unwrap_or(markdown::Prefer::Ours),
            );
            if merged.conflicts > 0 && prefer.is_none() {
                self.ask_whose_stays(
                    document,
                    title,
                    Some(pulled),
                    &merged.conflicted,
                    window,
                    cx,
                );
                return;
            }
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
        // What the document went by before is kept with what it goes by
        // now, for where this is undone.
        let held = if changed {
            pulled.from.brought_into(body, pulled.counterpart)
        } else {
            Held {
                counterpart: pulled.counterpart,
                earlier: pulled.from.earlier,
            }
        };
        self.keep_held(&document, held, cx);

        // What was done comes first; whose stays where both changed, and
        // what could not be brought, are under it, opened when asked for.
        let headline = if changed {
            format!(
                "已把飞书上的改动拉回“{title}”，改了 {places} 处。还没有保存，可以撤销（{UNDO_KEY}）。"
            )
        } else {
            format!("飞书上对“{title}”的改动，这里已经都有了。")
        };
        let mut details = Vec::new();
        if conflicts > 0 {
            let side = match prefer {
                Some(markdown::Prefer::Theirs) => "飞书",
                _ => "本地",
            };
            details.push(format!("两边都改了的 {conflicts} 处，以{side}为准。"));
        }
        details.extend(pulled.notes.iter().cloned());
        let stays = !details.is_empty();
        let notification = crate::ui::notice(NotificationType::Success, headline, details, None)
            .id::<PullNote>()
            .autohide(!stays);
        window.push_notification(notification, cx);
    }

    /// Asks whose way stays where both changed the same lines, showing
    /// what each side says there, and then brings in what was pulled that
    /// way. Asked off, nothing is brought, and the next pull asks again.
    fn ask_whose_stays(
        &mut self,
        document: Entity<Document>,
        title: String,
        pulled: Option<Pulled>,
        conflicted: &[markdown::Conflict],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let places: Rc<[(SharedString, SharedString)]> = conflicted
            .iter()
            .map(|conflict| (as_shown(&conflict.ours), as_shown(&conflict.theirs)))
            .collect();
        let long = places
            .iter()
            .any(|(ours, theirs)| is_long(ours) || is_long(theirs));
        let heading: SharedString =
            format!("“{title}”有 {} 处这里和飞书都改了", places.len()).into();
        // Answered once: what was pulled goes with the first answer.
        let pulled = Rc::new(RefCell::new(pulled));
        let workspace = cx.entity().downgrade();
        let choose = move |prefer: markdown::Prefer| {
            let (pulled, workspace) = (pulled.clone(), workspace.clone());
            let (document, title) = (document.clone(), title.clone());
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                window.remove_notification::<PullNote>(cx);
                let Some(pulled) = pulled.borrow_mut().take() else {
                    return;
                };
                _ = workspace.update(cx, |this, cx| {
                    this.bring_in(
                        document.clone(),
                        title.clone(),
                        pulled,
                        Some(prefer),
                        window,
                        cx,
                    );
                });
            }
        };
        let (theirs, ours) = (
            Rc::new(choose(markdown::Prefer::Theirs)),
            Rc::new(choose(markdown::Prefer::Ours)),
        );
        let full = Rc::new(Cell::new(false));
        // Asked where everything else about Feishu is said, and as it is
        // said: the document stays in reach meanwhile, and an answer is
        // put into it as it is then.
        let question = Notification::new()
            .with_type(NotificationType::Warning)
            .title(heading)
            .id::<PullNote>()
            .autohide(false)
            .content(move |_, _, cx| {
                let open = full.get();
                let muted = cx.theme().muted_foreground;
                let surface = cx.theme().muted;
                let radius = cx.theme().radius;
                // Until all is asked for, a long side is shown by its
                // start. (Cut here and not by `line_clamp`, which once
                // drawn kept its two lines when taken off.)
                let side = |label: &'static str, text: &SharedString| {
                    let shown = if open { text.clone() } else { start_of(text) };
                    v_flex()
                        .gap_0p5()
                        .child(div().text_xs().text_color(muted).child(label))
                        .child(div().text_sm().child(shown))
                };
                let toggle = long.then(|| {
                    let full = full.clone();
                    Button::new("pull-conflicts-all")
                        .ghost()
                        .xsmall()
                        .label(if open { "收起" } else { "展开全部" })
                        .on_click(cx.listener(move |_, _, _, cx| {
                            full.set(!full.get());
                            cx.notify();
                        }))
                });
                let (theirs, ours) = (theirs.clone(), ours.clone());
                v_flex()
                    .gap_2()
                    .pt_1()
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child("其余没冲突的改动都会照常拉回。不管选哪边，都可以撤销。"),
                    )
                    .child(
                        v_flex()
                            .id(if open {
                                "pull-conflicts-full"
                            } else {
                                "pull-conflicts"
                            })
                            .test_support()
                            .max_h(px(320.))
                            .overflow_y_scroll()
                            .gap_2()
                            .children(places.iter().map(|(here, there)| {
                                v_flex()
                                    .gap_2()
                                    .p_2p5()
                                    .rounded(radius)
                                    .bg(surface)
                                    .child(side("本地", here))
                                    .child(side("飞书", there))
                            })),
                    )
                    .child(
                        h_flex()
                            .pt_1()
                            .gap_2()
                            // The toggle under the places it opens, the
                            // answers where the eye ends.
                            .child(div().flex_1().ml(px(-6.)).children(toggle))
                            .child(
                                Button::new("pull-cancel")
                                    .ghost()
                                    .small()
                                    .label("取消")
                                    .on_click(|_, window, cx| {
                                        window.remove_notification::<PullNote>(cx)
                                    }),
                            )
                            .child(
                                Button::new("pull-ours")
                                    .small()
                                    .label(WITH_LOCAL)
                                    .on_click(move |event, window, cx| ours(event, window, cx)),
                            )
                            .child(
                                Button::new("pull-theirs")
                                    .primary()
                                    .small()
                                    .label(WITH_FEISHU)
                                    .on_click(move |event, window, cx| theirs(event, window, cx)),
                            ),
                    )
                    .into_any_element()
            });
        window.push_notification(question, cx);
    }
}

impl Workspace {
    /// The question of whose way stays, about `conflicted`, with nothing
    /// pulled behind it: for the snapshot tool to show it. An answer only
    /// closes it.
    pub fn show_whose_stays(
        &mut self,
        title: &str,
        conflicted: &[markdown::Conflict],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document().clone();
        self.ask_whose_stays(document, title.to_string(), None, conflicted, window, cx);
    }
}

/// The answers to whose way stays where both changed the same lines.
const WITH_FEISHU: &str = "以飞书为准";
const WITH_LOCAL: &str = "以本地为准";

/// How much of what a side says of a place is shown until all is asked
/// for: about two lines of a notification, counted in characters of Chinese
/// (one of ASCII is half), and no more than two lines of the text.
const SHOWN_WIDTH: usize = 40;
const SHOWN_LINES: usize = 2;

/// What was pulled, to be put into the document.
struct Pulled {
    was: String,
    text: String,
    places: usize,
    counterpart: feishu::Counterpart,
    notes: Vec<String>,
    /// What the document went by as this was pulled.
    from: Held,
}

/// What a side says of a place both changed, as it is shown: all of it,
/// or that it was taken away.
fn as_shown(text: &str) -> SharedString {
    let text = text.trim_matches('\n');
    if text.trim().is_empty() {
        "（删掉了）".into()
    } else {
        text.to_string().into()
    }
}

/// Whether `text` is more than is shown before all is asked for.
fn is_long(text: &str) -> bool {
    start_of(text).as_ref() != text
}

/// The start of `text` shown before all is asked for, with `…` where it
/// goes on.
fn start_of(text: &str) -> SharedString {
    let mut halves = 0;
    let mut shown = String::new();
    for (ix, line) in text.lines().enumerate() {
        if ix == SHOWN_LINES {
            return format!("{}…", shown.trim_end()).into();
        }
        if ix > 0 {
            shown.push('\n');
        }
        for c in line.chars() {
            halves += if c.is_ascii() { 1 } else { 2 };
            if halves > SHOWN_WIDTH * 2 {
                return format!("{}…", shown.trim_end()).into();
            }
            shown.push(c);
        }
    }
    text.to_string().into()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn standing_for(text: &str) -> feishu::Counterpart {
        feishu::Counterpart {
            document: "doc".into(),
            text: text.into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_text_with_nothing_of_what_was_brought_back_goes_by_what_was_kept_before() {
        let pushed = "一\n\n二\n\n三\n";
        let brought = "一，飞书改\n\n二\n\n三\n\n飞书加\n";
        let held = Held::of(standing_for(pushed)).brought_into(pushed, standing_for(brought));
        assert_eq!(held.counterpart.text, brought);
        let goes_by = |body: &str| held.clone().settled(body).counterpart.text;

        // With what was brought in it, and with more written since.
        assert_eq!(goes_by(brought), brought);
        assert_eq!(
            goes_by("一，飞书改\n\n二，这里改\n\n三\n\n飞书加\n"),
            brought
        );
        // One of the two changed back by hand: the other is still there.
        assert_eq!(goes_by("一\n\n二\n\n三\n\n飞书加\n"), brought);
        // As it was brought into; and so with something else written.
        assert_eq!(goes_by(pushed), pushed);
        assert_eq!(goes_by("一\n\n二，这里改\n\n三\n"), pushed);
        assert!(held.clone().settled(pushed).earlier.is_empty());

        // Brought back twice, and all of it left: by the first.
        let again = "一，飞书改\n\n二\n\n三，飞书又改\n\n飞书加\n";
        let twice = held.clone().brought_into(brought, standing_for(again));
        assert_eq!(twice.clone().settled(again).counterpart.text, again);
        assert_eq!(twice.clone().settled(brought).counterpart.text, brought);
        assert_eq!(twice.clone().settled(pushed).counterpart.text, pushed);

        // Only so many are kept, the oldest going first.
        let mut many = Held::of(standing_for("0\n"));
        for round in 1..=EARLIER_KEPT + 2 {
            let before = many.counterpart.text.clone();
            many = many.brought_into(&before, standing_for(&format!("{round}\n")));
        }
        assert_eq!(many.earlier.len(), EARLIER_KEPT);
        assert_eq!(many.earlier[0].counterpart.text, "2\n");
    }

    #[test]
    fn what_is_held_is_read_as_it_was_kept_before_there_was_more_to_it() {
        // As written before the earlier ones were kept: the file and the
        // counterpart alone.
        let kept: Kept =
            serde_json::from_str(r#"{"file":"/a.md","counterpart":{"document":"doc","url":"","text":"一\n","blocks":[],"pictures":{},"people":{}}}"#)
                .unwrap();
        assert_eq!(kept.held, Held::of(standing_for("一\n")));
        // And written without them where there are none.
        let written = serde_json::to_string(&Kept {
            file: "/a.md".into(),
            held: Held::of(standing_for("一\n")),
        })
        .unwrap();
        assert!(!written.contains("earlier"), "{written}");
        let with = Held::of(standing_for("一\n")).brought_into("一\n", standing_for("二\n"));
        let written = serde_json::to_string(&Kept {
            file: "/a.md".into(),
            held: with.clone(),
        })
        .unwrap();
        assert_eq!(serde_json::from_str::<Kept>(&written).unwrap().held, with);
    }

    #[test]
    fn a_side_of_a_place_both_changed_is_shown_whole() {
        assert_eq!(as_shown("\n第二段\n").as_ref(), "第二段");
        assert_eq!(as_shown("\n\n").as_ref(), "（删掉了）");
        assert!(!is_long("第二段"));
        assert!(!is_long("一\n二"));
        let long = "很长的一段".repeat(20);
        assert!(is_long(&long));
        let start = start_of(&long);
        assert!(start.ends_with('…') && start.chars().count() == SHOWN_WIDTH + 1);
        assert_eq!(start_of("一\n二\n三").as_ref(), "一\n二…");
        assert_eq!(start_of("第二段").as_ref(), "第二段");
    }

    #[test]
    fn a_counterpart_is_kept_under_its_files_name_and_read_back_for_it_alone() {
        let folder =
            std::env::temp_dir().join(format!("fasttext-counterparts-{}", std::process::id()));
        let file = Path::new("/notes/周报.md");
        assert_eq!(
            counterpart_path(&folder, file),
            counterpart_path(&folder, file)
        );
        assert_ne!(
            counterpart_path(&folder, file),
            counterpart_path(&folder, Path::new("/notes/月报.md"))
        );
        let counterpart = feishu::Counterpart {
            document: "doc1".into(),
            text: "# 周报\n".into(),
            ..Default::default()
        };
        write_held(&folder, file, Held::of(counterpart.clone())).unwrap();
        assert_eq!(read_held(&folder, file).unwrap(), Held::of(counterpart));
        // A file whose name is the same hash is not taken for this one's.
        std::fs::copy(
            counterpart_path(&folder, file),
            counterpart_path(&folder, Path::new("/elsewhere.md")),
        )
        .unwrap();
        assert!(read_held(&folder, Path::new("/elsewhere.md")).is_err());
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
                "2 处 @ 的人写成了“@某人”：飞书没给出他们的名字",
            ]
        );
        assert!(what_was_left_out(&after, &after).is_empty());
    }

    #[test]
    fn the_colors_behind_text_in_feishu_are_the_apps_own_highlights() {
        for color in feishu::HIGHLIGHT_COLORS {
            assert!(
                super::super::HIGHLIGHTS
                    .iter()
                    .any(|(_, kept, _, _)| *kept == color)
            );
        }
    }
}
