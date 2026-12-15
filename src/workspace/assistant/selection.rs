//! What is offered where text is selected: a small bar over the selection,
//! with the ways to mark it and to ask about it. It comes once the
//! selecting has stopped, and only where the settings ask for it.

use super::*;

impl Workspace {
    /// Whether what the assistant can do is offered beside a selection.
    pub fn assistant_on_selection(&self) -> bool {
        self.assistant.on_selection
    }

    /// Sets that and remembers it.
    pub fn set_assistant_on_selection(&mut self, offered: bool, cx: &mut Context<Self>) {
        self.assistant.on_selection = offered;
        self.assistant.selection_offered = None;
        self.assistant.selection_seen = None;
        Settings {
            assistant_on_selection: offered,
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// The editor a selection is made in, in the view showing: the source
    /// editor, or in the live view that of the block that is open. The
    /// preview has no editor.
    fn selection_editor(&self, cx: &App) -> Option<Entity<EditorState>> {
        match self.view_mode {
            ViewMode::Live => self.active_live().read(cx).region_editor().cloned(),
            ViewMode::Editor | ViewMode::Split => {
                Some(self.active_document().read(cx).editor().clone())
            }
            ViewMode::Preview => None,
        }
    }

    /// What is selected there, if anything is.
    fn selection(&self, cx: &App) -> Option<Selection> {
        let editor = self.selection_editor(cx)?;
        let range = editor.read(cx).selected_range();
        (!range.is_empty()).then(|| (editor.entity_id(), range))
    }

    /// Follows the selection: the offer beside it goes when it changes, and
    /// comes back once it has rested where it is.
    pub(in crate::workspace) fn track_selection(&mut self, cx: &mut Context<Self>) {
        let selection = self.selection(cx);
        if selection == self.assistant.selection_seen {
            return;
        }
        self.assistant.selection_seen = selection.clone();
        if selection.is_some() {
            self.assistant.preview_selected_last = false;
        }
        self.assistant.selection_pause = None;
        if self.assistant.selection_offered.take().is_some() {
            cx.notify();
        }
        // Offered for what can be done to the text, for what the assistant
        // can do with it, or for both.
        let offered = self.assistant.on_selection || self.selection_toolbar;
        let (Some(selection), true) = (selection, offered) else {
            return;
        };
        self.assistant.selection_pause = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SELECTION_PAUSE).await;
            _ = this.update(cx, |this, cx| {
                if this.selection(cx).as_ref() == Some(&selection) {
                    this.assistant.selection_offered = Some(selection);
                    cx.notify();
                }
            });
        }));
    }

    /// Follows what is selected in the preview, to know whether it or the
    /// source beside it was selected in last.
    pub(in crate::workspace) fn track_preview_selection(&mut self, cx: &mut Context<Self>) {
        if self.view_mode != ViewMode::Split {
            return;
        }
        let selected = self
            .active_document()
            .read(cx)
            .preview()
            .read(cx)
            .selected_source_range();
        if selected == self.assistant.preview_selection_seen {
            return;
        }
        if selected.is_some() {
            self.assistant.preview_selected_last = true;
        }
        self.assistant.preview_selection_seen = selected;
        cx.notify();
    }

    /// What can be done with the selection, offered just over where it
    /// begins: there, and not in a menu, is where the user is looking when
    /// they have selected something.
    ///
    /// What can be done to the text is on it where the text can be
    /// changed; what the assistant can do with it, where there is one to
    /// ask. A press on it leaves the caret and the selection where they
    /// are.
    pub(in crate::workspace) fn render_selection_bar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let begins = self.selection_bar_place(window, cx)?;
        let formats = self.selection_toolbar && self.view_mode != ViewMode::Preview;
        let asks = self.assistant.on_selection && self.ai_is_set_up();
        if !formats && !asks {
            return None;
        }
        let theme = cx.theme();
        let bar = h_flex()
            .id("selection-toolbar")
            .test_support()
            // The groups are told apart by the room between them, with no
            // line drawn.
            .gap_2p5()
            .p_1()
            .rounded(theme.radius + px(6.))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .text_sm()
            .shadow_md()
            // What lies under it is not what a press on it is for, and the
            // caret stays where it is.
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
            })
            .when(formats, |bar| {
                bar.child(selection_formats(cx))
                    .child(selection_highlights(cx))
            })
            .when(asks, |bar| bar.child(selection_asks(cx)))
            // With no service set up there is still the way to one: the
            // panel says how.
            .when(!asks && self.assistant.on_selection, |bar| {
                bar.child(way_to_the_assistant(cx))
            });
        Some(
            anchored()
                .position(point(begins.x, begins.y - SELECTION_BAR_GAP))
                .anchor(Anchor::BottomLeft)
                .snap_to_window_with_margin(px(8.))
                .child(bar),
        )
    }

    /// Where the selection the bar is offered for begins, or `None` where
    /// the bar is not to show: it shows while the caret is in the editor
    /// that selection is in, and where the selection begins in sight.
    fn selection_bar_place(&self, window: &Window, cx: &App) -> Option<Point<Pixels>> {
        let offered = self.assistant.selection_offered.clone()?;
        if self.settings_open || self.splash.is_some() || self.selection(cx)? != offered {
            return None;
        }
        let editor = self.selection_editor(cx)?;
        let editor = editor.read(cx);
        if !editor.focus_handle(cx).is_focused(window) {
            return None;
        }
        let begins = editor.range_to_bounds(&offered.1)?.origin;
        let in_sight = match self.view_mode {
            ViewMode::Live => self.active_live().read(cx).viewport_bounds(),
            _ => editor.input_bounds(),
        };
        (begins.y >= in_sight.top() && begins.y <= in_sight.bottom()).then_some(begins)
    }
}

