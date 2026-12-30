//! Tables in the live view: a grid in which one cell at a time is edited.
//!
//! A table is drawn by this view, rendered or open, so that opening a cell
//! leaves every other cell where it was. The open cell holds an editor with
//! that cell's source; the table as a whole is still one region of the
//! document, and what is typed is written into the cell's place in it.

use std::{ops::Range, sync::Arc};

use gpui_kit::base::text::editor_host::{
    BlockNode, ColumnAlign as NodeAlign, FlowPosition, parse_markdown,
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, h_flex,
    input::{Editor, EditorState},
    text::MarkdownExtensions,
    tooltip::Tooltip,
};
use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};

use super::{Caret, CellCaret, EDITOR_PADDING, EDITOR_RIGHT_MARGIN, LiveEditor, REGION_ROW};
use crate::{
    actions::editor_context_menu,
    markdown::{self, ColumnAlign, Table, TableLayout, TextEdit},
    preview,
};

/// Space inside a cell, left and right and above and below, as the
/// renderer's own tables have it.
const CELL_PADDING: (Pixels, Pixels) = (px(12.), px(7.));
/// From a line of text in a cell to the far side of the cell's border.
pub(super) const CELL_EDGE: Pixels = px(8.);
/// The narrowest a column gets while there is room.
const CELL_MIN_WIDTH: Pixels = px(48.);
/// How far the open cell's text box hangs into the cell's padding. The
/// editor wraps at the box's edge and the text that sizes the cell a little
/// before it, so the editor never takes more lines than the cell has.
const CELL_SLACK: Pixels = px(3.);
/// How much wider than its text the box is at least. Layout rounds to
/// whole pixels of the screen; text given exactly its width may lose a
/// fraction of one and wrap.
const CELL_SPARE: Pixels = px(1.);
const TABLE_RADIUS: Pixels = px(6.);
/// Thickness of the strips along the bottom and right edge of a table that
/// add a row or a column. The bottom one has to fit in the gap below the
/// table.
const STRIP: Pixels = px(10.);
/// Size of the handle beside the open cell's row and of the one above its
/// column, and how far they stand off the table.
const HANDLE: Pixels = px(18.);
const HANDLE_GAP: Pixels = px(4.);
/// The menu a handle opens: how wide it is, the space around its items, how
/// high an item is, how large the buttons that align a column are, and how
/// far under the handle the menu opens.
const MENU_WIDTH: Pixels = px(172.);
const MENU_PADDING: Pixels = px(4.);
const MENU_ITEM: Pixels = px(28.);
const MENU_ALIGN: Pixels = px(24.);
const MENU_GAP: Pixels = px(4.);
/// Names the hover state of a table, which shows its strips.
pub(super) const TABLE_GROUP: &str = "live-table";
/// Height of the line of hints under the page while a table is edited.
const BAR_HEIGHT: Pixels = px(30.);
/// The table the insert command starts with.
const NEW_TABLE: (usize, usize) = (3, 3);

/// What a column past the header shows where its name would be.
const UNNAMED_COLUMN: &str = "列名";

/// The cells of a table, each a paragraph to render.
pub(super) struct TableCells {
    pub aligns: Vec<ColumnAlign>,
    /// A row may be short of cells.
    pub rows: Vec<Vec<BlockNode>>,
    /// How many of the columns the header has. The others hold cells a
    /// row has past the header: shown, but with no name yet.
    pub header_columns: usize,
}

impl TableCells {
    pub fn of(node: &BlockNode) -> Option<Self> {
        let BlockNode::Table(table) = node else {
            return None;
        };
        let rows: Vec<Vec<BlockNode>> = table
            .rows()
            .map(|row| row.map(|cell| BlockNode::Paragraph(cell.clone())).collect())
            .collect();
        let columns = rows
            .iter()
            .map(Vec::len)
            .max()
            .unwrap_or(0)
            .max(table.column_aligns().len());
        if rows.is_empty() || columns == 0 {
            return None;
        }
        let mut aligns: Vec<ColumnAlign> = table
            .column_aligns()
            .iter()
            .map(|align| match align {
                NodeAlign::None => ColumnAlign::None,
                NodeAlign::Left => ColumnAlign::Left,
                NodeAlign::Center => ColumnAlign::Center,
                NodeAlign::Right => ColumnAlign::Right,
            })
            .collect();
        aligns.resize(columns, ColumnAlign::None);
        Some(Self {
            header_columns: aligns.len(),
            aligns,
            rows,
        })
    }

    /// For a table with cells past its header: all of its columns, those
    /// under the header and those without a name. The renderer leaves the
    /// latter out; they are what the user wrote, so this view shows them.
    /// `None` for any other table.
    pub fn with_unnamed_columns(
        source: &str,
        extensions: &Arc<MarkdownExtensions>,
    ) -> Option<Self> {
        let table = Table::parse(source)?;
        if table.header_columns() == table.column_count() {
            return None;
        }
        // Read as the renderer would read it with every column named.
        let headed = table.with_every_column_headed().to_markdown();
        let mut cells = Self::parse(&headed, extensions)?;
        cells.aligns = table.aligns().to_vec();
        cells.header_columns = table.header_columns();
        Some(cells)
    }

    /// Parses `source`, which is to be one table and nothing else.
    fn parse(source: &str, extensions: &Arc<MarkdownExtensions>) -> Option<Self> {
        // As in `parse_blocks`: the parser may panic on what it is given.
        let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            parse_markdown(source, extensions.clone())
        }));
        match parsed.ok()?.ok()?.as_slice() {
            [node] => Self::of(node),
            _ => None,
        }
    }
}

/// What a region that is a table keeps besides its editor, which holds the
/// source of one cell.
pub(super) struct TableRegion {
    /// The table as the document has it.
    pub table: Table,
    /// Row and column of the cell that is open.
    pub cell: (usize, usize),
    /// The other cells, as they were when the cell was opened.
    pub cells: TableCells,
    /// Where the open cell's source starts in the region's.
    cell_start: usize,
    /// The open cell's source as the document has it, and the text of the
    /// editor that it stands for.
    written: String,
    text: String,
    /// The source is written so that a cell can be replaced in place.
    regular: bool,
    /// A cell was rewritten in place, which may have left the columns of
    /// the source out of line.
    pub dirty: bool,
    /// The open cell had nothing in it when it was opened: a Backspace or
    /// Delete there may be for the table (see `deletes_the_table`). One
    /// that has been emptied, by a held key say, goes on to take nothing.
    pub opened_empty: bool,
}

