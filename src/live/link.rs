//! The card of a link: where it leads, a press away, and how to get there
//! from the rendered text without it. It shows over a link the pointer
//! rests on, and over one the caret is in.
//!
//! A press on rendered text puts the caret there, links included, so that
//! a link can be written in like anything else; a command-click opens it.
//! Nothing on the page said so, and the user asked for a word about it,
//! first once a link was pressed, then already while the pointer is on it.

use std::{path::Path, time::Duration};

use gpui_kit::base::text::editor_host::{link_at_pointer, link_bounds_at_pointer};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::LiveEditor;
use crate::markdown::{self, LinkTarget, SourceKind};
use crate::{preview, ui};

/// How far the card stands off the link, or the line of the caret, its
/// arrow in between; and off the edge of the window.
const CARD_GAP: Pixels = px(9.);
const WINDOW_MARGIN: Pixels = px(8.);
/// The arrow on the card's edge that points at the link: how wide, how
/// tall, how far into the link its tip points, and how far from the
/// card's side it stands where the card is not pushed in by the window.
const ARROW_WIDTH: Pixels = px(14.);
const ARROW_HEIGHT: Pixels = px(7.);
const ARROW_INTO_LINK: Pixels = px(10.);
const ARROW_FROM_SIDE: Pixels = px(22.);
/// The widest the address is shown; a longer one is cut in the middle.
const ADDRESS_WIDTH: Pixels = px(320.);
/// The most characters of an address shown, the rest cut out of its middle.
const ADDRESS_CHARACTERS: usize = 48;

/// How long the pointer rests on a link before its card shows, and how
/// long the card stays once the pointer has left the link and it: long
/// enough to get from the one to the other.
const HOVER_DELAY: Duration = Duration::from_millis(400);
const HOVER_GRACE: Duration = Duration::from_millis(300);

/// A link the pointer is on, in the text that is drawn.
pub(super) struct HoveredLink {
    address: SharedString,
    /// Where it is drawn, on the line the pointer came onto it on: the card
    /// goes over that.
    drawn: Bounds<Pixels>,
    /// Where the list was scrolled to then: scrolled, the link is no
    /// longer where the card was put.
    scrolled_to: ListOffset,
    /// Whether the pointer has rested on it long enough for the card.
    shown: bool,
    /// Whether the pointer has gone off it and the card, which then goes
    /// unless it comes back.
    leaving: bool,
}

/// The key that, held, makes a press on a link open it.
#[cfg(target_os = "macos")]
const OPENING_KEY: &str = "⌘";
#[cfg(not(target_os = "macos"))]
const OPENING_KEY: &str = "Ctrl";

impl LiveEditor {
    /// Where the link the caret is in leads, while the block it is in is
    /// being written in: the caret alone, nothing selected, outside code.
    /// A link by a name leads where the definition of that name says.
    pub fn link_at_caret(&self, window: &Window, cx: &App) -> Option<SharedString> {
        let region = self.region.as_ref()?;
        if region.slash.is_some() || (region.kind == SourceKind::Verbatim && region.table.is_none())
        {
            return None;
        }
        let editor = region.editor.read(cx);
        if !editor.focus_handle(cx).is_focused(window) || !editor.selected_range().is_empty() {
            return None;
        }
        // In the source: a link the editor shows without its address is
        // a link all the same.
        let link = markdown::link_at(&region.written(cx).0, region.caret(cx))?;
        self.address_of(&link.leads_to)
    }

    /// Where a link leads: its address, or what the definition of the name
    /// it goes by says.
    fn address_of(&self, target: &LinkTarget) -> Option<SharedString> {
        match target {
            LinkTarget::Address(address) => Some(address.clone().into()),
            LinkTarget::Reference(name) => {
                let name = normalized_label(name);
                self.link_references
                    .iter()
                    .find(|(identifier, _)| normalized_label(identifier) == name)
                    .map(|(_, mark)| mark.url.clone())
            }
        }
    }

    /// Notes whether a press that is to open a block is on a link in it,
    /// as the text drawn under the pointer says.
    pub(super) fn note_pressed_link(&mut self, position: Point<Pixels>) {
        self.pressed_link = link_at_pointer(position);
    }

