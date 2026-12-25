//! The menu a slash at the start of a line opens in the block being edited.
//!
//! It is this view's own. The editor's completion menu did the job first,
//! and looked it: a name and a note to a row and nothing else to be had, a
//! narrow box whose scrollbar lay over the notes and whose last row was cut
//! in half. Here each command has its picture, in a color of its own kind,
//! and the Markdown it writes beside it, where nothing covers it.
//!
//! It is one column, in groups with a name over each: what a document is
//! made of, headings, lists, code, quotes, rules and links, and then the
//! rest. For an afternoon it was two levels, the kinds and beside the one
//! marked its commands; having seen it the user asked for one level again,
//! grouped like this. What is typed after the slash is looked for among
//! all the commands, and what it finds is listed without the names.
//!
//! What is typed is found by `markdown::slash`; this is the menu, its keys
//! and its place by the caret.

use std::ops::Range;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    input::{EditorState, RopeExt as _},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{Caret, CellCaret, LiveEditor};
use crate::markdown::{self, SlashCommand};

/// How wide the menu is.
const WIDTH: Pixels = px(244.);
/// How high a command is in it, the name of a group over its commands, and
/// the room around them all.
const ROW: Pixels = px(30.);
const CAPTION: Pixels = px(26.);
const PADDING: Pixels = px(6.);
/// What sets the commands of one group apart from those of the next where
/// the groups are not named: room, and no line.
const GROUP_GAP: Pixels = px(6.);
/// How far the menu stands off the caret, and off the edge of the window.
const CARET_GAP: Pixels = px(6.);
const WINDOW_MARGIN: Pixels = px(8.);
/// The least of it that shows, however little room there is.
const LEAST_ROWS: f32 = 4.;
/// How far into the commands the menu fades where there are more of them
/// than it has room to show.
const FADE: Pixels = px(26.);

/// What the groups are called, in the order they are listed.
const GROUPS: [&str; 2] = ["基础", "常用"];

/// The menu while it is open.
pub(super) struct SlashMenu {
    /// What was typed, slash included, in the text of the block.
    typed: Range<usize>,
    /// What was typed after the slash.
    query: String,
    /// The commands that answer to it, in the order they are offered.
    items: Vec<&'static SlashCommand>,
    /// Which of them Enter would choose.
    selected: usize,
    /// Scrolls them where the window has no room for all.
    scroll: ScrollHandle,
}

impl SlashMenu {
    /// Whether the groups are named: while nothing was typed after the
    /// slash. What was typed for is a list of what was found.
    fn named(&self) -> bool {
        self.query.is_empty()
    }

    /// Whether the command at `ix` is the first of its group.
    fn leads(&self, ix: usize) -> bool {
        ix == 0 || group(self.items[ix]) != group(self.items[ix - 1])
    }

    /// How far down the menu the command at `ix` starts, with what is
    /// above it: the commands, and the names of the groups or the room
    /// between them.
    fn top_of(&self, ix: usize) -> Pixels {
        let leading = (0..=ix.min(self.items.len().saturating_sub(1)))
            .filter(|at| self.leads(*at))
            .count();
        let above = if self.named() {
            CAPTION * leading as f32
        } else {
            GROUP_GAP * leading.saturating_sub(1) as f32
        };
        ROW * ix as f32 + above
    }

    /// How high the menu is with all of its commands.
    fn height(&self) -> Pixels {
        match self.items.len() {
            0 => PADDING * 2.,
            count => self.top_of(count - 1) + ROW + PADDING * 2.,
        }
    }
}

/// The picture of a command.
fn icon(command: &SlashCommand) -> Lucide {
    match command.hint {
        "#" => Lucide::Heading1,
        "##" => Lucide::Heading2,
        "###" => Lucide::Heading3,
        "1." => Lucide::ListOrdered,
        "-" => Lucide::List,
        "```" => Lucide::Braces,
        ">" => Lucide::Quote,
        "---" => Lucide::Minus,
        "[ ](…)" => Lucide::Link,
        "- [ ]" => Lucide::SquareCheck,
        "| |" => Lucide::Table,
        "![ ](…)" => Lucide::Image,
        "$$" => Lucide::Sigma,
        _ => Lucide::Pilcrow,
    }
}

/// The color a command's picture is drawn in: one for text and what
/// orders it, others for what stands out of it.
fn tint(command: &SlashCommand, cx: &App) -> Hsla {
    let theme = cx.theme();
    match command.hint {
        "```" | "| |" => theme.green,
        "---" | "$$" => theme.yellow,
        "![ ](…)" => theme.magenta,
        _ => theme.blue,
    }
}

