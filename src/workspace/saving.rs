//! Saving documents and closing them: where a document is written, what
//! is asked before unsaved changes are let go, and what the window does
//! when it is itself asked to close.

use super::*;

impl Workspace {
    /// Saves a document, asking for a location when it has none or when
    /// `choose_path` is set. Resolves to whether the file was written.
    pub(super) fn save_document(
        &mut self,
        document: Entity<Document>,
        choose_path: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Result<bool>> {
        // Where a Save As still under way is taking the document counts as
        // where it is: a save asked for meanwhile goes there too.
        let (path, suggested_name) = {
            let document = document.read(cx);
            (
                document.save_target().map(Path::to_path_buf),
                document.suggested_file_name(),
            )
        };
        if path.is_some() && !choose_path {
            // Something else may have written the file since: what is to
            // be done then is asked before anything is written over.
            let settled = self.settle_with_disk(document.clone(), window, cx);
            return cx.spawn_in(window, async move |_, cx| {
                if !settled.await? {
                    return Ok(false);
                }
                let save = document.update(cx, |document, cx| document.save(None, cx));
                let result = save.await;
                if let Err(error) = &result {
                    _ = cx.update(|window, cx| report_error(error, window, cx));
                }
                result.map(|()| true)
            });
        }

        let directory = path
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or_else(|| self.sidebar.folder.clone())
            .or_else(|| std::env::home_dir().map(|home| home.join("Documents")))
            .unwrap_or_else(|| PathBuf::from("/"));
        let chosen = cx.prompt_for_new_path(&directory, Some(&suggested_name));
        cx.spawn_in(window, async move |this, cx| {
            let Some(named) = chosen.await??.filter(|path| !path.as_os_str().is_empty()) else {
                return Ok(false);
            };
            let path = file_to_write(&named);
            // The panel asked whether to replace the file it was given the
            // name of. Where that is not the file written to, the file that
            // is written to has not been asked about.
            if path.exists() && !same_file(&path, &named) {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let answer = cx.update(|window, cx| {
                    window.prompt(
                        PromptLevel::Warning,
                        &format!("“{name}”已经存在。要替换它吗？"),
                        Some("替换后，它原来的内容将会丢失。"),
                        &["替换", "取消"],
                        cx,
                    )
                })?;
                if answer.await? != 0 {
                    return Ok(false);
                }
            }
            // The file may be open in another tab, which would go on to
            // hold what the file no longer does, and write it back.
            let free = this.update_in(cx, |this, window, cx| {
                this.make_way_for(&document, &path, window, cx)
            })?;
            if !free {
                return Ok(false);
            }
            let save = document.update(cx, |document, cx| document.save(Some(path.clone()), cx));
            let result = save.await;
            this.update_in(cx, |this, window, cx| match &result {
                Ok(()) => {
                    cx.add_recent_document(&path);
                    this.sidebar.refresh(cx);
                    // Saved to somewhere outside the folder it was opened
                    // in, it is the folder's no longer.
                    if !this.sidebar.holds(Some(&path))
                        && let Some(ix) = this.position_of(&document)
                        && std::mem::take(&mut this.documents[ix].of_folder)
                    {
                        this.show_where_the_document_is();
                        cx.notify();
                    }
                }
                Err(error) => report_error(error, window, cx),
            })?;
            result.map(|()| true)
        })
    }

    /// Clears the way for `document` to be written to `path`: no other tab
    /// may go on showing the file. One without changes of its own is closed,
    /// since what it shows is about to be replaced. One with changes stays,
    /// and the answer is that the file is not free to write to.
    pub(super) fn make_way_for(
        &mut self,
        document: &Entity<Document>,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let others: Vec<_> = self
            .documents
            .iter()
            .map(|open| open.document.clone())
            .filter(|other| {
                other.entity_id() != document.entity_id()
                    && other
                        .read(cx)
                        .path()
                        .is_some_and(|open| same_file(open, path))
            })
            .collect();
        if let Some(edited) = others.iter().find(|other| other.read(cx).is_dirty()) {
            let title = edited.read(cx).title();
            window.push_notification(
                Notification::warning(format!(
                    "“{title}”在另一个标签页里有没保存的更改。先保存或关闭那个标签页，再存到这里。"
                )),
                cx,
            );
            return false;
        }
        for other in others {
            // The file is this document's now.
            self.remove_document(&other, Leave::List, window, cx);
        }
        // Closing a tab shows the one beside it; the document being saved
        // is the one the window goes on showing.
        if let Some(ix) = self.position_of(document) {
            self.activate(ix, window, cx);
        }
        true
    }

    /// Closes a document, first offering to save unsaved changes. Resolves
    /// to `false` when the user cancelled.
    ///
    /// A document never saved whose tab is closed is not asked about: it
    /// stays in the list of files with its text, and nothing is lost. See
    /// [`shelf`].
    pub(super) fn close_document(
        &mut self,
        document: Entity<Document>,
        leave: Leave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Result<bool>> {
        let kept_as_it_is = leave == Leave::Tab
            && self.restore_documents
            && document.read(cx).path().is_none()
            && !self.is_of_folder(&document);
        if kept_as_it_is || !document.read(cx).is_dirty() {
            self.remove_document(&document, leave, window, cx);
            return Task::ready(Ok(true));
        }

        if let Some(ix) = self.position_of(&document) {
            // Show what the question is about.
            self.activate(ix, window, cx);
        }
        let title = document.read(cx).title();
        let ask = move |window: &mut Window, cx: &mut App| {
            window.prompt(
                PromptLevel::Warning,
                &format!("要保存对“{title}”的更改吗？"),
                Some("如果不保存，这些更改将会丢失。"),
                &["保存", "不保存", "取消"],
                cx,
            )
        };
        let mut answer = ask(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let close = match answer.await? {
                    0 => {
                        let saved = this
                            .update_in(cx, |this, window, cx| {
                                this.save_document(document.clone(), false, window, cx)
                            })?
                            .await?;
                        // Writing a file takes a moment, in which more may
                        // have been typed. That is not in the file, and is
                        // asked about like any other change.
                        if saved && document.read_with(cx, |document, _| document.is_dirty()) {
                            answer = cx.update(|window, cx| ask(window, cx))?;
                            continue;
                        }
                        saved
                    }
                    1 => true,
                    _ => false,
                };
                if close {
                    this.update_in(cx, |this, window, cx| {
                        this.remove_document(&document, leave, window, cx)
                    })?;
                }
                return Ok(close);
            }
        })
    }

