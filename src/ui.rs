//! Small things that are drawn the same wherever they are.
//!
//! Each was written out where it was first wanted, and then again where it
//! was wanted next: the button a row shows under the pointer four times
//! over, the surface of a menu three. Here they are once, so that the
//! places that use them say what is theirs and no more.

use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use gpui_kit::*;

/// The surface of what is laid over the page for a moment: a menu, the bar
/// of a search. Set off by its tone and its shadow, with no line around
/// it; and what lies under it is not what a press on it is for.
///
/// What it holds is set in the window's own type, whatever the page is set
/// in: it may be drawn from inside a heading, or a page in another family.
pub fn popup_card(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .rounded(px(10.))
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .font_family(theme.font_family.clone())
        .font_weight(FontWeight::NORMAL)
        .shadow_lg()
        .cursor_default()
        .occlude()
}

/// The button that closes or removes what a row stands for. It is out of
/// sight until the pointer is over the row, which has to be the `group` of
/// that name: a column of them down a list would be most of what is seen.
pub fn row_close(id: impl Into<ElementId>, group: &'static str, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    div()
        .id(id)
        .size_5()
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme.radius)
        .invisible()
        .group_hover(group, |style| style.visible())
        .hover(|style| style.bg(theme.secondary_active))
        .child(Icon::new(IconName::Close).xsmall())
}

/// The mark of changes not saved, where the button of [`row_close`] comes
/// when the pointer is over the row: it gives way to the button.
pub fn unsaved_dot(group: &'static str, cx: &App) -> Div {
    div()
        .size_1p5()
        .rounded_full()
        .bg(cx.theme().muted_foreground)
        .group_hover(group, |style| style.invisible())
}