/// Which group a command is in, as a place in [`GROUPS`]: what a document
/// is made of, and the rest.
fn group(command: &SlashCommand) -> usize {
    match command.hint {
        "- [ ]" | "| |" | "![ ](…)" | "$$" => 1,
        _ => 0,
    }
}

impl LiveEditor {
    /// Whether the menu of slash commands is showing in the block being
    /// edited. While it is, the keys that move in a menu belong to it.
    pub fn slash_menu_is_open(&self, _: &App) -> bool {
        self.slash_menu().is_some()
    }

    /// The labels the slash menu is offering, in order.
    pub fn slash_menu_items(&self, _: &App) -> Vec<String> {
        self.slash_menu().map_or_else(Vec::new, |menu| {
            menu.items
                .iter()
                .map(|command| command.label.to_string())
                .collect()
        })
    }

    /// The names of the groups the menu shows, each with how many commands
    /// are under it. None while what was typed for is listed.
    pub fn slash_menu_groups(&self) -> Vec<(&'static str, usize)> {
        let Some(menu) = self.slash_menu().filter(|menu| menu.named()) else {
            return Vec::new();
        };
        GROUPS
            .iter()
            .enumerate()
            .map(|(at, name)| {
                let count = menu
                    .items
                    .iter()
                    .filter(|command| group(command) == at)
                    .count();
                (*name, count)
            })
            .filter(|(_, count)| *count > 0)
            .collect()
    }

    /// Which of the commands Enter would choose.
    pub fn slash_menu_selected(&self) -> Option<usize> {
        self.slash_menu().map(|menu| menu.selected)
    }

    /// Where the menu was last drawn.
    pub fn slash_menu_bounds(&self) -> Option<Bounds<Pixels>> {
        self.slash_menu()?;
        self.slash_bounds.get()
    }

    /// Where in it the command at `ix` was last drawn.
    pub fn slash_command_bounds(&self, ix: usize) -> Option<Bounds<Pixels>> {
        let menu = self.slash_menu()?;
        let card = self.slash_bounds.get()?;
        if ix >= menu.items.len() {
            return None;
        }
        let top = card.top() + PADDING + menu.top_of(ix) + menu.scroll.offset().y;
        Some(Bounds::new(
            point(card.left() + PADDING, top),
            size(card.size.width - PADDING * 2., ROW),
        ))
    }

    fn slash_menu(&self) -> Option<&SlashMenu> {
        self.region.as_ref()?.slash.as_ref()
    }

    fn slash_menu_mut(&mut self) -> Option<&mut SlashMenu> {
        self.region.as_mut()?.slash.as_mut()
    }

    /// Whether a press at `position` is on the menu.
    pub(super) fn on_slash_menu(&self, position: Point<Pixels>) -> bool {
        self.slash_menu_bounds()
            .is_some_and(|menu| menu.contains(&position))
    }

    /// Looks at the block being edited after its editor has changed, for a
    /// command being typed.
    ///
    /// Typing opens the menu and narrows it down. The caret moved by other
    /// means only closes it: put next to a slash that was typed a while
    /// ago, or left alone after Escape, it opens nothing.
    ///
    /// The editor says it changed for every blink of its caret, so with no
    /// menu open and nothing typed this reads nothing; and what it reads
    /// otherwise is the line the caret is on, not the block.
    pub(super) fn track_slash(&mut self, cx: &mut Context<Self>) {
        let Some(region) = self.region.as_mut() else {
            return;
        };
        let typed = std::mem::take(&mut region.slash_typed);
        // A cell of a table is one line, which the commands have no place
        // in.
        if region.table.is_some() || (!typed && region.slash.is_none()) {
            return;
        }
        let found = {
            let editor = region.editor.read(cx);
            let (text, caret) = (editor.text(), editor.cursor());
            let line = text.line_start_offset(text.offset_to_position(caret).line as usize);
            let before = text.slice(line..caret).to_string();
            // After the marker of an item, or the number signs of a
            // heading, a slash is not what its line starts with, whether
            // or not the editor holds what is before it.
            let after_marker = !region.lead().is_empty() && line == 0;
            markdown::slash_query(&before, before.len())
                .filter(|_| !after_marker)
                .map(|(typed, query)| {
                    (
                        line + typed.start..line + typed.end,
                        query.to_string(),
                        markdown::matching_commands(query),
                    )
                })
                .filter(|(_, _, items)| !items.is_empty())
        };
        let was_open = region.slash.is_some();
        region.slash = match (found, region.slash.take()) {
            // The same command, typed further or with the caret moved in
            // it: the same menu.
            (Some((range, query, items)), Some(mut menu)) if menu.typed.start == range.start => {
                if menu.query != query {
                    menu.query = query;
                    menu.items = items;
                    menu.selected = 0;
                    menu.scroll.set_offset(point(px(0.), px(0.)));
                }
                menu.typed = range;
                Some(menu)
            }
            (Some((range, query, items)), _) if typed => Some(SlashMenu {
                typed: range,
                query,
                items,
                selected: 0,
                scroll: ScrollHandle::new(),
            }),
            _ => None,
        };
        if was_open || region.slash.is_some() {
            cx.notify();
        }
    }

