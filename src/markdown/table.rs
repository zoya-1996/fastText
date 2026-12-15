//! Pipe tables as rows of cells, so that a table can be edited cell by cell
//! instead of as lines of source.

use std::ops::Range;

/// How the text of a column is set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ColumnAlign {
    /// Not said in the source; shown like `Left`.
    #[default]
    None,
    Left,
    Center,
    Right,
}

/// The fewest dashes a column's delimiter is written with.
const MIN_COLUMN_WIDTH: usize = 3;

/// A table: the header row, then the body rows, with a cell per column in
/// each. Cells hold their Markdown source without the spaces around it, and
/// with a pipe written as it reads rather than escaped.
///
/// A row may have more cells than the header has columns. Renderers leave
/// them out, but they are what the user wrote: here they are columns like
/// the others, only without a header yet (see [`Self::header_columns`]).
/// They are written back where they were, and the header gains them once
/// one of theirs is given a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// One for every column, those past the header included.
    aligns: Vec<ColumnAlign>,
    /// A cell for every column in every row.
    rows: Vec<Vec<String>>,
    /// How many of the columns the header has.
    header_columns: usize,
}

/// Where a table's cells are in its source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableLayout {
    /// One for every column, those past the header included.
    aligns: Vec<ColumnAlign>,
    /// The content of each cell, without the spaces around it. A cell its
    /// row leaves out is an empty range at the end of the row's line.
    cells: Vec<Vec<Range<usize>>>,
    /// Every row is written out in full, between pipes, so that a cell can
    /// be rewritten in place.
    regular: bool,
    /// How many of the columns the header has.
    header_columns: usize,
}

impl TableLayout {
    /// Finds the cells of the table that `source` is. `None` if it is
    /// anything else.
    pub fn of(source: &str) -> Option<Self> {
        let mut lines = Vec::new();
        let mut start = 0;
        for line in source.split('\n') {
            lines.push((start, line.trim_end_matches('\r')));
            start += line.len() + 1;
        }
        while lines.last().is_some_and(|(_, line)| line.trim().is_empty()) {
            lines.pop();
        }
        let [
            (header_start, header),
            (delimiter_start, delimiter),
            body @ ..,
        ] = lines.as_slice()
        else {
            return None;
        };
        // Without a pipe, a line of dashes under a line of text is a heading.
        if !header.contains('|') && !delimiter.contains('|') {
            return None;
        }
        let (header_cells, mut regular) = split_row(header, *header_start);
        let (delimiter_cells, _) = split_row(delimiter, *delimiter_start);
        if header_cells.is_empty() || header_cells.len() != delimiter_cells.len() {
            return None;
        }
        let aligns = delimiter_cells
            .iter()
            .map(|cell| delimiter_align(&source[cell.clone()]))
            .collect::<Option<Vec<_>>>()?;

        let header_columns = aligns.len();
        let header_end = header_start + header.trim_end().len();
        let mut cells = vec![header_cells];
        for (start, line) in body {
            if line.trim().is_empty() {
                return None;
            }
            let (row, between_pipes) = split_row(line, *start);
            regular &= between_pipes;
            cells.push(row);
        }
        // Every row has a cell in every column, its own or, where it has
        // none, an empty one at the end of its line.
        let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
        let mut aligns = aligns;
        aligns.resize(columns, ColumnAlign::None);
        let ends = std::iter::once(header_end).chain(
            body.iter()
                .map(|(start, line)| start + line.trim_end().len()),
        );
        for (row, end) in cells.iter_mut().zip(ends) {
            regular &= row.len() == columns;
            row.resize(columns, end..end);
        }
        Some(Self {
            aligns,
            cells,
            regular,
            header_columns,
        })
    }

    pub fn row_count(&self) -> usize {
        self.cells.len()
    }

    pub fn column_count(&self) -> usize {
        self.aligns.len()
    }

    /// How many of the columns the header has.
    pub fn header_columns(&self) -> usize {
        self.header_columns
    }

