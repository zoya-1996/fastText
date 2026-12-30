//! The live view: the document rendered block by block, with the block under
//! the caret shown as its Markdown source and edited in place.
//!
//! The document's source editor stays the one owner of the text. What is
//! typed here goes into a small editor holding a stretch of the source, the
//! *region*, and every change is forwarded to the document at once. The
//! blocks around the region are parsed from the text before and after it, so
//! a half-typed construct cannot swallow what follows.
//!
//! A table is the exception to "shown as its source": it stays a table and
//! opens one cell at a time, see [`table`].

mod find;
mod heading;
mod item;
mod link;
mod marks;
mod parse;
mod picture;
mod pointer;
mod render;
mod selection;
mod slash;
mod style;
mod table;

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    hash::{Hash as _, Hasher as _},
    ops::Range,
    rc::Rc,
    sync::Arc,
    task::Poll,
    time::{Duration, Instant},
};

use gpui_kit::assets::IconName;
use gpui_kit::base::actions::{SelectDown, SelectUp};
use gpui_kit::base::text::editor_host::{
    BlockNode, FlowPosition, LinkMark, RenderContext, parse_markdown,
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    input::{
        Backspace, BufferPoint, Copy, Cut, Delete, Editor, EditorState, Enter, Escape,
        IndentInline, InputEditsEvent, InputEvent, MoveDown, MoveLeft, MoveRight, MoveUp,
        OutdentInline, Redo, RopeExt as _, SelectAll, TabSize, Undo,
    },
    scroll::Scrollbar,
    text::MarkdownExtensions,
};
use gpui_kit::{prelude::FluentBuilder as _, *};

use crate::{
    actions::{
        AlignColumnCenter, AlignColumnLeft, AlignColumnRight, DeleteColumn, DeleteRow, DeleteTable,
        InsertColumnLeft, InsertColumnRight, InsertRowAbove, InsertRowBelow, LIVE_CONTEXT,
        editor_context_menu,
    },
    document::Document,
    markdown::{self, Change, ColumnAlign, SourceKind, TextEdit},
    preview::{self, PreviewOptions},
    settings::BlockStyle,
    sky,
};
use parse::*;
pub use style::rainbow;
use style::*;
use table::{TableCells, TableGeometry, TableRegion};
pub use table::{TableCommand, TableMenu};

/// Row id of the region's editor; blocks count up from 1.
const REGION_ROW: u64 = 0;
/// Row id of the space below the document.
const FOOTER_ROW: u64 = u64::MAX;
/// Height of the space below the document. Clicking it starts a paragraph.
const FOOTER_HEIGHT: Pixels = px(240.);
/// How far outside the viewport rows are kept laid out.
const OVERDRAW: Pixels = px(1200.);
/// How many frames a newly opened region is given to be laid out before
/// what waits for that gives up.
const LAYOUT_ATTEMPTS: usize = 12;
/// Space the editor keeps inside its frame on either side at its smallest
/// size, and to the right of wrapped text.
const EDITOR_PADDING: Pixels = px(4.);
const EDITOR_RIGHT_MARGIN: Pixels = px(10.);
/// How long after a press of the pointer a caret counts as placed by it.
const PRESS_SETTLES: Duration = Duration::from_millis(400);
/// Space between the items of a list, relative to the size of body text.
/// The renderer puts as much between the items of one list.
const ITEM_GAP: f32 = 0.25;
/// How far the panel behind the block being edited reaches past its text,
/// sideways and up and down.
const FOCUS_REACH: (Pixels, Pixels) = (px(22.), px(5.));
/// The star that twinkles at the head of the panel when a block opens: how
/// large it and its small companion are, and for how long they twinkle.
const STAR_SIZE: (Pixels, Pixels) = (px(12.), px(6.));
const STAR_TWINKLE: Duration = Duration::from_millis(2600);
/// How much of the page's color lies over the softened wallpaper in the
/// panel. With less, text loses its contrast over a wallpaper that is light
/// in the dark theme, or dark in the light one.
const GLASS_VEIL: f32 = 0.72;
/// How far around a task item's checkbox a press still counts as on it.
const CHECKBOX_SLACK: Pixels = px(6.);
/// Space kept between the caret and the edge of the viewport.
const CARET_MARGIN: Pixels = px(32.);

/// The stretch of the document being edited as source.
struct Region {
    /// Holds the source of the region or, in a table, of the cell that is
    /// open.
    editor: Entity<EditorState>,
    /// For a table, which is edited cell by cell.
    table: Option<TableRegion>,
    /// For an item of a list, whose marker stays as it is drawn: the
    /// editor holds what comes after it. See [`item`].
    item: Option<item::OpenItem>,
    /// For a heading, whose number signs are not shown: the editor holds
    /// what the heading says. See [`heading`].
    heading: Option<heading::OpenHeading>,
    /// For anything but code and the like: the marks of its inline
    /// elements, which the editor is shown without. See [`marks`].
    marks: Option<marks::Marks>,
    range: Range<usize>,
    /// How many blocks are above it, which is also its row.
    row: usize,
    kind: SourceKind,
    /// As [`Block::tight`], for source that is an item of a list.
    tight: (bool, bool),
    /// As [`Block::in_list`]. An empty paragraph being written in on a
    /// blank line between two items is in the list too: it stands for that
    /// line, and is as high.
    in_list: bool,
    /// As [`Block::rooms`].
    rooms: usize,
    /// Hash of what the region said when it was opened, after what it
    /// opens with: of its source, whatever of it the editor shows.
    opened_as: u64,
    /// Height of the rendered block the region took the place of.
    replaced_height: Option<Pixels>,
    /// For a paragraph nobody asked for by writing: one started by a press
    /// under the text, or by stepping down out of the last block. These are
    /// the line breaks put in to set it apart. Left empty, it goes with
    /// them, and the document is as it was.
    made_room: Option<Range<usize>>,
    /// The menu of slash commands, while one is being typed here.
    slash: Option<slash::SlashMenu>,
    /// Set by a change to the text until the menu has looked at it: the
    /// menu opens on what is typed, not on a caret put beside a slash.
    slash_typed: bool,
    _subscriptions: Vec<Subscription>,
}

impl Region {
    /// What the region's source opens with that its editor does not hold:
    /// the marker of an item of a list, the number signs of a heading, and
    /// for anything else nothing.
    fn lead(&self) -> &str {
        match (&self.item, &self.heading) {
            (Some(item), _) => item.lead.as_str(),
            (None, Some(heading)) => heading.lead.as_str(),
            (None, None) => "",
        }
    }

    /// Where in the document what the editor holds begins. Not for a
    /// table, whose editor holds a cell.
    fn text_start(&self) -> usize {
        self.range.start + self.lead().len()
    }
}

/// The rows of the list before a change.
struct RowsBefore {
    ids: Vec<u64>,
    /// For the region: its row, the height of that row, and the height the
    /// row will have once the region closes, where that is known.
    region: Option<(usize, Pixels, Option<Pixels>)>,
}

/// Where the caret goes in a region that was just opened.
#[derive(Debug, Clone, Copy)]
pub enum Caret {
    Start,
    End,
    /// A byte offset into the region.
    Offset(usize),
    /// A byte offset into the document.
    Document(usize),
    /// Under the pointer, which pressed at `position` on a row then laid
    /// out in `row_bounds`.
    Pointer {
        position: Point<Pixels>,
        row_bounds: Option<Bounds<Pixels>>,
    },
    /// In a table: in the cell at this row and column.
    Cell {
        row: usize,
        column: usize,
        at: CellCaret,
    },
}

/// Where the caret goes in a table cell that was just opened.
#[derive(Debug, Clone, Copy)]
pub enum CellCaret {
    Start,
    End,
    /// The whole cell selected, ready to be typed over.
    All,
    /// A byte offset into the cell's text.
    Offset(usize),
    /// As [`Caret::Pointer`].
    Pointer {
        position: Point<Pixels>,
        row_bounds: Option<Bounds<Pixels>>,
    },
}

/// A blank line of the document, as the caret is asked to be put on it.
#[derive(Debug, Clone, Copy)]
enum BlankLine {
    /// The line that starts at this offset of the document as it is.
    At(usize),
    /// So many lines under the empty paragraph being written in. Where that
    /// is in the document is only known once the paragraph has closed: left
    /// as a line it is in the way, and given up it is not.
    Under(usize),
}

/// A press on a rendered block, waiting to be repeated on the editor that
/// replaces it.
struct PendingClick {
    position: Point<Pixels>,
    row_bounds: Option<Bounds<Pixels>>,
    /// The button came up before the editor was there to see it.
    released: bool,
    /// The list was scrolled to bring the row back under the pointer; the
    /// press waits for that to be laid out.
    pinned: bool,
}

/// What a rendered row of the list shows.
enum Row {
    Block(usize),
    Region,
    Footer,
}

/// What the live view asks of the window around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveEvent {
    /// The file of the selected picture is to be thrown away, and the
    /// picture taken out with it. Files are not this view's to move.
    TrashPicture,
}

impl EventEmitter<LiveEvent> for LiveEditor {}

