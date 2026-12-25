//! An item of a list, open to be written in.
//!
//! Rendered, an item is its marker in a narrow column and its text beside
//! it, every line of the text starting where the first does. As source it
//! is `- ` and the text after it, and a line that wraps starts under the
//! hyphen. Opened as its source, every line of the item moved sideways,
//! the first by as much as `- ` is narrower than that column and the rest
//! by the whole column, and moved back when the item was left.
//!
//! So an item opens with its marker left as it is drawn. The renderer
//! draws the item, bullet or number or box, and where it would set the
//! text it is given the editor, which holds the source without what the
//! item opens with (its [`markdown::ItemLead`]). The text is where it was
//! and wraps where it did, and what is written is the text of the item.
//!
//! The region is still the whole item. Its source is the lead and then
//! what the editor holds, so a place in the editor is as many bytes
//! further on in the source as the lead is long: see
//! [`Region::text_start`]. What changes the marker itself, taking it away
//! with Backspace or a command that makes the line something else, is
//! done to the document, and the region is opened again on what its
//! source has become.

use gpui_kit::component::text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast};

use super::*;

/// Stands for the text of the item where its marker is parsed by itself: a
/// character for private use, which no item is written with.
const SLOT: &str = "\u{E000}";

/// What the renderer knows the place of the text by.
const SLOT_NAME: &str = "open-item";

/// The item of a list that is open.
pub(super) struct OpenItem {
    /// What the item opens with in the source, which is not in the editor.
    pub(super) lead: String,
    /// The item as the renderer draws it, with a place kept where its text
    /// goes.
    node: BlockNode,
    /// How far in from the edge of the page the renderer sets the text.
    pub(super) indent: Pixels,
}

impl OpenItem {
    /// What `source`, the source of a block, is opened with if it is an
    /// item of a list. `shown_as` is the number the renderer gave it,
    /// which counts from the first item of its list whatever is written.
    ///
    /// `of_the_page` says that the block is known to be an item of a list
    /// of the page's own, and not one under another item. Its marker may
    /// then be set in by a space or three, as ` - 一` is in notes pasted
    /// from elsewhere, and the item is drawn where any other is. Without
    /// that knowledge such a line may be an item's own item, which is
    /// drawn further in, and it opens as its source.
    ///
    /// `None` for anything else, and for an item the renderer reads
    /// otherwise than [`markdown::item_lead`] does: that one opens as its
    /// source, all of it.
    pub(super) fn of(
        source: &str,
        shown_as: Option<u32>,
        of_the_page: bool,
        options: PreviewOptions,
        window: &Window,
        cx: &App,
    ) -> Option<Self> {
        let lead = markdown::item_lead(source)?;
        if lead.indent > 0 && !of_the_page {
            return None;
        }
        let lead_text = &source[..lead.len];
        let extensions = Arc::new(MarkdownExtensions::default().plugin(ItemText(None)));
        let mut nodes = parse_markdown(&format!("{lead_text}{SLOT}"), extensions).ok()?;
        let Some(BlockNode::List {
            children,
            ordered,
            start,
            span,
        }) = nodes.pop().filter(|_| nodes.is_empty())
        else {
            return None;
        };
        let [
            BlockNode::ListItem {
                children: text,
                checked,
                ..
            },
        ] = children.as_slice()
        else {
            return None;
        };
        if !matches!(text.as_slice(), [BlockNode::Custom { .. }]) {
            return None;
        }
        let number = ordered.then(|| shown_as.or(start).unwrap_or(1));
        let read_alike = match lead.mark {
            markdown::ItemMark::Task(ticked) => *checked == Some(ticked),
            markdown::ItemMark::Number(_) => ordered && checked.is_none(),
            markdown::ItemMark::Bullet => !ordered && checked.is_none(),
        };
        if !read_alike {
            return None;
        }
        let indent = marker_column(checked.is_some(), number, options, window, cx);
        Some(Self {
            lead: lead_text.to_string(),
            node: BlockNode::List {
                children,
                ordered,
                start: number,
                span,
            },
            indent,
        })
    }

    /// The item as the renderer draws it, with `written` where its text
    /// goes.
    pub(super) fn render(
        &self,
        written: Written,
        options: PreviewOptions,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let id = ("live-open-item", written.editor.entity_id());
        let context = preview::item_render_context(options, ItemText(Some(written)), cx);
        // Nothing under it: the room under the region is the region's own.
        let flow = FlowPosition::at(&[&self.node], 0, false).last(true);
        self.node.render_with_id(id, flow, &context, window, cx)
    }
}

