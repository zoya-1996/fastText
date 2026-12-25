//! Files that something else wrote while they were open here: a sync
//! service, another editor, a change of branch.
//!
//! The app does not watch the file system. It looks at the files of the
//! open documents when its window comes to the front, every few seconds
//! while it is there, and before every save, and only reads one whose date
//! or length is not what it was. What it finds:
//!
//! - the same text: nothing happened, the file was only written again;
//! - another text, and nothing unsaved here: the document takes it, unless
//!   the settings say to ask;
//! - another text, and unsaved changes here: the user is asked, always.
//!   Either the changes or the file would be lost, and which is theirs to
//!   say;
//! - the file renamed, in its folder: the document goes with it;
//! - the file nowhere (deleted, moved to the trash or elsewhere), and
//!   nothing unsaved here: the document is closed and leaves the list of
//!   files, as a file of the list without a tab does. The user deleted it;
//!   it is in the trash if they want it back;
//! - the file nowhere, and unsaved changes here: the document stays, marked
//!   as deleted, and saving it puts the file back. It is not saved by
//!   itself, so a file deleted on purpose does not come back unasked.
//! - the file's folder nowhere either (a drive taken out, the folder
//!   renamed or moved): nothing is closed or taken off the list, the
//!   documents are only marked, until the folder is back.

use std::{path::PathBuf, time::Duration};

use gpui_kit::{
    component::{WindowExt as _, notification::Notification},
    *,
};

use super::{Leave, Workspace};
use crate::{
    document::{self, DiskStamp, Document, Gone},
    settings::{LineEndings, Settings},
};

/// How often the files of the open documents are looked at while the
/// window is in front.
pub(super) const DISK_POLL: Duration = Duration::from_secs(3);

/// How long a file found gone is given to come back before it is taken to
/// be: something that writes a file anew may take it away for a moment.
pub(super) const GONE_FOR: Duration = Duration::from_secs(1);

/// Marks the note about files deleted elsewhere, so that the next one
/// takes its place.
struct GoneNote;

impl Workspace {
    /// Whether a document without unsaved changes takes what its file holds
    /// once something else wrote it, without asking.
    pub fn reloads_changed_files(&self) -> bool {
        self.reload_changed_files
    }