    /// Where the content of a cell is in the source.
    pub fn cell(&self, row: usize, column: usize) -> Option<Range<usize>> {
        self.cells.get(row)?.get(column).cloned()
    }

    /// Whether a cell can be rewritten in place without touching the rest
    /// of its row.
    pub fn is_regular(&self) -> bool {
        self.regular
    }

    /// The cell that `offset` of the source is in or nearest to on its line,
    /// as row and column. The line of dashes counts as the header's.
    pub fn cell_at(&self, source: &str, offset: usize) -> (usize, usize) {
        let offset = offset.min(source.len());
        let line = source[..offset].matches('\n').count();
        let row = line.saturating_sub(1).min(self.cells.len() - 1);
        if line == 1 {
            // On the dashes there is no cell to be in.
            return (0, 0);
        }
        let cells = &self.cells[row];
        let column = cells
            .iter()
            .position(|cell| offset <= cell.end)
            .unwrap_or(cells.len() - 1);
        (row, column)
    }
}

/// What pads a cell, and is not part of its content: spaces and tabs. Other
/// spaces, as a Chinese input method types or a no-break space, are text of
/// the cell to the parser, and so they are here.
fn is_padding(ch: char) -> bool {
    ch == ' ' || ch == '\t'
}

/// A cell's text without what pads it.
pub fn trim_cell(text: &str) -> &str {
    text.trim_matches(is_padding)
}

/// The cells of one line as the ranges of their content, and whether the
/// line is written between a leading and a trailing pipe. `offset` is where
/// the line starts in the source.
fn split_row(line: &str, offset: usize) -> (Vec<Range<usize>>, bool) {
    let trimmed = trim_cell(line);
    let base = offset + (line.len() - line.trim_start_matches(is_padding).len());
    let bytes = trimmed.as_bytes();
    let leading = bytes.first() == Some(&b'|');
    let mut cells = Vec::new();
    let mut start = usize::from(leading);
    let mut ix = start;
    // A pipe is one byte and never part of another character. A backslash
    // escapes a pipe, or another backslash, which then escapes nothing.
    while ix < bytes.len() {
        match bytes[ix] {
            b'\\' if matches!(bytes.get(ix + 1), Some(b'|' | b'\\')) => ix += 2,
            b'|' => {
                cells.push(start..ix);
                ix += 1;
                start = ix;
            }
            _ => ix += 1,
        }
    }
    let trailing = start == bytes.len() && !cells.is_empty();
    if start < bytes.len() {
        cells.push(start..bytes.len());
    }
    let cells = cells
        .into_iter()
        .map(|range| {
            let cell = &trimmed[range.clone()];
            let lead = if trim_cell(cell).is_empty() {
                // An empty cell is where its text would start: after the
                // first of its spaces, where there is more than one.
                usize::from(cell.len() > 1)
            } else {
                cell.len() - cell.trim_start_matches(is_padding).len()
            };
            let start = base + range.start + lead;
            start..start + trim_cell(cell).len()
        })
        .collect();
    (cells, leading && trailing)
}

/// What a cell of the line of dashes says about its column.
fn delimiter_align(cell: &str) -> Option<ColumnAlign> {
    let dashes = cell.strip_prefix(':').unwrap_or(cell);
    let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
    if dashes.is_empty() || !dashes.bytes().all(|byte| byte == b'-') {
        return None;
    }
    Some(match (cell.starts_with(':'), cell.ends_with(':')) {
        (true, true) => ColumnAlign::Center,
        (true, false) => ColumnAlign::Left,
        (false, true) => ColumnAlign::Right,
        (false, false) => ColumnAlign::None,
    })
}

/// The source of a cell that reads as `text`: on one line, with pipes
/// escaped so they do not end the cell.
pub fn cell_source(text: &str) -> String {
    let text = trim_cell(text);
    let mut source = String::with_capacity(text.len());
    let mut escaped = false;
    for ch in text.chars() {
        match ch {
            '\n' | '\r' => source.push(' '),
            '|' if !escaped => source.push_str("\\|"),
            _ => source.push(ch),
        }
        escaped = ch == '\\' && !escaped;
    }
    source
}

