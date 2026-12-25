//! How the block being edited looks: the type its source is set in, so
//! that opening a block moves its text as little as can be, and what the
//! panel behind it is made of.

use super::*;

/// The star's glow and size at a moment of its twinkle, from 0 to 1: three
/// swells, each fainter than the one before, settling at rest.
pub(super) fn twinkle(moment: f32) -> f32 {
    let swell = (moment * 3. * std::f32::consts::PI).sin().powi(2);
    swell * (1. - moment * 0.6)
}

/// The colors of the rainbow panel, in the order they run along it.
pub(super) const RAINBOW: [u32; 6] = [0xff5f7a, 0xffa24d, 0xffd84d, 0x4fd18b, 0x4da3ff, 0xa97cff];

/// A rainbow as wide and as high as the panel it is put in, each color at
/// `strength`, from 0 to 1. A gradient runs between two colors, so the
/// rainbow is one stretch for every pair of neighbors, side by side.
pub fn rainbow(strength: f32) -> Div {
    let color = |ix: usize| Hsla::from(rgb(RAINBOW[ix])).opacity(strength);
    let last = RAINBOW.len() - 2;
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .children((0..=last).map(|ix| {
            div()
                .h_full()
                .flex_1()
                // The ends follow the panel's corners.
                .when(ix == 0, |this| this.rounded_tl(px(8.)).rounded_bl(px(8.)))
                .when(ix == last, |this| {
                    this.rounded_tr(px(8.)).rounded_br(px(8.))
                })
                .bg(linear_gradient(
                    90.,
                    linear_color_stop(color(ix), 0.),
                    linear_color_stop(color(ix + 1), 1.),
                ))
        }))
}

/// What the panel behind the block being edited is made of, under the wash
/// of its style if it has one.
pub(super) enum Panel {
    Color(Background),
    /// The softened wallpaper at this path, under a veil.
    Glass(Arc<std::path::Path>),
}

/// How the source of a block is set while it is edited, close to how the
/// block looks rendered so that opening it moves the text as little as
/// possible.
#[derive(Clone, Copy)]
pub(super) struct SourceStyle {
    pub(super) size: Pixels,
    pub(super) line_height: f32,
    pub(super) weight: FontWeight,
    pub(super) monospace: bool,
    /// Whether the editor highlights the syntax of Markdown itself, as it
    /// does for code. Anything else is set by what its inline elements
    /// are, see [`marks`]: the editor's own reading of the text would be
    /// of what it shows, which is not the source.
    pub(super) highlighted: bool,
    /// Whether the text is set in the quieter color, as the renderer sets
    /// a heading of the last level.
    pub(super) muted: bool,
    /// Space above and below the source.
    pub(super) padding: (Pixels, Pixels),
}

impl SourceStyle {
    /// The style for a region, which as an item of a list sits as close to
    /// its neighbours as the rendered item does.
    pub(super) fn of_region(region: &Region, options: PreviewOptions) -> Self {
        let font_size = options.font_size;
        let mut style = Self::of(region.kind, options);
        if region.tight.0 {
            style.padding.0 = font_size * ITEM_GAP;
        }
        if region.tight.1 {
            style.padding.1 = px(0.);
        }
        if region.table.is_none() && region.range.is_empty() {
            // On a blank line, between two blocks or two items of a list,
            // it is that line, and takes the room the line had: nothing
            // moves as the caret comes or goes.
            style.padding = (px(0.), px(0.));
        }
        style
    }

    /// The style for a cell of a table, whose header row is set in bold.
    pub(super) fn of_cell(header: bool, options: PreviewOptions) -> Self {
        Self {
            size: options.font_size,
            line_height: preview::line_height(options.spacing),
            weight: if header {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            },
            monospace: false,
            // The cell is sized by its text set plainly; the editor over
            // it has to wrap where that does.
            highlighted: false,
            muted: false,
            padding: (px(0.), px(0.)),
        }
    }

    pub(super) fn of(kind: SourceKind, options: PreviewOptions) -> Self {
        let font_size = options.font_size;
        // What sets a block apart from the next: the gap between
        // paragraphs, as the renderer leaves it under a block.
        let gap = font_size * preview::paragraph_gap(options.spacing);
        match kind {
            SourceKind::Heading(level) => {
                let (top, bottom) = preview::heading_padding(level, font_size);
                Self {
                    size: font_size * preview::heading_scale(level),
                    line_height: preview::HEADING_LINE_HEIGHT,
                    weight: FontWeight::SEMIBOLD,
                    monospace: false,
                    highlighted: false,
                    muted: level >= 6,
                    padding: (top, bottom.max(gap * 0.5)),
                }
            }
            SourceKind::Verbatim => Self {
                size: font_size * 0.86,
                line_height: 1.55,
                weight: FontWeight::NORMAL,
                monospace: true,
                highlighted: true,
                muted: false,
                padding: (px(0.), gap),
            },
            SourceKind::Prose => Self {
                size: font_size,
                line_height: preview::line_height(options.spacing),
                weight: FontWeight::NORMAL,
                monospace: false,
                highlighted: false,
                muted: false,
                padding: (px(0.), gap),
            },
        }
    }

    pub(super) fn font_family(&self, cx: &App) -> SharedString {
        if self.monospace {
            cx.theme().mono_font_family.clone()
        } else {
            preview::body_font_family(cx)
        }
    }
}