    pub fn set_reload_changed_files(&mut self, reload: bool, cx: &mut Context<Self>) {
        self.reload_changed_files = reload;
        Settings {
            reload_changed_files: reload,
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// How the lines of a file end when a document is written to it.
    pub fn line_endings(&self) -> LineEndings {
        self.line_endings
    }

    pub fn set_line_endings(&mut self, line_endings: LineEndings, cx: &mut Context<Self>) {
        self.line_endings = line_endings;
        Settings {
            line_endings,
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// Looks whether the files of the open documents were written by
    /// something else, and deals with those that were.
    pub fn check_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for open in &self.documents {
            let document = open.document.clone();
            let changed = document.read(cx).changed_on_disk(cx);
            cx.spawn_in(window, async move |this, cx| {
                let Some((read, stamp)) = changed.await else {
                    return anyhow::Ok(());
                };
                this.update_in(cx, |this, window, cx| {
                    this.take_disk_change(document, read, stamp, window, cx);
                })
            })
            .detach_and_log_err(cx);
        }
        self.look_where_files_went(window, cx);
    }

    /// Looks whether the files of the open documents, and of the list's
    /// files without a tab, are still where they were, and deals with
    /// those that are not.
    fn look_where_files_went(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for open in &self.documents {
            let document = open.document.clone();
            if !self.looking_where_gone.insert(document.entity_id()) {
                continue;
            }
            let (gone, marked, path) = {
                let document = document.read(cx);
                let path = document.path().map(PathBuf::from);
                (document.gone_from_disk(cx), document.is_gone(), path)
            };
            cx.spawn_in(window, async move |this, cx| {
                let mut gone = gone.await;
                // Deleted for a moment, a file written anew is back.
                if gone == Some(Gone::Deleted) {
                    cx.background_executor().timer(GONE_FOR).await;
                    gone = document
                        .read_with(cx, |document, cx| document.gone_from_disk(cx))
                        .await;
                }
                // Marked as not there, and there again.
                let back = match (&gone, marked, path) {
                    (None, true, Some(path)) => {
                        cx.background_spawn(async move { path.exists() }).await
                    }
                    _ => false,
                };
                this.update_in(cx, |this, window, cx| {
                    this.looking_where_gone.remove(&document.entity_id());
                    match gone {
                        Some(Gone::Renamed(path)) => this.follow_rename(&document, path, cx),
                        Some(Gone::Deleted) => this.file_deleted(&document, window, cx),
                        Some(Gone::FolderAway) => {
                            document.update(cx, |document, cx| {
                                document.set_gone(Some(Gone::FolderAway), cx)
                            });
                        }
                        None if back => {
                            document.update(cx, |document, cx| document.set_gone(None, cx));
                        }
                        None => {}
                    }
                })
            })
            .detach_and_log_err(cx);
        }
        let shelved: Vec<(u64, PathBuf)> = self
            .shelf
            .iter()
            .filter_map(|shelved| Some((shelved.place, shelved.path.clone()?)))
            .filter(|(place, _)| !self.shelved_looked_for.contains(place))
            .collect();
        for (place, path) in shelved {
            self.shelved_looked_for.insert(place);
            let executor = cx.background_executor().clone();
            // Away with its folder, it stays listed, to be there again.
            let gone = cx.background_spawn(async move {
                if !document::is_deleted(&path) {
                    return false;
                }
                executor.timer(GONE_FOR).await;
                document::is_deleted(&path)
            });
            cx.spawn(async move |this, cx| {
                let gone = gone.await;
                this.update(cx, |this, cx| {
                    this.shelved_looked_for.remove(&place);
                    if gone {
                        this.drop_shelved(place, cx);
                    }
                })
            })
            .detach_and_log_err(cx);
        }
    }

    /// The file of `document` was renamed elsewhere, in its folder, to
    /// `path`: the document is that file now.
    fn follow_rename(
        &mut self,
        document: &Entity<Document>,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let Some(old) = document.read(cx).path().map(PathBuf::from) else {
            return;
        };
        document.update(cx, |document, cx| document.moved_to(path.clone(), cx));
        self.move_feishu_counterpart(&old, &path, cx);
        self.sidebar.refresh(cx);
        cx.notify();
    }

    /// The file of `document` is nowhere to be found. With nothing unsaved
    /// in it, it is closed; with changes, it stays, marked, to be saved
    /// back or closed as the user says.
    fn file_deleted(
        &mut self,
        document: &Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (name, is_dirty, told) = {
            let document = document.read(cx);
            let told = document.gone() == Some(&Gone::Deleted);
            (document.title(), document.is_dirty(), told)
        };
        if told || self.position_of(document).is_none() {
            return;
        }
        self.sidebar.refresh(cx);
        if is_dirty {
            document.update(cx, |document, cx| {
                document.set_gone(Some(Gone::Deleted), cx)
            });
            window.push_notification(
                Notification::warning(format!(
                    "“{name}”的文件在别处被删除或移走了。这里还有没保存的修改，标签页先留着：保存会在原处重新建出这个文件，不要了就关掉它。"
                ))
                .id::<GoneNote>()
                .autohide(false),
                cx,
            );
        } else {
            self.remove_document(document, Leave::List, window, cx);
            window.push_notification(
                Notification::info(format!(
                    "“{name}”在别处被删除了，这里也关掉了。要找回，去废纸篓里看看。"
                ))
                .id::<GoneNote>(),
                cx,
            );
        }
        cx.notify();
    }

    /// The file of `document` holds `read` now, written by something else.
    fn take_disk_change(
        &mut self,
        document: Entity<Document>,
        read: String,
        stamp: DiskStamp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (same, is_dirty, name) = {
            let document = document.read(cx);
            (
                document.is_saved_text(&read),
                document.is_dirty(),
                document.title(),
            )
        };
        if same {
            document.update(cx, |document, _| document.keep_over_disk(stamp));
            return;
        }
        if !is_dirty && self.reload_changed_files {
            document.update(cx, |document, cx| document.reload(&read, stamp, window, cx));
            return;
        }
        // One question a document: the file may change again, and be looked
        // at again, before this one is answered.
        if !self.asking_about_disk.insert(document.entity_id()) {
            return;
        }
        let (detail, answers) = if is_dirty {
            (
                "这里还有没保存的修改。载入磁盘上的版本会换掉它们（可以撤销）。",
                ["保留我的修改", "载入磁盘上的版本"],
            )
        } else {
            ("要换成磁盘上的新内容吗？", ["先不", "载入磁盘上的版本"])
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("“{name}”在别处被改动了"),
            Some(detail),
            &answers,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let load = answer.await.is_ok_and(|answer| answer == 1);
            this.update_in(cx, |this, window, cx| {
                this.asking_about_disk.remove(&document.entity_id());
                document.update(cx, |document, cx| {
                    if load {
                        document.reload(&read, stamp, window, cx);
                    } else {
                        document.keep_over_disk(stamp);
                    }
                });
            })
        })
        .detach_and_log_err(cx);
    }

    /// Before `document` is written to its file: whether something else
    /// wrote the file since, and if so, what the user wants done. Answers
    /// whether the save is to go on.
    pub(super) fn settle_with_disk(
        &mut self,
        document: Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<anyhow::Result<bool>> {
        let changed = document.read(cx).changed_on_disk(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some((read, stamp)) = changed.await else {
                return Ok(true);
            };
            let (same, name) = document.read_with(cx, |document, _| {
                (document.is_saved_text(&read), document.title())
            });
            if same {
                document.update(cx, |document, _| document.keep_over_disk(stamp));
                return Ok(true);
            }
            // A save that comes by itself while this is being asked is not
            // asked again.
            let first = this.update(cx, |this, _| {
                this.asking_about_disk.insert(document.entity_id())
            })?;
            if !first {
                return Ok(false);
            }
            let answer = cx.update(|window, cx| {
                window.prompt(
                    PromptLevel::Warning,
                    &format!("“{name}”在别处被改动了"),
                    Some("保存会盖掉那边的改动。"),
                    &["覆盖", "载入磁盘上的版本", "取消"],
                    cx,
                )
            })?;
            let answer = answer.await;
            this.update(cx, |this, _| {
                this.asking_about_disk.remove(&document.entity_id());
            })?;
            match answer {
                Ok(0) => {
                    document.update(cx, |document, _| document.keep_over_disk(stamp));
                    Ok(true)
                }
                Ok(1) => {
                    cx.update(|window, cx| {
                        document.update(cx, |document, cx| {
                            document.reload(&read, stamp, window, cx);
                        });
                    })?;
                    Ok(false)
                }
                _ => Ok(false),
            }
        })
    }
}
