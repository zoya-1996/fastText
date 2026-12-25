//! The files of the window that have no tab just now.
//!
//! The sidebar's list of files is what the user is working with: the files
//! opened one by one, whether or not each has a tab at the moment. Closing
//! a tab puts the file away and leaves it in the list, where a press brings
//! it back; it leaves the list when it is taken out of it there.
//!
//! A file put away is not kept open. Of one that has a path only the path
//! is kept, and it is read again when it is wanted: a list that has grown
//! long costs nothing when the app starts. A document that was never saved
//! has nowhere else to be, and is kept as its text.

use std::path::{Path, PathBuf};

use gpui_kit::*;

use super::{Workspace, same_file};

/// A file of the list that has no tab.
pub(super) struct Shelved {
    /// Where it stands in the list: see [`super::OpenDocument::place`].
    pub place: u64,
    /// Its file, if it has one.
    pub path: Option<PathBuf>,
    /// What it is called in the list.
    pub name: SharedString,
    /// All of its text, for a document never saved.
    pub draft: Option<String>,
}

impl Workspace {
    /// A place at the end of the list of files.
    pub(super) fn take_place(&mut self) -> u64 {
        self.next_place += 1;
        self.next_place
    }

    /// Whether `path` is a file of the list that has no tab.
    pub(super) fn is_on_shelf(&self, path: &Path) -> bool {
        self.shelf
            .iter()
            .filter_map(|shelved| shelved.path.as_deref())
            .any(|shelved| shelved == path || same_file(shelved, path))
    }

    /// Takes `path` off the shelf, to be opened, and says where in the list
    /// it stood.
    pub(super) fn take_off_shelf(&mut self, path: &Path) -> Option<u64> {
        let ix = self.shelf.iter().position(|shelved| {
            shelved
                .path
                .as_deref()
                .is_some_and(|shelved| shelved == path || same_file(shelved, path))
        })?;
        Some(self.shelf.remove(ix).place)
    }

    /// Puts away the document at `ix`, whose tab is being closed: it stays
    /// in the list of files. Not one of a folder, which is listed there;
    /// not one with nothing in it; and not one whose file another tab
    /// shows or the list has already.
    pub(super) fn shelve(&mut self, ix: usize, cx: &App) {
        let open = &self.documents[ix];
        if open.of_folder {
            return;
        }
        let document = open.document.read(cx);
        let (place, name) = (open.place, document.title());
        let shelved = match document.path() {
            Some(path) => {
                let elsewhere = self.is_on_shelf(path)
                    || self.documents.iter().enumerate().any(|(other, open)| {
                        other != ix
                            && open
                                .document
                                .read(cx)
                                .path()
                                .is_some_and(|open| same_file(open, path))
                    });
                if elsewhere {
                    return;
                }
                Shelved {
                    place,
                    path: Some(path.to_path_buf()),
                    name,
                    draft: None,
                }
            }
            // Its text is all there is of it, and is kept only where what
            // was open is kept from one run of the app to the next.
            None => {
                let text = document.text(cx);
                if text.trim().is_empty() || !self.restore_documents {
                    return;
                }
                Shelved {
                    place,
                    path: None,
                    name,
                    draft: Some(text.to_string()),
                }
            }
        };
        self.shelf.push(shelved);
    }

    /// Opens a file of the list that has no tab, where it stood in the
    /// list.
    pub fn open_shelved(&mut self, place: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.shelf.iter().position(|shelved| shelved.place == place) else {
            return;
        };
        // A file is read first, and leaves the shelf once it is open.
        if let Some(path) = self.shelf[ix].path.clone() {
            self.open_file(path, window, cx);
            return;
        }
        let shelved = self.shelf.remove(ix);
        self.add_document(None, String::new(), window, cx);
        if let Some(open) = self.documents.get_mut(self.active) {
            open.place = shelved.place;
            let name = shelved.name.clone();
            open.document
                .update(cx, |document, _| document.set_untitled_name(name));
        }
        if let Some(draft) = shelved.draft {
            self.restore_draft(draft, window, cx);
        }
        self.update_window_title(window, cx);
        cx.notify();
    }

    /// Takes a file that has no tab out of the list. One that was never
    /// saved is all there is of its text, and is asked about first.
    pub fn remove_shelved(&mut self, place: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shelved) = self.shelf.iter().find(|shelved| shelved.place == place) else {
            return;
        };
        if shelved.draft.is_none() {
            self.drop_shelved(place, cx);
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("要把“{}”从列表中移除吗？", shelved.name),
            Some("它还没有保存过，移除之后内容就没有了。"),
            &["移除", "取消"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await? == 0 {
                this.update(cx, |this, cx| this.drop_shelved(place, cx))?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    pub(super) fn drop_shelved(&mut self, place: u64, cx: &mut Context<Self>) {
        self.shelf.retain(|shelved| shelved.place != place);
        self.remember_session_soon(cx);
        cx.notify();
    }

    /// The files of the list in the order they are listed: what each is
    /// called, and whether it has a tab.
    pub fn listed_files(&self, cx: &App) -> Vec<(SharedString, bool)> {
        let mut files: Vec<(u64, SharedString, bool)> = self
            .documents
            .iter()
            .filter(|open| !open.of_folder)
            .map(|open| (open.place, open.document.read(cx).title(), true))
            .chain(
                self.shelf
                    .iter()
                    .map(|shelved| (shelved.place, shelved.name.clone(), false)),
            )
            .collect();
        files.sort_by_key(|(place, _, _)| *place);
        files
            .into_iter()
            .map(|(_, name, open)| (name, open))
            .collect()
    }

    /// Where in the list the file called `name` that has no tab stands.
    pub fn shelved_place(&self, name: &str) -> Option<u64> {
        self.shelf
            .iter()
            .find(|shelved| shelved.name.as_ref() == name)
            .map(|shelved| shelved.place)
    }
}
