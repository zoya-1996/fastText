//! Typography of the rendered preview.

use gpui_kit::base::TextViewStyle;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;

use crate::settings::{BodyFont, LineSpacing, PageWidth};

/// Line height of body text, relative to its size, as the app comes.
pub const BODY_LINE_HEIGHT: f32 = 1.7;

/// Line height of body text set `spacing` apart, relative to its size.
pub fn line_height(spacing: LineSpacing) -> f32 {
    match spacing {
        LineSpacing::Compact => 1.5,
        LineSpacing::Regular => BODY_LINE_HEIGHT,
        LineSpacing::Loose => 1.9,
    }
}

/// The gap between two paragraphs set `spacing` apart, relative to the
/// size of their text.
pub fn paragraph_gap(spacing: LineSpacing) -> f32 {
    match spacing {
        LineSpacing::Compact => 0.7,
        LineSpacing::Regular => 1.,
        LineSpacing::Loose => 1.3,
    }
}

/// The family the text of documents is set in, where it is not the
/// window's own. One for the whole app, as the theme is: every view of
/// every document is set in it.
struct BodyFontFamily(Option<SharedString>);

impl Global for BodyFontFamily {}

/// The families with serifs looked for, the first the system has being the
/// one used: what macOS, Windows and Linux come with for Chinese text, and
/// then for any text.
const SERIF_FAMILIES: &[&str] = &[
    "Songti SC",
    "STSong",
    "Source Han Serif SC",
    "Noto Serif CJK SC",
    "SimSun",
    "Georgia",
    "Times New Roman",
];

/// Sets the family the text of documents is set in from now on, and says
/// which it is: `None` for the window's own, which is also what a family
/// the system does not have comes to.
pub fn set_body_font(font: BodyFont, named: &str, cx: &mut App) -> Option<SharedString> {
    // The system is asked for its families only when one of them is
    // wanted: as the app comes, starting it does not wait for the list.
    let family = match font {
        BodyFont::Default => None,
        BodyFont::Serif => {
            let installed = cx.text_system().all_font_names();
            SERIF_FAMILIES
                .iter()
                .copied()
                .find(|family| installed.iter().any(|name| name == family))
        }
        BodyFont::Custom => {
            let named = named.trim();
            let installed = cx.text_system().all_font_names();
            Some(named).filter(|family| installed.iter().any(|name| name == family))
        }
    }
    .map(|family| SharedString::from(family.to_string()));
    cx.set_global(BodyFontFamily(family.clone()));
    family
}

/// The family the text of documents is set in.
pub fn body_font_family(cx: &App) -> SharedString {
    cx.try_global::<BodyFontFamily>()
        .and_then(|family| family.0.clone())
        .unwrap_or_else(|| cx.theme().font_family.clone())
}

/// The widest a line of body text may run before the page stops growing:
/// about 45 Chinese characters, or 90 Latin ones, at the default size.
pub const READING_WIDTH: Pixels = px(720.);

/// The space between the top of the pane and where the page scrolls under
/// it. It stays empty while scrolling, so it is kept small; the space above
/// a title comes from the heading itself.
pub const PAGE_TOP: Pixels = px(12.);

/// The least space between the page and the edge of its pane.
const MIN_PAGE_MARGIN: Pixels = px(28.);

/// How wide a page set to `width` may grow, or `None` for as wide as its
/// pane.
pub fn reading_width(width: PageWidth) -> Option<Pixels> {
    match width {
        PageWidth::Narrow => Some(px(600.)),
        PageWidth::Medium => Some(READING_WIDTH),
        PageWidth::Wide => Some(px(900.)),
        PageWidth::Full => None,
    }
}

/// The space to leave on either side of the page in a pane `pane_width`
/// wide: enough to center a page as wide as `width` lets it grow.
pub fn page_margin(pane_width: Pixels, width: PageWidth) -> Pixels {
    match reading_width(width) {
        Some(width) => ((pane_width - width) / 2.).max(MIN_PAGE_MARGIN),
        None => MIN_PAGE_MARGIN,
    }
}

/// Builds the preview style for body text of `font_size` from the active theme.
pub fn text_view_style(font_size: Pixels, cx: &App) -> TextViewStyle {
    text_view_style_over(font_size, cx.theme().secondary, cx)
}

/// The same style for the text of a document, whose paragraphs are set
/// `spacing` apart.
pub fn text_view_style_spaced(font_size: Pixels, spacing: LineSpacing, cx: &App) -> TextViewStyle {
    text_view_style(font_size, cx)
        .with_paragraph_gap(rems(f32::from(font_size) * paragraph_gap(spacing) / 16.))
}

