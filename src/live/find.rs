//! Finding text without leaving the live view.
//!
//! What is looked for is looked for in the source, as the source view
//! looks for it: the same places, counted the same, replaced the same. The
//! page stays as it is drawn. A place that shows in the text as drawn is
//! marked there, behind its letters, and the one stepped to more strongly;
//! stepping scrolls and opens nothing, so nothing on the page moves but
//! the page. Putting the search away opens the block of the place stepped
//! to, with the place selected.
//!
//! The text as drawn is not the source: `**粗**` is drawn as `粗`. Where a
//! place is in it is not asked of the parser, whose positions are of the
//! stretch it was given and not of the document. The words are looked for
//! again in what each leaf of a block draws, and the places found there
//! are taken for those of the source in the order they come. Where there
//! are fewer of them, some of the source's are out of sight: those in the
//! marks of the block's inline elements, the address of a link say, are
//! told apart (see [`MarkedBlock::drawn`]). A place that is out of sight,
//! when it is the one stepped to, has its block washed over whole: it is
//! in there, and shows once the search is put away and the block opens.
//! So has a block whose places cannot be told apart at all.

use gpui_kit::base::text::editor_host::{Paragraph, collect_leaf_geometry};

use super::*;

/// How far under the top of the page a place stepped to is brought when
/// it was out of sight: clear of the bar of the search, which lies over
/// the top right corner of the page.
const REVEAL_LEAD: Pixels = px(96.);
/// How close to the top and the bottom of the page a place may be drawn
/// before the page is scrolled for it. Little at the top: the rows above
/// a place scrolled to are only as high as they were taken to be, and a
/// place that came out a little higher than it was meant to is left
/// there, not moved in the frame after.
const REVEAL_TOP: Pixels = px(8.);
const REVEAL_BOTTOM: Pixels = px(32.);
/// The corner of the page the bar of the search lies over, at its
/// largest: a place drawn under it is brought out from under it.
const BAR_CORNER: Size<Pixels> = size(px(380.), px(96.));
/// How many frames the place stepped to is looked at again for being in
/// view: rows that were never laid out are not as high as they were
/// taken to be.
const REVEAL_TRIES: u8 = 3;

/// What is being looked for, and where it is.
pub(super) struct Finding {
    query: String,
    case_insensitive: bool,
    /// Where it is in the document, in order.
    places: Vec<Range<usize>>,
    /// Which of them was stepped to.
    current: Option<usize>,
    /// From where that one is picked whenever the places change: the
    /// first at or after it.
    anchor: usize,
    /// Set while the place stepped to is yet to be seen in view, to how
    /// many frames are left to see to it.
    reveal: Option<u8>,
    /// The blocks drawn with places marked, by the identity of each.
    marked: HashMap<u64, MarkedBlock>,
    /// Where the place stepped to was drawn in the latest frame, and how
    /// many places were marked in it.
    current_box: Rc<Cell<Option<Bounds<Pixels>>>>,
    marks_drawn: Rc<Cell<usize>>,
    /// Where the caret was when the search began, for it to go back to
    /// when nothing was found.
    caret_before: Option<usize>,
}

impl Finding {
    fn new(anchor: usize, caret_before: Option<usize>) -> Self {
        Self {
            query: String::new(),
            case_insensitive: true,
            places: Vec::new(),
            current: None,
            anchor,
            reveal: None,
            marked: HashMap::new(),
            current_box: Rc::default(),
            marks_drawn: Rc::default(),
            caret_before,
        }
    }

    /// The place to step to first: the first at or after the anchor, and
    /// past the last of them the first.
    fn pick(&self) -> Option<usize> {
        let at = self
            .places
            .partition_point(|place| place.start < self.anchor);
        match self.places.len() {
            0 => None,
            count if at < count => Some(at),
            _ => Some(0),
        }
    }

    fn current_place(&self) -> Option<Range<usize>> {
        self.places.get(self.current?).cloned()
    }