pub struct LiveEditor {
    document: Entity<Document>,
    /// Holds the focus while no region is open.
    focus_handle: FocusHandle,
    list: ListState,
    /// The width of the list when the heights of the rows out of sight
    /// were last estimated; see [`Self::estimate_row_heights`].
    estimated_width: Option<Pixels>,
    /// The width of the list in the frame before.
    seen_width: Option<Pixels>,
    extensions: Arc<MarkdownExtensions>,
    blocks: Vec<Block>,
    /// The stretches of the document the blocks came from, in order: each
    /// was parsed by itself, and is parsed again only when it changes.
    stretches: Vec<Stretch>,
    /// How many blank lines end the document, each with room of its own in
    /// the space kept under the text; see [`Self::rooms_at_end`].
    rooms_at_end: usize,
    /// Set for the next time the region closes: if it is empty, it leaves
    /// nothing behind. See [`Self::settle_region`].
    discard_empty: bool,
    /// Set for the next region that opens: it begins at an item Return
    /// began under an item of a list of the page's own, and so is one
    /// too. See [`item::OpenItem::of`].
    item_begun: bool,
    link_references: Vec<(SharedString, LinkMark)>,
    region: Option<Region>,
    next_block_id: u64,
    /// Length of the text the blocks describe. Any other length means the
    /// text changed behind this view's back.
    text_len: usize,
    options: PreviewOptions,
    /// The background of the block being edited, if the user chose one.
    region_background: Option<Hsla>,
    /// How that block is set off where they did not.
    region_style: BlockStyle,
    /// The softened version of the window's wallpaper, if it has one. The
    /// panel behind that block is then made of it.
    wallpaper: Option<Arc<std::path::Path>>,
    /// This frame's context for rendering blocks, built once per frame.
    render_context: Option<RenderContext>,
    /// `render_context` for a heading of each level, the first first: code
    /// in a heading is as large as the heading.
    heading_contexts: Vec<RenderContext>,
    pending_click: Option<PendingClick>,
    /// Where the caret was when that press was made, for the status bar
    /// to go on showing until the press has put the caret where it goes:
    /// see `caret_shown`.
    caret_before_press: Option<usize>,
    /// The button that press was made with: the left one, or the right
    /// one, which asks for the menu of the editor that is about to open.
    pending_button: MouseButton,
    /// Width of the gutter the region's editor keeps left of its text, as
    /// last laid out. The editor is shifted by it to line the source up with
    /// the rendered text.
    gutter: Pixels,
    /// The editor, caret and text length last checked for being in view.
    revealed_caret: Option<(EntityId, usize, usize)>,
    /// When the pointer was last pressed in this view. A caret a press just
    /// placed is left where it is, see `keep_caret_visible`.
    pressed_at: Option<Instant>,
    /// Where the block of the selected picture begins, if one is selected.
    picture: Option<usize>,
    /// The drag that is making it wider or narrower.
    picture_drag: Option<picture::PictureDrag>,
    /// Where it was last drawn.
    picture_frame: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Where the controls drawn over it are, as the tables' are kept.
    picture_controls: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    /// Where this frame's pictures come from.
    images: Option<preview::Images>,
    /// Where the cells of each table were last drawn, by row id. Written
    /// while painting, which is outside of any update of this view.
    table_geometry: Rc<RefCell<HashMap<u64, TableGeometry>>>,
    /// Where the text of the open table cell was last drawn.
    cell_box: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Where the controls on tables were drawn in the latest frame.
    table_controls: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    /// Where the menu of slash commands was last drawn.
    slash_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Where the card of the link the caret is in was last drawn.
    link_card_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Where the link a press that opened a block was on leads, until the
    /// press is over; see `enter_pressed_link`.
    pressed_link: Option<SharedString>,
    /// Whether all of the document is selected (`select_all`): no block is
    /// open, and every one is drawn as selected.
    all_selected: bool,
    /// Whole blocks selected, as a selection that went past the block it
    /// began in is: no block is open, and these are drawn as selected. See
    /// [`selection`].
    selected_blocks: Option<selection::BlockSpan>,
    /// A press of the left button is held that may become a drag across
    /// blocks, and where it was made.
    dragging: bool,
    dragged_from: Point<Pixels>,
    /// A press of the left button is held, on anything: until it is over
    /// the marks of inline elements stay as they are, see [`marks`].
    pointer_held: bool,
    /// A press of the left button is only just over, and another may
    /// follow it: see `press_is_over`. And what waits for it to settle.
    press_settling: bool,
    press_settles: Option<Task<()>>,
    /// What was selected in the editor, and how long its text was, when
    /// that press was over: a key since has made it otherwise.
    press_left: Option<(Range<usize>, usize)>,
    /// The letter the last press of the left button was on, if it was on
    /// one of the block that is open. The second press of two is for the
    /// word of that letter, see `aim_double_press`; and a press on the
    /// first letter of an inline element is in that element, see
    /// `enter_pressed_element`.
    pressed_letter: Option<pointer::PressedLetter>,
    /// The link the pointer rests on in the text that is drawn, and what
    /// waits to show or put away its card; see `on_pointer_move_for_links`.
    hovered_link: Option<link::HoveredLink>,
    hover_task: Option<Task<()>>,
    /// The menu open on the table being edited, if one is.
    table_menu: Option<TableMenu>,
    /// What is being looked for in the document, while the bar of the
    /// search is over this view; see [`find`].
    finding: Option<find::Finding>,
}

