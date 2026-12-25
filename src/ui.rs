//! Small things that are drawn the same wherever they are.
//!
//! Each was written out where it was first wanted, and then again where it
//! was wanted next: the button a row shows under the pointer four times
//! over, the surface of a menu three. Here they are once, so that the
//! places that use them say what is theirs and no more.

use std::{cell::Cell, rc::Rc};

use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    notification::{Notification, NotificationType},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};

/// How much of what a [`notice`] says is shown before it is opened: two
/// lines of the narrow card, by the width of a character of Chinese.
const NOTICE_SHOWN: usize = 44;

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

/// The button a [`notice`] has, made again each time it is drawn.
pub type NoticeButton = Rc<dyn Fn() -> Button>;

/// A notification of one height, however much there is to say: at most two
/// lines of `headline`, then a row with what opens the rest (`details`,
/// and the headline in full) and `button`. A long notice had the button
/// beside it, its words in a narrow column under one another.
pub fn notice(
    kind: NotificationType,
    headline: impl Into<SharedString>,
    details: Vec<String>,
    button: Option<NoticeButton>,
) -> Notification {
    let headline: SharedString = headline.into();
    let details: Rc<[SharedString]> = details.into_iter().map(SharedString::from).collect();
    let more = !details.is_empty() || shown_width(&headline) > NOTICE_SHOWN;
    let open = Rc::new(Cell::new(false));
    Notification::new()
        .with_type(kind)
        .content(move |_, _, cx| {
            let opened = open.get();
            let muted = cx.theme().muted_foreground;
            let toggle = more.then(|| {
                let open = open.clone();
                let label: SharedString = match (opened, details.len()) {
                    (true, _) => "收起".into(),
                    (false, 0) => "展开".into(),
                    (false, n) => format!("还有 {n} 条说明").into(),
                };
                Button::new("notice-more")
                    .ghost()
                    .xsmall()
                    .label(label)
                    .icon(if opened {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        open.set(!open.get());
                        cx.notify();
                    }))
            });
            v_flex()
                .gap_1p5()
                .child(
                    div()
                        .text_sm()
                        .when(!opened, |this| this.line_clamp(2))
                        .child(headline.clone()),
                )
                .when(opened && !details.is_empty(), |this| {
                    this.child(
                        v_flex()
                            .id("notice-details")
                            .test_support()
                            .gap_1()
                            .children(
                                details.iter().map(|line| {
                                    div().text_sm().text_color(muted).child(line.clone())
                                }),
                            ),
                    )
                })
                .when(toggle.is_some() || button.is_some(), |this| {
                    this.child(
                        h_flex()
                            .pt_0p5()
                            .gap_2()
                            .justify_between()
                            // The toggle sits under the words, where the eye
                            // leaves them, a little out to line up its text.
                            .child(div().ml(px(-6.)).children(toggle))
                            .children(button.as_ref().map(|button| button())),
                    )
                })
                .into_any_element()
        })
}

/// How wide `text` is, in characters of Chinese: one of ASCII is half.
fn shown_width(text: &str) -> usize {
    let halves: usize = text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
    halves.div_ceil(2)
}