    /// Which of the places are in `range` of the document.
    fn places_in(&self, range: &Range<usize>) -> Range<usize> {
        let from = self
            .places
            .partition_point(|place| place.end <= range.start);
        let to = self.places.partition_point(|place| place.start < range.end);
        from..to.max(from)
    }
}

/// A block as it is drawn while places are marked in it: a copy of what
/// it is rendered from, in which the leaves that hold a place are named
/// to the renderer, which paints behind the text of a leaf it knows by
/// name. The block's own stays as it is, and is what is drawn again once
/// the search is put away.
struct MarkedBlock {
    node: Option<BlockNode>,
    cells: Option<TableCells>,
    /// The leaves that hold a place, in the order they are drawn: the
    /// name of each, and the places in its text as drawn.
    leaves: Vec<(u64, Vec<Range<usize>>)>,
    /// For each place of the source in the block, in order: which of the
    /// places in what is drawn it is, counted through the leaves, or
    /// `None` for one that is not drawn. `None` altogether where the two
    /// cannot be told to go together.
    drawn: Option<Vec<Option<usize>>>,
}

impl MarkedBlock {
    /// `places` are those of the source in the block, as offsets into
    /// it, and `source` gives what the block says: it is only read where
    /// the places drawn are not as many as those.
    fn of(
        block: &Block,
        places: &[Range<usize>],
        source: impl FnOnce() -> Option<(String, Vec<SharedString>)>,
        query: &str,
        case_insensitive: bool,
    ) -> Self {
        let mut marked = Self {
            node: None,
            cells: None,
            leaves: Vec::new(),
            drawn: None,
        };
        // What this view draws itself has no text of the renderer's.
        if block.raw.is_some() || block.picture.is_some() {
            marked.drawn = Some(vec![None; places.len()]);
            return marked;
        }
        let name_leaves = |node: &mut BlockNode, leaves: &mut Vec<_>| {
            name_leaves_holding(node, query, case_insensitive, leaves)
        };
        match &block.table {
            Some(cells) => {
                let mut rows = cells.rows.clone();
                for cell in rows.iter_mut().flatten() {
                    name_leaves(cell, &mut marked.leaves);
                }
                marked.cells = Some(TableCells {
                    aligns: cells.aligns.clone(),
                    rows,
                    header_columns: cells.header_columns,
                });
            }
            None => {
                let mut node = block.node.clone();
                name_leaves(&mut node, &mut marked.leaves);
                marked.node = Some(node);
            }
        }
        if marked.leaves.is_empty() {
            // Nothing of it is marked: its own is as good.
            marked.node = None;
            marked.cells = None;
        }
        let drawn = marked.places();
        marked.drawn = if drawn == places.len() {
            // One for one, in the order they come.
            Some((0..drawn).map(Some).collect())
        } else if drawn == 0 {
            Some(vec![None; places.len()])
        } else {
            source().and_then(|(source, defined)| {
                // What of the source is no text of what is drawn: the
                // marks its inline elements are written with, the
                // address of a link among them, and those of its blocks.
                let inline = markdown::inline_spans(&source, defined.iter().map(|name| &**name));
                let unseen: Vec<Range<usize>> = inline
                    .spans
                    .iter()
                    .flat_map(|span| [span.opens(), span.closes()])
                    .chain(inline.quiet)
                    .filter(|mark| !mark.is_empty())
                    .collect();
                let mut seen = 0;
                let told: Vec<Option<usize>> = places
                    .iter()
                    .map(|place| {
                        let is_unseen = unseen
                            .iter()
                            .any(|mark| mark.start < place.end && place.start < mark.end);
                        (!is_unseen).then(|| {
                            seen += 1;
                            seen - 1
                        })
                    })
                    .collect();
                (seen == drawn).then_some(told)
            })
        };
        marked
    }

    fn places(&self) -> usize {
        self.leaves.iter().map(|(_, places)| places.len()).sum()
    }
}

