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
//!   say.

use gpui_kit::*;

use super::Workspace;
use crate::{
    document::{DiskStamp, Document},
    settings::{LineEndings, Settings},
};

/// How often the files of the open documents are looked at while the
/// window is in front.
pub(super) const DISK_POLL: std::time::Duration = std::time::Duration::from_secs(3);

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