/// How wide the renderer makes the column an item's marker stands in: a
/// bullet has it as it is, a long number widens it, and the box of a task
/// is set off by a margin of its own. Only what the editor is wrapped to
/// before it is laid out goes by this; where it is drawn is the
/// renderer's doing.
fn marker_column(
    task: bool,
    number: Option<u32>,
    options: PreviewOptions,
    window: &Window,
    cx: &App,
) -> Pixels {
    let column = options.font_size * 1.4;
    if task {
        return rems(0.9375 + 0.5).to_pixels(window.rem_size());
    }
    let Some(number) = number else {
        return column;
    };
    let mut style = window.text_style();
    style.font_family = preview::body_font_family(cx);
    let text = format!("{number}.");
    let run = TextRun {
        len: text.len(),
        font: style.font(),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let width = window
        .text_system()
        .shape_line(text.into(), options.font_size, &[run], None)
        .width;
    column.max(width + column * 0.3)
}

/// The editor of a region, and how it is set and sized.
#[derive(Clone)]
pub(super) struct Written {
    pub(super) editor: Entity<EditorState>,
    pub(super) style: SourceStyle,
    /// As high as its rows.
    pub(super) height: Pixels,
    /// How far the editor sets its text in from its own edge.
    pub(super) gutter: Pixels,
}

impl Written {
    /// The editor, reaching past where it is put by its own padding and
    /// gutter, so that its text starts and wraps where rendered text put
    /// there would.
    pub(super) fn render(&self, cx: &App) -> Div {
        // The editor is never shorter than two rows; a one-line block
        // clips the spare one.
        div()
            .h(self.height)
            .ml(-(EDITOR_PADDING + self.gutter))
            .mr(-(EDITOR_PADDING + EDITOR_RIGHT_MARGIN))
            .overflow_hidden()
            .child(
                Editor::new(&self.editor)
                    .xsmall()
                    .h(self.height)
                    .context_menu(editor_context_menu(&self.editor))
                    .appearance(false)
                    .bordered(false)
                    .font_family(self.style.font_family(cx))
                    .font_weight(self.style.weight)
                    .text_size(self.style.size)
                    .line_height(relative(self.style.line_height))
                    .when(self.style.muted, |editor| {
                        editor.text_color(cx.theme().muted_foreground)
                    }),
            )
    }
}

/// Where the text of the open item goes. Read from a marker and [`SLOT`],
/// it is the place; drawn, it is the editor.
#[derive(Clone)]
struct ItemText(Option<Written>);

/// What stands for the place among the blocks: it says nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place;

impl MarkdownPlugin for ItemText {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        SLOT_NAME
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        _: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Paragraph(paragraph) = node else {
            return None;
        };
        let [markdown_ast::Node::Text(text)] = paragraph.children.as_slice() else {
            return None;
        };
        (text.value == SLOT).then(|| MarkdownNode::new(SLOT_NAME, Place))
    }

    fn render(&self, _: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        match &self.0 {
            // As wide as the column the renderer keeps for the text, and
            // past both its edges by the editor's own padding: given a
            // width of its own it would be set in from them instead. The
            // column hides what goes over its edge, which is only room
            // that is empty.
            Some(written) => written.render(cx),
            None => div(),
        }
    }
}

impl LiveEditor {
    /// The number the renderer shows the item at `range` by, if it is one
    /// of a numbered list: known from the block it was before it opened.
    pub(super) fn number_shown(&self, range: &Range<usize>) -> Option<u32> {
        let block = self.blocks.iter().find(|block| block.range == *range)?;
        match &block.node {
            BlockNode::List {
                ordered: true,
                start,
                ..
            } => *start,
            _ => None,
        }
    }

    /// Whether a block that is an item of a list starts at `start`: an
    /// item of a list of the page's own, since an item under another is
    /// part of that one's block. Known from when the document was last
    /// parsed.
    pub(super) fn item_starts_at(&self, start: usize) -> bool {
        self.blocks
            .binary_search_by_key(&start, |block| block.range.start)
            .is_ok_and(|ix| self.blocks[ix].item)
    }

    /// The source of the region and where the caret is in it. For an item
    /// of a list that is more than its editor holds; for a table the
    /// editor holds a cell, and this is not what to ask.
    pub(super) fn region_source(&self, cx: &App) -> Option<(String, Range<usize>)> {
        let region = self.region.as_ref()?;
        let (written, selection) = region.written(cx);
        let lead = region.lead();
        let at = lead.len();
        Some((
            format!("{lead}{written}"),
            selection.start + at..selection.end + at,
        ))
    }

