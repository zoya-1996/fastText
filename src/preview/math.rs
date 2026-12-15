//! LaTeX math in the preview: `$inline$` and `$$block$$`.
//!
//! A formula is laid out with KaTeX's metrics and drawn as an SVG of glyph
//! outlines, so it needs no fonts installed and no web view.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};

use gpui_kit::component::{
    ActiveTheme as _,
    text::{
        InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
        markdown_ast,
    },
};
use gpui_kit::*;
use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_svg::{SvgColorSyntax, SvgOptions, render_to_svg_with_color_syntax};
use ratex_types::{color::Color, math_style::MathStyle};

/// Display math is set a little larger than the text around it.
const DISPLAY_SCALE: f32 = 1.15;
/// Room around the formula, so outlines touching its box are not clipped.
const PADDING: f32 = 2.;
/// Formulas kept rendered; reaching it means a theme or zoom change left
/// stale entries behind, and starting over is cheaper than tracking them.
const CACHE_LIMIT: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
struct MathSource {
    tex: String,
}

/// A formula as an image, with the measurements needed to place it.
#[derive(Clone)]
struct RenderedMath {
    image: Arc<Image>,
    width: Pixels,
    height: Pixels,
    /// Distance from the top of the image to the formula's baseline.
    baseline: Pixels,
}

/// `$$ … $$` on lines of its own.
#[derive(Clone)]
pub(super) struct BlockMath;

/// `$ … $` within a line of text.
#[derive(Clone)]
pub(super) struct InlineMath;

impl MarkdownPlugin for BlockMath {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "math"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Math(math) = node else {
            return None;
        };
        let tex = math.value.trim().to_string();
        if tex.is_empty() {
            return None;
        }
        let source = cx.node_source(node).unwrap_or(math.value.as_str());
        Some(
            MarkdownNode::new("math", MathSource { tex: tex.clone() })
                .text(tex.clone())
                .accessibility_label(format!("公式：{tex}"))
                .markdown(source.to_string()),
        )
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(math) = node.data::<MathSource>() else {
            return div().into_any_element();
        };
        let text_style = window.text_style();
        let font_size =
            f32::from(text_style.font_size.to_pixels(window.rem_size())) * DISPLAY_SCALE;

        let formula = match render(&math.tex, true, font_size, text_style.color) {
            Some(rendered) => formula_image(rendered).into_any_element(),
            // TeX that cannot be set is shown as written.
            None => div()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(cx.theme().muted_foreground)
                .child(math.tex.clone())
                .into_any_element(),
        };
        div()
            .id("math-block")
            .w_full()
            .flex()
            .justify_center()
            .py_1()
            // A formula wider than the page scrolls instead of being cut off.
            .overflow_x_scroll()
            .child(formula)
            .into_any_element()
    }
}

impl MarkdownPlugin for InlineMath {
    fn name(&self) -> &str {
        "inline-math"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::InlineMath(math) = node else {
            return None;
        };
        let end = node.position()?.end.offset;
        let source = cx.node_source(node)?;
        if !reads_as_math(&math.value, cx.source().get(end..).unwrap_or_default()) {
            return None;
        }
        let tex = math.value.clone();
        Some(
            MarkdownNode::new("inline-math", MathSource { tex: tex.clone() })
                .text(tex.clone())
                .accessibility_label(format!("公式：{tex}"))
                .markdown(source.to_string()),
        )
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _: &mut Window,
        _: &mut App,
    ) -> Option<InlineElement> {
        let math = node.data::<MathSource>()?;
        let font_size = f32::from(context.font_size());
        // `None` falls back to the node's text: the TeX as written.
        let rendered = render(&math.tex, false, font_size, context.text_style().color)?;
        let baseline = rendered.baseline;
        Some(InlineElement::new(formula_image(rendered)).with_baseline(baseline))
    }
}

/// Tells a formula from prose that merely contains two dollar signs, such as
/// "$5 and $10": math hugs its delimiters, and a closing dollar is not
/// followed by a digit.
fn reads_as_math(tex: &str, after: &str) -> bool {
    !tex.is_empty()
        && !tex.starts_with(char::is_whitespace)
        && !tex.ends_with(char::is_whitespace)
        && !after.starts_with(|ch: char| ch.is_ascii_digit())
}