/// The style of the blocks of a document drawn by a view that writes in
/// them where they stand: [`text_view_style_spaced`], with code in a line
/// set as the editor that takes a block's place sets it.
///
/// That editor has one family and one size for all it holds, and no room to
/// leave beside a run of it: code in it is the text of the block, shaded.
/// Drawn in the monospaced family, smaller and with room at either end, a
/// span of Latin code came out a fifth wider than it is written, so a line
/// that ends near it broke elsewhere: a block was a line higher shut than
/// open, and the page moved by a line at each press on it. Here the code is
/// drawn in the family and at the size the editor has it in, without room
/// beside it, and stands where it is written.
///
/// `size` is the size of the text the code is among: that of the body, or
/// of a heading (`heading_scale`), whose code is as large as the heading.
pub fn written_view_style(
    size: Pixels,
    font_size: Pixels,
    spacing: LineSpacing,
    cx: &App,
) -> TextViewStyle {
    let style = text_view_style_spaced(font_size, spacing, cx);
    let mut code = style
        .inline_code_style()
        .clone()
        .font_family(body_font_family(cx))
        .text_size(size)
        .px(px(0.));
    // No room above and below either: it would be added to the line the
    // code is on, which is as high in the editor as any other.
    code.padding.top = None;
    code.padding.bottom = None;
    // Code of the size of the text and with no room about it is no box to
    // the renderer but a part of its line, shaded: with the shade the
    // editor has behind code.
    style
        .with_inline_code(HighlightStyle {
            background_color: Some(written_code_shade(cx)),
            ..Default::default()
        })
        .with_inline_code_style(code)
}

/// What is behind code in a line of a block that is written in where it
/// stands, drawn and being written alike: a little of the text's own
/// color, which shows over whatever the block lies on.
pub fn written_code_shade(cx: &App) -> Hsla {
    cx.theme().foreground.opacity(0.07)
}

/// The same style for text that is not on the page: `well` is the color
/// code is set off with, which has to differ from what the text lies on.
pub fn text_view_style_over(font_size: Pixels, well: Hsla, cx: &App) -> TextViewStyle {
    let theme = cx.theme();
    let border = theme.border;
    let radius = px(8.);

    // A code block is set off by its background alone. The renderer outlines
    // it; the outline keeps its width, so nothing moves, and loses its color.
    let code_block = StyleRefinement::default()
        .rounded(radius)
        .border_color(transparent_black())
        .bg(well)
        .font_family(theme.mono_font_family.clone())
        .text_size(font_size * 0.86)
        .line_height(relative(1.55));

    let mut table = StyleRefinement::default().rounded(radius);
    // Wide tables scroll sideways instead of squeezing their columns.
    table.overflow.x = Some(Overflow::Scroll);
    let table_head = StyleRefinement::default()
        .bg(theme.secondary)
        .font_weight(FontWeight::SEMIBOLD);

    let inline_code = StyleRefinement::default()
        .font_family(theme.mono_font_family.clone())
        .text_size(font_size * 0.86)
        .bg(well)
        .rounded(px(4.))
        .px(px(5.))
        .py(px(1.5));

    let blockquote = StyleRefinement::default()
        .border_l_4()
        .border_color(border)
        .pl(font_size)
        .text_color(theme.muted_foreground);

    TextViewStyle::default()
        .with_foreground(theme.foreground)
        .with_muted_foreground(theme.muted_foreground)
        .with_link(theme.link)
        .with_selection(theme.selection)
        .with_code_background(well)
        .with_border(border)
        .with_paragraph_gap(rems(f32::from(font_size) / 16.))
        .with_heading(move |level| heading_style(level, font_size))
        .with_code_block(code_block)
        .with_table(table)
        .with_table_head(table_head)
        .with_table_row_hover(theme.table_hover)
        .with_inline_code_style(inline_code)
        .with_blockquote_style(blockquote)
        .with_dark(theme.is_dark())
}

/// Heading sizes follow the scale GitHub renders READMEs with. Sections are
/// told apart by the space above a heading and by its size, not by rules.
///
/// The space is padding: each block is a row of the preview's list, which
/// measures a row without its margins, so space can only be reserved inside
/// a block.
fn heading_style(level: u8, font_size: Pixels) -> StyleRefinement {
    let size = font_size * heading_scale(level);
    let (top, bottom) = heading_padding(level, font_size);
    StyleRefinement::default()
        .text_size(size)
        .font_weight(FontWeight::SEMIBOLD)
        .line_height((size * HEADING_LINE_HEIGHT).round())
        .pt(top)
        .pb(bottom)
}

/// Line height of headings, relative to their size.
pub const HEADING_LINE_HEIGHT: f32 = 1.3;

/// Size of a heading relative to body text.
pub fn heading_scale(level: u8) -> f32 {
    match level {
        1 => 2.0,
        2 => 1.5,
        3 => 1.25,
        4 => 1.0,
        5 => 0.875,
        _ => 0.85,
    }
}

/// Space inside a heading's block, above and below its text.
pub fn heading_padding(level: u8, font_size: Pixels) -> (Pixels, Pixels) {
    let size = font_size * heading_scale(level);
    match level {
        1 => (font_size, size * 0.4),
        // A second-level heading opens a section.
        2 => (font_size * 1.5, size * 0.4),
        _ => (font_size * 0.6, font_size * 0.5),
    }
}