/// What the source of a cell reads as: an escaped pipe is a pipe.
fn cell_text(source: &str) -> String {
    source.replace("\\|", "|")
}

/// How many columns of a fixed-width font `text` takes: two for a wide
/// character such as a Chinese one, one for any other.
fn display_width(text: &str) -> usize {
    text.chars()
        .map(|ch| match ch as u32 {
            0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F
            | 0x1F900..=0x1F9FF
            | 0x20000..=0x3FFFD => 2,
            _ => 1,
        })
        .sum()
}

/// What a new table calls its column `column`, counted from 0: "列 1",
/// "列 2", and so on.
pub fn new_heading(column: usize) -> String {
    format!("列 {}", column + 1)
}

impl Table {
    /// Whether nothing has been written in it since it was made: no cell
    /// of its body has text, and each heading is empty or still what a new
    /// table calls it ([`new_heading`]).
    pub fn is_untouched(&self) -> bool {
        self.rows.iter().enumerate().all(|(row, cells)| {
            cells.iter().enumerate().all(|(column, cell)| {
                let cell = cell.trim();
                cell.is_empty() || (row == 0 && cell == new_heading(column))
            })
        })
    }

    /// An empty table of `columns` by `rows`, the header row included.
    pub fn new(columns: usize, rows: usize) -> Self {
        let columns = columns.max(1);
        Self {
            aligns: vec![ColumnAlign::None; columns],
            rows: vec![vec![String::new(); columns]; rows.max(1)],
            header_columns: columns,
        }
    }