    /// Makes `edit`, which is of the document and within the region, as
    /// what is written there: in the editor where the editor holds all
    /// that changes, as typing would. What reaches into the marker of an
    /// item is changed in the document, and the region opened again on
    /// what its source has become.
    pub(super) fn edit_region(
        &mut self,
        edit: TextEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The edit tells places in the source: the editor is given every
        // mark back, and its places are those.
        self.show_all_marks(window, cx);
        let Some(region) = self.region.as_ref() else {
            return;
        };
        let start = region.text_start();
        if edit.range.start >= start {
            let local = |offset: usize| offset.saturating_sub(start);
            region.editor.update(cx, |editor, cx| {
                editor.set_selected_range(local(edit.range.start)..local(edit.range.end), cx);
                editor.replace(edit.replacement, window, cx);
                editor
                    .set_selected_range(local(edit.selection.start)..local(edit.selection.end), cx);
                editor.focus(window, cx);
            });
            return;
        }
        // What the editor holds is in the document already: every change
        // to it was forwarded as it was made.
        let range = region.range.clone();
        let grown = edit.replacement.len() as isize - edit.range.len() as isize;
        let selection = edit.selection.clone();
        let rows_before = self.rows_before(cx);
        self.document
            .update(cx, |document, cx| document.apply_edit(edit, window, cx));
        let range = range.start..range.end.saturating_add_signed(grown).max(range.start);
        self.show_region(
            Some(range),
            Caret::Document(selection.start),
            rows_before,
            window,
            cx,
        );
        self.select_in_region(selection, window, cx);
    }

    /// Selects `selection` of the document in the region's editor, as far
    /// as the region reaches.
    pub(super) fn select_in_region(
        &mut self,
        selection: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(region) = self.region.as_ref().filter(|region| region.table.is_none()) else {
            return;
        };
        let start = region.text_start();
        let end = region.written(cx).0.len();
        let local = |offset: usize| offset.saturating_sub(start).min(end);
        self.select_written(local(selection.start)..local(selection.end), window, cx);
    }

    /// Where the marker of `region` is in the document, if the region is
    /// an item of a list that had text when it was opened and has none
    /// now. Likewise the number signs of a heading: with its text gone, a
    /// heading left behind would be one nobody can see.
    pub(super) fn lead_of_emptied_region(&self, region: &Region, cx: &App) -> Option<Range<usize>> {
        let lead = Some(region.lead().len()).filter(|lead| *lead > 0)?;
        let written = region.written(cx).0;
        let emptied = written.trim().is_empty() && fingerprint(&written) != region.opened_as;
        emptied.then(|| region.range.start..region.range.start + lead)
    }

    /// Takes the marker off the item that is open, as Backspace at the
    /// start of its text does: what was the item is a paragraph, with the
    /// caret where it was. Answers whether there was a marker to take.
    pub(super) fn unmark_item(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(region) = self.region.as_ref().filter(|region| region.item.is_some()) else {
            return false;
        };
        let (range, lead) = (region.range.clone(), region.lead().len());
        let marker = range.start..range.start + lead;
        let rows_before = self.rows_before(cx);
        self.document.update(cx, |document, cx| {
            document.seal_history(cx);
            document.apply_edit(
                TextEdit {
                    selection: marker.start..marker.start,
                    range: marker,
                    replacement: String::new(),
                },
                window,
                cx,
            );
        });
        self.show_region(
            Some(range.start..range.end - lead),
            Caret::Start,
            rows_before,
            window,
            cx,
        );
        true
    }

    /// Moves the lines that are selected in the open item a step in, the
    /// line of its marker among them, as Tab does to the lines of a
    /// selection: the marker goes in with its line, which the editor could
    /// not do to a marker it does not hold. Answers whether that was what
    /// Tab meant here.
    pub(super) fn indent_item(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(region) = self.region.as_ref().filter(|region| region.item.is_some()) else {
            return false;
        };
        let Some((source, selection)) = self.region_source(cx) else {
            return false;
        };
        let lead = region.lead().len();
        // With nothing selected Tab is space at the caret, and with the
        // marker's line not in it the editor has every line it moves.
        if selection.is_empty() || source[lead..selection.start].contains('\n') {
            return false;
        }
        // Whole lines, down to the one the selection ends in.
        let end = source[selection.end..]
            .find('\n')
            .map_or(source.len(), |ix| selection.end + ix);
        const STEP: &str = "  ";
        let moved: String = source[..end]
            .split('\n')
            .map(|line| format!("{STEP}{line}"))
            .collect::<Vec<_>>()
            .join("\n");
        let lines = source[..end].split('\n').count();
        let at = region.range.start;
        let selection = at + selection.start + STEP.len()..at + selection.end + STEP.len() * lines;
        self.edit_region(
            TextEdit {
                range: at..at + end,
                replacement: moved,
                selection,
            },
            window,
            cx,
        );
        true
    }
}
