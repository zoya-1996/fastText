//! Blank lines left on purpose, in the preview: a line of text each.
//!
//! The preview is given an empty paragraph for each of them (see
//! [`crate::markdown::show_blank_lines`]), and a renderer sets a paragraph
//! with a gap under it: a line and a gap for every blank line, close to
//! twice what the line takes in the source beside it. Here the empty
//! paragraph is taken out of the renderer's hands and drawn as much lower
//! than a line as the gap is high, so that with the gap it comes to a line.
//!
//! Only at the edge of the page. Between the paragraphs of an item of a
//! list the renderer leaves no gap, and the empty paragraph is a line
//! there as it is.

use gpui_kit::component::text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast};
use gpui_kit::*;

use super::{line_height, paragraph_gap};
use crate::{markdown, settings::LineSpacing};

/// A blank line left on purpose between two blocks of the page.
#[derive(Clone)]
pub(super) struct BlankLine {
    /// How lines and paragraphs are set apart, which is what a line and
    /// the gap under a block come to.
    pub spacing: LineSpacing,
}

/// What stands for the line among the blocks: it says nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Blank;

impl MarkdownPlugin for BlankLine {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "blank-line"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Paragraph(paragraph) = node else {
            return None;
        };
        // At the edge of the page: in a list it is indented.
        if paragraph.position.as_ref()?.start.column != 1 {
            return None;
        }
        let [markdown_ast::Node::Text(text)] = paragraph.children.as_slice() else {
            return None;
        };
        if !markdown::is_blank_line_shown(&text.value) {
            return None;
        }
        let source = cx.node_source(node).unwrap_or_default();
        Some(MarkdownNode::new("blank-line", Blank).markdown(source.to_string()))
    }

    fn render(&self, _: &MarkdownNode, _: &mut Window, _: &mut App) -> impl IntoElement {
        // A line of nothing, set as much closer than the text around it
        // as the gap that follows it is high.
        div()
            .line_height(relative(
                line_height(self.spacing) - paragraph_gap(self.spacing),
            ))
            .child("\u{00A0}")
    }
}
