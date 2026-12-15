//! Footnotes: `[^label]` references and their `[^label]: …` definitions.

use gpui_kit::base::TextView;
use gpui_kit::component::{
    ActiveTheme as _, h_flex,
    text::{
        InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
        markdown_ast,
    },
};
use gpui_kit::*;

use super::{
    images::Images,
    markdown_extensions,
    style::{BODY_LINE_HEIGHT, text_view_style},
};

/// Footnote text is set a step smaller than the body.
const NOTE_SCALE: f32 = 0.9;
/// References are set smaller still and raised off the baseline.
const REFERENCE_SCALE: f32 = 0.72;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Reference {
    label: SharedString,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Definition {
    label: SharedString,
    /// The note's own Markdown, without the `[^label]:` that introduces it.
    content: SharedString,
}

/// `[^label]` in running text, shown as a raised marker.
#[derive(Clone)]
pub(super) struct FootnoteReference;

/// `[^label]: text`, shown as a smaller note under its marker.
///
/// The note is Markdown of its own, drawn by a view of its own. It is given
/// the pictures of the Markdown it is part of: a view left to itself would
/// fetch whatever a picture in the note names, past the setting for remote
/// pictures, and not find one named relative to the document.
#[derive(Clone)]
pub(super) struct FootnoteDefinition {
    pub images: Images,
}

impl MarkdownPlugin for FootnoteReference {
    fn name(&self) -> &str {
        "footnote-reference"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::FootnoteReference(reference) = node else {
            return None;
        };
        let label: SharedString = reference
            .label
            .clone()
            .unwrap_or_else(|| reference.identifier.clone())
            .into();
        let source = cx
            .node_source(node)
            .map(str::to_string)
            .unwrap_or_else(|| format!("[^{label}]"));
        Some(
            MarkdownNode::new(
                self.name().to_string(),
                Reference {
                    label: label.clone(),
                },
            )
            .text(format!("[{label}]"))
            .accessibility_label(format!("脚注 {label}"))
            .markdown(source),
        )
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let reference = node.data::<Reference>()?;
        let font_size = context.font_size();
        let size = font_size * REFERENCE_SCALE;
        // The box stands on the line's baseline and the marker sits at its
        // top, which is what lifts it. The height is set outright, so the
        // baseline cannot land outside the box and be rejected.
        let height = px(f32::from(size + font_size * 0.32).ceil());
        let marker = div()
            .h(height)
            .px(font_size * 0.1)
            .text_size(size)
            .line_height(relative(1.))
            .text_color(cx.theme().link)
            .child(reference.label.clone());
        Some(InlineElement::new(marker).with_baseline(height))
    }
}

impl MarkdownPlugin for FootnoteDefinition {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "footnote-definition"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::FootnoteDefinition(definition) = node else {
            return None;
        };
        // The parser gives the blank lines under a note to the note, as
        // many as there are before whatever follows. They are no part of
        // it: a note is the same note whatever comes after it.
        let source = cx.node_source(node)?.trim_end();
        let content = definition_content(source)?;
        let label: SharedString = definition
            .label
            .clone()
            .unwrap_or_else(|| definition.identifier.clone())
            .into();
        Some(
            MarkdownNode::new(
                self.name().to_string(),
                Definition {
                    label: label.clone(),
                    content: content.clone().into(),
                },
            )
            .text(format!("[{label}] {content}"))
            .markdown(source.to_string()),
        )
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(definition) = node.data::<Definition>() else {
            return div().into_any_element();
        };
        let body_size = window.text_style().font_size.to_pixels(window.rem_size());
        let font_size = body_size * NOTE_SCALE;
        let muted = cx.theme().muted_foreground;

        h_flex()
            .w_full()
            .items_start()
            .gap_2()
            .text_size(font_size)
            .line_height(relative(BODY_LINE_HEIGHT))
            .text_color(muted)
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(cx.theme().link)
                    .child(format!("{}.", definition.label)),
            )
            .child(
                div().flex_1().min_w_0().child(
                    // The note is Markdown in its own right.
                    TextView::markdown(
                        SharedString::from(format!("footnote-{}", definition.label)),
                        definition.content.clone(),
                    )
                    .style(text_view_style(font_size, cx).with_foreground(muted))
                    .markdown_extensions(markdown_extensions(self.images.clone()))
                    .image_source({
                        let images = self.images.clone();
                        move |uri| images(uri)
                    })
                    .selectable(true),
                ),
            )
            .into_any_element()
    }
}

/// Takes `[^label]:` off a definition and the indentation off the lines
/// that continue it.
fn definition_content(source: &str) -> Option<String> {
    let (_, rest) = source.split_once("]:")?;
    let mut lines = rest.lines();
    let mut content = lines.next().unwrap_or_default().trim_start().to_string();
    for line in lines {
        content.push('\n');
        let indent = line
            .bytes()
            .take(4)
            .take_while(|byte| *byte == b' ')
            .count();
        content.push_str(line.strip_prefix('\t').unwrap_or(&line[indent..]));
    }
    Some(content)
}

#[cfg(test)]
mod tests {
    // `super::*` also carries GPUI's `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn definition_content_drops_the_label_and_continuation_indent() {
        assert_eq!(
            definition_content("[^1]: 内容 **强调**").as_deref(),
            Some("内容 **强调**")
        );
        assert_eq!(
            definition_content("[^note]: first\n    second\n\n    - item\n\tcode").as_deref(),
            Some("first\nsecond\n\n- item\ncode")
        );
        assert_eq!(definition_content("no label"), None);
    }
}