    pub(super) fn remove_document(
        &mut self,
        document: &Entity<Document>,
        leave: Leave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.position_of(document) else {
            return;
        };
        if leave == Leave::Tab {
            self.shelve(ix, cx);
        }
        self.documents.remove(ix);
        self.forget_outline_of(document.entity_id());
        self.remember_session_soon(cx);
        if self.documents.is_empty() {
            // The window always shows a document.
            self.active = 0;
            self.note_unsaved(cx);
            self.add_document(None, String::new(), window, cx);
            return;
        }
        if self.active > ix || self.active >= self.documents.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.note_unsaved(cx);
        self.did_activate(window, cx);
    }

    /// Answers the window's close request. With unsaved changes the answer is
    /// "not yet": each document is settled first, then the window closes.
    pub(super) fn confirm_window_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.save_settings();
        if self.closing
            || !self
                .documents
                .iter()
                .any(|open| open.document.read(cx).is_dirty())
        {
            // Nothing to ask about: what is open is what comes back.
            let open: Vec<_> = self
                .documents
                .iter()
                .map(|open| open.document.clone())
                .collect();
            let showing = self.active_document().clone();
            self.seal_session(&open, &showing, cx);
            return true;
        }
        self.close_all_then(window, cx, |window, _| window.remove_window());
        false
    }

    /// Closes every dirty document in turn, then runs `then` unless the user
    /// cancelled one of them.
    pub(super) fn close_all_then(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Window, &mut App) + 'static,
    ) {
        if self.settling {
            return;
        }
        self.settling = true;
        let mut then = Some(then);
        // What is open before anything is asked about: the documents the
        // user saves on the way out are closed by then, and are still what
        // comes back next time.
        let open: Vec<_> = self
            .documents
            .iter()
            .map(|open| open.document.clone())
            .collect();
        let showing = self.active_document().clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                // Looked for afresh every time round, and for the last time
                // in the very step that lets the window go: while one
                // document was being saved, another may have been changed.
                let dirty = this.update_in(cx, |this, window, cx| {
                    let dirty: Vec<_> = this
                        .documents
                        .iter()
                        .map(|open| open.document.clone())
                        .filter(|document| document.read(cx).is_dirty())
                        .collect();
                    if dirty.is_empty() {
                        this.settling = false;
                        this.closing = true;
                        this.seal_session(&open, &showing, cx);
                        // The system may be told so, should it be asking.
                        terminate::settle();
                        if let Some(then) = then.take() {
                            then(window, cx);
                        }
                    }
                    dirty
                })?;
                if dirty.is_empty() {
                    return Ok(());
                }
                for document in dirty {
                    // The window is going: each is asked about as it
                    // always was, the ones never saved too, and what comes
                    // back is what was written down of them all.
                    let closed = this
                        .update_in(cx, |this, window, cx| {
                            this.close_document(document, Leave::List, window, cx)
                        })?
                        .await;
                    if !matches!(closed, Ok(true)) {
                        return this.update(cx, |this, _| this.settling = false);
                    }
                }
            }
        })
        .detach_and_log_err(cx);
    }
}