    /// Moves to the command above or below the one marked, and around from
    /// the last to the first. Answers whether there was a menu to move in.
    pub(super) fn move_in_slash_menu(&mut self, down: bool, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.slash_menu_mut() else {
            return false;
        };
        let count = menu.items.len().max(1);
        menu.selected = if down {
            (menu.selected + 1) % count
        } else {
            (menu.selected + count - 1) % count
        };
        // Into view, with the name of its group where it is the first of
        // one: by where it is, the names being rows the commands are not
        // counted among.
        let (top, room) = (menu.top_of(menu.selected), menu.scroll.bounds().size.height);
        let leads = menu.leads(menu.selected) && menu.named();
        let from = top - if leads { CAPTION } else { px(0.) };
        let scrolled = -menu.scroll.offset().y;
        if from < scrolled {
            menu.scroll.set_offset(point(px(0.), -from));
        } else if room > px(0.) && top + ROW > scrolled + room {
            menu.scroll.set_offset(point(px(0.), -(top + ROW - room)));
        }
        cx.notify();
        true
    }

    /// Marks the command the pointer is over.
    fn point_at_slash_command(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(menu) = self.slash_menu_mut()
            && menu.selected != ix
            && ix < menu.items.len()
        {
            menu.selected = ix;
            cx.notify();
        }
    }