/// Names every leaf under `node` whose text as drawn holds `query`, and
/// tells of each with where the places are. A leaf that holds none is
/// left as it is: a paragraph with a name is laid out when it is empty,
/// and one without is not.
fn name_leaves_holding(
    node: &mut BlockNode,
    query: &str,
    case_insensitive: bool,
    leaves: &mut Vec<(u64, Vec<Range<usize>>)>,
) {
    let name_paragraph = |paragraph: &mut Paragraph, leaves: &mut Vec<_>| {
        // The text of a leaf as its places are counted: an image or an
        // object of an extension is one character that stands for it.
        let mut text = String::new();
        for run in paragraph.children() {
            if run.as_image().is_some() || run.as_custom().is_some() {
                text.push('\u{FFFC}');
            } else {
                text.push_str(run.text());
            }
        }
        let places = markdown::find_all(&text, query, case_insensitive);
        if places.is_empty() {
            return;
        }
        // Names are told apart within a block, which is what is drawn
        // under one collection.
        let name = leaves.len() as u64 + 1;
        *paragraph = std::mem::take(paragraph).with_leaf_key(name);
        leaves.push((name, places));
    };
    match node {
        BlockNode::Paragraph(paragraph) => name_paragraph(paragraph, leaves),
        BlockNode::Heading { children, .. } => name_paragraph(children, leaves),
        BlockNode::CodeBlock(code) => {
            let places = markdown::find_all(&code.code(), query, case_insensitive);
            if !places.is_empty() {
                let name = leaves.len() as u64 + 1;
                *code = code.clone().with_leaf_key(name);
                leaves.push((name, places));
            }
        }
        BlockNode::Root { children, .. }
        | BlockNode::Blockquote { children, .. }
        | BlockNode::Surface { children, .. }
        | BlockNode::List { children, .. }
        | BlockNode::ListItem { children, .. } => {
            for child in children {
                name_leaves_holding(child, query, case_insensitive, leaves);
            }
        }
        // A table inside of something, a rule, what an extension draws:
        // nothing of these can be named.
        _ => {}
    }
}

/// What a row is drawn with while places are marked in its block.
pub(super) struct RowMarks<'a> {
    /// What to render in place of the block's own node, or cells.
    pub(super) node: Option<&'a BlockNode>,
    pub(super) cells: Option<&'a TableCells>,
    /// What is painted behind the text of each named leaf.
    decorations: HashMap<u64, Vec<(Range<usize>, Hsla)>>,
    /// The leaf the place stepped to is drawn in, and where in its text.
    current: Option<(u64, Range<usize>)>,
    /// The place stepped to is in this block, and not told from the
    /// others in what is drawn of it, or not drawn at all.
    current_is_within: bool,
    /// How many places are marked in what is drawn.
    places: usize,
    current_box: Rc<Cell<Option<Bounds<Pixels>>>>,
    marks_drawn: Rc<Cell<usize>>,
}

impl RowMarks<'_> {
    /// The color to wash the block over with, if the place stepped to is
    /// in it and is not marked in what is drawn of it: lighter than a
    /// place that is marked. It says where to look, not what was found.
    pub(super) fn wash(&self, cx: &App) -> Option<Hsla> {
        self.current_is_within
            .then(|| found_color(cx).opacity(0.55))
    }

    /// `content`, the row's block as rendered, with the places painted
    /// behind its text once it is laid out; and with `washed`, under the
    /// [wash](Self::wash) the block is due.
    pub(super) fn over(self, content: AnyElement, washed: bool, cx: &App) -> AnyElement {
        let wash = self.wash(cx).filter(|_| washed);
        let content = if self.decorations.is_empty() {
            content
        } else {
            Marked {
                child: content,
                decorations: self.decorations,
                places: self.places,
                current: self.current,
                current_box: self.current_box,
                marks_drawn: self.marks_drawn,
            }
            .into_any_element()
        };
        let Some(wash) = wash else {
            return content;
        };
        // Over it and taking no room, as the wash of a selected block.
        div()
            .relative()
            .child(content)
            .child(div().absolute().inset_0().rounded(px(6.)).bg(wash))
            .into_any_element()
    }
}