    /// Reads the table that `source` is. `None` if it is anything else.
    pub fn parse(source: &str) -> Option<Self> {
        let layout = TableLayout::of(source)?;
        let rows = layout
            .cells
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| cell_text(&source[cell.clone()]))
                    .collect()
            })
            .collect();
        Some(Self {
            aligns: layout.aligns,
            rows,
            header_columns: layout.header_columns,
        })
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn column_count(&self) -> usize {
        self.aligns.len()
    }

    pub fn aligns(&self) -> &[ColumnAlign] {
        &self.aligns
    }

    /// How many of the columns the header has. Those past it are cells
    /// written beyond the header, which renderers leave out.
    pub fn header_columns(&self) -> usize {
        self.header_columns
    }

    /// This table with every column in the header, those past it under
    /// empty names: how it reads to a renderer that is to show them all.
    pub fn with_every_column_headed(&self) -> Self {
        Self {
            header_columns: self.aligns.len(),
            ..self.clone()
        }
    }

    /// Makes column `column` and the ones before it part of the header.
    fn head(&mut self, column: usize) {
        self.header_columns = self.header_columns.max(column + 1).min(self.aligns.len());
    }

    /// The text of a cell, empty for one that is not there.
    pub fn cell(&self, row: usize, column: usize) -> &str {
        self.rows
            .get(row)
            .and_then(|row| row.get(column))
            .map_or("", String::as_str)
    }

    /// Sets the text of a cell, as it would read back from the source.
    ///
    /// Naming a column past the header makes it part of the header, and the
    /// ones before it too: the user has taken it up as a column.
    pub fn set_cell(&mut self, row: usize, column: usize, text: &str) {
        if let Some(cell) = self.rows.get_mut(row).and_then(|row| row.get_mut(column)) {
            *cell = cell_text(&cell_source(text));
            if row == 0 && !cell.is_empty() {
                self.head(column);
            }
        }
    }

    /// Sets how a column is aligned. That is said in the line of dashes
    /// under the header, so a column past the header joins it.
    pub fn set_align(&mut self, column: usize, align: ColumnAlign) {
        if let Some(slot) = self.aligns.get_mut(column) {
            *slot = align;
            if align != ColumnAlign::None {
                self.head(column);
            }
        }
    }

    /// Adds an empty row so that it becomes row `at`. At the top it is the
    /// new header, and the old one the first row of the body.
    pub fn insert_row(&mut self, at: usize) {
        let at = at.min(self.rows.len());
        self.rows.insert(at, vec![String::new(); self.aligns.len()]);
    }

    /// Removes a row. Returns `false`, leaving the table as it is, for the
    /// only row there is: a table cannot do without one.
    pub fn remove_row(&mut self, row: usize) -> bool {
        if self.rows.len() < 2 || row >= self.rows.len() {
            return false;
        }
        self.rows.remove(row);
        true
    }

    /// Adds an empty column so that it becomes column `at`. It is part of
    /// the header, and so is every column before it: one asked for among or
    /// after the columns past the header takes them up as columns as well.
    pub fn insert_column(&mut self, at: usize) {
        let at = at.min(self.aligns.len());
        self.aligns.insert(at, ColumnAlign::None);
        for row in &mut self.rows {
            row.insert(at, String::new());
        }
        self.header_columns = (self.header_columns + 1).max(at + 1);
    }

    /// Removes a column. Returns `false`, leaving the table as it is, for
    /// the only column there is.
    pub fn remove_column(&mut self, column: usize) -> bool {
        if self.aligns.len() < 2 || column >= self.aligns.len() {
            return false;
        }
        self.aligns.remove(column);
        for row in &mut self.rows {
            row.remove(column);
        }
        if column < self.header_columns {
            // A header needs a column; the next one takes its place.
            self.header_columns = (self.header_columns - 1).max(1);
        }
        true
    }

    /// Writes the table as Markdown, its columns padded to line up in a
    /// fixed-width font.
    pub fn to_markdown(&self) -> String {
        let cells: Vec<Vec<String>> = self
            .rows
            .iter()
            .map(|row| row.iter().map(|cell| cell_source(cell)).collect())
            .collect();
        let widths: Vec<usize> = (0..self.aligns.len())
            .map(|column| {
                cells
                    .iter()
                    .map(|row| display_width(&row[column]))
                    .max()
                    .unwrap_or(0)
                    .max(MIN_COLUMN_WIDTH)
            })
            .collect();

        let mut source = String::new();
        for (ix, row) in cells.iter().enumerate() {
            if ix > 0 {
                source.push('\n');
            }
            // The header has its own columns. A row of the body has them
            // all, and those past the header as far as it says something
            // in them.
            let written = if ix == 0 {
                self.header_columns
            } else {
                row.iter()
                    .rposition(|cell| !cell.is_empty())
                    .map_or(0, |last| last + 1)
                    .max(self.header_columns)
            };
            for ((cell, &width), align) in row[..written].iter().zip(&widths).zip(&self.aligns) {
                let spare = width - display_width(cell);
                let (before, after) = match align {
                    ColumnAlign::None | ColumnAlign::Left => (0, spare),
                    ColumnAlign::Center => (spare / 2, spare - spare / 2),
                    ColumnAlign::Right => (spare, 0),
                };
                source.push_str("| ");
                source.extend(std::iter::repeat_n(' ', before));
                source.push_str(cell);
                source.extend(std::iter::repeat_n(' ', after + 1));
            }
            source.push('|');
            if ix == 0 {
                source.push('\n');
                for (&width, align) in widths.iter().zip(&self.aligns).take(self.header_columns) {
                    let (left, right) = match align {
                        ColumnAlign::None => ('-', '-'),
                        ColumnAlign::Left => (':', '-'),
                        ColumnAlign::Center => (':', ':'),
                        ColumnAlign::Right => ('-', ':'),
                    };
                    source.push_str("| ");
                    source.push(left);
                    source.extend(std::iter::repeat_n('-', width - 2));
                    source.push(right);
                    source.push(' ');
                }
                source.push('|');
            }
        }
        source
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_table_nothing_was_written_in_is_told_from_one_written_in() {
        let new = "| 列 1 | 列 2 |\n| --- | --- |\n|  |  |";
        assert!(Table::parse(new).unwrap().is_untouched());
        assert!(
            Table::parse("| | |\n|---|---|\n| | |")
                .unwrap()
                .is_untouched()
        );
        // A heading of its own, or anything in the body, is writing.
        assert!(
            !Table::parse("| 名字 | 列 2 |\n| --- | --- |\n|  |  |")
                .unwrap()
                .is_untouched()
        );
        assert!(
            !Table::parse("| 列 1 | 列 2 |\n| --- | --- |\n| a |  |")
                .unwrap()
                .is_untouched()
        );
        // A new table's name in the body is what someone wrote there.
        assert!(
            !Table::parse("| 列 1 | 列 2 |\n| --- | --- |\n| 列 1 |  |")
                .unwrap()
                .is_untouched()
        );
    }

    use super::*;

    #[test]
    fn spaces_wider_than_a_byte_do_not_split_a_character() {
        // A cell of one wide space, of two, of a wide one after a narrow
        // one, and one with text between wide spaces. Wide spaces are
        // content; only the narrow ones around it pad the cell.
        let line = "|\u{3000}|\u{3000}\u{3000}| \u{3000}|\u{3000}字\u{3000}|  |";
        let (cells, _) = split_row(line, 0);
        assert_eq!(cells.len(), 5);
        for cell in &cells {
            assert!(line.is_char_boundary(cell.start) && line.is_char_boundary(cell.end));
        }
        let texts: Vec<&str> = cells.iter().map(|cell| &line[cell.clone()]).collect();
        assert_eq!(
            texts,
            [
                "\u{3000}",
                "\u{3000}\u{3000}",
                "\u{3000}",
                "\u{3000}字\u{3000}",
                ""
            ]
        );
        // An empty cell is entered after its first space.
        assert_eq!(cells[4], line.len() - 2..line.len() - 2);

        let source = "| 甲 |\n| --- |\n|\u{3000}|\n";
        let layout = TableLayout::of(source).unwrap();
        // The line of dashes is not a row.
        let cell = layout.cell(1, 0).unwrap();
        assert_eq!(&source[cell], "\u{3000}");
        assert!(Table::parse(source).is_some());
    }

    #[test]
    fn only_spaces_and_tabs_pad_a_cell() {
        // What the parser keeps as content of the cell is kept here too:
        // the space a Chinese input method types, and a no-break space.
        let source = "| h | j |\n| - | - |\n|\u{3000}中\u{3000}| \u{a0}a\u{a0} |\n|\tt\t| x |";
        let rendered = markdown::to_html_with_options(source, &markdown::Options::gfm()).unwrap();
        assert!(
            rendered.contains("<td>\u{3000}中\u{3000}</td>"),
            "{rendered}"
        );
        assert!(rendered.contains("<td>\u{a0}a\u{a0}</td>"), "{rendered}");
        assert!(rendered.contains("<td>t</td>"), "{rendered}");

        let table = Table::parse(source).unwrap();
        assert_eq!(table.cell(1, 0), "\u{3000}中\u{3000}");
        assert_eq!(table.cell(1, 1), "\u{a0}a\u{a0}");
        assert_eq!(table.cell(2, 0), "t");
        let written = table.to_markdown();
        assert!(written.contains("| \u{3000}中\u{3000} |"), "{written:?}");
        assert_eq!(Table::parse(&written), Some(table));
        assert_eq!(cell_source("\u{3000}中 "), "\u{3000}中");
    }

    #[test]
    fn cells_past_the_header_are_columns_without_a_name() {
        // The renderer shows two columns. The third cell is what the user
        // wrote all the same: here it is a column, with no header yet.
        let source = "| h | j |\n| - | - |\n| a | b | extra \\| text |\n| c | d |";
        let mut table = Table::parse(source).unwrap();
        assert_eq!((table.column_count(), table.header_columns()), (3, 2));
        assert_eq!(table.cell(0, 2), "");
        assert_eq!(table.cell(1, 2), "extra | text");
        assert_eq!(table.cell(2, 2), "");
        assert!(!TableLayout::of(source).unwrap().is_regular());

        // Written back where it was, and nowhere else.
        table.set_cell(1, 0, "ax");
        let written = table.to_markdown();
        assert_eq!(
            written,
            "| h   | j   |\n| --- | --- |\n| ax  | b   | extra \\| text |\n| c   | d   |"
        );
        assert_eq!(Table::parse(&written).as_ref(), Some(&table));

        // For renderers to show it, it is given an empty name.
        assert_eq!(
            table.with_every_column_headed().to_markdown(),
            "| h   | j   |               |\n| --- | --- | ------------- |\n| ax  | b   | extra \\| text |\n| c   | d   |               |"
        );

        // Named, it is a column of the header.
        let mut named = table.clone();
        named.set_cell(0, 2, "备注");
        assert_eq!(named.header_columns(), 3);
        assert!(
            named
                .to_markdown()
                .starts_with("| h   | j   | 备注          |\n| --- | --- | ------------- |")
        );
        // So it is aligned.
        let mut aligned = table.clone();
        aligned.set_align(2, ColumnAlign::Right);
        assert_eq!(aligned.header_columns(), 3);

        // A column added before it shifts it; one added after takes it up.
        let mut before = table.clone();
        before.insert_column(1);
        assert_eq!((before.column_count(), before.header_columns()), (4, 3));
        assert_eq!(before.cell(1, 3), "extra | text");
        let mut after = table.clone();
        after.insert_column(3);
        assert_eq!(after.header_columns(), 4);
        // Rows take theirs along, and away.
        table.insert_row(1);
        assert_eq!(table.cell(2, 2), "extra | text");
        assert!(table.remove_row(2));
        assert!(!table.to_markdown().contains("extra"));
    }

    const PLAIN: &str = "| 名称 | 数量 |\n| --- | ---: |\n| 苹果 | 3 |\n| 梨 | 12 |";

    #[test]
    fn reads_cells_and_alignment() {
        let table = Table::parse(PLAIN).unwrap();
        assert_eq!((table.row_count(), table.column_count()), (3, 2));
        assert_eq!(table.aligns(), [ColumnAlign::None, ColumnAlign::Right]);
        assert_eq!(table.cell(0, 0), "名称");
        assert_eq!(table.cell(2, 1), "12");
        // A cell that is not there reads as empty.
        assert_eq!(table.cell(9, 9), "");
    }

    #[test]
    fn reads_tables_written_loosely() {
        // No pipes at the edges, a row too short and one too long.
        let table = Table::parse("a | b\n:-: | :--\n1\n2 | 3 | 4\n").unwrap();
        assert_eq!(
            table.aligns(),
            [ColumnAlign::Center, ColumnAlign::Left, ColumnAlign::None]
        );
        assert_eq!(table.header_columns(), 2);
        assert_eq!((table.cell(1, 0), table.cell(1, 1)), ("1", ""));
        assert_eq!((table.cell(2, 0), table.cell(2, 1)), ("2", "3"));
        assert_eq!(table.cell(2, 2), "4");
        assert!(!TableLayout::of("a | b\n:-: | :--\n1").unwrap().is_regular());
        assert!(TableLayout::of(PLAIN).unwrap().is_regular());
    }

    #[test]
    fn refuses_what_is_not_a_table() {
        for source in [
            "",
            "plain text",
            "| a | b |",
            "| a | b |\n| --- |",
            "| a | b |\n| --- | abc |",
            "Title\n-----",
            "| a |\n| - |\n\n| b |",
        ] {
            assert!(Table::parse(source).is_none(), "{source:?}");
        }
    }

    #[test]
    fn an_escaped_pipe_is_part_of_its_cell() {
        let table = Table::parse("| a \\| b | `x\\|y` |\n| - | - |").unwrap();
        assert_eq!(table.cell(0, 0), "a | b");
        assert_eq!(table.cell(0, 1), "`x|y`");
        assert_eq!(
            table.to_markdown(),
            "| a \\| b | `x\\|y` |\n| ------ | ------ |"
        );
        // A pipe that is already escaped is not escaped again.
        assert_eq!(cell_source("a \\| b | c"), "a \\| b \\| c");
        assert_eq!(cell_source("  two\nlines "), "two lines");

        // An escaped backslash escapes nothing: the pipe after it ends the
        // cell.
        let table = Table::parse("| a \\\\| b |\n| - | - |").unwrap();
        assert_eq!((table.cell(0, 0), table.cell(0, 1)), ("a \\\\", "b"));
        assert_eq!(Table::parse(&table.to_markdown()), Some(table));
    }

    #[test]
    fn an_empty_cell_is_where_its_text_would_start() {
        let source = "|     | b |\n| --- | - |\n|| |";
        let layout = TableLayout::of(source).unwrap();
        // One space is left before what gets typed into the cell.
        assert_eq!(layout.cell(0, 0), Some(2..2));
        assert_eq!(layout.cell(1, 0), Some(25..25));
        assert_eq!(layout.cell(1, 1), Some(26..26));
        assert!(layout.is_regular());
    }

    #[test]
    fn writes_columns_that_line_up() {
        let table = Table::parse(PLAIN).unwrap();
        assert_eq!(
            table.to_markdown(),
            "| 名称 | 数量 |\n| ---- | ---: |\n| 苹果 |    3 |\n| 梨   |   12 |"
        );

        let mut table = Table::new(3, 2);
        table.set_cell(0, 0, "a");
        table.set_cell(0, 1, "居中");
        table.set_align(1, ColumnAlign::Center);
        table.set_align(2, ColumnAlign::Left);
        table.set_cell(1, 1, "x");
        assert_eq!(
            table.to_markdown(),
            "| a   | 居中 |     |\n| --- | :--: | :-- |\n|     |  x   |     |"
        );
    }

    #[test]
    fn what_is_written_reads_back_the_same() {
        for source in [
            PLAIN,
            "a | b\n:-: | :--\n1\n2 | 3 | 4",
            "| a \\| b | |\n| - | - |",
        ] {
            let table = Table::parse(source).unwrap();
            let written = table.to_markdown();
            assert_eq!(Table::parse(&written).as_ref(), Some(&table), "{source:?}");
            // Writing again changes nothing, and can be edited in place
            // where every row has every column.
            assert_eq!(Table::parse(&written).unwrap().to_markdown(), written);
            assert_eq!(
                TableLayout::of(&written).unwrap().is_regular(),
                table.header_columns() == table.column_count()
            );
        }
    }

    #[test]
    fn rows_and_columns_come_and_go() {
        let mut table = Table::parse(PLAIN).unwrap();
        table.insert_row(1);
        table.insert_column(2);
        assert_eq!((table.row_count(), table.column_count()), (4, 3));
        assert_eq!(table.cell(1, 0), "");
        assert_eq!(table.cell(2, 0), "苹果");
        assert_eq!(table.aligns()[2], ColumnAlign::None);

        assert!(table.remove_row(1));
        assert!(table.remove_column(0));
        assert_eq!(table.cell(0, 0), "数量");
        assert_eq!(table.aligns(), [ColumnAlign::Right, ColumnAlign::None]);

        // A new row at the top is the header from then on.
        table.insert_row(0);
        assert_eq!((table.cell(0, 0), table.cell(1, 0)), ("", "数量"));

        let mut small = Table::new(1, 1);
        assert!(!small.remove_row(0));
        assert!(!small.remove_column(0));
        assert_eq!(small.to_markdown(), "|     |\n| --- |");
    }

    #[test]
    fn finds_the_cell_an_offset_is_in() {
        let layout = TableLayout::of(PLAIN).unwrap();
        let at = |needle: &str| PLAIN.find(needle).unwrap();
        assert_eq!(layout.cell_at(PLAIN, 0), (0, 0));
        assert_eq!(layout.cell_at(PLAIN, at("数量")), (0, 1));
        assert_eq!(layout.cell_at(PLAIN, at("---")), (0, 0));
        assert_eq!(layout.cell_at(PLAIN, at("苹果") + 3), (1, 0));
        assert_eq!(layout.cell_at(PLAIN, at("12") + 2), (2, 1));
        assert_eq!(layout.cell_at(PLAIN, PLAIN.len() + 10), (2, 1));
        assert_eq!(layout.cell(2, 1).map(|cell| &PLAIN[cell]), Some("12"));
    }
}
