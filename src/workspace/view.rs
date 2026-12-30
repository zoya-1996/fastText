//! How the window shows a document: the view it is in, the sidebar, the
//! size and family and spacing of text, and the other choices of the
//! settings that are about looks.

use super::*;

impl Workspace {
    pub(super) fn set_view_mode(
        &mut self,
        mode: ViewMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = std::mem::replace(&mut self.view_mode, mode);
        if previous != mode && (previous == ViewMode::Live || mode == ViewMode::Live) {
            self.carry_place_over(previous, window, cx);
        }
        self.scroll_sync = ScrollSync::default();
        self.focus_active_pane(window, cx);
        // What is looked for goes on being looked for, by the view that
        // now shows the document.
        if previous != mode {
            self.apply_find(cx);
        }
        self.save_settings();
        cx.notify();
    }

    /// Keeps the caret, or failing that the top of the view, where it was
    /// when switching between the live view and the others, which share
    /// neither a caret nor a scroll position.
    pub(super) fn carry_place_over(
        &mut self,
        previous: ViewMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document().clone();
        let live = self.active_live().clone();
        let editor = document.read(cx).editor().clone();

        if previous == ViewMode::Live {
            let (caret, top) = {
                let live = live.read(cx);
                (live.caret_offset(cx), live.top_offset())
            };
            // No document keeps a block open as source behind another view,
            // where the text can change under it.
            for open in &self.documents {
                open.live.update(cx, |live, cx| live.close(window, cx));
            }
            let text_len = editor.read(cx).text().len();
            let offset = caret.unwrap_or(top).min(text_len);
            if self.view_mode == ViewMode::Preview {
                let line = editor
                    .read(cx)
                    .text()
                    .offset_to_position(top.min(text_len))
                    .line;
                document.update(cx, |document, cx| document.refresh(cx));
                scroll_sync::scroll_preview_to_line(document.read(cx), line as usize, cx);
            } else {
                document.update(cx, |document, cx| {
                    document.reveal_offset(offset, window, cx)
                });
            }
            return;
        }

        live.update(cx, |live, cx| live.reset(window, cx));
        if previous == ViewMode::Preview {
            if let Some(line) = scroll_sync::preview_top_line(document.read(cx), cx) {
                let offset = editor.read(cx).text().line_start_offset(line);
                live.update(cx, |live, cx| live.scroll_to_offset(offset, cx));
            }
            return;
        }
        let (caret, visible) = {
            let editor = editor.read(cx);
            let line = editor.cursor_position().line as usize;
            let visible = editor.visible_row_range();
            (
                editor.cursor(),
                visible.map(|rows| (rows.contains(&line), rows.start)),
            )
        };
        match visible {
            // Go on typing where the caret was.
            Some((true, _)) => live.update(cx, |live, cx| {
                live.edit_at(caret, Caret::Document(caret), window, cx);
                live.reveal_offset(caret, cx);
            }),
            Some((false, top)) => {
                let offset = editor.read(cx).text().line_start_offset(top);
                live.update(cx, |live, cx| live.scroll_to_offset(offset, cx));
            }
            None => {}
        }
    }

    pub(super) fn on_toggle_editor_preview(
        &mut self,
        _: &ToggleEditorPreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = if self.view_mode == ViewMode::Preview {
            ViewMode::Live
        } else {
            ViewMode::Preview
        };
        self.set_view_mode(mode, window, cx);
    }