impl TableRegion {
    /// Opens the cell `caret` asks for, if `source` is a table. Returns what
    /// to select in the cell's text as well.
    pub fn open(
        source: &str,
        caret: &Caret,
        extensions: &Arc<MarkdownExtensions>,
    ) -> Option<(Self, Range<usize>)> {
        let layout = TableLayout::of(source)?;
        let table = Table::parse(source)?;
        let cells = TableCells::with_unnamed_columns(source, extensions)
            .or_else(|| TableCells::parse(source, extensions))?;
        let (rows, columns) = (table.row_count(), table.column_count());
        if cells.rows.len() != rows || cells.aligns.len() != columns {
            // The renderer reads this source another way; it is safer
            // edited as source.
            return None;
        }

        // An offset into the source, for a caret that names one.
        let offset_in = |cell: (usize, usize), offset: usize| {
            let span = layout.cell(cell.0, cell.1).unwrap_or(0..0);
            let offset = offset.clamp(span.start, span.end);
            // Escaped pipes read one byte shorter than they are written.
            source
                .get(span.start..offset)
                .map_or(0, |before| before.replace("\\|", "|").len())
        };
        let (cell, at) = match *caret {
            Caret::Start | Caret::Pointer { .. } => ((0, 0), CellCaret::Start),
            Caret::End => ((rows - 1, columns - 1), CellCaret::End),
            Caret::Offset(offset) => {
                let cell = layout.cell_at(source, offset);
                (cell, CellCaret::Offset(offset_in(cell, offset)))
            }
            // The caller knows where the table is in the document.
            Caret::Document(_) => ((0, 0), CellCaret::Start),
            Caret::Cell { row, column, at } => ((row.min(rows - 1), column.min(columns - 1)), at),
        };
        let text = table.cell(cell.0, cell.1);
        let selection = match at {
            CellCaret::Start | CellCaret::Pointer { .. } => 0..0,
            CellCaret::End => text.len()..text.len(),
            CellCaret::All => 0..text.len(),
            CellCaret::Offset(offset) => {
                let mut offset = offset.min(text.len());
                while !text.is_char_boundary(offset) {
                    offset -= 1;
                }
                offset..offset
            }
        };
        let span = layout.cell(cell.0, cell.1)?;
        let opened_empty = text.trim().is_empty();
        Some((
            Self {
                opened_empty,
                text: text.to_string(),
                table,
                cell,
                cells,
                cell_start: span.start,
                written: source[span].to_string(),
                regular: layout.is_regular(),
                dirty: false,
            },
            selection,
        ))
    }

    /// The source of the table once the open cell reads `text`, given the
    /// source `old` it has now.
    pub fn source_with(&mut self, old: &str, text: &str) -> String {
        let text = markdown::trim_cell(text);
        if text == self.text {
            // Nothing was typed: the source stays as it was written, down
            // to how its author spaced and escaped it.
            return old.to_string();
        }
        let (row, column) = self.cell;
        self.text = text.to_string();
        self.table.set_cell(row, column, text);
        let cell = markdown::cell_source(text);
        let span = self.cell_start..self.cell_start + self.written.len();
        if self.regular && old.get(span.clone()) == Some(self.written.as_str()) {
            // Only the cell changes; the columns are lined up again when
            // the table is left.
            self.written = cell;
            self.dirty = true;
            return format!("{}{}{}", &old[..span.start], self.written, &old[span.end..]);
        }
        // A row written loosely cannot be patched, nor a cell that is not
        // where it was left. The table is written anew.
        let new = self.table.to_markdown();
        if let Some(span) = TableLayout::of(&new).and_then(|layout| layout.cell(row, column)) {
            self.cell_start = span.start;
            self.written = new[span].to_string();
        }
        if let Some(layout) = TableLayout::of(&new) {
            // A table with columns past its header is written anew each time.
            self.regular = layout.is_regular();
        }
        new
    }

    /// Where a caret `cursor` bytes into the open cell's text is in the
    /// region's source.
    pub fn caret_offset(&self, text: &str, cursor: usize) -> usize {
        let before = text.get(..cursor).unwrap_or(text);
        // Padding before the text, which `cell_source` leaves out.
        let lead = before.len() - before.trim_start_matches([' ', '\t']).len();
        let written = markdown::cell_source(&before[lead..]).len();
        self.cell_start + written.min(self.written.len())
    }
}

/// Where a table's cells were last drawn.
pub(super) struct TableGeometry {
    /// The row of the list the table is in, as drawn at the same time.
    row: Bounds<Pixels>,
    columns: usize,
    /// Row by row.
    cells: Vec<Bounds<Pixels>>,
}

impl TableGeometry {
    fn cell(&self, cell: (usize, usize)) -> Option<Bounds<Pixels>> {
        self.cells.get(cell.0 * self.columns + cell.1).copied()
    }
}

/// The menus of the table being edited: what can be done to the open cell's
/// row, and to its column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableMenu {
    Row,
    Column,
}

/// A change to the shape of the table being edited, around its open cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableCommand {
    InsertRowAbove,
    InsertRowBelow,
    InsertColumnLeft,
    InsertColumnRight,
    DeleteRow,
    DeleteColumn,
    /// Removes all of it.
    DeleteTable,
    /// Sets how the open cell's column is aligned; a second time clears it.
    Align(ColumnAlign),
}