/// The color behind a place that was found, and the one laid over it for
/// the place stepped to: as the source editor marks them.
fn found_color(cx: &App) -> Hsla {
    Hsla {
        s: 0.1,
        ..cx.theme().selection
    }
}

/// A row's block, painted with its places marked: the renderer is told
/// what to paint behind which leaf while the block is laid out, and tells
/// back where each leaf was drawn.
struct Marked {
    child: AnyElement,
    decorations: HashMap<u64, Vec<(Range<usize>, Hsla)>>,
    current: Option<(u64, Range<usize>)>,
    /// How many places are marked in it.
    places: usize,
    current_box: Rc<Cell<Option<Bounds<Pixels>>>>,
    marks_drawn: Rc<Cell<usize>>,
}

impl Element for Marked {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        // It is its child, and takes the room its child takes.
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let decorations = std::mem::take(&mut self.decorations);
        let child = &mut self.child;
        let (_, leaves) = collect_leaf_geometry(decorations, || child.prepaint(window, cx));
        if !leaves.is_empty() {
            self.marks_drawn.set(self.marks_drawn.get() + self.places);
        }
        let Some((name, place)) = &self.current else {
            return;
        };
        if let Some(leaf) = leaves.get(name) {
            let from = leaf.position_for_index(place.start);
            let to = leaf.position_for_index(place.end);
            // A place that goes over the end of a line is as high as
            // the lines it is on.
            self.current_box.set(Some(Bounds::from_corners(
                point(from.x.min(to.x), from.y),
                point(from.x.max(to.x), to.y + leaf.line_height()),
            )));
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

impl LiveEditor {
    /// Whether text is being looked for in this view.
    pub fn is_finding(&self) -> bool {
        self.finding.is_some()
    }

    /// What is selected in the block that is open, as its source: what a
    /// search begun now looks for. `None` with nothing selected.
    pub fn selected_source(&self, cx: &App) -> Option<String> {
        let (written, selection) = self.region.as_ref()?.written(cx);
        written
            .get(selection)
            .filter(|selected| !selected.is_empty())
            .map(str::to_string)
    }

    /// Begins a search: from the caret, or without one from the top of
    /// what is in view. The block that is open is closed, so that all of
    /// the page is as it is drawn; the caret goes back into it if the
    /// search finds nothing.
    pub fn begin_finding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let caret = self.caret_offset(cx);
        let anchor = caret.unwrap_or_else(|| self.top_offset());
        let anchor = self.close_for_finding(anchor, window, cx);
        match self.finding.as_mut() {
            // Asked for again while it is on: from the caret, if a block
            // was opened since, and else from where it has come to.
            Some(finding) => {
                if caret.is_some() {
                    finding.anchor = anchor;
                    finding.caret_before = Some(anchor);
                }
            }
            None => self.finding = Some(Finding::new(anchor, caret.map(|_| anchor))),
        }
        cx.notify();
    }

    /// Looks for `query`, marking every place it is at in what is drawn,
    /// and brings the first of them from where the search began into
    /// view. Looked for again as it is, it stays at the place it was at.
    pub fn look_for(&mut self, query: &str, case_insensitive: bool, cx: &mut Context<Self>) {
        let top = self.top_offset();
        let finding = self.finding.get_or_insert_with(|| Finding::new(top, None));
        if finding.query == query
            && finding.case_insensitive == case_insensitive
            && !finding.query.is_empty()
        {
            return;
        }
        finding.query = query.to_string();
        finding.case_insensitive = case_insensitive;
        let text = self.document.read(cx).text(cx);
        self.refresh_found(&text);
        self.reveal_found(cx);
        cx.notify();
    }

    /// Which place was stepped to, and how many there are. `None` while
    /// nothing is looked for.
    pub fn found(&self) -> Option<(Option<usize>, usize)> {
        let finding = self.finding.as_ref()?;
        (!finding.query.is_empty()).then(|| (finding.current, finding.places.len()))
    }

    /// Where in the document the place stepped to is.
    pub fn found_place(&self) -> Option<Range<usize>> {
        self.finding.as_ref()?.current_place()
    }

    /// Where the place stepped to was drawn in the latest frame, if it
    /// was: in the window.
    pub fn found_box(&self) -> Option<Bounds<Pixels>> {
        self.finding.as_ref()?.current_box.get()
    }

    /// How many places were marked in the text drawn in the latest frame.
    pub fn marks_drawn(&self) -> usize {
        self.finding
            .as_ref()
            .map_or(0, |finding| finding.marks_drawn.get())
    }

    /// Steps to the next place, or the one before, round and round, and
    /// brings it into view.
    pub fn step_found(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Stepping reads the page: a block opened since is closed.
        self.close_for_finding(0, window, cx);
        let Some(finding) = self.finding.as_mut() else {
            return;
        };
        let count = finding.places.len();
        let Some(current) = finding.current.filter(|current| *current < count) else {
            return;
        };
        let next = match back {
            true => (current + count - 1) % count,
            false => (current + 1) % count,
        };
        finding.current = Some(next);
        finding.anchor = finding.places[next].start;
        self.reveal_found(cx);
        cx.notify();
    }

    /// Writes `with` in place of the place stepped to and steps on, or
    /// with `all` in place of every one: a change of the document that
    /// one undo takes back.
    pub fn replace_found(
        &mut self,
        with: &str,
        all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_for_finding(0, window, cx);
        let Some(finding) = self.finding.as_mut() else {
            return;
        };
        let Some(place) = finding.current_place() else {
            return;
        };
        let text = self.document.read(cx).text(cx);
        let edit = if all {
            let first = finding.places[0].start;
            let last = finding.places.last().map_or(first, |place| place.end);
            let mut replacement = String::new();
            let mut at = first;
            for place in &finding.places {
                let Some(between) = text.get(at..place.start) else {
                    return;
                };
                replacement.push_str(between);
                replacement.push_str(with);
                at = place.end;
            }
            finding.anchor = first;
            TextEdit {
                range: first..last,
                replacement,
                selection: first..first,
            }
        } else {
            if text.get(place.clone()).is_none() {
                return;
            }
            // On to the place after what was written, which may hold
            // what is looked for itself.
            finding.anchor = place.start + with.len();
            TextEdit {
                selection: finding.anchor..finding.anchor,
                range: place,
                replacement: with.to_string(),
            }
        };
        self.document.update(cx, |document, cx| {
            // Apart from what was typed before, and from what comes next.
            document.seal_history(cx);
            document.apply_edit(edit, window, cx);
            document.seal_history(cx);
        });
        // The text may be as long as it was: the view is told.
        self.reset(window, cx);
        self.reveal_found(cx);
    }

    /// Puts the search away. With `to_the_place`, the block of the place
    /// stepped to opens with the place selected, as the source view puts
    /// its caret there; or, nothing found, the block the caret was in.
    pub fn stop_finding(
        &mut self,
        to_the_place: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(finding) = self.finding.take() else {
            return;
        };
        cx.notify();
        if !to_the_place {
            return;
        }
        if let Some(region) = &self.region {
            // A block opened since the search began keeps its caret, and
            // has the keys again.
            let editor = region.editor.clone();
            editor.update(cx, |editor, cx| editor.focus(window, cx));
            return;
        }
        match finding.current_place() {
            Some(place) => self.select_place(place, window, cx),
            None => match finding.caret_before {
                Some(caret) => self.edit_at(caret, Caret::Document(caret), window, cx),
                None => self.focus_handle.focus(window, cx),
            },
        }
    }

    /// Puts the search away where it is, as when the window goes on to
    /// show another document, or this one in another view.
    pub fn forget_found(&mut self, cx: &mut Context<Self>) {
        if self.finding.take().is_some() {
            cx.notify();
        }
    }

    /// Opens the block holding `place` of the document with the place
    /// selected.
    fn select_place(&mut self, place: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_at(place.start, Caret::Document(place.start), window, cx);
        let Some(region) = self.region.as_ref() else {
            return;
        };
        let written = region.written(cx).0;
        // Where the place is in what the block says. Of a table that is
        // the cell the caret was put in, and the place is from the caret
        // on, where all of it is in the cell.
        let from = match region.table {
            Some(_) => region.caret(cx),
            None => place.start.saturating_sub(region.text_start()),
        };
        let selected = from..from + place.len();
        if written.get(selected.clone()).is_none() {
            return;
        }
        self.select_written(selected.clone(), window, cx);
        // A place the block does not show, in the address of a link say,
        // is not selected by that: nothing comes out for a selection. It
        // is what was looked for, so here it does.
        let is_selected = |this: &Self| {
            this.region
                .as_ref()
                .is_some_and(|region| region.written(cx).1 == selected)
        };
        if !is_selected(self) {
            self.select_written_in_sight(selected, window, cx);
        }
    }

    /// Closes the block that is open and leaves the keys with whoever
    /// has them outside of this view: the field of the search. Returns
    /// where `offset` of the document ended up.
    fn close_for_finding(
        &mut self,
        offset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        if self.region.is_none() {
            return offset;
        }
        let outside = window
            .focused(cx)
            .filter(|_| !self.focus_handle.contains_focused(window, cx));
        let rows_before = self.rows_before(cx);
        let offset = self.settle_region(offset, window, cx);
        self.show_region(None, Caret::Start, rows_before, window, cx);
        if let Some(outside) = outside {
            outside.focus(window, cx);
        }
        offset
    }

    /// Looks for what is looked for in `text`, which the document now is.
    pub(super) fn refresh_found(&mut self, text: &str) {
        let Some(finding) = self.finding.as_mut() else {
            return;
        };
        finding.places = markdown::find_all(text, &finding.query, finding.case_insensitive);
        finding.current = finding.pick();
        // The blocks may be other blocks, and the words other words.
        finding.marked.clear();
    }

    /// Scrolls to the place stepped to if its row is out of view, and has
    /// the place itself seen to once the row is drawn; see
    /// [`Self::settle_reveal`].
    fn reveal_found(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.found_place() else {
            if let Some(finding) = self.finding.as_mut() {
                finding.reveal = None;
            }
            return;
        };
        let row = self.row_at(place.start);
        let viewport = self.list.viewport_bounds();
        let in_view = self
            .list
            .bounds_for_item(row)
            .is_some_and(|row| row.bottom() > viewport.top() && row.top() < viewport.bottom());
        if !in_view {
            let at_top = ListOffset {
                item_ix: row,
                offset_in_item: px(0.),
            };
            self.list.scroll_to(at_top);
            // A little under the top, by what the rows above are taken
            // to be high. Rows not laid out yet count as nothing, and
            // scrolling back over them can end past the row.
            self.list.scroll_by(-REVEAL_LEAD);
            if self.list.logical_scroll_top().item_ix > row {
                self.list.scroll_to(at_top);
            }
        }
        if let Some(finding) = self.finding.as_mut() {
            finding.reveal = Some(REVEAL_TRIES);
        }
        cx.notify();
    }

    /// Before a frame is drawn: what the frame tells of the places is
    /// told anew, and the place stepped to is looked at once the frame is
    /// done.
    pub(super) fn prepare_found(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(finding) = self.finding.as_ref() else {
            return;
        };
        finding.current_box.set(None);
        finding.marks_drawn.set(0);
        if finding.reveal.is_some() {
            cx.defer_in(window, |this, _, cx| this.settle_reveal(cx));
        }
    }

    /// Scrolls just enough to have the place stepped to clear of the top
    /// and the bottom of the page, now that the frame has told where it
    /// was drawn. A place that is not drawn, in the address of a link
    /// say, is taken to be at the head of its row.
    fn settle_reveal(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.found_place() else {
            return;
        };
        let row = self.row_at(place.start);
        let viewport = self.list.viewport_bounds();
        let line = self.room_height();
        let row_bounds = self.list.bounds_for_item(row);
        let Some(finding) = self.finding.as_mut() else {
            return;
        };
        let Some(tries) = finding.reveal else {
            return;
        };
        finding.reveal = tries.checked_sub(1).filter(|left| *left > 0);
        let drawn = finding.current_box.get();
        let under_the_bar = drawn.is_some_and(|drawn| {
            drawn.right() > viewport.right() - BAR_CORNER.width
                && drawn.top() < viewport.top() + BAR_CORNER.height
        });
        let drawn = drawn
            .map(|drawn| (drawn.top(), drawn.bottom()))
            .or_else(|| row_bounds.map(|row| (row.top(), row.top() + line)));
        let Some((from, to)) = drawn else {
            // Not laid out yet: the next frame tells.
            cx.notify();
            return;
        };
        let top = match under_the_bar {
            true => viewport.top() + BAR_CORNER.height,
            false => viewport.top() + REVEAL_TOP,
        };
        let bottom = viewport.bottom() - REVEAL_BOTTOM;
        let distance = if from < top {
            from - top
        } else if to > bottom {
            (to - bottom).min(from - top)
        } else {
            px(0.)
        };
        if distance.abs() < px(1.) {
            finding.reveal = None;
            return;
        }
        self.list.scroll_by(distance);
        cx.notify();
    }

    /// Has the block at `ix` ready to be drawn with its places marked, if
    /// it holds any.
    pub(super) fn mark_block(&mut self, ix: usize, cx: &App) {
        let Self {
            finding,
            blocks,
            document,
            link_references,
            ..
        } = self;
        let (Some(finding), Some(block)) = (finding.as_mut(), blocks.get(ix)) else {
            return;
        };
        let places = finding.places_in(&block.range);
        if places.is_empty() || finding.marked.contains_key(&block.id) {
            return;
        }
        // Where the places are in the block.
        let start = block.range.start;
        let places: Vec<Range<usize>> = finding.places[places]
            .iter()
            .map(|place| place.start.saturating_sub(start)..place.end.saturating_sub(start))
            .collect();
        // What the block says is a block's worth of the document, read
        // only for a block whose places are not all drawn.
        let source = || {
            let text = document.read(cx).editor().read(cx).text();
            (block.range.end <= text.len()).then(|| {
                (
                    text.slice(block.range.clone()).to_string(),
                    link_references
                        .iter()
                        .map(|(name, _)| name.clone())
                        .collect(),
                )
            })
        };
        let marked = MarkedBlock::of(
            block,
            &places,
            source,
            &finding.query,
            finding.case_insensitive,
        );
        finding.marked.insert(block.id, marked);
    }

    /// What the row of the block at `ix` is drawn with for the places in
    /// it; see [`Self::mark_block`], which is to be called first.
    pub(super) fn row_marks(&self, ix: usize, cx: &App) -> Option<RowMarks<'_>> {
        let finding = self.finding.as_ref()?;
        let block = self.blocks.get(ix)?;
        let marked = finding.marked.get(&block.id)?;
        let places = finding.places_in(&block.range);
        let current = finding.current.filter(|current| places.contains(current));
        // Which of the places in what is drawn the one stepped to is.
        let current_drawn = current.and_then(|current| {
            marked
                .drawn
                .as_ref()?
                .get(current - places.start)
                .copied()
                .flatten()
        });
        let found = found_color(cx);
        let stepped_to = cx.theme().selection;
        let mut decorations = HashMap::new();
        let mut current_leaf = None;
        let mut nth = 0;
        for (name, leaf_places) in &marked.leaves {
            let mut painted = Vec::with_capacity(leaf_places.len() + 1);
            for place in leaf_places {
                painted.push((place.clone(), found));
                if current_drawn == Some(nth) {
                    painted.push((place.clone(), stepped_to));
                    current_leaf = Some((*name, place.clone()));
                }
                nth += 1;
            }
            decorations.insert(*name, painted);
        }
        Some(RowMarks {
            node: marked.node.as_ref(),
            cells: marked.cells.as_ref(),
            decorations,
            current_is_within: current.is_some() && current_leaf.is_none(),
            current: current_leaf,
            places: nth,
            current_box: finding.current_box.clone(),
            marks_drawn: finding.marks_drawn.clone(),
        })
    }
}
