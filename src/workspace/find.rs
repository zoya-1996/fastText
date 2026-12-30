//! Find and replace in the document showing: a small bar at the top right
//! of the pane, over the source or over the live view, whichever it is.
//!
//! The editor has a panel of its own for this. It lies across the whole
//! pane above the text, pushing the text down, for a field a few words
//! long; and Escape only puts it away while the caret is in one of its
//! fields. The editor also searches without it: given a query it marks
//! the matches and steps through them, for whoever draws the fields (see
//! `EditorState::set_search_query`). So the document's editor is not
//! `searchable`, the commands that would open its panel come here instead,
//! and what is drawn is this: over the corner of the text, as wide as it
//! needs to be, and put away by Escape wherever the caret is.
//!
//! In the live view the search stays in the live view: the same words are
//! found at the same places of the source, and marked in the text as it is
//! drawn (see `live::find`). It used to hand over to the source view, and
//! whoever searched a page they were reading found themselves looking at
//! its Markdown.

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{EditorState, Escape, Input, InputEvent, InputState},
};
use gpui_kit::*;

use super::{ViewMode, Workspace};

/// How wide the bar is.
const WIDTH: Pixels = px(348.);

pub(super) struct Find {
    open: bool,
    /// Whether the field for what to put in place of a match shows.
    replacing: bool,
    case_sensitive: bool,
    query: Entity<InputState>,
    replacement: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl Find {
    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("查找"));
        let replacement = cx.new(|cx| InputState::new(window, cx).placeholder("替换为"));
        let _subscriptions = vec![
            cx.subscribe_in(&query, window, Workspace::on_find_query),
            cx.subscribe_in(&replacement, window, Workspace::on_find_replacement),
        ];
        Self {
            open: false,
            replacing: false,
            case_sensitive: false,
            query,
            replacement,
            _subscriptions,
        }
    }
}

impl Workspace {
    /// Whether the bar is showing.
    pub fn find_is_open(&self) -> bool {
        self.find.open
    }

    /// Which match is marked and how many there are, as the bar says it:
    /// `2/5`. Empty while nothing is looked for.
    pub fn find_status(&self, cx: &App) -> String {
        if !self.find.open || self.find.query.read(cx).value().is_empty() {
            return String::new();
        }
        if self.finds_in_live() {
            return match self.active_live().read(cx).found() {
                Some((Some(current), count)) => format!("{}/{count}", current + 1),
                Some((None, _)) => "0/0".into(),
                None => String::new(),
            };
        }
        let editor = self.active_document().read(cx).editor().read(cx);
        editor.search_session().matcher.label()
    }

    /// The field what is looked for is typed in.
    pub fn find_query(&self) -> &Entity<InputState> {
        &self.find.query
    }

    /// The field what replaces a match is typed in.
    pub fn find_replacement(&self) -> &Entity<InputState> {
        &self.find.replacement
    }

    fn find_editor(&self, cx: &App) -> Entity<EditorState> {
        self.active_document().read(cx).editor().clone()
    }

    /// Whether what is looked for is looked for in the live view: there
    /// the view marks the places itself, in the text as it draws it.
    fn finds_in_live(&self) -> bool {
        self.view_mode == ViewMode::Live
    }

    /// Shows the bar, with the caret in it, looking for what is selected
    /// in the text if anything is. `replacing` brings the second field
    /// with it.
    pub fn show_find(&mut self, replacing: bool, window: &mut Window, cx: &mut Context<Self>) {
        // The preview has no caret to go from.
        if self.view_mode == ViewMode::Preview || self.settings_open {
            return;
        }
        self.find.open = true;
        self.find.replacing |= replacing;
        let selected = if self.finds_in_live() {
            // What is selected in the block that is open, as it is written:
            // that is what is found. The block closes, and the page is
            // all as it is drawn.
            let live = self.active_live().clone();
            let selected = live.read(cx).selected_source(cx).unwrap_or_default();
            live.update(cx, |live, cx| live.begin_finding(window, cx));
            selected
        } else {
            self.find_editor(cx).read(cx).selected_text().to_string()
        };
        let query = self.find.query.clone();
        query.update(cx, |query, cx| {
            if !selected.is_empty() && !selected.contains('\n') {
                query.set_value(selected, window, cx);
            }
            let all = query.value().len();
            query.set_selected_range(0..all, cx);
            query.focus(window, cx);
        });
        self.apply_find(cx);
        cx.notify();
    }

    /// Looks for `query`, as if it had been typed into the bar.
    pub fn look_for(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.find.query.clone();
        field.update(cx, |field, cx| field.set_value(query, window, cx));
        // A value set and not typed is not said to have changed.
        self.apply_find(cx);
    }