    /// Puts the menu away. What was typed stays as it is. Answers whether
    /// there was a menu.
    pub(super) fn close_slash_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let closed = self
            .region
            .as_mut()
            .and_then(|region| region.slash.take())
            .is_some();
        if closed {
            cx.notify();
        }
        closed
    }

    /// Writes the command at `ix`, or the one marked, in place of what was
    /// typed, slash included, and puts the caret where the command wants
    /// it: between the fences of a code block, say. Answers whether there
    /// was a menu.
    pub(super) fn choose_slash_command(
        &mut self,
        ix: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(region) = self.region.as_mut() else {
            return false;
        };
        let Some(menu) = region.slash.take() else {
            return false;
        };
        let Some(command) = menu.items.get(ix.unwrap_or(menu.selected)).copied() else {
            return true;
        };
        let editor = region.editor.clone();
        let typed = menu.typed;
        // A table written where a block starts is a table at once, edited
        // cell by cell from its first heading, as one put in from the
        // Format menu is: written as its source, it was a block of pipes
        // and dashes to be read as one.
        let table_at = (markdown::Table::parse(command.text).is_some()
            && region.lead().is_empty()
            && region.table.is_none()
            && typed.start == 0)
            .then(|| region.text_start());
        editor.update(cx, |editor, cx| {
            if typed.end > editor.text().len() {
                return;
            }
            editor.set_selected_range(typed.clone(), cx);
            editor.replace(command.text, window, cx);
            let caret = typed.start + command.caret;
            editor.set_selected_range(caret..caret, cx);
            editor.focus(window, cx);
        });
        if let Some(at) = table_at {
            // Once the document has what was written: the editor's events
            // reach it after this.
            cx.defer_in(window, move |this, window, cx| {
                this.edit_at(
                    at,
                    Caret::Cell {
                        row: 0,
                        column: 0,
                        at: CellCaret::All,
                    },
                    window,
                    cx,
                );
            });
        }
        cx.notify();
        true
    }

    /// The menu, drawn over the page by the caret. `None` while it is shut.
    pub(super) fn render_slash_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let region = self.region.as_ref()?;
        region.slash.as_ref()?;
        Some(
            deferred(SlashPopup {
                editor: region.editor.downgrade(),
                live: cx.weak_entity(),
                content: None,
            })
            .with_priority(1),
        )
    }

    /// The menu itself, no higher than `max_height`.
    fn slash_card(&self, max_height: Pixels, live: &WeakEntity<Self>, cx: &App) -> AnyElement {
        let Some(menu) = self.slash_menu() else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let (marked, found) = (theme.accent, theme.primary);
        let mono = theme.mono_font_family.clone();
        let named = menu.named();
        // The part of a name that was typed is set in the color of what
        // is marked elsewhere. A command found by another of its names has
        // none of it.
        let query = menu.query.to_lowercase();
        let rows = menu.items.iter().enumerate().flat_map(|(ix, command)| {
            let selected = ix == menu.selected;
            let leads = menu.leads(ix);
            let highlights = (!query.is_empty())
                .then(|| command.label.find(query.as_str()))
                .flatten()
                .map(|at| {
                    (
                        at..at + query.len(),
                        HighlightStyle {
                            color: Some(found),
                            ..Default::default()
                        },
                    )
                });
            // The name of the group, over the first of its commands.
            let caption = (named && leads).then(|| {
                div()
                    .flex_none()
                    .h(CAPTION)
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(GROUPS[group(command)])
                    .into_any_element()
            });
            let row = div()
                .id(("slash-command", ix))
                .flex_none()
                .h(ROW)
                .px(px(8.))
                .gap(px(10.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .cursor_pointer()
                .when(!named && leads && ix > 0, |row| row.mt(GROUP_GAP))
                .when(selected, |row| row.bg(marked))
                .child(
                    Icon::new(icon(command))
                        .with_size(px(16.))
                        .text_color(tint(command, cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(StyledText::new(command.label).with_highlights(highlights)),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(mono.clone())
                        .text_size(px(11.5))
                        .text_color(muted.opacity(if selected { 0.95 } else { 0.7 }))
                        .child(command.hint),
                )
                .on_mouse_move({
                    let live = live.clone();
                    move |_, _, cx| {
                        _ = live.update(cx, |this, cx| this.point_at_slash_command(ix, cx));
                    }
                })
                // On the press, and the press goes no further: the caret
                // stays in the editor, which keeps the focus.
                .on_mouse_down(MouseButton::Left, {
                    let live = live.clone();
                    move |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        _ = live.update(cx, |this, cx| {
                            this.choose_slash_command(Some(ix), window, cx);
                        });
                    }
                })
                .into_any_element();
            caption.into_iter().chain([row])
        });
        // Where there is no room for all of them, the ones out of sight
        // are told of by the menu fading out toward them, not by a row
        // cut off at the edge.
        let hidden = menu.height() - max_height;
        let scrolled = -menu.scroll.offset().y;
        let ground = theme.popover;
        let fade = |down: bool| {
            let (from, to) = if down {
                (ground.opacity(0.), ground)
            } else {
                (ground, ground.opacity(0.))
            };
            div()
                .absolute()
                .left(PADDING)
                .right(PADDING)
                .h(FADE)
                .map(|fade| {
                    if down {
                        fade.bottom(PADDING)
                    } else {
                        fade.top(PADDING)
                    }
                })
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(from, 0.),
                    linear_color_stop(to, 1.),
                ))
        };
        // The menu is drawn from the page, whose text may be set larger or
        // further apart: the card sets its own.
        crate::ui::popup_card(cx)
            .id("slash-menu")
            .relative()
            .w(WIDTH)
            .max_h(max_height)
            .p(PADDING)
            .flex()
            .flex_col()
            .text_size(px(13.))
            .line_height(px(18.))
            .child(
                div()
                    .id("slash-commands")
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&menu.scroll)
                    .children(rows),
            )
            .when(hidden > px(1.) && scrolled > px(1.), |card| {
                card.child(fade(false))
            })
            .when(hidden > px(1.) && scrolled < hidden - px(1.), |card| {
                card.child(fade(true))
            })
            .into_any_element()
    }
}

/// The menu, placed by the caret of the block's editor.
///
/// Where the caret is this frame is known once the editor has laid itself
/// out, so the menu is built and placed while this is prepainted, which as
/// something deferred is after that: under the caret, or above it where
/// there is more room, and never out of the page.
struct SlashPopup {
    editor: WeakEntity<EditorState>,
    live: WeakEntity<LiveEditor>,
    content: Option<AnyElement>,
}

