//! The rendered view of a document.

mod alerts;
mod footnotes;
mod images;
mod math;
mod spacer;
mod style;

use std::{path::Path, sync::Arc};

use gpui_kit::base::{TextView, text::editor_host::RenderContext};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    clipboard::Clipboard,
    text::{FrontmatterPlugin, MarkdownExtensions, MarkdownPlugin},
};
use gpui_kit::*;

use crate::document::Document;

pub use images::{Images, document_images, embedded_images, local_path};
pub(crate) use images::{percent_decode, percent_encode};
pub use style::{
    BODY_LINE_HEIGHT, HEADING_LINE_HEIGHT, PAGE_TOP, READING_WIDTH, body_font_family,
    heading_padding, heading_scale, line_height, page_margin, paragraph_gap, set_body_font,
    text_view_style, text_view_style_over, text_view_style_spaced, written_code_shade,
    written_view_style,
};

/// How a preview is drawn, beyond the document it shows.
#[derive(Debug, Clone, Copy)]
pub struct PreviewOptions {
    /// Size of body text.
    pub font_size: Pixels,
    /// Space on either side of the page.
    pub margin: Pixels,
    /// Whether `http(s)` images are fetched.
    pub remote_images: bool,
    /// How far apart lines and paragraphs are set.
    pub spacing: crate::settings::LineSpacing,
}

/// The Markdown the preview understands beyond CommonMark and GFM:
/// frontmatter, alerts, math and footnotes. Footnotes are drawn as views of
/// their own and get their pictures from `images`, as the view around them
/// is to.
pub fn markdown_extensions(images: Images) -> MarkdownExtensions {
    alerts::register(MarkdownExtensions::default().frontmatter())
        .plugin(FrontmatterPlugin::new())
        .plugin(math::BlockMath)
        .plugin(math::InlineMath)
        .plugin(footnotes::FootnoteReference)
        .plugin(footnotes::FootnoteDefinition { images })
}

/// What the preview of a document is parsed and drawn with: the extensions
/// above, and the blank lines left on purpose drawn a line high. The live
/// view leaves the room for those itself.
///
/// The document hands these to its preview before its text (with pictures
/// and spacing of its own, which the parse does not go by), so that the
/// text is parsed once, with them; see `Document::new`.
pub fn preview_extensions(
    images: Images,
    spacing: crate::settings::LineSpacing,
) -> MarkdownExtensions {
    markdown_extensions(images).plugin(spacer::BlankLine { spacing })
}

/// What rendering single blocks of a document takes, for a view that lays
/// the blocks out itself. They come out as they do in the preview, but for
/// code in a line, which is set as it is written; see
/// [`written_view_style`].
pub fn block_render_context(
    base_dir: Option<&Path>,
    options: PreviewOptions,
    cx: &App,
) -> RenderContext {
    let images = document_images(base_dir, options.remote_images);
    RenderContext::from_app(cx)
        .with_style(written_view_style(
            options.font_size,
            options.font_size,
            options.spacing,
            cx,
        ))
        .with_markdown_extensions(Arc::new(markdown_extensions(images.clone())))
        .with_body_font_size(options.font_size)
        .with_image_source(move |uri| images(uri))
}

/// `context` for a heading of `level`: code in it is as large as the
/// heading, as it is in the editor the heading is written in.
pub fn heading_render_context(
    context: &RenderContext,
    level: u8,
    options: PreviewOptions,
    cx: &App,
) -> RenderContext {
    context.clone().with_style(written_view_style(
        options.font_size * heading_scale(level),
        options.font_size,
        options.spacing,
        cx,
    ))
}

/// What rendering the one item of a list that is being written in takes.
/// The item is drawn as any other, marker and all, and `text` draws what
/// stands where its text would be set: the view that lays the blocks out
/// puts the editor there, and so has its text where the rendered text was.
pub fn item_render_context(
    options: PreviewOptions,
    text: impl MarkdownPlugin,
    cx: &App,
) -> RenderContext {
    RenderContext::from_app(cx)
        .with_style(written_view_style(
            options.font_size,
            options.font_size,
            options.spacing,
            cx,
        ))
        .with_markdown_extensions(Arc::new(MarkdownExtensions::default().plugin(text)))
        .with_body_font_size(options.font_size)
}

/// Builds the preview element for `document`.
pub fn render_preview(
    document: &Entity<Document>,
    options: PreviewOptions,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let PreviewOptions {
        font_size,
        margin,
        remote_images,
        spacing,
    } = options;
    let (state, images, base_dir) = {
        let document = document.read(cx);
        (
            document.preview().clone(),
            document_images(document.base_dir(), remote_images),
            document.base_dir().map(|dir| dir.to_path_buf()),
        )
    };
    let toggled = document.downgrade();

    TextView::new(&state)
        .style(text_view_style_spaced(font_size, spacing, cx))
        // The preview is given the blank lines left on purpose as empty
        // paragraphs, and here they are drawn a line high.
        .markdown_extensions(preview_extensions(images.clone(), spacing))
        .image_source(move |uri| images(uri))
        .code_block_actions(|code_block, _, _| {
            Clipboard::new("copy").value(code_block.code()).xsmall()
        })
        // A link to a file opens the file, from where the document is.
        .on_link_click(move |url, event, _, cx| {
            if event.is_right_click() {
                return;
            }
            match local_path(url, base_dir.as_deref()) {
                Some(file) => cx.open_with_system(&file),
                None => cx.open_url(url),
            }
        })
        .on_task_toggle(move |event, window, cx| {
            _ = toggled.update(cx, |document, cx| {
                document.toggle_task(event.marker_range(), event.checked(), window, cx);
            });
        })
        .scrollable(true)
        .selectable(true)
        .px(margin)
        .pt(PAGE_TOP)
        .text_size(font_size)
        .font_family(body_font_family(cx))
        .line_height(relative(line_height(spacing)))
        .text_color(cx.theme().foreground)
}