    /// Once a press on a link has opened its block and come up: puts the
    /// caret in that link, where the press left it outside of it.
    ///
    /// The press is repeated on the editor where it was made on the
    /// rendered text, and the two are not set alike to the last point: a
    /// span of code before the link on its line is narrower drawn than
    /// written in, and in a cell of a table the marks before the link
    /// push it to the right, so the caret may land short of it. A press on
    /// a link is for that link, and the card under it says how to open it.
    pub(super) fn enter_pressed_link(&mut self, cx: &mut Context<Self>) {
        let Some(address) = self.pressed_link.take() else {
            return;
        };
        let Some(region) = self.region.as_ref() else {
            return;
        };
        if !region.editor.read(cx).selected_range().is_empty() {
            // A drag that started on a link selected something.
            return;
        }
        // As the source has them: the editor may show the link without
        // its bracket and its address.
        let (text, caret) = (region.written(cx).0, region.caret(cx));
        let leads_there = |link: &markdown::LinkAt| {
            self.address_of(&link.leads_to).as_deref() == Some(address.as_ref())
        };
        if markdown::link_at(&text, caret).is_some_and(|link| leads_there(&link)) {
            return;
        }
        let links = markdown::links_in(&text);
        // The link that leads where the one pressed did; any, if what the
        // renderer made of its address is written otherwise here.
        let candidates: Vec<_> = if links.iter().any(leads_there) {
            links.into_iter().filter(|link| leads_there(link)).collect()
        } else {
            links
        };
        let distance = |link: &markdown::LinkAt| {
            if caret < link.range.start {
                link.range.start - caret
            } else {
                caret.saturating_sub(link.range.end)
            }
        };
        let Some(link) = candidates.into_iter().min_by_key(distance) else {
            return;
        };
        // Into its text, past the bracket it opens with.
        let opens_with_bracket = text[link.range.clone()].starts_with(['[', '<']);
        let into = link.range.start + usize::from(opens_with_bracket);
        // Where the editor has that place: its marks come out with any
        // others, once the press has settled.
        let into = region.shown_offset(into, cx);
        region
            .editor
            .update(cx, |editor, cx| editor.set_selected_range(into..into, cx));
        // It is the press that put the caret there.
        self.press_left_the_caret_here(cx);
        cx.notify();
    }

    /// Where the card was last drawn, while there is one.
    pub fn link_card_bounds(&self) -> Option<Bounds<Pixels>> {
        self.link_card_bounds.get()
    }

    /// Where the link the pointer rests on leads, once its card shows.
    pub fn hovered_link(&self) -> Option<SharedString> {
        self.hovered_link
            .as_ref()
            .filter(|link| link.shown)
            .map(|link| link.address.clone())
    }

    /// The card, drawn over the page: under the caret while the caret is in
    /// a link, or else under the pointer while it rests on one.
    pub(super) fn render_link_card(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        self.link_card_bounds.set(None);
        let base_dir = self.document.read(cx).base_dir().map(Path::to_path_buf);
        let (address, anchor) = match self.link_at_caret(window, cx) {
            Some(address) => {
                let editor = self.region.as_ref()?.editor.downgrade();
                (address, Anchor::Caret(editor))
            }
            None => {
                let scrolled_to = self.list.logical_scroll_top();
                if self
                    .hovered_link
                    .as_ref()
                    .is_some_and(|link| link.scrolled_to != scrolled_to)
                {
                    self.hovered_link = None;
                    self.hover_task = None;
                }
                let link = self.hovered_link.as_ref().filter(|link| link.shown)?;
                (link.address.clone(), Anchor::Link(link.drawn))
            }
        };
        // The pointer over the card is the card's, not the page's: it says
        // so itself when it comes and goes.
        let on_hover = matches!(anchor, Anchor::Link(_)).then(|| {
            let live = cx.weak_entity();
            Box::new(move |hovered: &bool, window: &mut Window, cx: &mut App| {
                _ = live.update(cx, |live, cx| {
                    if *hovered {
                        live.stay_on_hovered_link();
                    } else {
                        live.leave_hovered_link(window, cx);
                    }
                });
            }) as Box<dyn Fn(&bool, &mut Window, &mut App)>
        });
        Some(
            deferred(LinkCard {
                anchor,
                live: cx.weak_entity(),
                card: Some(link_card(address, base_dir, on_hover, cx)),
                content: None,
                arrow: None,
            })
            .with_priority(1),
        )
    }