impl Element for SlashPopup {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        // It takes no room of the page: it is laid out when it is placed.
        (window.request_layout(Style::default(), [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let (Some(editor), Some(live)) = (self.editor.upgrade(), self.live.upgrade()) else {
            return;
        };
        let Some(caret) = editor
            .read(cx)
            .prepaint_caret_geometry()
            .map(|caret| caret.cursor_bounds())
        else {
            return;
        };
        let viewport = window.viewport_size();
        let (wanted, page) = {
            let live = live.read(cx);
            let Some(menu) = live.slash_menu() else {
                return;
            };
            (menu.height(), live.list.viewport_bounds())
        };
        // Within the page, not over the bars above and below it; the
        // window, where the page is not known or too low to hold it.
        let least = ROW * LEAST_ROWS + PADDING * 2.;
        let (highest, lowest) = if page.size.height >= least + WINDOW_MARGIN * 2. {
            (page.top().max(px(0.)), page.bottom().min(viewport.height))
        } else {
            (px(0.), viewport.height)
        };
        // Under the caret; above it where it does not fit under and there
        // is more room above.
        let below = lowest - caret.bottom() - CARET_GAP - WINDOW_MARGIN;
        let above = caret.top() - CARET_GAP - WINDOW_MARGIN - highest;
        let under = wanted <= below || below >= above;
        let room = if under { below } else { above };
        let mut content = live.read(cx).slash_card(room.max(least), &self.live, cx);
        let size = content.layout_as_root(
            Size {
                width: AvailableSpace::Definite(viewport.width),
                height: AvailableSpace::Definite(viewport.height),
            },
            window,
            cx,
        );
        let left = (caret.left() - px(8.))
            .min(viewport.width - size.width - WINDOW_MARGIN)
            .max(WINDOW_MARGIN);
        let top = if under {
            caret.bottom() + CARET_GAP
        } else {
            (caret.top() - CARET_GAP - size.height).max(highest + WINDOW_MARGIN)
        };
        let origin = point(left, top);
        content.prepaint_at(origin, window, cx);
        self.content = Some(content);

        // A press on the menu is not a press on the block under it; and
        // where it is, for whoever asks.
        let bounds = Bounds::new(origin, size);
        let live = live.read(cx);
        live.table_controls.borrow_mut().push(bounds);
        live.slash_bounds.set(Some(bounds));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(content) = self.content.as_mut() {
            content.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn every_command_has_a_picture_of_its_own_and_a_group() {
        let mut seen = std::collections::HashSet::new();
        for command in &markdown::SLASH_COMMANDS {
            let picture = icon(command);
            assert!(
                !matches!(picture, Lucide::Pilcrow),
                "{} has no picture",
                command.label
            );
            assert!(
                seen.insert(command.hint),
                "{} is told by a note another has",
                command.label
            );
            assert!(group(command) < GROUPS.len());
        }
        // The groups come one after another: no command stands among those
        // of another group. And each has commands.
        let groups: Vec<usize> = markdown::SLASH_COMMANDS.iter().map(group).collect();
        assert!(
            groups.windows(2).all(|pair| pair[0] <= pair[1]),
            "{groups:?}"
        );
        for at in 0..GROUPS.len() {
            assert!(groups.contains(&at), "{at}");
        }
        // What a document is made of comes first, in the order a page
        // usually has it.
        let labels: Vec<&str> = markdown::SLASH_COMMANDS
            .iter()
            .map(|command| command.label)
            .collect();
        assert_eq!(
            labels,
            [
                "一级标题",
                "二级标题",
                "三级标题",
                "有序列表",
                "无序列表",
                "代码块",
                "引用",
                "分隔线",
                "链接",
                "任务列表",
                "表格",
                "图片",
                "公式"
            ]
        );
    }

    #[test]
    fn the_rows_of_the_menu_are_where_its_height_says() {
        let all: Vec<&'static SlashCommand> = markdown::SLASH_COMMANDS.iter().collect();
        let menu = |query: &str, items: Vec<&'static SlashCommand>| SlashMenu {
            typed: 0..1,
            query: query.to_string(),
            items,
            selected: 0,
            scroll: ScrollHandle::new(),
        };
        // Named groups: a name over the first, another over the tenth.
        let named = menu("", all.clone());
        assert_eq!(named.top_of(0), CAPTION);
        assert_eq!(named.top_of(8), CAPTION + ROW * 8.);
        assert_eq!(named.top_of(9), CAPTION * 2. + ROW * 9.);
        assert_eq!(named.height(), CAPTION * 2. + ROW * 13. + PADDING * 2.);
        // What was typed for: no names, and room between the groups.
        let found = menu("x", all);
        assert_eq!(found.top_of(0), px(0.));
        assert_eq!(found.top_of(9), ROW * 9. + GROUP_GAP);
        assert_eq!(found.height(), ROW * 13. + GROUP_GAP + PADDING * 2.);
    }
}