fn formula_image(rendered: RenderedMath) -> Img {
    img(rendered.image)
        .object_fit(ObjectFit::Contain)
        .flex_shrink_0()
        .w(rendered.width)
        .h(rendered.height)
}

type CacheKey = (String, bool, u32, [u8; 4]);

/// Sets `tex` at `font_size` pixels per em in `color`. `None` when the TeX
/// does not parse.
fn render(tex: &str, display: bool, font_size: f32, color: Hsla) -> Option<RenderedMath> {
    static CACHE: LazyLock<Mutex<HashMap<CacheKey, Option<RenderedMath>>>> =
        LazyLock::new(Default::default);

    let rgba = Rgba::from(color);
    let channel = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    let key = (
        tex.to_string(),
        display,
        font_size.to_bits(),
        [
            channel(rgba.r),
            channel(rgba.g),
            channel(rgba.b),
            channel(rgba.a),
        ],
    );
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(rendered) = cache.get(&key) {
        return rendered.clone();
    }
    if cache.len() >= CACHE_LIMIT {
        cache.clear();
    }
    let rendered = typeset(tex, display, font_size, rgba);
    cache.insert(key, rendered.clone());
    rendered
}

fn typeset(tex: &str, display: bool, font_size: f32, color: Rgba) -> Option<RenderedMath> {
    // The layout engine is young; a formula it chokes on must not take the
    // app down with it.
    let svg = std::panic::catch_unwind(|| {
        let ast = ratex_parser::parser::parse(tex).ok()?;
        let style = if display {
            MathStyle::Display
        } else {
            MathStyle::Text
        };
        let options = LayoutOptions::default()
            .with_style(style)
            .with_color(Color::rgb(color.r, color.g, color.b));
        let layout_box = layout(&ast, &options);
        validate_layout(&layout_box).ok()?;
        let list = to_display_list(&layout_box);

        let em = f64::from(font_size);
        let svg = render_to_svg_with_color_syntax(
            &list,
            &SvgOptions {
                font_size: em,
                padding: f64::from(PADDING),
                stroke_width: em * 0.04,
                embed_glyphs: true,
                font_dir: String::new(),
            },
            // The rasterizer does not read `rgba()` paint.
            SvgColorSyntax::Rgb,
        );
        Some((svg, list.width, list.height, list.depth))
    })
    .ok()
    .flatten()?;

    let (svg, width, height, depth) = svg;
    let em = f64::from(font_size);
    let padding = f64::from(PADDING);
    Some(RenderedMath {
        image: Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes())),
        width: px((width * em + padding * 2.).ceil() as f32),
        height: px(((height + depth) * em + padding * 2.).ceil() as f32),
        baseline: px((height * em + padding) as f32),
    })
}

#[cfg(test)]
mod tests {
    // `super::*` also carries GPUI's `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn prose_with_dollar_amounts_is_not_math() {
        assert!(reads_as_math("E = mc^2", " 与"));
        assert!(reads_as_math("x", ""));
        // "$5 and $10": the content ends in a space and a digit follows.
        assert!(!reads_as_math("5 and ", "10"));
        assert!(!reads_as_math(" x", ""));
        assert!(!reads_as_math("a", "5"));
        assert!(!reads_as_math("", ""));
    }

    #[test]
    fn a_formula_becomes_an_svg_of_outlines_with_a_baseline() {
        let black = Rgba {
            r: 0.,
            g: 0.,
            b: 0.,
            a: 1.,
        };
        let fraction = typeset(r"\frac{a}{b}", true, 20., black).expect("valid TeX renders");
        assert!(fraction.width > px(0.) && fraction.height > px(20.));
        assert!(fraction.baseline > px(0.) && fraction.baseline < fraction.height);
        let svg = String::from_utf8(fraction.image.bytes().to_vec()).unwrap();
        assert!(svg.contains("<path"), "glyphs are drawn as outlines");
        assert!(
            !svg.contains("<text"),
            "no font is needed to show the formula"
        );

        // A fraction is taller than a letter on the baseline.
        let letter = typeset("x", false, 20., black).unwrap();
        assert!(letter.height < fraction.height);
    }

    #[test]
    fn invalid_tex_renders_nothing() {
        let black = Rgba {
            r: 0.,
            g: 0.,
            b: 0.,
            a: 1.,
        };
        assert!(typeset(r"\frac{a}{", true, 16., black).is_none());
    }
}