/// A button of the bar. Not one of the kit's: nothing here may take the
/// keyboard from the editor the selection is in.
fn tool(id: &'static str, cx: &App) -> Stateful<Div> {
    let (radius, hover) = (cx.theme().radius, cx.theme().accent);
    div()
        .id(id)
        .h(TOOL_SIZE)
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
}

/// A button that marks the selection: a picture, and what it does said to
/// the pointer that stays on it.
fn format_tool(
    id: &'static str,
    icon: IconName,
    hint: &'static str,
    apply: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
    cx: &Context<Workspace>,
) -> impl IntoElement + use<> {
    tool(id, cx)
        .test_support()
        .w(TOOL_SIZE)
        .child(Icon::new(icon).small())
        .tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
        .on_click(cx.listener(move |this, _, window, cx| apply(this, window, cx)))
}

/// The marks Markdown has for a run of text.
fn selection_formats(cx: &Context<Workspace>) -> impl IntoElement + use<> {
    h_flex()
        .id("selection-formats")
        .test_support()
        .child(format_tool(
            "selection-bold",
            IconName::Bold,
            "粗体",
            |this, window, cx| this.wrap("**", window, cx),
            cx,
        ))
        .child(format_tool(
            "selection-italic",
            IconName::Italic,
            "斜体",
            |this, window, cx| this.wrap("*", window, cx),
            cx,
        ))
        .child(format_tool(
            "selection-underline",
            IconName::Underline,
            "下划线",
            |this, window, cx| this.underline(window, cx),
            cx,
        ))
        .child(format_tool(
            "selection-strikethrough",
            IconName::Strikethrough,
            "删除线",
            |this, window, cx| this.wrap("~~", window, cx),
            cx,
        ))
        .child(format_tool(
            "selection-code",
            IconName::Code,
            "行内代码",
            |this, window, cx| this.wrap("`", window, cx),
            cx,
        ))
        .child(format_tool(
            "selection-link",
            IconName::Link,
            "链接",
            |this, window, cx| this.insert_link(false, window, cx),
            cx,
        ))
}

/// The colors a run of text can be marked in, and the way to take the
/// mark off.
fn selection_highlights(cx: &Context<Workspace>) -> impl IntoElement + use<> {
    let swatch = |(name, color, shown, id): (&'static str, &'static str, u32, &'static str)| {
        tool(id, cx)
            .test_support()
            .w(TOOL_SIZE - px(4.))
            .child(div().size(px(16.)).rounded_full().bg(rgb(shown)))
            .tooltip(move |window, cx| Tooltip::new(format!("{name}色高亮")).build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.highlight(Some(color), window, cx);
            }))
    };
    h_flex()
        .id("selection-highlights")
        .test_support()
        .children(crate::workspace::HIGHLIGHTS.map(swatch))
        .child(format_tool(
            "selection-highlight-none",
            IconName::Eraser,
            "去掉高亮",
            |this, window, cx| this.highlight(None, window, cx),
            cx,
        ))
}

/// What the assistant can be asked about the selection.
fn selection_asks(cx: &Context<Workspace>) -> impl IntoElement + use<> {
    let ask = |id: &'static str, ask: Ask| {
        tool(id, cx)
            .test_support()
            .px_2()
            .child(ask.label())
            .on_click(cx.listener(move |this, _, window, cx| {
                // It has done what it was for, until something else is
                // selected.
                this.assistant.selection_offered = None;
                this.ask_assistant(ask, window, cx);
            }))
    };
    h_flex()
        .id("assistant-selection-bar")
        .test_support()
        .gap_0p5()
        .pl_1()
        .child(
            Icon::new(IconName::Bot)
                .small()
                .text_color(cx.theme().muted_foreground)
                .flex_shrink_0(),
        )
        .child(ask("selection-explain", Ask::Explain))
        .child(ask("selection-summarize", Ask::Summarize))
        .child(ask("selection-translate", Ask::Translate))
        .child(ask("selection-ask", Ask::Ask))
}

/// The way to the panel, where no service is set up to be asked.
fn way_to_the_assistant(cx: &Context<Workspace>) -> impl IntoElement + use<> {
    tool("selection-ai", cx)
        .test_support()
        .px_2()
        .gap_1()
        .child(
            Icon::new(IconName::Bot)
                .small()
                .text_color(cx.theme().muted_foreground),
        )
        .child("问 AI")
        .on_click(cx.listener(|this, _, window, cx| {
            this.assistant.selection_offered = None;
            this.show_assistant(true, window, cx);
        }))
}

/// How long a selection must stay as it is before the assistant is offered
/// beside it: not while it is still being dragged out.
const SELECTION_PAUSE: Duration = Duration::from_millis(350);

/// How far over a selection the offer stands.
const SELECTION_BAR_GAP: Pixels = px(8.);

/// How large a button of that bar is: large enough to be hit without
/// aiming, as the things on it are pressed with the selection still held
/// in mind.
const TOOL_SIZE: Pixels = px(32.);
