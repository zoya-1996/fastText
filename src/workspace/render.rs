//! Drawing the window: the title bar, the sidebar, the panes of the
//! document showing, and the commands the window answers to.

use super::*;

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if window.focused(cx).is_none() {
            // Commands are dispatched along the focus path; with nothing
            // focused they would never reach the workspace.
            let focus_handle = self.focus_handle.clone();
            window.defer(cx, move |window, cx| {
                if window.focused(cx).is_none() {
                    focus_handle.focus(window, cx);
                }
            });
        }

        let show_editor = matches!(self.view_mode, ViewMode::Editor | ViewMode::Split);
        let show_preview = matches!(self.view_mode, ViewMode::Split | ViewMode::Preview);
        let live = (self.view_mode == ViewMode::Live).then(|| self.render_live_pane(cx));
        let editor = show_editor.then(|| self.render_editor_pane(cx));
        let preview = show_preview.then(|| self.render_preview_pane(cx));

        // The tabs sit over the document only, so that the one showing can
        // join the page under it.
        let tab_bar = self
            .render_tab_bar(window, cx)
            .map(IntoElement::into_any_element);
        // Built only while it shows: put away, it costs nothing.
        let assistant = if self.assistant.visible {
            self.render_assistant(window, cx).into_any_element()
        } else {
            div().into_any_element()
        };
        let panes = h_resizable("panes")
            .with_handle_appearance(sidebar_divider())
            .child(
                resizable_panel()
                    .visible(self.sidebar.visible)
                    .size(SIDEBAR_WIDTH)
                    .size_range(px(210.)..px(420.))
                    .child(self.render_sidebar(window, cx)),
            )
            .child(
                resizable_panel().child(
                    v_flex().size_full().children(tab_bar).child(
                        div().flex_1().min_h_0().child(
                            h_resizable("document").children(
                                live.into_iter()
                                    .chain(editor)
                                    .chain(preview)
                                    .map(|pane| resizable_panel().child(pane)),
                            ),
                        ),
                    ),
                ),
            )
            .child(
                resizable_panel()
                    .visible(self.assistant.visible)
                    .size(assistant::PANEL_WIDTH)
                    .size_range(assistant::PANEL_WIDTH_RANGE)
                    .child(assistant),
            );

        v_flex()
            .id("workspace")
            .key_context(WORKSPACE_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_drop(cx.listener(Self::on_drop_paths))
            // What the settings themselves answer to, and quitting.
            .on_action(cx.listener(Self::on_quit))
            .on_action(
                cx.listener(|this, _: &ToggleSettings, window, cx| {
                    this.toggle_settings(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &ChooseEditingBackground, window, cx| {
                    this.choose_editing_background(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ChooseEditingImage, window, cx| {
                this.choose_editing_image(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ResetEditingBackground, window, cx| {
                this.reset_editing_background(window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenAssistantSettings, window, cx| {
                this.show_ai_settings(window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenFeishuSettings, window, cx| {
                this.show_feishu_settings(window, cx)
            }))
            // Everything else acts on the document or the window behind
            // the settings, and is out of reach while they are open: their
            // keys would otherwise go through the dialog to a page that
            // cannot be seen.
            .when(!self.settings_open, |root| {
                self.with_document_commands(root, cx)
            })
            .child(self.render_title_bar(window, cx))
            // The wallpaper lies under everything between the title bar
            // and the status bar; what is on it lets it show through.
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .children(self.render_backdrop(window, cx))
                    // The settings take the panes' place. The panes are
                    // still laid out under them, only not drawn, so that
                    // the sizes they were dragged to, and where each
                    // document was scrolled, are there when they come back.
                    .child(
                        div()
                            .size_full()
                            .when(self.settings_open, |this| this.invisible())
                            .child(panes),
                    )
                    .children(self.render_settings(window, cx)),
            )
            .child(self.render_status_bar(window, cx))
            .children(self.render_selection_bar(window, cx))
            // Over all of it while the documents the window starts with
            // are on their way, and under the startup animation.
            .children(self.render_wait(cx))
            // Last, so that it lies over everything else.
            .children(self.render_splash())
            // Last, so that the frame has been painted when it looks.
            .children(self.frame_watch.clone().map(|look| {
                canvas(|_, _, _| (), move |_, _, window, cx| look(window, cx))
                    .absolute()
                    .size_0()
            }))
    }
}

impl Workspace {
    /// The pane of the source: the document's editor, and over its corner
    /// the bar of the search while that is open.
    fn render_editor_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self.active_document().read(cx).editor().clone();
        div()
            .id("editor-pane")
            .test_support()
            .relative()
            .size_full()
            .bg(self.page_surface(cx))
            // Escape puts the search away from the text as well as from
            // its own fields.
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.close_find(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .size_full()
                    // Two presses on a letter select the word it is of,
                    // which the editor by itself does not always; see
                    // `double_press`. The bar of the search lies over
                    // this and keeps its own presses.
                    .capture_any_mouse_down({
                        let editor = state.clone();
                        move |event: &MouseDownEvent, window, cx| {
                            if crate::double_press::aim(&editor, event, window, cx) {
                                cx.stop_propagation();
                                window.prevent_default();
                            }
                        }
                    })
                    .child(
                        Editor::new(&state)
                            .size_full()
                            .context_menu(editor_context_menu(&state))
                            // Over a wallpaper the pane is the editor's ground.
                            .appearance(self.editing_image.is_none())
                            .bordered(false)
                            .px_4()
                            .py_2()
                            .text_size(px(self.editor_font_size))
                            .line_height(relative(1.7)),
                    ),
            )
            // Over the text, which is drawn first.
            .children(self.render_find(cx))
            .into_any_element()
    }

    /// The pane of the preview. Beside the source, what brings it to the
    /// caret is drawn before it: see [`Self::caret_follower`].
    fn render_preview_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let document = self.active_document().clone();
        div()
            .id("preview-pane")
            .test_support()
            .relative()
            .size_full()
            .bg(self.page_surface(cx))
            .child(Self::measure_page(cx))
            .when(self.view_mode == ViewMode::Split, |this| {
                this.child(self.caret_follower(&document))
            })
            .child(preview::render_preview(
                &document,
                self.preview_options(),
                cx,
            ))
            .into_any_element()
    }

    /// The pane of the live view, which is told how the page is set and
    /// what the block being edited lies on before it is drawn.
    fn render_live_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let live = self.active_live().clone();
        let options = self.preview_options();
        let background = self.editing_background(cx);
        live.update(cx, |live, _| {
            live.set_options(options);
            live.set_region_background(background);
            live.set_region_style(self.block_style);
            live.set_wallpaper(self.soft_image.clone());
        });
        div()
            .id("live-pane")
            .test_support()
            .relative()
            .size_full()
            .bg(self.page_surface(cx))
            // Escape puts the search away from the page as well as from
            // its own fields, before it closes the block that is open.
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.close_find(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(Self::measure_page(cx))
            .child(live)
            // Over the page, which is drawn first.
            .children(self.render_find(cx))
            .into_any_element()
    }

    /// Measures the pane showing the page, so that the page can be
    /// centered in it. Takes no room itself.
    fn measure_page(cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let workspace = cx.weak_entity();
        canvas(
            move |bounds, window, cx| {
                let width = bounds.size.width;
                window.defer(cx, move |_, cx| {
                    _ = workspace.update(cx, |this, cx| {
                        if this.preview_width != width {
                            this.preview_width = width;
                            cx.notify();
                        }
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// Has the window answer to the commands that act on the document or
    /// on the window behind the settings. They are out of reach while the
    /// settings are open: their keys would otherwise go through the page
    /// of settings to a document that cannot be seen.
    fn with_document_commands(&self, this: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        this.on_action(cx.listener(Self::on_new_document))
            .on_action(cx.listener(Self::on_open_file))
            .on_action(cx.listener(Self::on_open_folder))
            .on_action(
                cx.listener(|this, _: &CloseFolder, window, cx| this.close_folder(window, cx)),
            )
            .on_action(cx.listener(|this, action: &NewFile, window, cx| {
                this.start_naming(NewEntry::File, action.within.clone(), window, cx)
            }))
            .on_action(cx.listener(|this, action: &NewFolder, window, cx| {
                this.start_naming(NewEntry::Folder, action.within.clone(), window, cx)
            }))
            .on_action(
                cx.listener(|_, action: &RevealPath, _, cx| {
                    reveal_in_file_manager(&action.path, cx)
                }),
            )
            .on_action(cx.listener(Self::on_save))
            .on_action(cx.listener(Self::on_save_as))
            .on_action(cx.listener(Self::on_close_document))
            .on_action(cx.listener(Self::on_close_documents))
            .on_action(cx.listener(Self::on_rename_document))
            .on_action(cx.listener(Self::on_reveal_in_finder))
            .on_action(
                cx.listener(|this, _: &PushToFeishu, window, cx| this.push_to_feishu(window, cx)),
            )
            .on_action(cx.listener(|this, _: &SelectParagraph, window, cx| {
                this.select_paragraph(window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenFromFeishuLink, window, cx| {
                this.ask_for_feishu_link(window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &PullFromFeishu, window, cx| {
                    this.pull_from_feishu(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &OpenLinkedFile, window, cx| {
                this.open_linked_file(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &RevealLinkedFile, window, cx| {
                this.open_linked_file(true, window, cx)
            }))
            .on_action(cx.listener(Self::on_open_syntax_guide))
            .on_action(cx.listener(|this, _: &ShowLive, window, cx| {
                this.set_view_mode(ViewMode::Live, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowEditor, window, cx| {
                this.set_view_mode(ViewMode::Editor, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowSplit, window, cx| {
                this.set_view_mode(ViewMode::Split, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowPreview, window, cx| {
                this.set_view_mode(ViewMode::Preview, window, cx)
            }))
            .on_action(cx.listener(Self::on_toggle_editor_preview))
            .on_action(cx.listener(Self::on_toggle_source))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            // The editor leaves these to the window, which has
            // a search of its own.
            .on_action(
                cx.listener(|this, _: &Search, window, cx| this.show_find(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &Replace, window, cx| this.show_find(true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &ShowListOfFiles, _, cx| {
                this.show_sidebar_tab(SidebarTab::OpenDocuments, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowFiles, _, cx| {
                this.show_sidebar_tab(SidebarTab::Files, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowOutline, _, cx| {
                this.show_sidebar_tab(SidebarTab::Outline, cx)
            }))
            .on_action(
                cx.listener(|this, _: &SearchFolder, window, cx| {
                    this.show_folder_search(window, cx)
                }),
            )
            .on_action(cx.listener(Self::on_toggle_line_numbers))
            .on_action(cx.listener(|this, _: &ToggleAssistant, window, cx| {
                this.toggle_assistant(window, cx)
            }))
            .on_action(cx.listener(|this, _: &AskAssistant, window, cx| {
                this.ask_assistant(ai::Task::Ask, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ExplainWithAssistant, window, cx| {
                this.ask_assistant(ai::Task::Explain, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SummarizeWithAssistant, window, cx| {
                this.ask_assistant(ai::Task::Summarize, window, cx)
            }))
            .on_action(cx.listener(|this, _: &TranslateWithAssistant, window, cx| {
                this.ask_assistant(ai::Task::Translate, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom(Some(1.), cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom(Some(-1.), cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.zoom(None, cx)))
            .on_action(cx.listener(|this, _: &NextDocument, window, cx| {
                this.step_document(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousDocument, window, cx| {
                this.step_document(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Bold, window, cx| this.wrap("**", window, cx)))
            .on_action(cx.listener(|this, _: &Italic, window, cx| this.wrap("*", window, cx)))
            .on_action(
                cx.listener(|this, _: &Strikethrough, window, cx| this.wrap("~~", window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleUnderline, window, cx| this.underline(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Highlight, window, cx| {
                this.highlight(Some(HIGHLIGHTS[0].1), window, cx)
            }))
            .on_action(cx.listener(|this, _: &HighlightGreen, window, cx| {
                this.highlight(Some(HIGHLIGHTS[1].1), window, cx)
            }))
            .on_action(cx.listener(|this, _: &HighlightBlue, window, cx| {
                this.highlight(Some(HIGHLIGHTS[2].1), window, cx)
            }))
            .on_action(cx.listener(|this, _: &HighlightPurple, window, cx| {
                this.highlight(Some(HIGHLIGHTS[3].1), window, cx)
            }))
            .on_action(cx.listener(|this, _: &HighlightOrange, window, cx| {
                this.highlight(Some(HIGHLIGHTS[4].1), window, cx)
            }))
            .on_action(cx.listener(|this, _: &HighlightRed, window, cx| {
                this.highlight(Some(HIGHLIGHTS[5].1), window, cx)
            }))
            .on_action(cx.listener(|this, _: &HighlightGray, window, cx| {
                this.highlight(Some(HIGHLIGHTS[6].1), window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ClearHighlight, window, cx| {
                    this.highlight(None, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &InlineCode, window, cx| this.wrap("`", window, cx)))
            .on_action(
                cx.listener(|this, _: &InsertLink, window, cx| this.insert_link(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &InsertImage, window, cx| this.insert_link(true, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &InsertImageFile, window, cx| {
                    this.choose_pictures(window, cx)
                }),
            )
            // Before the editor has it: a picture on the clipboard
            // is put into the document as one, see `on_paste`.
            .capture_action(cx.listener(Self::on_paste))
            .on_action(cx.listener(|this, _: &Heading1, window, cx| {
                this.prefix(LinePrefix::Heading(1), window, cx)
            }))
            .on_action(cx.listener(|this, _: &Heading2, window, cx| {
                this.prefix(LinePrefix::Heading(2), window, cx)
            }))
            .on_action(cx.listener(|this, _: &Heading3, window, cx| {
                this.prefix(LinePrefix::Heading(3), window, cx)
            }))
            .on_action(cx.listener(|this, _: &Heading4, window, cx| {
                this.prefix(LinePrefix::Heading(4), window, cx)
            }))
            .on_action(cx.listener(|this, _: &Heading5, window, cx| {
                this.prefix(LinePrefix::Heading(5), window, cx)
            }))
            .on_action(cx.listener(|this, _: &Heading6, window, cx| {
                this.prefix(LinePrefix::Heading(6), window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &Quote, window, cx| {
                    this.prefix(LinePrefix::Quote, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &BulletList, window, cx| {
                this.prefix(LinePrefix::Bullet, window, cx)
            }))
            .on_action(cx.listener(|this, _: &OrderedList, window, cx| {
                this.prefix(LinePrefix::Ordered, window, cx)
            }))
            .on_action(cx.listener(|this, _: &TaskList, window, cx| {
                this.prefix(LinePrefix::Task, window, cx)
            }))
            .on_action(cx.listener(|this, _: &CodeBlock, window, cx| {
                this.insert_block("```\n\n```", 3..3, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Table, window, cx| this.insert_table(window, cx)))
            .on_action(cx.listener(|this, _: &HorizontalRule, window, cx| {
                this.insert_block("---", 3..3, window, cx)
            }))
    }
}
