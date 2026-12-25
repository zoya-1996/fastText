//! The documents of a window: opening files and folders, adding a
//! document and showing it, and what follows the document that shows.

use super::*;

impl Workspace {
    /// Opens files as documents and a directory as the sidebar folder.
    pub fn open_paths(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        for path in paths {
            if path.is_dir() {
                self.open_folder(path, window, cx);
            } else {
                self.open_file(path, window, cx);
            }
        }
    }

    /// Opens a file by itself: asked for by name, from a panel, the Finder
    /// or a drop, and not picked in the sidebar's folder.
    pub fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_file_at(path, None, false, window, cx);
    }

    /// Opens a file picked in the sidebar's folder, as one of the folder's.
    pub fn open_file_of_folder(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_file_at(path, None, true, window, cx);
    }

    /// Whether `document` was opened in the folder; see [`OpenDocument`].
    pub fn is_of_folder(&self, document: &Entity<Document>) -> bool {
        self.position_of(document)
            .is_some_and(|ix| self.documents[ix].of_folder)
    }

    /// Opens a file, or shows it if it is open already, and then the place
    /// in it to `reveal`, if any. `of_folder` is how it is being opened,
    /// which a file open already is not changed by: it is one document,
    /// and whichever way opened it first is the way it was opened.
    pub(super) fn open_file_at(
        &mut self,
        path: PathBuf,
        reveal: Option<Reveal>,
        of_folder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = path.canonicalize().unwrap_or(path);
        // A file of the list is one of the list's, wherever it is opened
        // from.
        let of_folder = of_folder && !self.is_on_shelf(&path);
        if let Some(ix) = self.documents.iter().position(|open| {
            open.document
                .read(cx)
                .path()
                .is_some_and(|open| open == path || same_file(open, &path))
        }) {
            self.activate(ix, window, cx);
            if let Some((range, line)) = reveal {
                self.reveal_range(range, line, window, cx);
            }
            return;
        }
        // Being read already: only where to go in it is new.
        if let Some(pending) = self.opening.get_mut(&path) {
            if reveal.is_some() {
                *pending = reveal;
            }
            return;
        }
        self.opening.insert(path.clone(), reveal);

        let read = cx.background_spawn({
            let path = path.clone();
            async move { read_markdown_file(&path) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            _ = this.update_in(cx, |this, window, cx| {
                let reveal = this.opening.remove(&path).flatten();
                match result {
                    Ok(text) => {
                        cx.add_recent_document(&path);
                        this.add_document_from(Some(path), text, of_folder, window, cx);
                        if let Some((range, line)) = reveal {
                            this.reveal_range(range, line, window, cx);
                        }
                    }
                    Err(error) => {
                        // A file of the list that is no longer there is
                        // no longer listed.
                        if !path.exists() && this.take_off_shelf(&path).is_some() {
                            this.remember_session_soon(cx);
                            cx.notify();
                        }
                        report_error(&error, window, cx)
                    }
                }
            });
        })
        .detach();
    }

    /// Shows a range of the active document's text, which is on `line`, and
    /// puts the caret there.
    pub(super) fn reveal_range(
        &mut self,
        range: Range<usize>,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document().clone();
        // The text may have changed since the range was found in it.
        let text = document.read(cx).text(cx);
        let fits = range.end <= text.len()
            && text.is_char_boundary(range.start)
            && text.is_char_boundary(range.end);
        let range = if fits {
            range
        } else {
            let mut start = range.start.min(text.len());
            while !text.is_char_boundary(start) {
                start -= 1;
            }
            start..start
        };

        if self.view_mode == ViewMode::Live {
            // The block opens as source with the caret at the place.
            let live = self.active_live().clone();
            live.update(cx, |live, cx| {
                live.edit_at(range.start, Caret::Document(range.start), window, cx);
            });
            return;
        }
        self.jump_to_line(range.start, line, window, cx);
        if self.view_mode != ViewMode::Preview {
            let editor = document.read(cx).editor().clone();
            editor.update(cx, |editor, cx| editor.set_selected_range(range, cx));
        }
    }

    /// Opens a folder in the sidebar, or shows the files of one that is
    /// open. The folders open before it stay open, each a row of the
    /// sidebar, and so do their documents: a folder goes when it is
    /// closed, not when another comes.
    pub(super) fn open_folder(&mut self, folder: PathBuf, _: &mut Window, cx: &mut Context<Self>) {
        self.sidebar.set_folder(folder, cx);
        self.sidebar.visible = true;
        self.sidebar.tab = SidebarTab::Files;
        // The folders that are open are what is searched: the same words
        // are looked for again, in this one too.
        self.schedule_search(cx);
        self.save_settings();
        cx.notify();
    }

    /// Closes the documents that were opened in the folder in the sidebar,
    /// which is going. The ones with changes not saved are asked about, as
    /// when they are closed by hand; one the user means to keep stays open,
    /// and with its folder gone is a file by itself from then on.
    pub(super) fn close_documents_of_folder(
        &mut self,
        folder: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The ones in this folder and no other that is open: a folder
        // inside it that is open by itself keeps its own.
        let folder = folder.to_path_buf();
        let mut of_folder = Vec::new();
        for ix in 0..self.documents.len() {
            let path = self.documents[ix]
                .document
                .read(cx)
                .path()
                .map(Path::to_path_buf);
            let here = path.is_none_or(|path| {
                self.sidebar
                    .folder_holding(&path)
                    .is_none_or(|holding| holding == folder)
            });
            let open = &mut self.documents[ix];
            if open.of_folder && here {
                open.of_folder = false;
                of_folder.push(open.document.clone());
            }
        }
        if of_folder.is_empty() {
            return;
        }
        let showing = self.active_document().clone();
        // They are the folder's, which is going: they go from the window.
        self.close_set(
            of_folder,
            Leave::List,
            [showing.clone(), showing],
            window,
            cx,
        );
    }

    /// Shows no folder in the sidebar any more, and remembers that. The
    /// documents open from it are closed with it; the files opened one by
    /// one stay. Nothing on disk is touched.
    pub fn close_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(folder) = self.sidebar.folder.clone() {
            self.close_folder_at(&folder, window, cx);
        }
    }

    /// Closes `folder`, one of the folders open in the sidebar, whether or
    /// not it is the one listing its files, with the documents open from
    /// it. Another that is open lists its files in its place.
    pub fn close_folder_at(&mut self, folder: &Path, window: &mut Window, cx: &mut Context<Self>) {
        // Its documents first, by the name it is closed by: closing them
        // shows another document, which may have the sidebar list the
        // files of another folder.
        self.close_documents_of_folder(folder, window, cx);
        self.sidebar.close_folder(folder, cx);
        // What was found was found in that folder.
        self.schedule_search(cx);
        self.save_settings();
        cx.notify();
    }

    /// The folders open in the sidebar, in the order they were opened.
    pub fn folders(&self) -> Vec<PathBuf> {
        self.sidebar
            .folders
            .iter()
            .map(|(folder, _)| folder.clone())
            .collect()
    }

    /// Adds a document and shows it. An untouched untitled document gives
    /// way to the new one instead of piling up.
    pub(super) fn add_document(
        &mut self,
        path: Option<PathBuf>,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_document_from(path, text, false, window, cx);
    }

    /// Adds a document and shows it, as one opened in the folder or by
    /// itself; see [`OpenDocument::of_folder`].
    pub(super) fn add_document_from(
        &mut self,
        path: Option<PathBuf>,
        text: String,
        of_folder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A document the window was waiting for, if it was.
        self.documents_are_here(cx);
        let replace_active = self
            .documents
            .get(self.active)
            .is_some_and(|active| active.document.read(cx).is_pristine());
        // Numbered among the others never saved, those put away included,
        // the one it replaces aside.
        let untitled_name = path.is_none().then(|| {
            let titles: Vec<SharedString> = self
                .documents
                .iter()
                .enumerate()
                .filter(|(ix, _)| !(replace_active && *ix == self.active))
                .map(|(_, open)| open.document.read(cx).title())
                .chain(self.shelf.iter().map(|shelved| shelved.name.clone()))
                .collect();
            untitled_name(free_untitled_number(
                titles.iter().map(|title| title.as_ref()),
            ))
        });
        // The preview is parsed with what it is drawn with; the pictures and
        // the spacing it is drawn with come with each frame.
        let extensions = preview::preview_extensions(preview::embedded_images(), self.line_spacing);
        let document = cx.new(|cx| {
            let mut document = Document::new(path, text, extensions, window, cx);
            if let Some(name) = untitled_name {
                document.set_untitled_name(name);
            }
            document
        });
        let editor = document.read(cx).editor().clone();
        let preview = document.read(cx).preview().clone();
        let options = self.preview_options();
        let live = cx.new(|cx| LiveEditor::new(document.clone(), options, cx));
        let subscriptions = vec![
            cx.subscribe_in(&document, window, Self::on_document_event),
            // The preview catching up with the text is drawn with the
            // workspace: what waits for it is among its elements.
            cx.observe(&document, |_, _, cx| cx.notify()),
            cx.observe(&editor, Self::on_editor_changed),
            cx.observe(&preview, |this, _, cx| this.track_preview_selection(cx)),
            cx.observe(&live, Self::on_live_changed),
            cx.subscribe_in(&live, window, Self::on_live_event),
        ];
        self.install_preview_scroll_handler(&document, cx);
        // Where it stood in the list of files, if it was put away there.
        let shelved = document
            .read(cx)
            .path()
            .map(Path::to_path_buf)
            .and_then(|path| self.take_off_shelf(&path));
        let place = shelved.unwrap_or_else(|| self.take_place());
        let open = OpenDocument {
            document,
            of_folder: of_folder && shelved.is_none(),
            place,
            live,
            _subscriptions: subscriptions,
        };

        if replace_active {
            self.documents[self.active] = open;
        } else {
            self.documents.push(open);
            self.active = self.documents.len() - 1;
        }
        self.remember_session_soon(cx);
        self.did_activate(window, cx);
    }

    pub(super) fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.documents.len() {
            return;
        }
        self.active = ix;
        self.remember_session_soon(cx);
        self.did_activate(window, cx);
    }

    /// Brings the window chrome in step with the newly shown document.
    pub(super) fn did_activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_sync = ScrollSync::default();
        self.apply_editor_options(window, cx);
        // Inline boxes may have been measured at another zoom or theme.
        let preview = self.active_document().read(cx).preview().clone();
        preview.update(cx, |preview, cx| preview.invalidate_inline_layout(cx));
        if self.view_mode == ViewMode::Live {
            self.refresh_live(window, cx);
        }
        self.update_window_title(window, cx);
        self.focus_active_pane(window, cx);
        self.show_where_the_document_is();
        self.show_the_folder_of_the_document(cx);
        // What is looked for is looked for in the document showing.
        self.apply_find(cx);
        cx.notify();
    }

    /// Brings the sidebar to the tab the document showing has its row on:
    /// the folder's, if it is one of the folder's, or else the tab of the
    /// files opened one by one. Only between those two: the outline and
    /// the search are about the document whichever it is.
    pub(super) fn show_where_the_document_is(&mut self) {
        if !matches!(
            self.sidebar.tab,
            SidebarTab::Files | SidebarTab::OpenDocuments
        ) {
            return;
        }
        let of_folder = self.documents[self.active].of_folder;
        let tab = if of_folder {
            SidebarTab::Files
        } else {
            SidebarTab::OpenDocuments
        };
        if self.sidebar.tab != tab {
            self.sidebar.tab = tab;
            self.save_settings();
        }
    }

    /// Has the sidebar list the files of the folder the document showing
    /// was opened in, where several folders are open and another is
    /// listing its own.
    pub(super) fn show_the_folder_of_the_document(&mut self, cx: &mut Context<Self>) {
        let open = &self.documents[self.active];
        if !open.of_folder || self.sidebar.folders.len() < 2 {
            return;
        }
        let holding = open
            .document
            .read(cx)
            .path()
            .and_then(|path| self.sidebar.folder_holding(path))
            .map(Path::to_path_buf);
        if let Some(holding) = holding
            && self.sidebar.folder.as_deref() != Some(holding.as_path())
        {
            self.sidebar.set_folder(holding, cx);
            self.save_settings();
        }
    }

    /// Brings the live view up to the text, which other views may have
    /// changed while it was not showing. A block open as source is proof
    /// that it has been showing all along.
    pub(super) fn refresh_live(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let live = self.active_live().clone();
        if !live.read(cx).is_editing() {
            live.update(cx, |live, cx| live.reset(window, cx));
        }
    }

    pub(super) fn focus_active_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.view_mode {
            ViewMode::Preview => self.focus_handle.focus(window, cx),
            ViewMode::Live => {
                let focus_handle = self.active_live().focus_handle(cx);
                focus_handle.focus(window, cx);
            }
            ViewMode::Editor | ViewMode::Split => {
                let editor = self.active_document().read(cx).editor().clone();
                editor.update(cx, |editor, cx| editor.focus(window, cx));
            }
        }
    }

    pub(super) fn apply_editor_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let line_numbers = self.line_numbers;
        let editor = self.active_document().read(cx).editor().clone();
        editor.update(cx, |editor, cx| {
            editor.set_line_number(line_numbers, window, cx);
        });
    }

    pub(super) fn update_window_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.active_document().read(cx);
        window.set_window_title(&format!("{} — fastText", document.title()));
        window.set_window_edited(document.is_dirty());
        window.set_document_path(document.path());
    }

    /// Tells whoever answers the system's request to quit whether there is
    /// anything unsaved; see [`terminate`].
    pub(super) fn note_unsaved(&self, cx: &App) {
        terminate::set_unsaved(
            self.documents
                .iter()
                .any(|open| open.document.read(cx).is_dirty()),
        );
    }

    pub(super) fn on_document_event(
        &mut self,
        document: &Entity<Document>,
        event: &DocumentEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.note_unsaved(cx);
        self.remember_session_soon(cx);
        if *event == DocumentEvent::Changed && self.auto_save {
            self.save_when_rested(window, cx);
        }
        // Saved under the name of a file that was put away: it is this
        // document now, and listed once.
        if *event == DocumentEvent::Saved
            && let Some(path) = document.read(cx).path().map(Path::to_path_buf)
        {
            self.take_off_shelf(&path);
        }
        if self.position_of(document) != Some(self.active) {
            cx.notify();
            return;
        }
        self.update_window_title(window, cx);
        cx.notify();
    }

    pub(super) fn on_editor_changed(
        &mut self,
        editor: Entity<EditorState>,
        cx: &mut Context<Self>,
    ) {
        let active = self.active_document().read(cx).editor().entity_id();
        if editor.entity_id() != active {
            return;
        }
        self.track_selection(cx);
        self.note_caret(cx);
        if self.view_mode == ViewMode::Split {
            self.sync_preview_to_editor(cx);
        }
        if self.view_mode == ViewMode::Live {
            // The caret is the live view's; see `on_live_changed`.
            return;
        }
        // The editor notifies for every repaint of its own; the workspace
        // only has the caret position to redraw.
        let caret = editor.read(cx).cursor_position();
        if caret != self.caret {
            self.caret = caret;
            cx.notify();
        }
    }

    pub(super) fn on_live_event(
        &mut self,
        _: &Entity<LiveEditor>,
        event: &LiveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            LiveEvent::FindRequested => {
                // Search lives in the source editor, which has all the text.
                self.set_view_mode(ViewMode::Editor, window, cx);
                cx.spawn_in(window, async move |_, cx| {
                    // The editor takes the command once it has been drawn.
                    cx.background_executor().timer(FIND_DELAY).await;
                    cx.update(|window, cx| window.dispatch_action(Box::new(Search), cx))
                })
                .detach_and_log_err(cx);
            }
            LiveEvent::TrashPicture => self.trash_selected_picture(window, cx),
        }
    }

    pub(super) fn on_live_changed(&mut self, live: Entity<LiveEditor>, cx: &mut Context<Self>) {
        if self.view_mode != ViewMode::Live || live.entity_id() != self.active_live().entity_id() {
            return;
        }
        self.track_selection(cx);
        let caret = live.read(cx).caret_offset(cx).map(|offset| {
            let editor = self.active_document().read(cx).editor().read(cx);
            editor.text().offset_to_position(offset)
        });
        // Without a block open the status bar shows no position.
        let caret = caret.unwrap_or(Position::new(u32::MAX, 0));
        if caret != self.caret {
            self.caret = caret;
            cx.notify();
        }
    }
}