    /// Follows the pointer onto links in the text that is drawn, and off
    /// them: the card of one shows once the pointer has rested on it, and
    /// goes a moment after the pointer has left it and the card.
    pub(super) fn on_pointer_move_for_links(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.pressed_button.is_some() {
            self.forget_hovered_link(cx);
            return;
        }
        let position = event.position;
        match link_bounds_at_pointer(position) {
            Some((address, drawn)) => {
                if let Some(link) = self
                    .hovered_link
                    .as_mut()
                    .filter(|link| link.address == address)
                {
                    if link.leaving {
                        // Back before the card went.
                        link.leaving = false;
                        self.hover_task = None;
                    }
                    return;
                }
                let was_shown = self.hovered_link.as_ref().is_some_and(|link| link.shown);
                self.hovered_link = Some(HoveredLink {
                    address: address.clone(),
                    drawn,
                    scrolled_to: self.list.logical_scroll_top(),
                    shown: false,
                    leaving: false,
                });
                self.hover_task = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(HOVER_DELAY).await;
                    _ = this.update_in(cx, |this, window, cx| {
                        let still_on_it =
                            link_at_pointer(window.mouse_position()).as_ref() == Some(&address);
                        if let Some(link) = this.hovered_link.as_mut().filter(|_| still_on_it) {
                            link.shown = true;
                            cx.notify();
                        }
                    });
                }));
                if was_shown {
                    cx.notify();
                }
            }
            None => {
                let Some(link) = self.hovered_link.as_mut() else {
                    return;
                };
                if !link.shown {
                    self.hovered_link = None;
                    self.hover_task = None;
                    return;
                }
                if self.on_link_card(position) {
                    self.stay_on_hovered_link();
                } else {
                    self.leave_hovered_link(window, cx);
                }
            }
        }
    }

    /// The pointer is on the link or its card again: the card stays.
    fn stay_on_hovered_link(&mut self) {
        if let Some(link) = self.hovered_link.as_mut().filter(|link| link.leaving) {
            link.leaving = false;
            self.hover_task = None;
        }
    }

    /// The pointer has gone off the link and its card: the card goes in a
    /// moment, unless the pointer is back on either by then.
    fn leave_hovered_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = self
            .hovered_link
            .as_mut()
            .filter(|link| link.shown && !link.leaving)
        else {
            return;
        };
        link.leaving = true;
        let address = link.address.clone();
        self.hover_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(HOVER_GRACE).await;
            _ = this.update_in(cx, |this, window, cx| {
                let pointer = window.mouse_position();
                let back = this.on_link_card(pointer)
                    || link_at_pointer(pointer).as_ref() == Some(&address);
                if back {
                    this.stay_on_hovered_link();
                } else if this.hovered_link.as_ref().is_some_and(|link| link.leaving) {
                    this.forget_hovered_link(cx);
                }
            });
        }));
    }

    /// Puts away the card of a link under the pointer: on a press anywhere
    /// but on the card, or a drag.
    pub(super) fn forget_hovered_link(&mut self, cx: &mut Context<Self>) {
        self.hover_task = None;
        if self.hovered_link.take().is_some_and(|link| link.shown) {
            cx.notify();
        }
    }

    /// Whether `position` is on the card of a link.
    pub(super) fn on_link_card(&self, position: Point<Pixels>) -> bool {
        self.link_card_bounds
            .get()
            .is_some_and(|card| card.contains(&position))
    }
}

/// What a card is placed by: the caret of the block being written in, or
/// a link in the text that is drawn, where the pointer is on it.
enum Anchor {
    Caret(WeakEntity<gpui_kit::component::input::EditorState>),
    Link(Bounds<Pixels>),
}

/// Opens where a link leads: a file from where the document is, with what
/// the system opens such files with, as it would not know where
/// "report.pdf" is; anything else in the browser.
pub(super) fn open_link(address: &str, base_dir: Option<&Path>, cx: &mut App) {
    match preview::local_path(address, base_dir) {
        Some(file) => cx.open_with_system(&file),
        None => cx.open_url(address),
    }
}

