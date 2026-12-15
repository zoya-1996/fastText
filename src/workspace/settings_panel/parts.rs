//! What the pages of settings are built of: a group with its heading, the
//! card of a group, a row of it with what the setting is called, and the
//! controls that are drawn the same on every page.

use super::*;

impl Workspace {
    /// A card of settings: a shade off the page, its rows set apart by the
    /// space between them alone.
    pub(super) fn card(&self, cx: &App) -> Div {
        let theme = cx.theme();
        v_flex()
            .px_5()
            .py_1()
            .rounded(theme.radius + px(6.))
            .bg(self.chrome_surface(theme.secondary, cx))
    }
}

/// The well a few choices of which one holds sit in: a shade under the
/// card, so that the one chosen can stand out of it.
pub(super) fn choices(cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .flex_shrink_0()
        .gap_0p5()
        .p(px(3.))
        .rounded(theme.radius + px(3.))
        .bg(well_color(cx))
}

/// One of the choices in such a well. The one chosen is raised out of it,
/// in the color the fields and keys of the settings have; the others are
/// words in the well, a little fainter, until the pointer is over them.
pub(super) fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    chosen: bool,
    cx: &App,
) -> Button {
    let theme = cx.theme();
    let raised = raised_color(cx);
    let look = ButtonCustomVariant::new(cx)
        .foreground(if chosen {
            theme.foreground
        } else {
            theme.foreground.opacity(0.68)
        })
        .hover(if chosen {
            raised
        } else {
            theme.foreground.opacity(0.06)
        })
        .active(raised)
        .shadow(chosen);
    Button::new(id)
        .custom(look)
        .small()
        .label(label)
        .selected(chosen)
}

/// A button of the settings that is not the one to press first: raised off
/// its card in the color of the fields, with no line around it. The line
/// the kit draws around its plain button is the only one the page would
/// have.
pub(super) fn soft(button: Button, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex_shrink_0()
        .rounded(theme.radius)
        .bg(raised_color(cx))
        .child(button.ghost())
}

/// The color of what stands out of a card: a button, a number to be set,
/// the choice made in a well. On the light page that is the white the
/// fields have; on the dark one fields are sunk, and this is raised.
pub(super) fn raised_color(cx: &App) -> Hsla {
    let theme = cx.theme();
    if theme.is_dark() {
        // Lighter than the card, as the page is darker than it.
        theme.foreground.opacity(0.11)
    } else {
        theme.background
    }
}

/// The color of a well sunk into a card.
fn well_color(cx: &App) -> Hsla {
    let theme = cx.theme();
    if theme.is_dark() {
        theme.background.opacity(0.7)
    } else {
        theme.foreground.opacity(0.065)
    }
}

/// The groups of a page, one under another.
pub(super) fn groups() -> Div {
    v_flex().gap_8()
}

/// A group of settings: a card, under a name if it needs one.
pub(super) fn group(heading: Option<&'static str>, card: Div, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    v_flex()
        .gap_2()
        .when_some(heading, |this, heading| {
            this.child(
                div()
                    .px_1()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(heading),
            )
        })
        .child(card)
}

/// A group whose name has something at the other end of its line: how the
/// group stands, or what can be done with all of it.
pub(super) fn headed_group(
    heading: &'static str,
    trailing: AnyElement,
    card: Div,
    cx: &App,
) -> Div {
    let muted = cx.theme().muted_foreground;
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .px_1()
                .min_h_5()
                .justify_between()
                .text_xs()
                .text_color(muted)
                .child(div().font_weight(FontWeight::MEDIUM).child(heading))
                .child(trailing),
        )
        .child(card)
}

/// One setting: what it is, with a line about it if there is one, and room
/// at the end for its control.
///
/// Rows are set apart by the space between them alone, like everything else
/// in the window.
pub(super) fn row(title: &'static str, about: Option<&'static str>, cx: &App) -> Div {
    described_row(title, about.map(SharedString::from), cx)
}

/// A setting whose line about it is made up as the window is drawn.
pub(super) fn described_row(title: &'static str, about: Option<SharedString>, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .min_h(ROW_HEIGHT)
        .py_2()
        .gap_4()
        .justify_between()
        .child(
            v_flex()
                .flex_1()
                .min_w(NAME_MIN_WIDTH)
                .gap_0p5()
                .child(title)
                .when_some(about, |this, about| {
                    this.child(div().text_xs().text_color(muted).child(about))
                }),
        )
}

/// A field to type into, called `id`: a well in the page's color in its
/// card, and not an outlined box. It is as wide as what it is put in.
pub(super) fn field(id: &'static str, input: Input, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .id(id)
        .test_support()
        .w_full()
        .rounded(theme.radius + px(2.))
        .bg(theme.background)
        .child(input.appearance(false).bordered(false))
}

/// A line of a form: its name in a column of its own down the left, so that
/// what the lines hold begins at one edge. The name is level with the first
/// `height` of what follows it, which may run on under that.
pub(super) fn form_line(name: &'static str, height: Pixels, cx: &App) -> Div {
    h_flex().items_start().gap_3().child(
        h_flex()
            .flex_shrink_0()
            .w(FORM_NAME_WIDTH)
            .h(height)
            .text_color(cx.theme().muted_foreground)
            .child(name),
    )
}

/// A line about what is over it: small, and set back.
pub(super) fn about(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}