    /// Puts the bar away. The caret goes back to the text, onto the match
    /// that was marked.
    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.find.open {
            return false;
        }
        self.find.open = false;
        if self.finds_in_live() {
            // The block of the place stepped to opens with the place
            // selected; a block opened since keeps the caret it has.
            let live = self.active_live().clone();
            live.update(cx, |live, cx| live.stop_finding(true, window, cx));
            cx.notify();
            return true;
        }
        let editor = self.find_editor(cx);
        editor.update(cx, |editor, cx| {
            let marked = {
                let matcher = &editor.search_session().matcher;
                matcher
                    .current()
                    .and_then(|ix| matcher.matched_ranges().get(ix).cloned())
            };
            editor.close_search(cx);
            if let Some(marked) = marked.filter(|marked| marked.end <= editor.text().len()) {
                editor.set_selected_range(marked, cx);
            }
            editor.focus(window, cx);
        });
        cx.notify();
        true
    }

    /// Has the view of the document showing look for what the bar says,
    /// its editor or its live view, and every other stop looking.
    pub(super) fn apply_find(&mut self, cx: &mut Context<Self>) {
        let in_live = self.find.open && self.finds_in_live();
        let in_source = self.find.open && !in_live;
        let showing = self.find_editor(cx);
        let live = self.active_live().clone();
        for open in &self.documents {
            let editor = open.document.read(cx).editor().clone();
            if !(in_source && editor == showing) && editor.read(cx).search_session().is_active() {
                editor.update(cx, |editor, cx| editor.close_search(cx));
            }
            if !(in_live && open.live == live) && open.live.read(cx).is_finding() {
                open.live.update(cx, |live, cx| live.forget_found(cx));
            }
        }
        if !self.find.open {
            return;
        }
        let query = self.find.query.read(cx).value().to_string();
        let case_insensitive = !self.find.case_sensitive;
        if in_live {
            live.update(cx, |live, cx| live.look_for(&query, case_insensitive, cx));
        } else {
            showing.update(cx, |editor, cx| {
                editor.set_search_query(query, case_insensitive, cx)
            });
        }
        cx.notify();
    }

    fn find_step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.finds_in_live() {
            let live = self.active_live().clone();
            live.update(cx, |live, cx| live.step_found(back, window, cx));
            cx.notify();
            return;
        }
        self.find_editor(cx).update(cx, |editor, cx| {
            if back {
                editor.previous_search_match(cx);
            } else {
                editor.next_search_match(cx);
            }
        });
        cx.notify();
    }

    fn find_replace(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let with = self.find.replacement.read(cx).value().to_string();
        if self.finds_in_live() {
            let live = self.active_live().clone();
            live.update(cx, |live, cx| live.replace_found(&with, all, window, cx));
            cx.notify();
            return;
        }
        self.find_editor(cx).update(cx, |editor, cx| {
            if all {
                editor.replace_all_search_matches(&with, window, cx);
            } else {
                editor.replace_current_search_match(&with, window, cx);
            }
        });
        cx.notify();
    }

    fn on_find_query(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => self.apply_find(cx),
            // Return goes on to the next match, and with Shift back.
            InputEvent::PressEnter { shift, .. } => self.find_step(*shift, window, cx),
            _ => {}
        }
    }

    fn on_find_replacement(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let InputEvent::PressEnter { .. } = event {
            self.find_replace(false, window, cx);
        }
    }

    /// The bar, laid over the top right corner of the pane the search is
    /// in. `None` while it is put away.
    pub(super) fn render_find(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.find.open {
            return None;
        }
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let status = self.find_status(cx);
        let nothing_found = status == "0/0";
        let has_matches = !status.is_empty() && !nothing_found;
        let replacing = self.find.replacing;
        let case_sensitive = self.find.case_sensitive;
        let first = h_flex()
            .gap_1()
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.find.query)
                        .small()
                        .focus_bordered(false)
                        .shadow_none()
                        .suffix(
                            Button::new("find-case")
                                .xsmall()
                                .compact()
                                .text()
                                .icon(IconName::CaseSensitive)
                                .selected(case_sensitive)
                                .tooltip("区分大小写")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.find.case_sensitive = !this.find.case_sensitive;
                                    this.apply_find(cx);
                                })),
                        ),
                ),
            )
            .child(
                div()
                    .id("find-status")
                    .test_support()
                    .flex_none()
                    .min_w(px(38.))
                    .text_xs()
                    .text_color(if nothing_found { theme.danger } else { muted })
                    .child(if nothing_found {
                        "没有".to_string()
                    } else {
                        status
                    }),
            )
            .child(
                Button::new("find-previous")
                    .xsmall()
                    .ghost()
                    .icon(IconName::ChevronUp)
                    .disabled(!has_matches)
                    .tooltip("上一个（⇧↵）")
                    .on_click(cx.listener(|this, _, window, cx| this.find_step(true, window, cx))),
            )
            .child(
                Button::new("find-next")
                    .xsmall()
                    .ghost()
                    .icon(IconName::ChevronDown)
                    .disabled(!has_matches)
                    .tooltip("下一个（↵）")
                    .on_click(cx.listener(|this, _, window, cx| this.find_step(false, window, cx))),
            )
            .child(
                Button::new("find-replacing")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Replace)
                    .selected(replacing)
                    .tooltip("替换")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.find.replacing = !this.find.replacing;
                        let field = if this.find.replacing {
                            this.find.replacement.clone()
                        } else {
                            this.find.query.clone()
                        };
                        field.update(cx, |field, cx| field.focus(window, cx));
                        cx.notify();
                    })),
            )
            .child(
                Button::new("find-close")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Close)
                    .tooltip("关闭（Esc）")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_find(window, cx);
                    })),
            );
        let second = replacing.then(|| {
            h_flex()
                .gap_1()
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&self.find.replacement)
                            .small()
                            .focus_bordered(false)
                            .shadow_none(),
                    ),
                )
                .child(
                    Button::new("find-replace")
                        .xsmall()
                        .label("替换")
                        .disabled(!has_matches)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.find_replace(false, window, cx);
                        })),
                )
                .child(
                    Button::new("find-replace-all")
                        .xsmall()
                        .label("全部")
                        .disabled(!has_matches)
                        .tooltip("全部替换")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.find_replace(true, window, cx);
                        })),
                )
        });
        Some(
            crate::ui::popup_card(cx)
                .id("find-bar")
                .test_support()
                .absolute()
                .top(px(8.))
                .right(px(18.))
                .w(WIDTH)
                .flex()
                .flex_col()
                .p_1p5()
                .gap_1p5()
                .text_sm()
                // From either of its fields.
                .on_action(cx.listener(|this, _: &Escape, window, cx| {
                    this.close_find(window, cx);
                }))
                .child(first)
                .children(second)
                .into_any_element(),
        )
    }
}