/// How wide `text` has to be given to stay on one line, to the next whole
/// pixel of the screen. `faces` are the stretches of it set in bold or in
/// italics, which run wider than the rest.
///
/// Wrapping adds up the widths of the characters one by one. That leaves
/// out kerning, so it can come to more than the line measures set as a
/// whole; the larger of the two is what keeps the text from wrapping.
fn unwrapped_width(
    text: &str,
    font: &Font,
    faces: &[(Range<usize>, HighlightStyle)],
    font_size: Pixels,
    window: &Window,
) -> Pixels {
    let system = window.text_system();
    let font_at = |offset: usize| {
        let mut font = font.clone();
        if let Some((_, face)) = faces.iter().find(|(range, _)| range.contains(&offset)) {
            font.weight = face.font_weight.unwrap_or(font.weight);
            font.style = face.font_style.unwrap_or(font.style);
        }
        font
    };
    let run = |len: usize, font: Font| TextRun {
        len,
        font,
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let mut runs: Vec<TextRun> = Vec::new();
    let mut by_character = px(0.);
    let mut buffer = [0; 4];
    for (offset, character) in text.char_indices() {
        let font = font_at(offset);
        let written = character.encode_utf8(&mut buffer).to_string();
        let len = written.len();
        by_character += system
            .shape_line(written.into(), font_size, &[run(len, font.clone())], None)
            .width;
        match runs.last_mut() {
            Some(last) if last.font == font => last.len += len,
            _ => runs.push(run(len, font)),
        }
    }
    let whole = match text.is_empty() {
        true => px(0.),
        false => {
            system
                .shape_line(text.to_string().into(), font_size, &runs, None)
                .width
        }
    };
    let width = whole.max(by_character);
    let scale = window.scale_factor();
    px((f32::from(width) * scale).ceil() / scale)
}

/// How far `position` is outside of `bounds`, squared.
fn distance(bounds: &Bounds<Pixels>, position: Point<Pixels>) -> f32 {
    let outside =
        |low: Pixels, high: Pixels, at: Pixels| f32::from((low - at).max(at - high).max(px(0.)));
    let dx = outside(bounds.left(), bounds.right(), position.x);
    let dy = outside(bounds.top(), bounds.bottom(), position.y);
    dx * dx + dy * dy
}

impl LiveEditor {
    /// Whether the block being edited is a table.
    pub fn in_table(&self) -> bool {
        self.open_table().is_some()
    }

    /// Row and column of the table cell being edited.
    pub fn table_cell(&self) -> Option<(usize, usize)> {
        Some(self.open_table()?.cell)
    }

    /// Where a cell of the table in `row` of the list was last drawn.
    pub fn cell_bounds(&self, row: usize, cell: (usize, usize)) -> Option<Bounds<Pixels>> {
        let id = self.row_ids().get(row).copied()?;
        self.table_geometry.borrow().get(&id)?.cell(cell)
    }

    fn open_table(&self) -> Option<&TableRegion> {
        self.region.as_ref()?.table.as_ref()
    }

    /// Height of a line of text in a cell.
    fn cell_line_height(&self) -> Pixels {
        (self.options.font_size * preview::line_height(self.options.spacing)).round()
    }

    // Finding cells

    /// The cell drawn nearest to `position` in the table with row id `id`.
    pub(super) fn cell_near(&self, id: u64, position: Point<Pixels>) -> Option<(usize, usize)> {
        let geometry = self.table_geometry.borrow();
        let geometry = geometry.get(&id)?;
        let (ix, _) = geometry
            .cells
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| distance(a, position).total_cmp(&distance(b, position)))?;
        Some((ix / geometry.columns, ix % geometry.columns))
    }

    /// Where the open cell's text is now, going by where it was drawn and
    /// where its row has moved to since.
    pub(super) fn open_cell_box(&self) -> Option<Bounds<Pixels>> {
        let drawn = self.cell_box.get()?;
        let region = self.region.as_ref()?;
        let row_then = self.table_geometry.borrow().get(&REGION_ROW)?.row;
        let row_now = self.list.bounds_for_item(region.row)?;
        Some(Bounds::new(
            drawn.origin + (row_now.origin - row_then.origin),
            drawn.size,
        ))
    }

    /// How far below the top of its row the open cell's first line is.
    pub(super) fn open_cell_top(&self) -> Option<Pixels> {
        let cell = self.open_table()?.cell;
        let geometry = self.table_geometry.borrow();
        let geometry = geometry.get(&REGION_ROW)?;
        Some(geometry.cell(cell)?.top() - geometry.row.top() + CELL_PADDING.1)
    }

    /// Height a table of `rows` takes, roughly, before it is laid out.
    pub(super) fn table_height(&self, rows: usize) -> Pixels {
        (self.cell_line_height() + CELL_PADDING.1 * 2. + px(1.)) * rows as f32
            + self.options.font_size
    }

    // Moving between cells

    /// Opens another cell of the table being edited.
    pub(super) fn edit_cell(
        &mut self,
        cell: (usize, usize),
        at: CellCaret,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows_before = self.rows_before(cx);
        self.forward_region(window, cx);
        let Some(region) = self.region.as_ref() else {
            return;
        };
        let range = region.range.clone();
        let dirty = region.table.as_ref().is_some_and(|open| open.dirty);
        // The table stays as it is drawn, so where its cells are still holds.
        let geometry = self.table_geometry.borrow_mut().remove(&REGION_ROW);
        self.document
            .update(cx, |document, cx| document.seal_history(cx));
        let caret = Caret::Cell {
            row: cell.0,
            column: cell.1,
            at,
        };
        self.show_region(Some(range), caret, rows_before, window, cx);
        if let Some(geometry) = geometry {
            self.table_geometry
                .borrow_mut()
                .insert(REGION_ROW, geometry);
        }
        if let Some(open) = self
            .region
            .as_mut()
            .and_then(|region| region.table.as_mut())
        {
            open.dirty |= dirty;
        }
    }

    /// Moves to the next or previous cell, as Tab does. Past the last cell
    /// a row is added.
    pub(super) fn table_step(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.open_table() else {
            return;
        };
        let (row, column) = open.cell;
        let (rows, columns) = (open.table.row_count(), open.table.column_count());
        let target = if forward {
            if column + 1 < columns {
                Some((row, column + 1))
            } else if row + 1 < rows {
                Some((row + 1, 0))
            } else {
                None
            }
        } else if column > 0 {
            Some((row, column - 1))
        } else if row > 0 {
            Some((row - 1, columns - 1))
        } else {
            return;
        };
        match target {
            Some(cell) => self.edit_cell(cell, CellCaret::All, window, cx),
            None => self.append_row(0, window, cx),
        }
    }

    /// Moves to the cell above or below. Returns `false` at the edge of
    /// the table, unless `adds_row` has a row added below the last.
    pub(super) fn table_move_vertically(
        &mut self,
        down: bool,
        adds_row: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(open) = self.open_table() else {
            return false;
        };
        let (row, column) = open.cell;
        let rows = open.table.row_count();
        if down && row + 1 < rows {
            self.edit_cell((row + 1, column), CellCaret::End, window, cx);
        } else if !down && row > 0 {
            self.edit_cell((row - 1, column), CellCaret::End, window, cx);
        } else if down && adds_row {
            self.append_row(column, window, cx);
        } else {
            return false;
        }
        true
    }

    /// Moves to the cell before or after, as an arrow key at the end of a
    /// cell's text does. Returns `false` at the ends of the table.
    pub(super) fn table_move_sideways(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(open) = self.open_table() else {
            return false;
        };
        let (row, column) = open.cell;
        let (rows, columns) = (open.table.row_count(), open.table.column_count());
        let (cell, at) = if forward {
            if column + 1 < columns {
                ((row, column + 1), CellCaret::Start)
            } else if row + 1 < rows {
                ((row + 1, 0), CellCaret::Start)
            } else {
                return false;
            }
        } else if column > 0 {
            ((row, column - 1), CellCaret::End)
        } else if row > 0 {
            ((row - 1, columns - 1), CellCaret::End)
        } else {
            return false;
        };
        self.edit_cell(cell, at, window, cx);
        true
    }

    // Changing the table

    /// Adds a row below the last and opens its cell in `column`.
    fn append_row(&mut self, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.forward_region(window, cx);
        let Some(mut table) = self.open_table().map(|open| open.table.clone()) else {
            return;
        };
        let row = table.row_count();
        table.insert_row(row);
        self.replace_table(table, (row, column), CellCaret::Start, window, cx);
    }

    /// Changes the shape of the table being edited, as one undo step.
    pub fn table_command(
        &mut self,
        command: TableCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Whatever menu the command came from has done its work.
        self.table_menu = None;
        self.forward_region(window, cx);
        let Some((open, cursor)) = self
            .region
            .as_ref()
            .and_then(|region| Some((region.table.as_ref()?, region.caret(cx))))
        else {
            return;
        };
        let (row, column) = open.cell;
        let mut table = open.table.clone();
        let (cell, at) = match command {
            TableCommand::DeleteTable => return self.delete_table(window, cx),
            TableCommand::InsertRowAbove => {
                table.insert_row(row);
                ((row, column), CellCaret::Start)
            }
            TableCommand::InsertRowBelow => {
                table.insert_row(row + 1);
                ((row + 1, column), CellCaret::Start)
            }
            TableCommand::InsertColumnLeft => {
                table.insert_column(column);
                ((row, column), CellCaret::Start)
            }
            TableCommand::InsertColumnRight => {
                table.insert_column(column + 1);
                ((row, column + 1), CellCaret::Start)
            }
            TableCommand::DeleteRow => {
                if !table.remove_row(row) {
                    // Nothing would be left of the table.
                    return self.delete_table(window, cx);
                }
                ((row.min(table.row_count() - 1), column), CellCaret::End)
            }
            TableCommand::DeleteColumn => {
                if !table.remove_column(column) {
                    return self.delete_table(window, cx);
                }
                ((row, column.min(table.column_count() - 1)), CellCaret::End)
            }
            TableCommand::Align(align) => {
                let align = if table.aligns().get(column) == Some(&align) {
                    ColumnAlign::None
                } else {
                    align
                };
                table.set_align(column, align);
                ((row, column), CellCaret::Offset(cursor))
            }
        };
        self.replace_table(table, cell, at, window, cx);
    }

    /// Writes `table` in place of the one being edited and opens `cell`.
    fn replace_table(
        &mut self,
        table: Table,
        cell: (usize, usize),
        at: CellCaret,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(range) = self.region.as_ref().map(|region| region.range.clone()) else {
            return;
        };
        let rows_before = self.rows_before(cx);
        let source = table.to_markdown();
        let end = range.start + source.len();
        self.region = None;
        self.document.update(cx, |document, cx| {
            // A step of its own, apart from the typing around it.
            document.seal_history(cx);
            document.apply_edit(
                TextEdit {
                    range: range.clone(),
                    replacement: source,
                    selection: range.start..range.start,
                },
                window,
                cx,
            );
            document.seal_history(cx);
        });
        let caret = Caret::Cell {
            row: cell.0,
            column: cell.1,
            at,
        };
        self.show_region(Some(range.start..end), caret, rows_before, window, cx);
    }

    /// Whether the block being edited is a table only just made, and
    /// nothing has been written in it: given up with Escape it goes, as an
    /// empty paragraph does. Edited cell by cell (put in from the menu) or
    /// as its source (put in from the menu of slash commands) alike.
    pub(super) fn open_table_is_untouched(&self, cx: &App) -> bool {
        let Some(region) = self.region.as_ref() else {
            return false;
        };
        let text = self.document.read(cx).text(cx);
        text.get(region.range.clone())
            .and_then(Table::parse)
            .is_some_and(|table| table.is_untouched())
    }

    /// Whether a Backspace or Delete in the open cell is for all of the
    /// table: nothing is written anywhere in it, and the cell was empty
    /// when it was opened and is still. A cell emptied by the keys never
    /// takes the table along with it, however long the key is held.
    pub(super) fn deletes_the_table(&self, cx: &App) -> bool {
        let Some(region) = self.region.as_ref() else {
            return false;
        };
        let Some(open) = region.table.as_ref() else {
            return false;
        };
        open.opened_empty
            && region.editor.read(cx).value().trim().is_empty()
            && self.open_table_is_untouched(cx)
    }

    /// Whether the rendered block at `ix` is a table with nothing written
    /// in it.
    pub(super) fn is_untouched_table_at(&self, ix: usize, text: &str) -> bool {
        self.blocks.get(ix).is_some_and(|block| {
            block.table.is_some()
                && text
                    .get(block.range.clone())
                    .and_then(Table::parse)
                    .is_some_and(|table| table.is_untouched())
        })
    }

    /// Takes away the table with nothing written in it that is the
    /// rendered block at `ix`, just above the block being edited (`above`)
    /// or just below it: what a Backspace at the start of the block, or a
    /// Delete at its end, does to it, as to an empty paragraph there. The
    /// block stays open, the caret where it was.
    pub(super) fn delete_table_beside(
        &mut self,
        ix: usize,
        above: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(region) = self.region.as_ref() else {
            return;
        };
        let Some(table) = self.blocks.get(ix).map(|block| block.range.clone()) else {
            return;
        };
        let range = region.range.clone();
        // With the gap between it and the block, which then stands where
        // the table did, set apart from what was above it as it was.
        let removed = if above {
            table.start..range.start
        } else {
            range.end..table.end
        };
        let range = if above {
            range.start - removed.len()..range.end - removed.len()
        } else {
            range
        };
        let rows_before = self.rows_before(cx);
        self.document.update(cx, |document, cx| {
            document.seal_history(cx);
            document.apply_edit(
                TextEdit {
                    range: removed.clone(),
                    replacement: String::new(),
                    selection: removed.start..removed.start,
                },
                window,
                cx,
            );
            document.seal_history(cx);
        });
        let caret = if above { Caret::Start } else { Caret::End };
        self.show_region(Some(range), caret, rows_before, window, cx);
    }

    /// Removes the table being edited from the document.
    pub(super) fn delete_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(range) = self.region.as_ref().map(|region| region.range.clone()) else {
            return;
        };
        let rows_before = self.rows_before(cx);
        self.region = None;
        self.document.update(cx, |document, cx| {
            document.seal_history(cx);
            document.apply_edit(
                TextEdit {
                    range: range.clone(),
                    replacement: String::new(),
                    selection: range.start..range.start,
                },
                window,
                cx,
            );
        });
        // The blank lines that set the table apart go with it. At the end
        // of the document, all of them: the text ends as it did before the
        // table, with the end of its last line.
        let text = self.document.read(cx).text(cx);
        let at_end = text[range.start..]
            .bytes()
            .all(|byte| matches!(byte, b'\n' | b'\r'));
        let gap = if at_end {
            let kept = text.trim_end_matches(['\n', '\r']).len();
            let ending = if kept == 0 { "" } else { "\n" };
            (text[kept..] != *ending).then(|| TextEdit {
                range: kept..text.len(),
                replacement: ending.to_string(),
                selection: kept..kept,
            })
        } else {
            markdown::settle(&text, range.start..range.start)
        };
        self.document.update(cx, |document, cx| {
            if let Some(gap) = gap {
                document.glue_next_change(cx);
                document.apply_edit(gap, window, cx);
            }
            document.seal_history(cx);
        });
        self.show_region(None, Caret::Start, rows_before, window, cx);
    }

    /// Lines up the columns of the table that `range` of the document is,
    /// after cells of it were rewritten in place. Returns the edit made.
    pub(super) fn tidy_table(
        &mut self,
        table: &Table,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<TextEdit> {
        let text = self.document.read(cx).text(cx);
        let tidy = table.to_markdown();
        if text.get(range.clone()).is_none_or(|source| source == tidy) {
            return None;
        }
        let edit = TextEdit {
            range: range.clone(),
            replacement: tidy,
            selection: range.start..range.start,
        };
        self.document.update(cx, |document, cx| {
            // Tidying belongs to the typing it follows.
            document.glue_next_change(cx);
            document.apply_edit(edit.clone(), window, cx);
        });
        Some(edit)
    }

    /// Starts a table below the block being edited, or at the end of the
    /// document, and opens its first cell.
    pub fn insert_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows_before = self.rows_before(cx);
        // Below the whole block, not below the caret's line: that may be a
        // row of another table.
        let below = self.region.as_ref().map(|region| region.range.end);
        let below = below.map(|end| self.settle_region(end, window, cx));
        let text = self.document.read(cx).text(cx);
        let at = match below {
            Some(end) => end.min(text.len()),
            None => text.trim_end_matches(['\n', '\r']).len(),
        };
        let mut table = Table::new(NEW_TABLE.0, NEW_TABLE.1);
        for column in 0..NEW_TABLE.0 {
            table.set_cell(0, column, &markdown::new_heading(column));
        }
        let source = table.to_markdown();
        let edit = markdown::insert_block(&text, at, &source, 0..0);
        let start = edit.selection.start;
        self.document.update(cx, |document, cx| {
            document.seal_history(cx);
            document.apply_edit(edit, window, cx);
            document.seal_history(cx);
        });
        let caret = Caret::Cell {
            row: 0,
            column: 0,
            at: CellCaret::All,
        };
        self.show_region(
            Some(start..start + source.len()),
            caret,
            rows_before,
            window,
            cx,
        );
    }

    /// Adds a row below the last row, or a column after the last column, of
    /// the table with row id `id`, and opens a cell of it.
    fn extend_table(&mut self, id: u64, column: bool, window: &mut Window, cx: &mut Context<Self>) {
        if id != REGION_ROW {
            // A table that is only shown is opened first.
            let Some(block) = self.blocks.iter().find(|block| block.id == id) else {
                return;
            };
            self.edit_at(block.range.start, Caret::Start, window, cx);
        }
        self.forward_region(window, cx);
        let Some(open) = self.open_table() else {
            return;
        };
        let (row, in_column) = open.cell;
        let mut table = open.table.clone();
        let cell = if column {
            let at = table.column_count();
            table.insert_column(at);
            (row, at)
        } else {
            let at = table.row_count();
            table.insert_row(at);
            (at, in_column)
        };
        self.replace_table(table, cell, CellCaret::Start, window, cx);
    }

    // Pointer

    /// Whether `position` is on one of the controls drawn on tables. A
    /// press there is the control's, not the cell's or block's under it.
    /// Which menu of the table being edited is open, if one is.
    pub fn table_menu_open(&self) -> Option<TableMenu> {
        self.table_menu
    }

    pub(super) fn on_table_control(&self, position: Point<Pixels>) -> bool {
        self.table_controls
            .borrow()
            .iter()
            .any(|control| control.contains(&position))
    }

    /// A press on the table being edited: another cell opens under the
    /// pointer, and a press beside the open cell's text moves the caret to
    /// the nearer end of it.
    fn on_table_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left
            || event.modifiers.platform
            || self.on_table_control(event.position)
        {
            return;
        }
        // The blank lines above the table are not part of it.
        if self.on_region_mouse_down(event, window, cx) {
            return;
        }
        let (Some(region), Some(cell)) = (
            self.region.as_ref(),
            self.cell_near(REGION_ROW, event.position),
        ) else {
            return;
        };
        let Some(open) = region.table.as_ref() else {
            return;
        };
        if cell != open.cell {
            cx.stop_propagation();
            window.prevent_default();
            let at = CellCaret::Pointer {
                position: event.position,
                row_bounds: self.list.bounds_for_item(region.row),
            };
            self.edit_cell(cell, at, window, cx);
            return;
        }
        let Some(text) = self.cell_box.get() else {
            return;
        };
        if text.contains(&event.position) {
            // The editor places the caret itself.
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        let editor = region.editor.clone();
        let at_end = event.position.x >= text.center().x;
        editor.update(cx, |editor, cx| {
            let offset = if at_end { editor.text().len() } else { 0 };
            editor.set_selected_range(offset..offset, cx);
            editor.focus(window, cx);
        });
    }

    // Rendering

    /// A table that is not being edited. `wash` is a color laid over all
    /// of it, and over no more than it: for a table that holds what a
    /// search has stepped to where it cannot be shown, see [`find`].
    pub(super) fn render_table_block(
        &self,
        id: u64,
        cells: &TableCells,
        wash: Option<Hsla>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let columns = cells.aligns.len();
        let rows = cells
            .rows
            .iter()
            .enumerate()
            .map(|(row_ix, row)| {
                (0..columns)
                    .map(|column| {
                        if row_ix == 0 && column >= cells.header_columns {
                            self.render_unnamed_header(cx)
                        } else {
                            self.render_cell(row.get(column), row_ix * columns + column, window, cx)
                        }
                    })
                    .collect()
            })
            .collect();
        self.table_frame(id, &cells.aligns, rows, None, wash, cx)
            .into_any_element()
    }

    /// The table being edited: as it renders, but for the open cell, which
    /// holds the editor.
    pub(super) fn render_table_region(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((region, open)) = self
            .region
            .as_ref()
            .and_then(|region| Some((region, region.table.as_ref()?)))
        else {
            return div().into_any_element();
        };
        if let Some(gutter) = region.editor.read(cx).text_origin_offset() {
            self.gutter = gutter;
        }
        let columns = open.cells.aligns.len();
        // Where the text of the open cell is set in bold or in italics,
        // which what sizes the cell has to be set in too.
        let faces = match &region.marks {
            Some(marks) => marks.faces_of(&region.editor.read(cx).value()).to_vec(),
            None => Vec::new(),
        };
        let rows = open
            .cells
            .rows
            .iter()
            .enumerate()
            .map(|(row_ix, row)| {
                (0..columns)
                    .map(|column| {
                        if (row_ix, column) == open.cell {
                            self.render_open_cell(&region.editor, &faces, row_ix == 0, window, cx)
                        } else if row_ix == 0 && column >= open.table.header_columns() {
                            self.render_unnamed_header(cx)
                        } else {
                            self.render_cell(row.get(column), row_ix * columns + column, window, cx)
                        }
                    })
                    .collect()
            })
            .collect();
        let frame = self.table_frame(
            REGION_ROW,
            &open.cells.aligns,
            rows,
            Some(open.cell),
            None,
            cx,
        );
        // As above the table when no cell of it is open.
        let space_above = self.space_above(region.range.start);

        // The frame around the open cell marks what is being edited; the
        // margin left of the table is for the controls of its row.
        div()
            .id("live-region")
            .relative()
            .px(self.options.margin)
            .pt(space_above)
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                this.on_table_mouse_down(event, window, cx)
            }))
            .child(frame)
            .child(self.row_canvas(REGION_ROW, true, cx))
            .into_any_element()
    }

    /// Records where the row of a table is drawn and, for the region, keeps
    /// its caret in view each frame it is drawn.
    pub(super) fn row_canvas(&self, id: u64, region: bool, cx: &Context<Self>) -> impl IntoElement {
        let geometry = self.table_geometry.clone();
        let this = cx.weak_entity();
        canvas(
            move |bounds, window, cx| {
                if let Some(geometry) = geometry.borrow_mut().get_mut(&id) {
                    geometry.row = bounds;
                }
                if region {
                    let this = this.clone();
                    window.defer(cx, move |_, cx| {
                        _ = this.update(cx, |this, cx| this.keep_caret_visible(cx));
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    /// A rendered cell. A cell its row leaves out is drawn empty.
    fn render_cell(
        &self,
        node: Option<&BlockNode>,
        key: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let content = match (node, &self.render_context) {
            (Some(node), Some(context)) => Some(node.render_with_id(
                ("cell", key),
                FlowPosition::at(&[node], 0, true),
                context,
                window,
                cx,
            )),
            _ => None,
        };
        div()
            .min_w_0()
            .min_h(self.cell_line_height())
            .children(content)
            .into_any_element()
    }

    /// Where a column past the header would have its name: a hint, in the
    /// tone of a field's placeholder, that it has none and can be given one.
    /// Given one, it is a column of the header, and shows in any renderer.
    fn render_unnamed_header(&self, cx: &App) -> AnyElement {
        div()
            .min_w_0()
            .min_h(self.cell_line_height())
            .text_color(cx.theme().muted_foreground.opacity(0.6))
            .font_weight(FontWeight::NORMAL)
            .child(UNNAMED_COLUMN)
            .into_any_element()
    }

    /// The open cell: its editor, laid over the same text set unseen, which
    /// gives the cell its size in the same frame the text changes. `faces`
    /// are the stretches of the text the editor sets in bold or italics.
    fn render_open_cell(
        &self,
        editor: &Entity<EditorState>,
        faces: &[(Range<usize>, HighlightStyle)],
        header: bool,
        window: &mut Window,
        cx: &App,
    ) -> AnyElement {
        let text = editor.read(cx).value();
        let cell_box = self.cell_box.clone();
        let weight = if header {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        };
        let font = Font {
            family: preview::body_font_family(cx),
            weight,
            ..window.text_style().font()
        };
        let line = text.replace(['\n', '\r'], " ");
        let width = unwrapped_width(&line, &font, faces, self.options.font_size, window);
        let unseen = StyledText::new(text).with_highlights(faces.to_vec());
        div()
            .relative()
            .min_w(px(2.))
            .min_h(self.cell_line_height())
            // The slack hangs into the cell's padding, so that the text
            // stands and wraps where it does rendered.
            .mr(-CELL_SLACK)
            // While there is room, the box is as wide as the text on one
            // line and a little more.
            .child(div().h_0().w(width + CELL_SLACK).max_w_full())
            .child(div().invisible().pr(CELL_SLACK - CELL_SPARE).child(unseen))
            .child(
                // The editor reaches out of the text's box by its own
                // padding and gutter, so that its text starts and wraps
                // where the text under it does.
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(-(EDITOR_PADDING + self.gutter))
                    .right(-(EDITOR_PADDING + EDITOR_RIGHT_MARGIN))
                    .overflow_hidden()
                    .child(
                        Editor::new(editor)
                            .xsmall()
                            .h(relative(1.))
                            .context_menu(editor_context_menu(editor))
                            .appearance(false)
                            .bordered(false)
                            .font_family(preview::body_font_family(cx))
                            .font_weight(weight)
                            .text_size(self.options.font_size)
                            .line_height(relative(preview::line_height(self.options.spacing))),
                    ),
            )
            .child(
                canvas(
                    move |bounds, _, _| cell_box.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }

    /// Lays cells out as a table: columns as wide as their widest cell
    /// while there is room, sharing the page when there is not.
    ///
    /// Around the table go the controls that change its shape. None of them
    /// takes room in the layout: a table is as large open as it is shown.
    fn table_frame(
        &self,
        id: u64,
        aligns: &[ColumnAlign],
        rows: Vec<Vec<AnyElement>>,
        open: Option<(usize, usize)>,
        wash: Option<Hsla>,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.theme();
        let columns = aligns.len();
        let row_count = rows.len();
        let geometry = self.table_geometry.clone();
        // The frame does not clip, for the controls outside of it, so the
        // corner cells are rounded to fit into it themselves.
        let corner = TABLE_RADIUS - px(1.);
        let mut grid = div()
            .grid()
            .grid_cols_max_content(columns as u16)
            .on_children_prepainted(move |cells, _, _| {
                let mut geometry = geometry.borrow_mut();
                let row = geometry.get(&id).map(|drawn| drawn.row).unwrap_or_default();
                geometry.insert(
                    id,
                    TableGeometry {
                        row,
                        columns,
                        cells,
                    },
                );
            });
        for (row_ix, row) in rows.into_iter().enumerate() {
            for (column, content) in row.into_iter().enumerate() {
                let (first_row, last_row) = (row_ix == 0, row_ix + 1 == row_count);
                let (first_column, last_column) = (column == 0, column + 1 == columns);
                grid = grid.child(
                    div()
                        .relative()
                        .flex()
                        .min_w(CELL_MIN_WIDTH)
                        .px(CELL_PADDING.0)
                        .py(CELL_PADDING.1)
                        .map(|cell| match aligns[column] {
                            ColumnAlign::Center => cell.justify_center(),
                            ColumnAlign::Right => cell.justify_end(),
                            ColumnAlign::None | ColumnAlign::Left => cell,
                        })
                        .when(!last_column, |cell| cell.border_r_1())
                        .when(!last_row, |cell| cell.border_b_1())
                        .border_color(theme.border)
                        .when(first_row, |cell| {
                            cell.bg(theme.secondary).font_weight(FontWeight::SEMIBOLD)
                        })
                        .when(first_row && first_column, |cell| cell.rounded_tl(corner))
                        .when(first_row && last_column, |cell| cell.rounded_tr(corner))
                        .when(last_row && first_column, |cell| cell.rounded_bl(corner))
                        .when(last_row && last_column, |cell| cell.rounded_br(corner))
                        .child(content)
                        // Frames the cell being edited. Drawn over the
                        // cell, so it takes no room of its own.
                        .when(open == Some((row_ix, column)), |cell| {
                            cell.child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .border_2()
                                    .border_color(theme.primary.opacity(0.7)),
                            )
                        })
                        // Left of the open cell's row, and above its
                        // column: the handles on them.
                        .when_some(
                            open.filter(|open| first_column && open.0 == row_ix),
                            |cell, open| {
                                let align = aligns.get(open.1).copied().unwrap_or_default();
                                cell.child(self.table_handle(TableMenu::Row, align, cx))
                            },
                        )
                        .when(
                            first_row && open.is_some_and(|open| open.1 == column),
                            |cell| {
                                cell.child(self.table_handle(TableMenu::Column, aligns[column], cx))
                            },
                        ),
                );
            }
        }
        // The table is as wide as its columns, not as the page.
        div().flex().pb(self.options.font_size).child(
            div()
                .relative()
                .min_w_0()
                .rounded(TABLE_RADIUS)
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .child(grid)
                // Over the cells and taking no room.
                .children(
                    wash.map(|wash| div().absolute().inset_0().rounded(TABLE_RADIUS).bg(wash)),
                )
                .child(self.table_strip(id, false, open.is_some(), cx))
                .child(self.table_strip(id, true, open.is_some(), cx)),
        )
    }

    /// The rail along the bottom of a table that adds a row, or the one
    /// along its right edge that adds a column. On a table that is only
    /// shown they appear with the pointer.
    ///
    /// Quiet until pointed at: a tint of the text colour, no outline.
    fn table_strip(&self, id: u64, column: bool, shown: bool, cx: &Context<Self>) -> Stateful<Div> {
        let theme = cx.theme();
        let (name, hint) = if column {
            ("table-add-column", "在最右边添加一列")
        } else {
            ("table-add-row", "在最下面添加一行")
        };
        div()
            .id(name)
            .absolute()
            .map(|strip| {
                if column {
                    strip.left_full().top_0().bottom_0().ml(px(5.)).w(STRIP)
                } else {
                    strip.top_full().left_0().right_0().mt(px(3.)).h(STRIP)
                }
            })
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(theme.muted_foreground.opacity(0.1))
            .text_color(theme.muted_foreground.opacity(0.7))
            .cursor_pointer()
            .hover(|style| {
                style
                    .bg(theme.primary.opacity(0.2))
                    .text_color(theme.primary)
            })
            .when(!shown, |strip| {
                strip
                    .invisible()
                    .group_hover(TABLE_GROUP, |style| style.visible())
            })
            .child(Icon::new(IconName::Plus).size(px(9.)))
            .tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
            .on_click(
                cx.listener(move |this, _, window, cx| this.extend_table(id, column, window, cx)),
            )
            .child(self.control_area())
    }

    /// The handle of the open cell's row, left of the table, or of its
    /// column, above the table. A press on it opens a menu of what can be
    /// done to that row or column.
    ///
    /// One quiet mark each, like the strips: what it offers is spelled out
    /// in the menu, where there is room for words, rather than standing
    /// around the table as a row of pictures to be told apart.
    fn table_handle(&self, kind: TableMenu, align: ColumnAlign, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let open = self.table_menu == Some(kind);
        let (name, icon, hint) = match kind {
            TableMenu::Row => ("table-row-handle", IconName::GripVertical, "插入或删除行"),
            TableMenu::Column => (
                "table-column-handle",
                IconName::GripHorizontal,
                "插入、删除或对齐列",
            ),
        };
        let marked = theme.primary;
        let handle = div()
            .id(name)
            .relative()
            .size(HANDLE)
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .cursor_pointer()
            .bg(theme.muted_foreground.opacity(0.1))
            .text_color(theme.muted_foreground.opacity(0.8))
            .hover(move |style| style.bg(marked.opacity(0.2)).text_color(marked))
            .when(open, |handle| {
                handle.bg(marked.opacity(0.2)).text_color(marked)
            })
            .child(Icon::new(icon).size(px(12.)))
            // The menu says what the handle is for once it is open.
            .when(!open, |handle| {
                handle.tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.table_menu = (!open).then_some(kind);
                cx.notify();
            }))
            .child(self.control_area());
        let handle = div()
            .relative()
            .flex_none()
            .child(handle)
            .when(open, |handle| {
                handle.child(self.table_menu(kind, align, cx))
            });
        // Centred on the row or column, whatever its size.
        let anchor = div().absolute().flex().justify_center();
        match kind {
            TableMenu::Row => anchor
                .right_full()
                .top_0()
                .bottom_0()
                .mr(HANDLE_GAP)
                .flex_col()
                .child(handle),
            TableMenu::Column => anchor
                .bottom_full()
                .left_0()
                .right_0()
                .mb(HANDLE_GAP)
                .child(handle),
        }
    }

    /// The menu under a handle: insert before and after, remove, and for a
    /// column how it is aligned.
    ///
    /// It is drawn over whatever is below the handle, the rows after this
    /// one included, and kept inside the window.
    fn table_menu(
        &self,
        kind: TableMenu,
        align: ColumnAlign,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (accent, danger, muted) = (theme.accent, theme.danger, theme.muted_foreground);
        let run = |command: TableCommand| {
            cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.table_command(command, window, cx);
            })
        };
        let item = |name: &'static str, icon: IconName, label: &'static str, command| {
            let removes = matches!(
                command,
                TableCommand::DeleteRow | TableCommand::DeleteColumn | TableCommand::DeleteTable
            );
            let first_to_remove = removes && command != TableCommand::DeleteTable;
            div()
                .id(name)
                .h(MENU_ITEM)
                .px_2()
                .gap_2()
                .flex()
                .items_center()
                .rounded(px(5.))
                .cursor_pointer()
                .hover(move |style| {
                    if removes {
                        style.bg(danger.opacity(0.16)).text_color(danger)
                    } else {
                        style.bg(accent)
                    }
                })
                // Removing stands a little apart from the rest.
                .when(first_to_remove, |item| item.mt(MENU_PADDING))
                .child(Icon::new(icon).size(px(14.)))
                .child(label)
                .on_click(run(command))
        };
        let align_button = |name: &'static str, icon: IconName, hint: &'static str, to| {
            div()
                .id(name)
                .size(MENU_ALIGN)
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .cursor_pointer()
                .hover(move |style| style.bg(accent))
                .when(align == to, |button| {
                    button
                        .bg(theme.primary.opacity(0.2))
                        .text_color(theme.primary)
                })
                .child(Icon::new(icon).size(px(14.)))
                .tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
                .on_click(run(TableCommand::Align(to)))
        };
        // The menu is drawn from inside a cell, whose text may be set
        // larger or in bold: the card sets its own.
        let card = crate::ui::popup_card(cx)
            .relative()
            .flex()
            .flex_col()
            .w(MENU_WIDTH)
            .p(MENU_PADDING)
            .rounded(px(8.))
            .text_size(px(13.))
            .line_height(px(18.));
        let card = match kind {
            TableMenu::Row => card
                .child(item(
                    "table-insert-row-above",
                    IconName::ArrowUp,
                    "在上方插入一行",
                    TableCommand::InsertRowAbove,
                ))
                .child(item(
                    "table-insert-row-below",
                    IconName::ArrowDown,
                    "在下方插入一行",
                    TableCommand::InsertRowBelow,
                ))
                .child(item(
                    "table-remove-row",
                    IconName::Trash,
                    "删除这一行",
                    TableCommand::DeleteRow,
                ))
                .child(item(
                    "table-remove-table",
                    IconName::Trash,
                    "删除表格",
                    TableCommand::DeleteTable,
                )),
            TableMenu::Column => card
                .child(item(
                    "table-insert-column-left",
                    IconName::ArrowLeft,
                    "在左侧插入一列",
                    TableCommand::InsertColumnLeft,
                ))
                .child(item(
                    "table-insert-column-right",
                    IconName::ArrowRight,
                    "在右侧插入一列",
                    TableCommand::InsertColumnRight,
                ))
                .child(
                    div()
                        .h(MENU_ITEM)
                        .px_2()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_color(muted).child("对齐"))
                        .child(
                            div()
                                .flex()
                                .gap(px(2.))
                                .child(align_button(
                                    "table-menu-align-left",
                                    IconName::TextAlignStart,
                                    "左对齐",
                                    ColumnAlign::Left,
                                ))
                                .child(align_button(
                                    "table-menu-align-center",
                                    IconName::TextAlignCenter,
                                    "居中",
                                    ColumnAlign::Center,
                                ))
                                .child(align_button(
                                    "table-menu-align-right",
                                    IconName::TextAlignEnd,
                                    "右对齐",
                                    ColumnAlign::Right,
                                )),
                        ),
                )
                .child(item(
                    "table-remove-column",
                    IconName::Trash,
                    "删除这一列",
                    TableCommand::DeleteColumn,
                ))
                .child(item(
                    "table-remove-whole-table",
                    IconName::Trash,
                    "删除表格",
                    TableCommand::DeleteTable,
                )),
        };
        div().absolute().top_full().left_0().mt(MENU_GAP).child(
            deferred(
                anchored()
                    .snap_to_window_with_margin(Edges::all(px(8.)))
                    .child(card.child(self.control_area())),
            )
            .with_priority(1),
        )
    }

    /// Reports where a control is drawn, so that a press on it is not taken
    /// for a press on what lies under it. Goes into the control as a child.
    fn control_area(&self) -> impl IntoElement + use<> {
        let controls = self.table_controls.clone();
        canvas(
            move |bounds, _, _| controls.borrow_mut().push(bounds),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    /// The line under the page while a table is being edited: the keys that
    /// move about in it, and where its commands are.
    ///
    /// It used to carry a button for every command. They are in the menus
    /// of the handles now, on the row and column they act on, so the line
    /// says only what cannot be seen on the table itself.
    pub(super) fn render_table_bar(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        self.open_table()?;
        let theme = cx.theme();
        Some(
            h_flex()
                .id("table-bar")
                .flex_none()
                .h(BAR_HEIGHT)
                .px_3()
                .gap_4()
                .justify_between()
                // Set off from the page by its background, like the other bars.
                .bg(theme.secondary)
                .text_xs()
                .text_color(theme.muted_foreground)
                .overflow_hidden()
                .child(
                    div()
                        .flex_none()
                        .child("Tab 下一格 · Enter 下一行 · ⌘Enter 离开表格 · Esc 完成"),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child("插入、删除和对齐：点行左边或列上方的把手"),
                ),
        )
    }
}
