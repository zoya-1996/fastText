//! The commands of the file and format menus as the window carries them
//! out: new, open, save, close, and what is done to the text.

use super::*;

impl Workspace {
    pub(super) fn on_new_document(
        &mut self,
        _: &NewDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pristine = self
            .documents
            .iter()
            .position(|open| open.document.read(cx).is_pristine());
        match pristine {
            Some(ix) => self.activate(ix, window, cx),
            None => self.add_document(None, String::new(), window, cx),
        }
    }

    pub(super) fn on_open_file(
        &mut self,
        _: &OpenFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("打开".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(paths) = paths.await?? {
                this.update_in(cx, |this, window, cx| this.open_paths(paths, window, cx))?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    pub(super) fn on_open_folder(
        &mut self,
        _: &OpenFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("打开文件夹".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(folder) = paths.await??.and_then(|paths| paths.into_iter().next()) {
                this.update_in(cx, |this, window, cx| this.open_folder(folder, window, cx))?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    pub(super) fn on_save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.active_document().clone();
        self.save_document(document, false, window, cx)
            .detach_and_log_err(cx);
    }

    pub(super) fn on_save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.active_document().clone();
        self.save_document(document, true, window, cx)
            .detach_and_log_err(cx);
    }

    pub(super) fn on_close_document(
        &mut self,
        _: &CloseDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document().clone();
        if self.documents.len() == 1 && document.read(cx).is_pristine() {
            window.remove_window();
            return;
        }
        self.close_document(document, Leave::Tab, window, cx)
            .detach_and_log_err(cx);
    }

    pub(super) fn on_reveal_in_finder(
        &mut self,
        _: &RevealInFinder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document().read(cx);
        match document.path() {
            Some(path) => reveal_in_file_manager(path, cx),
            // Said, rather than nothing happening.
            None => {
                let message = format!(
                    "“{}”还没有保存，还没有文件可以显示。先保存再试。",
                    document.title()
                );
                window.push_notification(Notification::info(message), cx);
            }
        }
    }

    pub(super) fn on_quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        self.save_settings();
        self.close_all_then(window, cx, |_, cx| cx.quit());
    }

    pub(super) fn on_open_syntax_guide(
        &mut self,
        _: &OpenSyntaxGuide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_document(None, crate::syntax_guide(), window, cx);
    }

    pub(super) fn on_drop_paths(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.take_dropped(paths.paths().to_vec(), window, cx);
    }

    /// Whether the caret is in a field of the window's own, not in the
    /// document: the folder search, or the assistant's.
    pub(super) fn typing_outside_the_document(&self, window: &Window, cx: &App) -> bool {
        [
            self.sidebar.search.input.focus_handle(cx),
            self.assistant.composer.focus_handle(cx),
        ]
        .iter()
        .any(|field| field.is_focused(window))
    }

    /// Selects the paragraph the caret is in, in the view that is showing.
    pub(super) fn select_paragraph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.typing_outside_the_document(window, cx) {
            return;
        }
        match self.view_mode {
            ViewMode::Preview => {}
            ViewMode::Live => self
                .active_live()
                .clone()
                .update(cx, |live, cx| live.select_open_block(window, cx)),
            ViewMode::Editor | ViewMode::Split => self
                .active_document()
                .clone()
                .update(cx, |document, cx| document.select_paragraph(window, cx)),
        }
    }

    pub(super) fn format(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        command: impl FnOnce(&str, std::ops::Range<usize>) -> TextEdit,
    ) {
        // A key of a format command pressed in another field is not meant
        // for the document, which would change out of sight.
        if self.typing_outside_the_document(window, cx) {
            return;
        }
        match self.view_mode {
            ViewMode::Preview => {}
            ViewMode::Live => self
                .active_live()
                .clone()
                .update(cx, |live, cx| live.format(window, cx, command)),
            ViewMode::Editor | ViewMode::Split => self
                .active_document()
                .clone()
                .update(cx, |document, cx| document.format(window, cx, command)),
        }
    }

    pub(super) fn wrap(
        &mut self,
        marker: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.format(window, cx, |text, selection| {
            markdown::toggle_wrap(text, selection, marker)
        });
    }

    /// Whether the caret is in a cell of a table in the live view, which
    /// holds a line of text and no blocks.
    pub(super) fn in_table_cell(&self, cx: &App) -> bool {
        self.view_mode == ViewMode::Live && self.active_live().read(cx).in_table()
    }

    pub(super) fn prefix(
        &mut self,
        prefix: LinePrefix,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.in_table_cell(cx) {
            return;
        }
        self.format(window, cx, |text, selection| {
            markdown::toggle_line_prefix(text, selection, prefix)
        });
    }

    pub(super) fn insert_block(
        &mut self,
        snippet: &'static str,
        select: std::ops::Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.in_table_cell(cx) {
            return;
        }
        self.format(window, cx, |text, selection| {
            markdown::insert_block(text, selection.end, snippet, select)
        });
    }

    /// Starts a table. The live view opens its first cell; the source
    /// editor gets the source with the first heading selected.
    pub(super) fn insert_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.typing_outside_the_document(window, cx) {
            return;
        }
        if self.view_mode == ViewMode::Live {
            self.active_live()
                .clone()
                .update(cx, |live, cx| live.insert_table(window, cx));
        } else {
            self.insert_block(TABLE_SNIPPET, 2..7, window, cx);
        }
    }

    pub(super) fn insert_link(&mut self, image: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.format(window, cx, |text, selection| {
            markdown::wrap_link(text, selection, image)
        });
    }
}