    pub(super) fn on_toggle_source(
        &mut self,
        _: &ToggleSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = if self.view_mode == ViewMode::Editor {
            ViewMode::Live
        } else {
            ViewMode::Editor
        };
        self.set_view_mode(mode, window, cx);
    }

    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar.visible = !self.sidebar.visible;
        self.save_settings();
        cx.notify();
    }

    pub(super) fn show_sidebar_tab(&mut self, tab: SidebarTab, cx: &mut Context<Self>) {
        // Asking for the tab already showing hides the sidebar again.
        self.sidebar.visible = !(self.sidebar.visible && self.sidebar.tab == tab);
        self.sidebar.tab = tab;
        self.save_settings();
        cx.notify();
    }

    pub(super) fn zoom(&mut self, delta: Option<f32>, cx: &mut Context<Self>) {
        let (source, rendered) = match delta {
            Some(delta) => (
                self.editor_font_size + delta,
                self.preview_font_size + delta,
            ),
            None => (DEFAULT_EDITOR_FONT_SIZE, DEFAULT_PREVIEW_FONT_SIZE),
        };
        self.set_font_sizes(source, rendered, cx);
    }

    pub(super) fn on_toggle_line_numbers(
        &mut self,
        _: &ToggleLineNumbers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_line_numbers(!self.line_numbers, window, cx);
    }

    /// Whether the source editor numbers its lines.
    pub fn line_numbers(&self) -> bool {
        self.line_numbers
    }

    pub fn set_line_numbers(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.line_numbers = shown;
        self.apply_editor_options(window, cx);
        self.save_settings();
        cx.notify();
    }

    /// The sizes text is set in: of the source, and of the document as it
    /// is rendered.
    pub fn font_sizes(&self) -> (f32, f32) {
        (self.editor_font_size, self.preview_font_size)
    }

    /// Sets them, each kept within what can be read, and remembers them.
    pub fn set_font_sizes(&mut self, source: f32, rendered: f32, cx: &mut Context<Self>) {
        self.editor_font_size = clamp_font_size(source);
        self.preview_font_size = clamp_font_size(rendered);
        // Inline boxes in the preview were measured at the old size.
        let preview = self.active_document().read(cx).preview().clone();
        preview.update(cx, |preview, cx| preview.invalidate_inline_layout(cx));
        self.save_settings();
        cx.notify();
    }

    /// Whether what can be done with a selection is offered beside it.
    pub fn shows_selection_toolbar(&self) -> bool {
        self.selection_toolbar
    }

    pub fn set_selection_toolbar(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.selection_toolbar = shown;
        Settings {
            selection_toolbar: shown,
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// Underlines what is selected, or takes the underline off it.
    pub fn underline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.format(window, cx, |text, selection| {
            markdown::toggle_tag(text, selection, "<u>", "</u>")
        });
    }

    /// Highlights what is selected in `color`, a color as CSS writes it,
    /// or with `None` takes its highlight off.
    pub fn highlight(
        &mut self,
        color: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.format(window, cx, |text, selection| {
            markdown::highlight(text, selection, color)
        });
    }

    /// How wide the page of a document may grow.
    pub fn page_width(&self) -> PageWidth {
        self.page_width
    }

    pub fn set_page_width(&mut self, width: PageWidth, cx: &mut Context<Self>) {
        self.page_width = width;
        Settings {
            page_width: width,
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// How far apart lines and paragraphs are set.
    pub fn line_spacing(&self) -> LineSpacing {
        self.line_spacing
    }

    pub fn set_line_spacing(&mut self, spacing: LineSpacing, cx: &mut Context<Self>) {
        self.line_spacing = spacing;
        Settings {
            line_spacing: spacing,
            ..Settings::load()
        }
        .save();
        self.typeset_again(cx);
    }

    /// The family the text of documents is set in.
    pub fn body_font(&self) -> BodyFont {
        self.body_font
    }

    /// The family chosen by name, whether or not it is the one in use.
    pub fn body_font_family(&self) -> &str {
        &self.body_font_family
    }

    /// Whether the system has the family asked for.
    pub fn body_font_is_found(&self) -> bool {
        self.body_font_found
    }

    /// The list a family is chosen by name from, while one is to be.
    pub fn body_font_picker(&self) -> Option<&Entity<FontPicker>> {
        self.body_font_picker
            .as_ref()
            .filter(|_| self.body_font == BodyFont::Custom)
    }

    pub fn set_body_font(&mut self, font: BodyFont, window: &mut Window, cx: &mut Context<Self>) {
        self.body_font = font;
        if font == BodyFont::Custom {
            self.show_font_picker(window, cx);
        }
        self.remember_body_font(cx);
    }

    /// Sets the text of documents in the family called `family`.
    pub fn set_body_font_family(
        &mut self,
        family: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.body_font = BodyFont::Custom;
        self.body_font_family = family.trim().to_string();
        self.show_font_picker(window, cx);
        self.remember_body_font(cx);
    }

    pub(super) fn remember_body_font(&mut self, cx: &mut Context<Self>) {
        Settings {
            body_font: self.body_font,
            body_font_family: self.body_font_family.clone(),
            ..Settings::load()
        }
        .save();
        self.apply_body_font(cx);
    }

    pub(super) fn apply_body_font(&mut self, cx: &mut Context<Self>) {
        let family = preview::set_body_font(self.body_font, &self.body_font_family, cx);
        self.body_font_found = family.is_some() || self.body_font == BodyFont::Default;
        self.typeset_again(cx);
    }

    /// Has every document measured again: its text is set otherwise now,
    /// and wraps and stands where it will.
    pub(super) fn typeset_again(&mut self, cx: &mut Context<Self>) {
        for open in &self.documents {
            open.live.update(cx, |live, cx| live.remeasure(cx));
            let preview = open.document.read(cx).preview().clone();
            preview.update(cx, |preview, cx| {
                preview.list_state().remeasure();
                preview.invalidate_inline_layout(cx);
            });
        }
        cx.notify();
    }

    /// Lists the system's families, the one chosen by name picked out.
    pub(super) fn show_font_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = SharedString::from(self.body_font_family.clone());
        if let Some(picker) = &self.body_font_picker {
            picker.update(cx, |picker, cx| {
                picker.set_selected_value(&chosen, window, cx)
            });
            return;
        }
        let families: Vec<SharedString> = cx
            .text_system()
            .all_font_names()
            .into_iter()
            // Families the system keeps to itself start with a dot.
            .filter(|family| !family.starts_with('.'))
            .map(SharedString::from)
            .collect();
        let picker = cx.new(|cx| {
            let mut picker =
                SelectState::new(SearchableVec::new(families), None, window, cx).searchable(true);
            picker.set_selected_value(&chosen, window, cx);
            picker
        });
        self._body_font_chosen = Some(cx.subscribe_in(
            &picker,
            window,
            |this, _, event: &SelectEvent<SearchableVec<SharedString>>, window, cx| {
                if let SelectEvent::Confirm(Some(family)) = event {
                    this.set_body_font_family(&family.clone(), window, cx);
                }
            },
        ));
        self.body_font_picker = Some(picker);
    }

    /// The folder shown in the sidebar, if one is.
    pub fn folder(&self) -> Option<&Path> {
        self.sidebar.folder.as_deref()
    }

    /// Whether the folder shown is shown again when the app next starts.
    pub fn restores_folder(&self) -> bool {
        self.restore_folder
    }

    /// Starts with the folder last shown, or with none. A folder named to
    /// start with gives way: asking for one of these is asking for it.
    pub fn set_restore_folder(&mut self, restore: bool, cx: &mut Context<Self>) {
        self.restore_folder = restore;
        self.startup_folder = None;
        Settings {
            restore_folder: restore,
            startup_folder: None,
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// The folder the app starts with whatever was shown last, if the user
    /// named one.
    pub fn startup_folder(&self) -> Option<&Path> {
        self.startup_folder.as_deref()
    }

    /// Starts with `folder` from now on, whatever is shown when the app is
    /// left.
    pub fn set_startup_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.startup_folder = Some(folder.clone());
        Settings {
            startup_folder: Some(folder),
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// Asks which folder to start with. Nothing changes if none is chosen.
    pub(super) fn choose_startup_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("启动时打开".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(folder) = paths.await??.and_then(|paths| paths.into_iter().next()) {
                this.update(cx, |this, cx| this.set_startup_folder(folder, cx))?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    /// What the files of the folder are listed by in the sidebar, and
    /// whether from the other end.
    pub fn file_order(&self) -> sidebar::Order {
        self.sidebar.order
    }

    /// Lists the files of the folder by `order` from now on, and again now.
    pub fn set_file_order(&mut self, order: sidebar::Order, cx: &mut Context<Self>) {
        self.sidebar.order = order;
        Settings {
            file_sort: order.by,
            file_sort_reversed: order.reversed,
            ..Settings::load()
        }
        .save();
        self.sidebar.refresh(cx);
        cx.notify();
    }

    /// Whether documents that have a file are written to it by themselves.
    pub fn auto_saves(&self) -> bool {
        self.auto_save
    }

    /// Switches that on or off. Switched on, what is unsaved by then is
    /// saved as well, once the writing rests.
    pub fn set_auto_save(&mut self, saves: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.auto_save = saves;
        Settings {
            auto_save: saves,
            ..Settings::load()
        }
        .save();
        if saves {
            self.save_when_rested(window, cx);
        } else {
            self.auto_saving = None;
        }
        cx.notify();
    }

    /// Saves the documents that have a file once nothing was changed for a
    /// while. Every change puts it off again, so that a file is not written
    /// at every key.
    pub(super) fn save_when_rested(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rest = cx.background_executor().timer(AUTO_SAVE_REST);
        self.auto_saving = Some(cx.spawn_in(window, async move |this, cx| {
            rest.await;
            _ = this.update_in(cx, |this, window, cx| this.save_what_has_a_file(window, cx));
        }));
    }

    /// Writes every changed document that has a file to it. One that was
    /// never saved has nowhere to go, and is left for the user to name;
    /// one whose file was deleted elsewhere is not put back unasked.
    pub(super) fn save_what_has_a_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let unsaved: Vec<_> = self
            .documents
            .iter()
            .map(|open| open.document.clone())
            .filter(|document| {
                let document = document.read(cx);
                document.is_dirty() && document.path().is_some() && !document.is_gone()
            })
            .collect();
        for document in unsaved {
            self.save_document(document, false, window, cx)
                .detach_and_log_err(cx);
        }
    }

    pub(super) fn step_document(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.documents.len();
        let next = if forward {
            (self.active + 1) % count
        } else {
            (self.active + count - 1) % count
        };
        self.activate(next, window, cx);
    }
}