/// A name of a definition as Markdown compares it: case and runs of
/// whitespace do not count.
fn normalized_label(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// An address as it is shown: without its scheme, and cut in the middle
/// where it is long.
fn shown_address(address: &str) -> String {
    let bare = ["https://", "http://", "mailto:"]
        .iter()
        .find_map(|scheme| address.strip_prefix(scheme))
        .unwrap_or(address);
    let characters: Vec<char> = bare.chars().collect();
    if characters.len() <= ADDRESS_CHARACTERS {
        return bare.to_string();
    }
    let half = ADDRESS_CHARACTERS / 2;
    let head: String = characters[..half].iter().collect();
    let tail: String = characters[characters.len() - half + 1..].iter().collect();
    format!("{head}…{tail}")
}

/// What the card holds: the address, which opens where it leads, and the
/// way to do that without the card.
fn link_card(
    address: SharedString,
    base_dir: Option<std::path::PathBuf>,
    on_hover: Option<Box<dyn Fn(&bool, &mut Window, &mut App)>>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (link, muted, hover) = (theme.link, theme.muted_foreground, theme.secondary);
    let shown = shown_address(&address);
    ui::popup_card(cx)
        .id("link-card")
        .when_some(on_hover, |card, on_hover| card.on_hover(on_hover))
        .flex()
        .items_center()
        // Low, so as to cover as little as it can of the line over the
        // link: about a line of text high.
        .gap(px(10.))
        .p(px(3.))
        .pr(px(10.))
        .text_size(px(12.5))
        .line_height(px(18.))
        .child(
            div()
                .id("link-card-open")
                .flex()
                .items_center()
                .gap(px(6.))
                .max_w(ADDRESS_WIDTH)
                .px(px(7.))
                .py(px(1.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_color(link)
                .hover(|this| this.bg(hover))
                .child(Icon::new(IconName::ExternalLink).xsmall().flex_none())
                .child(div().min_w_0().truncate().child(shown))
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    // The block keeps its caret and its focus.
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(move |_, _, cx| open_link(&address, base_dir.as_deref(), cx)),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(11.5))
                .text_color(muted)
                .child(format!("{OPENING_KEY} 点击链接可直接打开")),
        )
        .into_any_element()
}

/// The card, placed over the link, or over the line of the caret of the
/// block's editor, its start by the link's or the caret; under them where
/// there is no room over them. As with the menu of slash commands, where
/// the caret is this frame is known once the editor has been laid out,
/// which as something deferred this is after.
struct LinkCard {
    anchor: Anchor,
    live: WeakEntity<LiveEditor>,
    card: Option<AnyElement>,
    content: Option<AnyElement>,
    /// The arrow, as the corners of a triangle: two on the card's edge and
    /// the tip toward the link.
    arrow: Option<[Point<Pixels>; 3]>,
}

impl Element for LinkCard {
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
        let (Some(live), Some(mut card)) = (self.live.upgrade(), self.card.take()) else {
            return;
        };
        // What the card goes over: the line of the caret, or the link.
        let over = match &self.anchor {
            Anchor::Caret(editor) => {
                let Some(caret) = editor
                    .upgrade()
                    .and_then(|editor| editor.read(cx).prepaint_caret_geometry())
                    .map(|caret| caret.cursor_bounds())
                else {
                    return;
                };
                caret
            }
            Anchor::Link(drawn) => *drawn,
        };
        let viewport = window.viewport_size();
        let page = live.read(cx).list.viewport_bounds();
        let size = card.layout_as_root(
            Size {
                width: AvailableSpace::MinContent,
                height: AvailableSpace::MinContent,
            },
            window,
            cx,
        );
        // The arrow points a little into the start of the link, and the
        // card stands with it near its own start; pushed in by the window,
        // the card moves and the arrow stays on the link.
        let tip_x = match self.anchor {
            Anchor::Caret(_) => over.left(),
            Anchor::Link(_) => (over.left() + ARROW_INTO_LINK).min(over.right()),
        };
        let left = (tip_x - ARROW_FROM_SIDE)
            .min(viewport.width - size.width - WINDOW_MARGIN)
            .max(WINDOW_MARGIN);
        // Over all of the link, where there is room for it on the page;
        // under all of it where there is not.
        let highest = page.top().max(px(0.));
        let fits_over = over.top() - CARD_GAP - size.height >= highest + WINDOW_MARGIN;
        let top = if fits_over {
            over.top() - CARD_GAP - size.height
        } else {
            over.bottom() + CARD_GAP
        };
        let origin = point(left, top);
        card.prepaint_at(origin, window, cx);
        self.content = Some(card);

        let half = ARROW_WIDTH / 2.;
        let x = tip_x.clamp(left + px(12.) + half, left + size.width - px(12.) - half);
        // A pixel into the card, so that no seam shows between the two.
        self.arrow = Some(if fits_over {
            let edge = top + size.height - px(1.);
            [
                point(x - half, edge),
                point(x + half, edge),
                point(x, edge + px(1.) + ARROW_HEIGHT),
            ]
        } else {
            let edge = top + px(1.);
            [
                point(x - half, edge),
                point(x + half, edge),
                point(x, edge - px(1.) - ARROW_HEIGHT),
            ]
        });

        // A press on the card is not a press on the block under it.
        let bounds = Bounds::new(origin, size);
        let live = live.read(cx);
        live.table_controls.borrow_mut().push(bounds);
        live.link_card_bounds.set(Some(bounds));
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
        if let Some([first, second, tip]) = self.arrow {
            let mut arrow = PathBuilder::fill();
            arrow.move_to(first);
            arrow.line_to(second);
            arrow.line_to(tip);
            arrow.close();
            if let Ok(arrow) = arrow.build() {
                window.paint_path(arrow, cx.theme().popover);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn an_address_is_shown_without_its_scheme_and_cut_in_the_middle() {
        assert_eq!(shown_address("https://example.com/a"), "example.com/a");
        assert_eq!(shown_address("mailto:a@b.cn"), "a@b.cn");
        assert_eq!(shown_address("notes/计划.md"), "notes/计划.md");
        let long = format!("https://example.com/{}", "长".repeat(80));
        let shown = shown_address(&long);
        assert_eq!(shown.chars().count(), ADDRESS_CHARACTERS);
        assert!(shown.starts_with("example.com/") && shown.contains('…'));
    }

    #[test]
    fn names_of_definitions_compare_without_case_or_extra_spaces() {
        assert_eq!(normalized_label("My  Site"), normalized_label("my site"));
    }
}