impl LiveEditor {
    pub fn new(
        document: Entity<Document>,
        options: PreviewOptions,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            document,
            focus_handle: cx.focus_handle(),
            // Only the rows in view and near it are laid out: laying out
            // every row of a long document up front took most of the time
            // it took to open. The others count with a height estimated
            // from their lines (`estimate_row_heights`) until they are
            // scrolled to.
            list: ListState::new(1, ListAlignment::Top, OVERDRAW),
            estimated_width: None,
            seen_width: None,
            // For parsing only: what blocks are drawn with, pictures among
            // it, comes with the render context of each frame.
            extensions: Arc::new(preview::markdown_extensions(preview::embedded_images())),
            blocks: Vec::new(),
            stretches: Vec::new(),
            rooms_at_end: 0,
            discard_empty: false,
            item_begun: false,
            link_references: Vec::new(),
            region: None,
            next_block_id: 1,
            text_len: 0,
            options,
            render_context: None,
            heading_contexts: Vec::new(),
            pending_click: None,
            caret_before_press: None,
            pending_button: MouseButton::Left,
            gutter: px(6.),
            region_background: None,
            region_style: BlockStyle::default(),
            wallpaper: None,
            revealed_caret: None,
            pressed_at: None,
            table_geometry: Rc::default(),
            cell_box: Rc::default(),
            table_controls: Rc::default(),
            slash_bounds: Rc::default(),
            link_card_bounds: Rc::default(),
            pressed_link: None,
            all_selected: false,
            selected_blocks: None,
            dragging: false,
            dragged_from: Point::default(),
            pointer_held: false,
            press_settling: false,
            press_settles: None,
            press_left: None,
            pressed_letter: None,
            hovered_link: None,
            hover_task: None,
            table_menu: None,
            finding: None,
            picture: None,
            picture_drag: None,
            picture_frame: Rc::default(),
            picture_controls: Rc::default(),
            images: None,
        };
        this.reload(cx);
        this
    }

    /// Gives the rows that were never laid out the height a row of this
    /// document has on average, as it would be set: what the scrollbar
    /// goes by until they are drawn. Rows laid out already are laid out
    /// again when next in view.
    ///
    /// The list forgets every height it knows, estimates among them, when
    /// it is first laid out and whenever its width changes; this is done
    /// again in the frame after. See `estimate_rows_at_new_width`.
    fn estimate_row_heights(&self, cx: &App) {
        let text = self.document.read(cx).text(cx);
        let line = self.options.font_size * preview::line_height(self.options.spacing);
        let gap = self.options.font_size * preview::paragraph_gap(self.options.spacing);
        let rows = self.blocks.len().max(1);
        let lines: usize = self
            .blocks
            .iter()
            .map(|block| text[block.range.clone()].lines().count().max(1))
            .sum();
        let height = (line * lines as f32 + gap * self.blocks.len() as f32) / rows as f32;
        // The setter takes the list's state by value; a clone shares it.
        _ = self.list.clone().with_uniform_item_height(height.max(line));
    }

    /// Estimates the rows out of sight once the list has been laid out,
    /// and again at a new width, which made it forget them: at once the
    /// first time, and after a change once the width has held for a
    /// frame, so that a window being resized does not have the rows in
    /// view laid out twice in every frame (rows laid out already are laid
    /// out again when estimated).
    fn estimate_rows_at_new_width(&mut self, window: &mut Window, cx: &App) {
        let width = self.list.viewport_bounds().size.width;
        let held = self.seen_width == Some(width);
        self.seen_width = Some(width);
        if width <= px(0.) || self.estimated_width == Some(width) {
            return;
        }
        if self.estimated_width.is_some() && !held {
            window.request_animation_frame();
            return;
        }
        self.estimated_width = Some(width);
        self.estimate_row_heights(cx);
    }

    /// Sets how the blocks are drawn. Cheap enough to call every frame.
    pub fn set_options(&mut self, options: PreviewOptions) {
        if options.font_size != self.options.font_size
            || options.margin != self.options.margin
            || options.spacing != self.options.spacing
        {
            // Every row has another height now, in view or not.
            self.list.remeasure();
        }
        self.options = options;
    }

    /// Measures every row again: the text is set in another family, which
    /// wraps where it will.
    pub fn remeasure(&mut self, cx: &mut Context<Self>) {
        self.list.remeasure();
        cx.notify();
    }

    /// Sets the background of the block being edited, or leaves it to the
    /// theme with `None`.
    pub fn set_region_background(&mut self, color: Option<Hsla>) {
        self.region_background = color;
    }

    /// The background chosen for the block being edited, if one was.
    pub fn region_background(&self) -> Option<Hsla> {
        self.region_background
    }

    /// Sets how the block being edited is set off, where the user has not
    /// given it a color of their own.
    pub fn set_region_style(&mut self, style: BlockStyle) {
        self.region_style = style;
    }

    /// How the block being edited is set off.
    pub fn region_style(&self) -> BlockStyle {
        self.region_style
    }

    /// Whether anything is drawn behind the block being edited to set it
    /// off. With the style switched off and no color chosen, nothing is.
    pub fn region_has_panel(&self) -> bool {
        self.region_background.is_some() || self.region_style != BlockStyle::Off
    }

    /// Gives the view the softened version of the wallpaper it is drawn
    /// over, see [`crate::backdrop`], or `None` when there is none. The
    /// block being edited then sits on frosted glass made of it.
    pub fn set_wallpaper(&mut self, softened: Option<Arc<std::path::Path>>) {
        self.wallpaper = softened;
    }

    /// Whether the block being edited is drawn as glass over a wallpaper.
    pub fn is_over_wallpaper(&self) -> bool {
        self.wallpaper.is_some()
    }

    /// Whether a block is open as source.
    pub fn is_editing(&self) -> bool {
        self.region.is_some()
    }

    /// The editor of the block that is open. It holds the block's source,
    /// but for an item of a list, whose marker stays as it is drawn and is
    /// not in it, for a heading, whose number signs are not in it either,
    /// and for a table, of which it holds a cell; and without the marks of
    /// the inline elements the caret is not at. See [`Self::open_source`]
    /// for the source.
    pub fn region_editor(&self) -> Option<&Entity<EditorState>> {
        Some(&self.region.as_ref()?.editor)
    }

    /// The source of the block that is open, the marker of an item and
    /// the number signs of a heading included; of a table, the cell that
    /// is open.
    pub fn open_source(&self, cx: &App) -> Option<String> {
        let region = self.region.as_ref()?;
        Some(format!("{}{}", region.lead(), region.written(cx).0))
    }

    /// The part of the window the rows scroll in.
    pub fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.list.viewport_bounds()
    }

    /// The row of the block that is open, if one is.
    pub fn region_row(&self) -> Option<usize> {
        self.region.as_ref().map(|region| region.row)
    }

    /// How tall the document is taken to be, the rows not laid out yet at
    /// their estimated height: what the scrollbar goes by.
    pub fn scroll_height(&self) -> Pixels {
        self.list.max_offset_for_scrollbar().y + self.list.viewport_bounds().size.height
    }

    /// Where a row was last laid out, counting the open block as a row.
    pub fn row_bounds(&self, row: usize) -> Option<Bounds<Pixels>> {
        self.list.bounds_for_item(row)
    }

    /// How much room a blank line left on purpose is given: above a block,
    /// or under the last one.
    pub fn blank_line_height(&self) -> Pixels {
        self.room_height()
    }

    /// How much room one left between two items of a list is given.
    pub fn blank_line_height_in_list(&self) -> Pixels {
        self.list_room_height()
    }

    /// Number of rendered blocks, not counting the one being edited.
    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    /// Whether all of the document is selected.
    pub fn is_all_selected(&self) -> bool {
        self.all_selected
    }

    /// Selects all of the document, as the key to select all does anywhere
    /// else. The block that is open closes: what is selected is drawn, and
    /// what can be done with it (copy, cut, delete) is done to the text.
    pub fn select_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.read(cx).text(cx).is_empty() {
            return;
        }
        if self.region.is_some() {
            self.close(window, cx);
        }
        self.selected_blocks = None;
        self.all_selected = true;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// Selects all the text of the block that is open: its paragraph, or
    /// in a table the cell, or for an item of a list its text after the
    /// marker. With none open there is nothing to select.
    pub fn select_open_block(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.let_go_of_all(cx);
        let Some(region) = self.region.as_ref() else {
            return;
        };
        let editor = region.editor.clone();
        editor.update(cx, |editor, cx| {
            let end = editor.value().len();
            editor.set_selected_range(0..end, cx);
            editor.focus(window, cx);
        });
    }

    /// Lets go of all of the document, leaving nothing selected.
    pub(super) fn let_go_of_all(&mut self, cx: &mut Context<Self>) {
        let blocks = self.selected_blocks.take().is_some();
        if std::mem::take(&mut self.all_selected) || blocks {
            cx.notify();
        }
    }

    /// Puts all of the document on the clipboard.
    pub(super) fn copy_all(&self, cx: &mut Context<Self>) {
        let text = self.document.read(cx).text(cx).to_string();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    /// Takes away all of the document, as one change undo brings back. The
    /// view then has an empty paragraph to write in, as a new document has.
    pub(super) fn delete_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.all_selected = false;
        self.document
            .update(cx, |document, cx| document.take_text("", window, cx));
        self.reset(window, cx);
    }

    /// Whether each block shows what the document says where it is. Not so
    /// once the document was changed from elsewhere and the view not
    /// brought up to it; and for a first line of `---`, which is parsed as
    /// another rule of the same length (`markdown::for_parser`).
    pub fn shows_the_document(&self, cx: &App) -> bool {
        let text = self.document.read(cx).text(cx);
        self.blocks.iter().all(|block| {
            text.get(block.range.clone())
                .is_some_and(|source| parse::fingerprint(source) == block.fingerprint)
        })
    }

    /// The row showing `offset` of the document.
    pub fn row_of(&self, offset: usize) -> usize {
        self.row_at(offset)
    }

    /// The caret as a byte offset into the document.
    pub fn caret_offset(&self, cx: &App) -> Option<usize> {
        let region = self.region.as_ref()?;
        Some(match &region.table {
            Some(open) => {
                let offset = open.caret_offset(&region.written(cx).0, region.caret(cx));
                (region.range.start + offset).min(region.range.end)
            }
            None => region.text_start() + region.caret(cx),
        })
    }

    /// The caret as the status bar is to tell of it. A press that opened a
    /// block has yet to put the caret where it was made; until it has, the
    /// caret is told where it was before, not at the head of the block,
    /// where the editor has it for the frame or two in between.
    pub fn caret_shown(&self, cx: &App) -> Option<usize> {
        match self.pending_click {
            Some(_) => self.caret_before_press,
            None => self.caret_offset(cx),
        }
    }

    /// Whether a press that opened a block has yet to be made on it.
    pub fn press_is_pending(&self) -> bool {
        self.pending_click.is_some()
    }

    /// The offset of the block at the top of the viewport.
    pub fn top_offset(&self) -> usize {
        self.row_start(self.list.logical_scroll_top().item_ix)
    }

    /// Scrolls the block holding `offset` to the top of the viewport.
    pub fn scroll_to_offset(&mut self, offset: usize, cx: &mut Context<Self>) {
        let row = self.row_at(offset);
        self.list.scroll_to(ListOffset {
            item_ix: row,
            offset_in_item: px(0.),
        });
        cx.notify();
    }

    /// Scrolls just enough to show the block holding `offset`.
    pub fn reveal_offset(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.list.scroll_to_reveal_item(self.row_at(offset));
        cx.notify();
    }

    /// Scrolls down by `distance`.
    pub fn scroll_by(&mut self, distance: Pixels, cx: &mut Context<Self>) {
        self.list.scroll_by(distance);
        cx.notify();
    }

    /// The row showing `offset`: the last one starting at or before it.
    fn row_at(&self, offset: usize) -> usize {
        let rows = self.blocks.len() + usize::from(self.region.is_some());
        (0..rows)
            .take_while(|row| self.row_start(*row) <= offset)
            .count()
            .saturating_sub(1)
    }

    /// Where in the document the source of a row starts.
    fn row_start(&self, row: usize) -> usize {
        match self.row(row) {
            Row::Block(ix) => self.blocks[ix].range.start,
            Row::Region => self.region.as_ref().map_or(0, |region| region.range.start),
            Row::Footer => self.text_len,
        }
    }

    fn row(&self, row: usize) -> Row {
        let ix = match &self.region {
            Some(region) if row == region.row => return Row::Region,
            Some(region) if row > region.row => row - 1,
            _ => row,
        };
        if ix < self.blocks.len() {
            Row::Block(ix)
        } else {
            Row::Footer
        }
    }

    /// The rows as they are, taken before a change to tell the list
    /// afterwards what changed.
    fn rows_before(&self, cx: &App) -> RowsBefore {
        let region = self.region.as_ref().and_then(|region| {
            let height = self.list.bounds_for_item(region.row)?.size.height;
            let unchanged = fingerprint(&region.written(cx).0) == region.opened_as;
            Some((
                region.row,
                height,
                region.replaced_height.filter(|_| unchanged),
            ))
        });
        RowsBefore {
            ids: self.row_ids(),
            region,
        }
    }

    fn row_ids(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self.blocks.iter().map(|block| block.id).collect();
        if let Some(region) = &self.region {
            ids.insert(region.row.min(ids.len()), REGION_ROW);
        }
        ids.push(FOOTER_ROW);
        ids
    }

    // Parsing

    /// Parses the document again, around the region if one is open.
    fn reload(&mut self, cx: &mut Context<Self>) {
        let rows_before = self.rows_before(cx);
        let text = self.document.read(cx).text(cx);
        self.parse(&text);
        self.sync_list(rows_before, None, cx);
        cx.notify();
    }

    /// Drops the region and shows the document as it is now. For when the
    /// text was changed by something other than this view.
    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.all_selected = false;
        self.selected_blocks = None;
        self.region = None;
        self.pending_click = None;
        self.reload(cx);
        if self.focus_handle.contains_focused(window, cx) {
            self.focus_handle.focus(window, cx);
        }
    }

    fn parse(&mut self, text: &str) {
        // What is rendered: all of the document, or what is above the
        // region and what is below it. The two are parsed apart, so that
        // what is half typed in the region cannot change how the rest
        // reads.
        let parts = match &mut self.region {
            Some(region) => {
                region.range.end = region.range.end.min(text.len());
                region.range.start = region.range.start.min(region.range.end);
                vec![0..region.range.start, region.range.end..text.len()]
            }
            None => vec![0..text.len()],
        };
        // Parsing is what takes time, and all but a stretch or two of the
        // document is as it was: the blocks of those stretches are kept as
        // they are, identity and all, so their rows keep their measured
        // height and element state.
        let reparsed = parse_stretches(
            text,
            &parts,
            std::mem::take(&mut self.blocks),
            std::mem::take(&mut self.stretches),
            &self.extensions,
        );
        let mut parsed = reparsed.blocks;
        self.stretches = reparsed.stretches;
        if let Some(region) = &mut self.region {
            region.row = reparsed.blocks_in_part[0];
        }
        // In a stretch that was parsed again most blocks are still what
        // they were: each takes up the identity of the block it was,
        // looked for among the ones not kept, in the order they stood in.
        let mut unmatched = reparsed.replaced.as_slice();
        for block in parsed.iter_mut().filter(|block| block.id == 0) {
            let found = unmatched
                .iter()
                .position(|(fingerprint, _)| *fingerprint == block.fingerprint);
            block.id = match found {
                Some(found) => {
                    let id = unmatched[found].1;
                    unmatched = &unmatched[found + 1..];
                    id
                }
                None => {
                    self.next_block_id += 1;
                    self.next_block_id - 1
                }
            };
        }

        // Items of one list follow each other without the gap between
        // blocks, whether rendered or open as source.
        let region_row = self.region.as_ref().map(|region| {
            let marked = markdown::opens_with_marker(&text[region.range.clone()]);
            (region.row, region.range.clone(), marked)
        });
        let rows = parsed.len() + usize::from(region_row.is_some());
        let row_source = |row: usize| -> (Range<usize>, bool) {
            match &region_row {
                Some((at, range, marked)) if row == *at => (range.clone(), *marked),
                Some((at, ..)) if row > *at => {
                    (parsed[row - 1].range.clone(), parsed[row - 1].item)
                }
                _ => (parsed[row].range.clone(), parsed[row].item),
            }
        };
        let tight: Vec<bool> = (0..rows.saturating_sub(1))
            .map(|row| {
                let ((above, above_item), (below, below_item)) =
                    (row_source(row), row_source(row + 1));
                above_item
                    && below_item
                    && above.end <= below.start
                    && text[above.end..below.start].matches('\n').count() <= 1
            })
            .collect();
        let tight_around = |row: usize| {
            (
                row > 0 && tight[row - 1],
                tight.get(row).copied().unwrap_or(false),
            )
        };
        // A row is in a list if it is an item under another item. An empty
        // paragraph being written in on a blank line is looked through: the
        // rows on either side of it are neighbours as they were before the
        // caret came, and it is in the list itself if both are items.
        let empty_paragraph = self
            .region
            .as_ref()
            .filter(|region| region.table.is_none() && region.range.is_empty())
            .map(|region| region.row);
        let is_item = |row: usize| match &region_row {
            Some((at, range, _)) if row == *at => markdown::opens_item(&text[range.clone()]),
            Some((at, ..)) if row > *at => parsed[row - 1].item,
            _ => parsed[row].item,
        };
        let in_list: Vec<bool> = (0..rows)
            .map(|row| {
                if Some(row) == empty_paragraph {
                    return row > 0 && is_item(row - 1) && row + 1 < rows && is_item(row + 1);
                }
                let above = match row.checked_sub(1) {
                    Some(above) if Some(above) == empty_paragraph => above.checked_sub(1),
                    above => above,
                };
                is_item(row) && above.is_some_and(is_item)
            })
            .collect();
        // The blank lines left above each row on purpose: the line breaks
        // between it and the row above, less the two that end that row and
        // set this one apart. Above the first row every blank line counts,
        // and under the last all but the break that ends it.
        let breaks =
            |range: Range<usize>| text[range].bytes().filter(|byte| *byte == b'\n').count();
        let rooms: Vec<usize> = (0..rows)
            .map(|row| {
                let start = row_source(row).0.start;
                match row.checked_sub(1) {
                    Some(above) => {
                        let above = row_source(above).0.end;
                        breaks(above.min(start)..start).saturating_sub(2)
                    }
                    None => breaks(0..start),
                }
            })
            .collect();
        self.rooms_at_end = match rows.checked_sub(1) {
            Some(last) => breaks(row_source(last).0.end..text.len()).saturating_sub(1),
            None => markdown::blank_lines_at_end(text),
        };
        if let Some(region) = &mut self.region {
            region.tight = tight_around(region.row);
            region.in_list = in_list[region.row];
            region.rooms = rooms[region.row];
        }
        let nodes: Vec<&BlockNode> = parsed.iter().map(|block| &block.node).collect();
        // The last block ends the document and has no gap under it, unless
        // the region is below it: then it is followed by a paragraph like
        // any other block.
        let region_is_last = region_row
            .as_ref()
            .is_some_and(|(at, ..)| *at >= nodes.len());
        let flows: Vec<FlowPosition> = (0..nodes.len())
            .map(|ix| FlowPosition::at(&nodes, ix, ix + 1 == nodes.len() && !region_is_last))
            .collect();
        for (ix, (block, flow)) in parsed.iter_mut().zip(flows).enumerate() {
            let row = match &region_row {
                Some((at, ..)) if ix >= *at => ix + 1,
                _ => ix,
            };
            block.tight = tight_around(row);
            block.in_list = in_list[row];
            block.rooms = rooms[row];
            block.flow = if block.tight.1 { flow.last(true) } else { flow };
        }

        self.link_references = parsed
            .iter()
            .filter_map(|block| match &block.node {
                BlockNode::Definition {
                    identifier,
                    url,
                    title,
                    ..
                } => Some((
                    identifier.clone(),
                    LinkMark {
                        url: url.clone(),
                        identifier: None,
                        title: title.clone(),
                    },
                )),
                _ => None,
            })
            .collect();
        self.blocks = parsed;
        self.text_len = text.len();
        // What is looked for is looked for in the text as it now is.
        self.refresh_found(text);
        let blocks = &self.blocks;
        self.table_geometry
            .borrow_mut()
            .retain(|id, _| *id == REGION_ROW || blocks.iter().any(|block| block.id == *id));
    }

    /// Tells the list which rows changed since `rows_before` was taken,
    /// leaving every other row, and where the list is scrolled to, alone.
    ///
    /// `reveal` names a new row and the height it is expected to have. If
    /// the row it replaces was out of view, the list scrolls to show it.
    fn sync_list(&mut self, before: RowsBefore, reveal: Option<(usize, Pixels)>, cx: &App) {
        let rows = self.row_ids();
        let hunks = changed_rows(&before.ids, &rows);

        // A new row has no place yet; the row it takes over from has,
        // unless it lies above the viewport.
        let viewport = self.list.viewport_bounds();
        let replaced_row = reveal.and_then(|(row, _)| {
            let (old, new) = hunks.iter().find(|(_, new)| new.contains(&row))?;
            if old.is_empty() {
                // Nothing gave way: the row goes in below the one above.
                return Some((old.start.saturating_sub(1), false));
            }
            // A stretch of rows changed together when the region moved to
            // the block next to it. The first of the new rows comes for the
            // first of the old ones; any other is counted from the end.
            let from_end = new.end - 1 - row;
            let old_row = if row == new.start && from_end > 0 {
                old.start
            } else {
                old.end.saturating_sub(1 + from_end).max(old.start)
            };
            // A rendered block gave way to the region: its height is the
            // height it will have again when the region closes unchanged.
            Some((old_row, before.ids[old_row] != REGION_ROW))
        });
        let replaced = replaced_row.map(|(row, _)| self.list.bounds_for_item(row));
        if let (Some(region), Some((_, true)), Some(Some(bounds))) =
            (self.region.as_mut(), replaced_row, replaced)
        {
            region.replaced_height = Some(bounds.size.height);
        }

        // The list keeps a focused row laid out when it is scrolled out of
        // view, so that it goes on taking keys. That is the region's row.
        let region_focus = self
            .region
            .as_ref()
            .map(|region| region.editor.read(cx).focus_handle(cx));
        let top = self.list.logical_scroll_top();
        // From the last one up, so the rows above keep their numbers.
        for (old, new) in hunks.iter().rev() {
            let focus_handles = new
                .clone()
                .map(|row| region_focus.clone().filter(|_| rows[row] == REGION_ROW));
            self.list.splice_focusable(old.clone(), focus_handles);
            if old.contains(&top.item_ix) && !new.is_empty() {
                // The list starts over at the first of the new rows. Stay
                // as far into them as the view was into the old ones.
                let into = (top.item_ix - old.start).min(new.len() - 1);
                self.list.scroll_to(ListOffset {
                    item_ix: old.start + into,
                    offset_in_item: top.offset_in_item,
                });
            }
        }

        // The region that closed takes another height as a rendered block,
        // which moves everything below it. When that is where the new
        // region is, the view moves along, so that what was pressed or
        // stepped into stays where it was.
        if let (Some((closed_row, height, rendered)), Some((new_row, _))) =
            (before.region, replaced_row)
            && new_row > closed_row
            && closed_row >= top.item_ix
        {
            let grown = rendered.unwrap_or(height) - height;
            let top = self.list.logical_scroll_top();
            if top.offset_in_item + grown >= px(0.) {
                self.list.scroll_to(ListOffset {
                    item_ix: top.item_ix,
                    offset_in_item: top.offset_in_item + grown,
                });
            } else {
                self.list.scroll_by(grown);
                // A row just put into the list has no height until it is
                // laid out, and the list, stopping where such a row
                // begins, takes the place after it. Asked to go up from
                // the top of the page, where there is nowhere to go, it
                // left the first row out of view: a title half a point
                // higher open than drawn, and for a frame the whole page
                // stood a title higher, until the press was repeated and
                // found what was pressed gone from under the pointer (the
                // user's recording has that frame three times over).
                // Going up never ends further down.
                if self.list.logical_scroll_top().item_ix > top.item_ix {
                    self.list.scroll_to(ListOffset {
                        item_ix: top.item_ix,
                        offset_in_item: px(0.),
                    });
                }
            }
        }

        // Where exactly the caret ends up is for `keep_caret_visible`, once
        // the row has been laid out.
        let (Some((row, height)), Some(replaced)) = (reveal, replaced) else {
            return;
        };
        match replaced {
            Some(bounds) if bounds.top() >= viewport.bottom() => {
                // The list takes the new row to have no height and stops
                // with it just below the edge.
                self.list.scroll_to_reveal_item(row);
                self.list.scroll_by(height.min(viewport.size.height / 2.));
            }
            Some(bounds) if bounds.bottom() > viewport.top() => {}
            _ => self.list.scroll_to_reveal_item(row),
        }
    }

    // Opening and closing the region

    /// Stops editing, tidying up the blank lines the region may have been
    /// left with. Returns where `offset` ended up.
    fn settle_region(
        &mut self,
        offset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        let mut offsets = [offset];
        self.settle_region_keeping(&mut offsets, window, cx);
        offsets[0]
    }

    /// As [`Self::settle_region`], for several offsets of the document at
    /// once: each is moved along with the text around it.
    fn settle_region_keeping(
        &mut self,
        offsets: &mut [usize],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shift_all = |offsets: &mut [usize], edit: &TextEdit| {
            for offset in offsets.iter_mut() {
                *offset = shifted(*offset, edit);
            }
        };
        // What an input method was still composing has reached the editor
        // but not the document; it is kept as it stands.
        self.forward_region(window, cx);
        let Some(mut region) = self.region.take() else {
            return;
        };
        // Cells were rewritten where they stood; now that the table is
        // left, its columns are lined up again.
        if let Some(open) = region.table.as_ref().filter(|open| open.dirty)
            && let Some(edit) = self.tidy_table(&open.table, region.range.clone(), window, cx)
        {
            shift_all(offsets, &edit);
            region.range.end = region.range.start + edit.replacement.len();
        }
        let discard = std::mem::take(&mut self.discard_empty);
        // An item of a list that was emptied and then given up goes with
        // its marker, which the editor did not hold to be emptied of: left
        // behind, it would be an item nobody wrote.
        if discard && let Some(marker) = self.lead_of_emptied_region(&region, cx) {
            let edit = TextEdit {
                selection: marker.start..marker.start,
                range: marker.clone(),
                replacement: String::new(),
            };
            shift_all(offsets, &edit);
            region.range.end -= marker.len();
            self.document.update(cx, |document, cx| {
                document.glue_history();
                document.apply_edit(edit, window, cx);
            });
        }
        let text = self.document.read(cx).text(cx);
        // A paragraph that was only offered, and not written in, is taken
        // back with the breaks that were put in for it.
        let made_room = region.made_room.take().filter(|made| {
            region.range.is_empty()
                && made.end <= region.range.start
                && text
                    .get(made.clone())
                    .is_some_and(|made| made.bytes().all(|byte| byte == b'\n'))
        });
        // An empty paragraph the caret is taken out of stays, as the blank
        // line it is; one given up with Escape or Backspace goes.
        let edit = match made_room {
            Some(made) => {
                let at = region.range.start;
                // Where every byte from those breaks to the caret is a
                // break, which of them go is all the same to the text. The
                // ones around the caret go, so that each line above it is
                // where it was: a press on one of them is still on it.
                let range = if text[made.end..at].bytes().all(|byte| byte == b'\n') {
                    let below = usize::from(text[at..].starts_with('\n')).min(made.len());
                    at - (made.len() - below)..at + below
                } else {
                    made
                };
                (!range.is_empty()).then(|| TextEdit {
                    selection: range.start..range.start,
                    range,
                    replacement: String::new(),
                })
            }
            None if discard => markdown::settle(&text, region.range),
            None => markdown::settle_keeping_room(&text, region.range),
        };
        if let Some(edit) = &edit {
            shift_all(offsets, edit);
        }
        self.document.update(cx, |document, cx| {
            if let Some(edit) = edit {
                // Tidying belongs to the typing it follows.
                document.glue_history();
                document.apply_edit(edit, window, cx);
            }
            document.seal_history(cx);
        })
    }

    /// Stops editing and shows every block rendered.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.region.is_none() {
            return;
        }
        let rows_before = self.rows_before(cx);
        self.settle_region(0, window, cx);
        self.show_region(None, Caret::Start, rows_before, window, cx);
    }

    /// Opens the block holding `offset` as source, closing the region that
    /// was open.
    pub fn edit_at(
        &mut self,
        offset: usize,
        caret: Caret,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows_before = self.rows_before(cx);
        let offset = self.settle_region(offset, window, cx);
        let text = self.document.read(cx).text(cx);
        // With nothing open the blocks are those of the whole document,
        // and all but the stretch that was being edited are there already.
        self.parse(&text);
        let range = self
            .blocks
            .iter()
            .map(|block| block.range.clone())
            .find(|range| offset <= range.end)
            .or_else(|| self.blocks.last().map(|block| block.range.clone()));
        self.show_region(range, caret, rows_before, window, cx);
    }

    /// Makes `range` of the document the region, or closes it with `None`,
    /// and brings the blocks and the list in step.
    fn show_region(
        &mut self,
        range: Option<Range<usize>>,
        caret: Caret,
        rows_before: RowsBefore,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.region = None;
        self.pending_click = None;
        // Which blocks were selected is told by where they were.
        self.selected_blocks = None;
        // A menu belongs to the cell it was opened from.
        self.table_menu = None;
        let item_begun = std::mem::take(&mut self.item_begun);
        let text = self.document.read(cx).text(cx);
        if let Some(range) = range {
            let range = range.start.min(text.len())..range.end.min(text.len());
            let source = &text[range.clone()];
            let caret = match caret {
                Caret::Document(offset) => {
                    Caret::Offset(offset.saturating_sub(range.start).min(source.len()))
                }
                caret => caret,
            };
            // A table opens one cell at a time; anything else as its source.
            let table = TableRegion::open(source, &caret, &self.extensions);
            let (editor, selection, item, heading, marks, opened_as) = match &table {
                Some((open, selection)) => {
                    let header = open.cell.0 == 0;
                    let style = SourceStyle::of_cell(header, self.options);
                    let text = open.table.cell(open.cell.0, open.cell.1);
                    // The marks of the cell's inline elements are left out
                    // too, all of them until a press has placed the caret.
                    let by_pointer = matches!(
                        caret,
                        Caret::Pointer { .. }
                            | Caret::Cell {
                                at: CellCaret::Pointer { .. },
                                ..
                            }
                    );
                    let selected = (!by_pointer).then(|| selection.clone());
                    let (marks, selection) = self.open_cell_marks(text, selected);
                    let marks = Some((marks, selection.clone()));
                    let shown = Self::text_shown(&marks, text);
                    let editor = self.new_region_editor(shown, &style, px(0.), false, window, cx);
                    let marks = marks.map(|(marks, _)| marks);
                    (editor, selection, None, None, marks, fingerprint(text))
                }
                None => {
                    // An item of a list keeps its marker as it is drawn,
                    // and what is written in is what comes after it.
                    let shown_as = self.number_shown(&range);
                    // Whether it is an item of a list of the page's own,
                    // whatever its marker is set in by: one that was a
                    // block, or the next one Return began under such a one.
                    let of_the_page = item_begun || self.item_starts_at(range.start);
                    let item =
                        item::OpenItem::of(source, shown_as, of_the_page, self.options, window, cx);
                    // A heading keeps its number signs to the document:
                    // what is written in is what it says.
                    let heading = match item {
                        Some(_) => None,
                        None => heading::OpenHeading::of(source),
                    };
                    let (lead, indent) = match (&item, &heading) {
                        (Some(item), _) => (item.lead.len(), item.indent),
                        (None, Some(heading)) => (heading.lead.len(), px(0.)),
                        (None, None) => (0, px(0.)),
                    };
                    let written = &source[lead..];
                    let caret = match caret {
                        Caret::End => Some(written.len()),
                        Caret::Offset(offset) => {
                            Some(offset.saturating_sub(lead).min(written.len()))
                        }
                        // Where the pointer is about to put it: until then
                        // the text is as it was drawn, marks and all out
                        // of sight, for the press to land on.
                        Caret::Pointer { .. } => None,
                        _ => Some(0),
                    };
                    // The marks of inline elements are left out of what
                    // the editor holds, but for those the caret is at.
                    let marks = self.open_marks(source, lead, caret.map(|caret| caret..caret));
                    let caret = match &marks {
                        Some((_, selection)) => selection.start,
                        None => caret.unwrap_or(0),
                    };
                    let style = SourceStyle::of(markdown::source_kind(source), self.options);
                    let editor = self.new_region_editor(
                        Self::text_shown(&marks, written),
                        &style,
                        indent,
                        text.is_empty(),
                        window,
                        cx,
                    );
                    let marks = marks.map(|(marks, _)| marks);
                    (
                        editor,
                        caret..caret,
                        item,
                        heading,
                        marks,
                        fingerprint(written),
                    )
                }
            };
            let opened_len = editor.read(cx).text().len();
            let pointer = match caret {
                Caret::Pointer {
                    position,
                    row_bounds,
                }
                | Caret::Cell {
                    at:
                        CellCaret::Pointer {
                            position,
                            row_bounds,
                        },
                    ..
                } => Some((position, row_bounds)),
                _ => None,
            };
            editor.update(cx, |editor, cx| {
                editor.set_selected_range(selection.clone(), cx);
                // A press that opened the block is made again on the
                // editor once that is laid out, and puts the caret under
                // the pointer. Until then the editor has no caret to
                // draw: given the focus here, it drew one at the head of
                // the block for the frame or two in between, and the
                // caret was seen to start there and jump to where the
                // press was. The press brings the focus as it lands.
                if pointer.is_none() {
                    editor.focus(window, cx);
                }
            });
            if pointer.is_some() {
                // The keys are the view's until then.
                self.focus_handle.focus(window, cx);
            }
            let subscriptions = vec![
                cx.subscribe_in(&editor, window, Self::on_region_event),
                cx.subscribe_in(&editor, window, Self::on_region_edits),
                // The status bar follows the caret, the menu of slash
                // commands what is typed, and the marks of inline elements
                // where the caret has come to.
                cx.observe_in(&editor, window, |this, _, window, cx| {
                    this.track_slash(cx);
                    this.tend_marks(window, cx);
                    cx.notify();
                }),
            ];
            self.region = Some(Region {
                editor,
                // Like code, a table is left with the arrow keys and never
                // joined with the text around it.
                kind: match table {
                    Some(_) => SourceKind::Verbatim,
                    None => markdown::source_kind(source),
                },
                table: table.map(|(open, _)| open),
                item,
                heading,
                marks,
                range,
                row: 0,
                tight: (false, false),
                in_list: false,
                rooms: 0,
                opened_as,
                replaced_height: None,
                made_room: None,
                slash: None,
                slash_typed: false,
                _subscriptions: subscriptions,
            });
            self.style_marks(cx);
            self.revealed_caret = None;
            // Nothing is known yet of where the new region is drawn.
            self.table_geometry.borrow_mut().remove(&REGION_ROW);
            self.cell_box.set(None);
            if let Some((position, row_bounds)) = pointer {
                self.pending_click = Some(PendingClick {
                    position,
                    row_bounds,
                    released: false,
                    pinned: false,
                });
                self.repeat_click_when_laid_out(window, cx);
                // The caret is about to go under the pointer; where it is
                // until then is no reason to scroll.
                self.revealed_caret = self
                    .region
                    .as_ref()
                    .map(|region| (region.editor.entity_id(), selection.start, opened_len));
            } else {
                self.reveal_caret_when_laid_out(window, cx);
            }
        } else {
            self.focus_handle.focus(window, cx);
        }
        self.parse(&text);
        let reveal = self.region.as_ref().map(|region| {
            if let Some(open) = &region.table {
                let space = self.space_above(region.range.start);
                return (
                    region.row,
                    space + self.table_height(open.table.row_count()),
                );
            }
            let editor = region.editor.read(cx);
            let style = SourceStyle::of_region(region, self.options);
            let rows = editor.display_map().wrap_row_count().max(1);
            let height = (style.size * style.line_height).round() * rows as f32;
            let space = self.space_above(region.range.start);
            (
                region.row,
                space + style.padding.0 + height + style.padding.1,
            )
        });
        self.sync_list(rows_before, reveal, cx);
        cx.notify();
    }

    /// The editor for a block's source, or for a cell of a table.
    fn new_region_editor(
        &self,
        source: &str,
        style: &SourceStyle,
        indent: Pixels,
        document_is_empty: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        // The text area is as wide as the page, less what the marker of
        // an item takes of it: see `render_region`.
        let width = self.list.viewport_bounds().size.width.max(px(240.)) - self.options.margin * 2.
            + EDITOR_RIGHT_MARGIN
            - indent;
        let source = source.to_string();
        cx.new(|cx| {
            let state = EditorState::new(window, cx);
            let state = if style.highlighted {
                state.language("markdown")
            } else {
                state
            };
            let mut state = state
                .line_number(false)
                .soft_wrap(true)
                .folding(false)
                .indent_guides(false)
                .tab_size(TabSize {
                    tab_size: 2,
                    hard_tabs: false,
                })
                .searchable(false)
                .scroll_beyond_last_line(Some(0))
                .cursor_surrounding_lines(Some(0))
                .placeholder(if document_is_empty {
                    "开始写作…"
                } else {
                    ""
                })
                .default_value(source);
            // The row is sized from the wrapped rows, which are otherwise
            // only known after the first layout.
            let mut text_style = window.text_style();
            text_style.font_family = style.font_family(cx);
            text_style.font_weight = style.weight;
            state.prewrap(text_style.font(), style.size, width, cx);
            state
        })
    }

    // Changes made in the region

    fn on_region_edits(
        &mut self,
        _: &Entity<EditorState>,
        _: &InputEditsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The menu of slash commands goes by what is typed.
        if let Some(region) = self.region.as_mut() {
            region.slash_typed = true;
        }
        self.track_slash(cx);
        if let Some(region) = self.region.as_ref().filter(|region| region.table.is_some()) {
            // A cell is one line. Line breaks, as pasted text may bring
            // them, become spaces before the text reaches the document.
            let editor = region.editor.clone();
            let text = editor.read(cx).value();
            if text.contains(['\n', '\r']) {
                let cursor = editor.read(cx).cursor();
                editor.update(cx, |editor, cx| {
                    editor.set_selected_range(0..text.len(), cx);
                    editor.replace(text.replace(['\n', '\r'], " "), window, cx);
                    editor.set_selected_range(cursor..cursor, cx);
                });
                return;
            }
        }
        // A number sign typed at the head of a heading is one of its
        // signs, which the editor does not hold.
        if self.type_into_heading_signs(window, cx) {
            return;
        }
        self.forward_region(window, cx);
        // What was written may have made a heading of the block, or made
        // of a heading something else. That is seen to once all that this
        // key set off has been done: Return goes on to end the paragraph,
        // and is heard from the editor that is open now.
        // Likewise code begun in what was text, whose letters all count
        // from then on, and the other way about.
        if self.heading_is_out_of_step(cx) || self.marks_are_out_of_step() {
            cx.defer_in(window, |this, window, cx| this.follow_heading(window, cx));
        }
    }

    /// Writes what the region's editor holds into the document, as the
    /// one change that turns the document's copy into the editor's.
    ///
    /// Comparing the two texts, instead of replaying the editor's edits,
    /// cannot drift: whatever the editor did, afterwards the document says
    /// what the editor shows. The texts are a block long, so this is cheap.
    pub(super) fn forward_region(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(region) = self.region.as_mut() else {
            return;
        };
        let (text, caret) = {
            let editor = region.editor.read(cx);
            (editor.value(), editor.cursor())
        };
        let old = {
            let document = self.document.read(cx).editor().read(cx).text();
            if document.len() != self.text_len || region.range.end > document.len() {
                // The text changed behind this view's back. Start over from
                // the document rather than write to the wrong place.
                self.reset(window, cx);
                return;
            }
            document.slice(region.range.clone()).to_string()
        };
        // What the editor holds is without the marks of the inline elements
        // it does not show.
        let written = match region.marks.as_mut() {
            Some(marks) => marks.source_of(&text, caret),
            None => text.to_string(),
        };
        let new = match region.table.as_mut() {
            // The editor holds one cell; the region is the whole table.
            Some(open) => open.source_with(&old, &written),
            // The editor holds what comes after the marker of an item, or
            // after the number signs of a heading.
            None => {
                let source = format!("{}{written}", region.lead());
                region.kind = markdown::source_kind(&source);
                source
            }
        };
        let change = Change::between(region.range.start, &old, &new);
        if change.is_noop() {
            return;
        }

        let grown = new.len() as isize - old.len() as isize;
        region.range.end = region.range.end.saturating_add_signed(grown);
        let row = region.row;
        for block in &mut self.blocks[row..] {
            block.move_by(grown);
        }
        self.text_len = self.text_len.saturating_add_signed(grown);
        let caret = change.end();
        self.document.update(cx, |document, cx| {
            document.apply_edit(
                TextEdit {
                    range: change.start..change.start + change.old.len(),
                    replacement: change.new,
                    selection: caret..caret,
                },
                window,
                cx,
            );
        });
        if self.finding.is_some() {
            // The blocks were moved along, not parsed again: the places
            // of what is looked for are found anew.
            let text = self.document.read(cx).text(cx);
            self.refresh_found(&text);
        }
        cx.notify();
    }

    fn on_region_event(
        &mut self,
        _: &Entity<EditorState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let InputEvent::PressEnter {
            secondary: false,
            shift: false,
        } = event
            && !self.in_table()
        {
            self.after_enter(window, cx);
        }
    }

    /// Finishes what Enter began: continues a list, or ends the paragraph
    /// and hands the text above the caret back to the renderer.
    fn after_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(region) = self.region.as_ref() else {
            return;
        };
        let cursor = region.text_start() + region.caret(cx);
        // Judged in the document, not in the region: whether a list goes on
        // or a code block is open depends on the lines above it too.
        let text = self.document.read(cx).text(cx);
        let edit = markdown::continue_list(&text, cursor)
            .or_else(|| markdown::break_paragraph(&text, cursor))
            .filter(|edit| {
                region.range.start <= edit.range.start && edit.range.end <= region.range.end
            });
        if let Some(edit) = edit {
            self.edit_region(edit, window, cx);
        }
        // The edit's changes are queued; split once they reached the
        // document, or the region would be cut at stale offsets.
        cx.defer_in(window, |this, window, cx| {
            this.split_above_caret(window, cx)
        });
    }

    /// Shrinks the region to start at the caret when everything above it is
    /// complete, so that it shows rendered.
    fn split_above_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(region) = self.region.as_ref() else {
            return;
        };
        // Of the region's source, which for an item of a list is more
        // than its editor holds.
        let (text, cursor) = {
            let lead = region.lead();
            (
                format!("{lead}{}", region.written(cx).0),
                lead.len() + region.caret(cx),
            )
        };
        let mut item_begun = false;
        let split = markdown::completed_above(&text, cursor)
            // An item begun under the one that was being written: that one
            // is done, and the new one is what is open.
            .or_else(|| {
                let begun = markdown::item_begun_at(&text, cursor);
                item_begun = begun.is_some();
                begun
            })
            .or_else(|| {
                // Nothing but blank lines above the caret: they set the
                // region apart from what is above it and need not be part
                // of it.
                let at_line_start = cursor > 0 && text[..cursor].ends_with('\n');
                (at_line_start && text[..cursor].trim().is_empty()).then_some(cursor)
            });
        let Some(split) = split else {
            return;
        };
        let range = region.range.start + split..region.range.end;
        let rows_before = self.rows_before(cx);
        self.document
            .update(cx, |document, cx| document.seal_history(cx));
        self.item_begun = item_begun;
        self.show_region(
            Some(range),
            Caret::Offset(cursor - split),
            rows_before,
            window,
            cx,
        );
    }

    /// Starts an empty paragraph below the block ending at `offset`, under
    /// the `lines_down` blank lines that follow the block. `offered` says
    /// that it was not asked for by writing; see [`Region::made_room`].
    fn insert_paragraph_at(
        &mut self,
        offset: usize,
        lines_down: usize,
        offered: bool,
        rows_before: RowsBefore,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.document.read(cx).text(cx);
        let offset = offset.min(text.len());
        let above_is_blank = text[..offset].trim().is_empty();
        let separator = if above_is_blank { "" } else { "\n\n" };
        let made = offset..offset + separator.len();
        // A blank line is a break: so many further on.
        let caret = (made.end + lines_down).min(text.len() + separator.len());
        if !separator.is_empty() {
            self.document.update(cx, |document, cx| {
                document.apply_edit(
                    TextEdit {
                        range: offset..offset,
                        replacement: separator.to_string(),
                        selection: caret..caret,
                    },
                    window,
                    cx,
                );
                // The separator alone is not worth an undo step: what is
                // typed next undoes along with it.
                document.glue_next_change(cx);
            });
        }
        self.show_region(Some(caret..caret), Caret::Start, rows_before, window, cx);
        if let Some(region) = self.region.as_mut().filter(|_| offered) {
            region.made_room = Some(made);
        }
    }

    /// Starts a paragraph at the end of the document, under the blank lines
    /// that end it. It is an offer: left empty, nothing has changed.
    pub fn append_paragraph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows_before = self.rows_before(cx);
        self.settle_region(0, window, cx);
        let text = self.document.read(cx).text(cx);
        let end = text.trim_end_matches(['\n', '\r']).len();
        let lines_down = if text[..end].trim().is_empty() {
            // Nothing but blank lines: on the last of them.
            text.len() - end
        } else {
            markdown::blank_lines_at_end(&text)
        };
        self.insert_paragraph_at(end, lines_down, true, rows_before, window, cx);
    }

    /// Starts a paragraph below the block being edited. `offered` as for
    /// [`Self::insert_paragraph_at`].
    fn insert_paragraph_below(
        &mut self,
        offered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(end) = self.region.as_ref().map(|region| region.range.end) else {
            return;
        };
        let rows_before = self.rows_before(cx);
        let end = self.settle_region(end, window, cx);
        self.insert_paragraph_at(end, 0, offered, rows_before, window, cx);
    }

    // Moving between blocks

    /// Moves the caret out of the region, up or down: onto the blank line
    /// next to it, if one was left there, and otherwise into the block above
    /// or below.
    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(line) = self.blank_line_beside(forward, cx) {
            self.edit_blank_line(line, window, cx);
            return true;
        }
        let Some(region) = self.region.as_ref() else {
            return false;
        };
        let target = if forward {
            self.blocks.get(region.row)
        } else {
            region.row.checked_sub(1).and_then(|ix| self.blocks.get(ix))
        };
        let target = target.map(|block| block.range.start);
        let kind = region.kind;
        match target {
            Some(offset) => {
                let caret = if forward { Caret::Start } else { Caret::End };
                self.edit_at(offset, caret, window, cx);
                true
            }
            // Below the last block there is nowhere to go, but out of a
            // code block or table there has to be a way.
            None if forward && kind == SourceKind::Verbatim => {
                // A way out, not something written: left empty, it goes.
                self.insert_paragraph_below(true, window, cx);
                true
            }
            None => false,
        }
    }

    /// The blank line next to the region, above it or below: the one an
    /// arrow key steps onto before it reaches the next block.
    fn blank_line_beside(&self, forward: bool, cx: &App) -> Option<BlankLine> {
        let region = self.region.as_ref()?;
        let text = self.document.read(cx).text(cx);
        if !forward {
            let rooms = self.rooms_above(region.range.start);
            return markdown::blank_line_start(&text, region.range.start, rooms.checked_sub(1)?)
                .map(BlankLine::At);
        }
        let below = self.blocks.get(region.row).map(|block| block.range.start);
        if self.empty_paragraph().is_some() {
            let rooms = match below {
                Some(start) => self.rooms_above(start),
                None => self.rooms_at_end(),
            };
            return (rooms > 0).then_some(BlankLine::Under(0));
        }
        match below {
            Some(start) => markdown::blank_line_start(&text, start, 0),
            None => markdown::blank_line_at_end(&text, 0),
        }
        .map(BlankLine::At)
    }

    /// Takes away one of the blank lines left under the region, as Delete
    /// at the end of it does before it joins anything: the opposite of
    /// Return, and what Backspace does to the lines above.
    fn remove_blank_line_below(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(region) = self.region.as_ref().filter(|region| region.table.is_none()) else {
            return false;
        };
        let below = self.blocks.get(region.row).map(|block| block.range.start);
        let rooms = match below {
            Some(start) => self.rooms_above(start),
            None => self.rooms_at_end(),
        };
        let text = self.document.read(cx).text(cx);
        // The break that ends the last of them: all of them are alike.
        let end = below.unwrap_or(text.len());
        if rooms == 0 || end <= region.range.end || !text[..end].ends_with('\n') {
            return false;
        }
        let range = region.range.clone();
        let caret = match region.range.is_empty() {
            true => Caret::Start,
            false => Caret::End,
        };
        let rows_before = self.rows_before(cx);
        self.document.update(cx, |document, cx| {
            document.seal_history(cx);
            document.apply_edit(
                TextEdit {
                    range: end - 1..end,
                    replacement: String::new(),
                    selection: range.end..range.end,
                },
                window,
                cx,
            );
        });
        self.show_region(Some(range), caret, rows_before, window, cx);
        true
    }

    /// Joins the region with the block above it, as Backspace at the start
    /// of a paragraph does.
    fn merge_with_previous(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(region) = self.region.as_ref() else {
            return false;
        };
        // Blank lines left above it on purpose go first, one a press, as
        // Return put them there; only then is it joined on.
        let text = self.document.read(cx).text(cx);
        if markdown::extra_blank_lines_before(&text, region.range.start) > 0 {
            let start = region.range.start;
            let line = text[..start - 1].rfind('\n').map_or(0, |ix| ix + 1)..start;
            let range = start - line.len()..region.range.end - line.len();
            let rows_before = self.rows_before(cx);
            self.document.update(cx, |document, cx| {
                document.seal_history(cx);
                document.apply_edit(
                    TextEdit {
                        range: line.clone(),
                        replacement: String::new(),
                        selection: line.start..line.start,
                    },
                    window,
                    cx,
                );
            });
            self.show_region(Some(range), Caret::Start, rows_before, window, cx);
            return true;
        }
        let Some(previous) = region.row.checked_sub(1).map(|ix| &self.blocks[ix]) else {
            return false;
        };
        // A table with nothing written in it goes, as an empty paragraph
        // would: going into it instead, the user pressed again and again
        // and was only ever taken back into its last cell.
        if region.table.is_none() && self.is_untouched_table_at(region.row - 1, &text) {
            let above = region.row - 1;
            self.delete_table_beside(above, true, window, cx);
            return true;
        }
        // Only plain text is joined on. A list item would bring its marker
        // along, and code its fence.
        let source = format!("{}{}", region.lead(), region.written(cx).0);
        let joins = region.kind != SourceKind::Verbatim
            && !region.range.is_empty()
            && !markdown::opens_with_marker(&source)
            && joins_as_text(&previous.node);
        let gap = previous.range.end..region.range.start;
        let merged = previous.range.start..region.range.end - gap.len();
        let caret = previous.range.len();
        if !joins {
            // Nothing sensible to join: just move up. An empty region is
            // removed as it closes.
            self.discard_empty = true;
            self.edit_at(merged.start, Caret::End, window, cx);
            return true;
        }
        let rows_before = self.rows_before(cx);
        self.document.update(cx, |document, cx| {
            document.seal_history(cx);
            document.apply_edit(
                TextEdit {
                    range: gap.clone(),
                    replacement: String::new(),
                    selection: gap.start..gap.start,
                },
                window,
                cx,
            );
        });
        self.show_region(Some(merged), Caret::Offset(caret), rows_before, window, cx);
        true
    }

    /// Joins the block below with the region, as Delete at the end of a
    /// paragraph does.
    fn merge_with_next(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Blank lines left under it on purpose go first, one a press.
        if self.remove_blank_line_below(window, cx) {
            return true;
        }
        let Some(region) = self.region.as_ref() else {
            return false;
        };
        // An empty table below goes, as one above does with Backspace.
        let text = self.document.read(cx).text(cx);
        if region.table.is_none() && self.is_untouched_table_at(region.row, &text) {
            let below = region.row;
            self.delete_table_beside(below, false, window, cx);
            return true;
        }
        let Some(next) = self.blocks.get(region.row) else {
            return false;
        };
        if region.kind == SourceKind::Verbatim || next.marked || !joins_as_text(&next.node) {
            return false;
        }
        let gap = region.range.end..next.range.start;
        let merged = region.range.start..next.range.end - gap.len();
        let caret = region.range.len();
        let rows_before = self.rows_before(cx);
        self.document.update(cx, |document, cx| {
            document.seal_history(cx);
            document.apply_edit(
                TextEdit {
                    range: gap.clone(),
                    replacement: String::new(),
                    selection: gap.start..gap.start,
                },
                window,
                cx,
            );
        });
        self.show_region(Some(merged), Caret::Offset(caret), rows_before, window, cx);
        true
    }

    /// Whether the caret is alone on the first or last visual row of the
    /// region, so that an arrow key leaves it.
    fn caret_at_edge(&self, last: bool, cx: &App) -> bool {
        let Some(region) = self.region.as_ref() else {
            return false;
        };
        let editor = region.editor.read(cx);
        if !editor.selected_range().is_empty() {
            return false;
        }
        let point = editor.text().offset_to_point(editor.cursor());
        let map = editor.display_map();
        let row = map
            .buffer_pos_to_display_pos(BufferPoint::new(point.row, point.column))
            .row;
        if last {
            row + 1 >= map.display_row_count()
        } else {
            row == 0
        }
    }

    /// Whether the caret sits at the very start or end of the region with
    /// nothing selected.
    fn caret_at_end(&self, end: bool, cx: &App) -> bool {
        let Some(region) = self.region.as_ref() else {
            return false;
        };
        let editor = region.editor.read(cx);
        let selection = editor.selected_range();
        selection.is_empty() && selection.start == if end { editor.text().len() } else { 0 }
    }

    // Commands

    /// Runs a formatting command on the region. Without one, a paragraph is
    /// started at the end of the document for it.
    pub fn format(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        command: impl FnOnce(&str, Range<usize>) -> TextEdit,
    ) {
        // A command for the selected text does not reach the whole of it.
        self.let_go_of_all(cx);
        if self.region.is_none() {
            self.append_paragraph(window, cx);
        }
        // The command reads the source and says what to make of it: the
        // editor is given every mark back to have it made in.
        self.show_all_marks(window, cx);
        let Some(region) = self.region.as_ref() else {
            return;
        };
        if !region.lead().is_empty() {
            // The command is given the source of an item or a heading,
            // marker or number signs and all, and what it makes of those
            // is made of them in the document.
            let at = region.range.start;
            let Some((source, selection)) = self.region_source(cx) else {
                return;
            };
            let edit = command(&source, selection);
            let edit = TextEdit {
                range: at + edit.range.start..at + edit.range.end,
                replacement: edit.replacement,
                selection: at + edit.selection.start..at + edit.selection.end,
            };
            self.edit_region(edit, window, cx);
            return;
        }
        region.editor.update(cx, |editor, cx| {
            let edit = command(&editor.value(), editor.selected_range());
            editor.set_selected_range(edit.range, cx);
            editor.replace(edit.replacement, window, cx);
            editor.set_selected_range(edit.selection, cx);
            editor.focus(window, cx);
        });
    }

    /// Takes back the latest change to the document and shows where it was.
    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.replay(false, window, cx);
    }

    pub fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.replay(true, window, cx);
    }

    fn replay(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        let rows_before = self.rows_before(cx);
        // The region is dropped as it is: tidying it would be a change of
        // its own, and there would be nothing left to redo.
        self.region = None;
        let caret = self.document.update(cx, |document, cx| {
            let caret = if redo {
                document.redo(window, cx)
            } else {
                document.undo(window, cx)
            };
            document.refresh(cx);
            caret
        });
        let Some(caret) = caret else {
            self.show_region(None, Caret::Start, rows_before, window, cx);
            return;
        };

        // Open what changed, with the caret where the change ended.
        let text = self.document.read(cx).text(cx);
        self.parse(&text);
        let range = self
            .blocks
            .iter()
            .map(|block| block.range.clone())
            .find(|range| caret <= range.end);
        match range {
            Some(range) if range.start <= caret => {
                let offset = caret - range.start;
                self.show_region(Some(range), Caret::Offset(offset), rows_before, window, cx);
            }
            // The caret is between blocks: what was there is gone.
            _ => {
                self.show_region(None, Caret::Start, rows_before, window, cx);
                self.reveal_offset(caret, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    // `super::*` also carries GPUI's `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    use super::*;

    /// Whether a block shows a link that a definition elsewhere gives.
    fn links_by_reference(block: &Block, identifier: &str) -> bool {
        format!("{:?}", block.node).contains(&format!("identifier: Some({identifier:?})"))
    }

    /// The blocks of `text`, parsed a stretch at a time with nothing kept.
    fn by_stretches(text: &str, parts: &[Range<usize>]) -> Reparsed {
        let extensions = Arc::new(preview::markdown_extensions(preview::embedded_images()));
        parse_stretches(text, parts, Vec::new(), Vec::new(), &extensions)
    }

    /// What a block is, apart from where it is: the parser's own account
    /// of it, with the numbers in it left out. Those are places in the
    /// text it was parsed from, which is not always the whole document.
    fn what_it_is(block: &Block) -> String {
        let told = format!("{:?}", block.node);
        let mut out = String::with_capacity(told.len());
        let mut in_number = false;
        for ch in told.chars() {
            if ch.is_ascii_digit() {
                if !in_number {
                    out.push('#');
                }
                in_number = true;
            } else {
                in_number = false;
                out.push(ch);
            }
        }
        // The number an item of a list is shown with is not a place.
        if let BlockNode::List { ordered, start, .. } = &block.node {
            out.push_str(&format!(" ordered={ordered} start={start:?}"));
        }
        out
    }

    /// Fails unless `blocks` are the blocks `expected`, each where it is
    /// expected and what it is expected to be.
    fn assert_same_blocks(blocks: &[Block], expected: &[Block], text: &str) {
        let told = |blocks: &[Block]| -> Vec<(Range<usize>, Option<Range<usize>>, String)> {
            blocks
                .iter()
                .map(|block| {
                    let task = block.task.as_ref().map(|(marker, _)| marker.clone());
                    (block.range.clone(), task, what_it_is(block))
                })
                .collect()
        };
        let (told, expected) = (told(blocks), told(expected));
        // The first that differs says more than all of them.
        let differs = told
            .iter()
            .zip(&expected)
            .position(|(told, expected)| told != expected)
            .unwrap_or(told.len().min(expected.len()));
        assert!(
            told == expected,
            "{} blocks, {} expected; the first to differ is {differs}:\n{:?}\n{:?}\nin {:?}",
            told.len(),
            expected.len(),
            told.get(differs),
            expected.get(differs),
            &text[..text.len().min(300)]
        );
    }

    #[test]
    fn a_link_defined_beyond_the_open_block_stays_a_link() {
        let text = "[网站][id]\n\n正在编辑\n\n[id]: https://example.com\n\n后面 [另一个][up]\n";
        let text = &format!("[up]: https://up.example\n\n{text}");
        let open = text.find("正在编辑").unwrap();
        let open = open..open + "正在编辑".len();
        let reparsed = by_stretches(text, &[0..open.start, open.end..text.len()]);
        let (above, below) = reparsed.blocks.split_at(reparsed.blocks_in_part[0]);

        // The parts are what they were; the definitions written after each
        // stretch to parse it are not among its blocks.
        assert_eq!(above.len(), 2);
        assert_eq!(below.len(), 2);
        assert!(
            above
                .iter()
                .chain(below)
                .all(|block| block.range.end <= text.len())
        );
        assert_eq!(&text[above[1].range.clone()], "[网站][id]");
        assert_eq!(&text[below[1].range.clone()], "后面 [另一个][up]");
        // Above, the link defined below; below, the one defined above.
        assert!(links_by_reference(&above[1], "id"), "{:?}", above[1].node);
        assert!(links_by_reference(&below[1], "up"), "{:?}", below[1].node);
    }

    #[test]
    fn a_document_parsed_a_stretch_at_a_time_is_the_document_parsed_whole() {
        let extensions = Arc::new(preview::markdown_extensions(preview::embedded_images()));
        let whole = |text: &str| {
            let mut blocks = Vec::new();
            parse_blocks(text, 0, &extensions, &mut blocks);
            blocks
        };
        let guide = crate::SYNTAX_GUIDE;
        let cases = [
            guide.to_string(),
            "- a\n\n\n- b\n\n  more of b\n\n1. one\n\n1. two\n\ntext\n\n- [ ] task\n\n- [x] done\n".to_string(),
            "---\n\n- a\n- b\n\n> quote\n\n---\n\ntext\n".to_string(),
            "---\ntitle: x\n---\n\n# T\n\ntext\n\n```\ncode\n\nmore\n```\n\nend\n".to_string(),
            "| a | b |\n| - | - |\n| 1 | 2 |\n\ntext\n\n    code\n\n    more\n\nend\n".to_string(),
            // What is defined in one stretch and referred to from others:
            // at the edge of the page, in an item of a list, in a quote,
            // under a paragraph, and twice over.
            "see [one][a], [two][B] and a note[^n]\n\n[a]: https://a.example\n\n- item\n\n  [b]: https://b.example\n\n> [^n]: the note\n\nagain [one][a][^n]\n".to_string(),
            "[a]: https://first.example\n\nsee [one][a] and [^n]\n\ntext\n[^n]: under text\n\n[a]: https://second.example\n\nand [one][a] here[^n]\n".to_string(),
            "text [x][a]\nmore\n[a]: not a definition\n\nend [x][a]\n".to_string(),
        ];
        for text in &cases {
            let cut = by_stretches(text, &[0..text.len()]);
            assert!(cut.stretches.len() > 1, "{text:?} is cut into stretches");
            assert_same_blocks(&cut.blocks, &whole(text), text);
        }
        // And whatever is written. What the parser itself gives up on is
        // left out: parsed whole, all of such a document is shown as its
        // source, and by stretches only the stretch that cannot be read.
        let mut compared = 0;
        for text in markdown::random_documents(1500) {
            let shown = markdown::show_blank_lines_inside_blocks(&text);
            if !markdown::parser_reads(&text) || !markdown::parser_reads(&shown.text) {
                continue;
            }
            let cut = by_stretches(&text, &[0..text.len()]);
            assert_same_blocks(&cut.blocks, &whole(&text), &text);
            compared += 1;
        }
        assert!(compared > 1400, "only {compared} documents were compared");
    }

    #[test]
    fn a_long_document_parsed_on_several_threads_is_the_document_parsed_whole() {
        // Long enough to be shared out among threads; each copy with a
        // paragraph of its own, so the stretches differ.
        let text: String = (0..12)
            .map(|copy| format!("第 {copy} 份\n\n{}\n\n", crate::SYNTAX_GUIDE.trim_end()))
            .collect();
        assert!(text.len() > parse::PARSED_TOGETHER_FROM);
        let extensions = Arc::new(preview::markdown_extensions(preview::embedded_images()));
        let mut whole = Vec::new();
        parse_blocks(&text, 0, &extensions, &mut whole);
        // Twice over: which thread takes which stretch differs from run to
        // run, and what comes of it must not.
        for _ in 0..2 {
            let cut = by_stretches(&text, &[0..text.len()]);
            assert_same_blocks(&cut.blocks, &whole, &text);
        }
        // Around an open block too, the parts parsed apart.
        let middle = text.find("第 6 份").unwrap();
        let parts = [0..middle, middle + 10..text.len()];
        let cut = by_stretches(&text, &parts);
        let mut above = Vec::new();
        parse_blocks(&text[..middle], 0, &extensions, &mut above);
        assert_same_blocks(&cut.blocks[..cut.blocks_in_part[0]], &above, &text);
    }

    #[test]
    fn moving_the_caret_parses_only_what_changed() {
        let extensions = Arc::new(preview::markdown_extensions(preview::embedded_images()));
        // A long document: the guide many times over, each copy with a
        // paragraph of its own so that no two stretches are the same.
        let text: String = (0..40)
            .map(|copy| format!("第 {copy} 份\n\n{}\n\n", crate::SYNTAX_GUIDE.trim_end()))
            .collect();
        let first = parse_stretches(&text, &[0..text.len()], Vec::new(), Vec::new(), &extensions);
        assert!(first.parsed > 400, "{} stretches", first.parsed);
        let mut ids = 0;
        let mut blocks = first.blocks;
        for block in &mut blocks {
            ids += 1;
            block.id = ids;
        }

        // A block in the middle opens: what is above it and what is below
        // it are the stretches they were, but for the one it was in.
        let opened = blocks[blocks.len() / 2].range.clone();
        let around = [0..opened.start, opened.end..text.len()];
        let expected = by_stretches(&text, &around);
        let moved = parse_stretches(&text, &around, blocks, first.stretches, &extensions);
        assert!(
            moved.parsed <= 2,
            "{} stretches were parsed again",
            moved.parsed
        );
        assert_same_blocks(&moved.blocks, &expected.blocks, "a block opened");
        assert_eq!(moved.blocks_in_part, expected.blocks_in_part);
        // The blocks kept are the very ones there were.
        let kept = moved.blocks.iter().filter(|block| block.id != 0).count();
        assert!(
            kept + 3 >= moved.blocks.len(),
            "{kept} of {}",
            moved.blocks.len()
        );

        // Text is typed into it, which moves everything below; it closes,
        // and the document is whole again.
        let written = "新写的一段，比原来长。";
        let typed = format!("{}{written}{}", &text[..opened.start], &text[opened.end..]);
        let whole = by_stretches(&typed, &[0..typed.len()]);
        // As it is typed, the blocks below are moved along with their
        // text, without being parsed.
        let mut blocks = moved.blocks;
        let grown = written.len() as isize - opened.len() as isize;
        for block in &mut blocks[moved.blocks_in_part[0]..] {
            block.move_by(grown);
        }
        let closed = parse_stretches(
            &typed,
            &[0..typed.len()],
            blocks,
            moved.stretches,
            &extensions,
        );
        assert!(
            closed.parsed <= 2,
            "{} stretches were parsed again",
            closed.parsed
        );
        assert_same_blocks(&closed.blocks, &whole.blocks, "a block closed");
        // The box of a task far below is where the text now has it.
        let task = closed
            .blocks
            .iter()
            .rev()
            .find_map(|block| block.task.clone())
            .expect("the guide has tasks");
        assert!(matches!(&typed[task.0], "[ ]" | "[x]" | "[X]"));
    }

    /// What parsing costs, for a look at it now and then:
    /// `cargo test --release --lib what_a_move_of_the_caret_costs -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn what_a_move_of_the_caret_costs() {
        let extensions = Arc::new(preview::markdown_extensions(preview::embedded_images()));
        for copies in [1usize, 20, 100, 300] {
            let text: String = (0..copies)
                .map(|copy| format!("第 {copy} 份\n\n{}\n\n", crate::SYNTAX_GUIDE.trim_end()))
                .collect();
            println!("{} KB, {} lines", text.len() / 1024, text.lines().count());
            let started = Instant::now();
            let mut whole = Vec::new();
            parse_blocks(&text, 0, &extensions, &mut whole);
            println!(
                "  parsed whole, as every move used to     {:>10.2?}",
                started.elapsed()
            );

            let started = Instant::now();
            let first =
                parse_stretches(&text, &[0..text.len()], Vec::new(), Vec::new(), &extensions);
            println!(
                "  parsed by stretches, the first time     {:>10.2?}",
                started.elapsed()
            );

            let (mut blocks, mut stretches) = (first.blocks, first.stretches);
            let mut spent = Duration::ZERO;
            let moves = 20;
            for step in 0..moves {
                let opened = blocks[blocks.len() / 3 + step].range.clone();
                let started = Instant::now();
                let around = [0..opened.start, opened.end..text.len()];
                let moved = parse_stretches(&text, &around, blocks, stretches, &extensions);
                spent += started.elapsed();
                (blocks, stretches) = (moved.blocks, moved.stretches);
            }
            println!(
                "  a move of the caret, now                {:>10.2?}",
                spent / moves as u32
            );
        }
    }

    #[test]
    fn nesting_past_reason_is_shown_as_source() {
        let extensions = Arc::new(preview::markdown_extensions(preview::embedded_images()));
        let deep = format!("{}body", "> ".repeat(20_000));
        let started = Instant::now();
        let mut blocks = Vec::new();
        parse_blocks(&deep, 0, &extensions, &mut blocks);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(blocks.len(), 1);
        assert!(matches!(blocks[0].node, BlockNode::Unknown));
        assert_eq!(blocks[0].raw.as_deref(), Some(deep.as_str()));
    }
}
