//! Text logic of the live view, where one stretch of the source at a time is
//! edited in place while everything around it stays rendered.

use std::ops::Range;

use super::format::{TextEdit, has_container_marker, in_fenced_code, in_math_block};
use super::scan::{Fence, frontmatter_end, line_range_at};

/// How the source of a block is best shown while it is edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// A heading of this level, shown at the heading's size.
    Heading(u8),
    /// Text whose columns and whitespace matter: code, math, tables, HTML
    /// and frontmatter.
    Verbatim,
    Prose,
}

/// Classifies the source of one block by how it opens.
pub fn source_kind(text: &str) -> SourceKind {
    let text = text.trim_matches(['\n', '\r']);
    let first = text.lines().next().unwrap_or_default();
    let hashes = first.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && first[hashes..].starts_with([' ', '\t']) && !text.contains('\n')
    {
        return SourceKind::Heading(hashes as u8);
    }
    // A line that opens with a tag is raw HTML only where the parser
    // takes it for that: `<mark>重点</mark> 之后的话` is a paragraph.
    let verbatim = Fence::open(first).is_some()
        || first.starts_with('|')
        || (first.starts_with('<') && super::blank::begins_raw_html(first))
        || first.starts_with("$$")
        || first.starts_with("    ")
        || first.starts_with('\t')
        || frontmatter_end(text) > 0;
    if verbatim {
        SourceKind::Verbatim
    } else {
        SourceKind::Prose
    }
}

/// What a heading written with number signs opens with: the signs and the
/// space after them. It says of what level the heading is and is no part of
/// what the heading says, so a renderer shows none of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeadingLead {
    /// How many bytes of the source it is, the space after the signs
    /// included: all of it, however much was left there.
    pub len: usize,
    /// From 1 to 6.
    pub level: u8,
}

/// Reads what `source`, the source of a block, opens with as a heading.
/// `None` for anything [`source_kind`] does not take for one, and for a
/// source that begins with a line break, where the signs are not where the
/// source starts.
pub fn heading_lead(source: &str) -> Option<HeadingLead> {
    let SourceKind::Heading(level) = source_kind(source) else {
        return None;
    };
    let line = source.lines().next().unwrap_or_default();
    let signs = usize::from(level);
    let after = line.get(signs..).filter(|_| line.starts_with('#'))?;
    let said = after.trim_start_matches([' ', '\t']);
    Some(HeadingLead {
        len: signs + after.len() - said.len(),
        level,
    })
}

/// How many blank lines stand above the block that starts at `start`
/// beyond the one that sets blocks apart: the lines the user left empty on
/// purpose, which a renderer would close up. At the top of the document
/// every blank line above the first block counts.
pub fn extra_blank_lines_before(source: &str, start: usize) -> usize {
    let start = start.min(source.len());
    let before = &source[..start];
    let content_end = before.trim_end().len();
    let gap = &before[content_end..];
    let breaks = gap.matches('\n').count();
    if content_end == 0 {
        // Nothing above: each line break is a line left empty.
        return breaks;
    }
    // The first break ends the line with content, the next is the one blank
    // line that starts a new block.
    breaks.saturating_sub(2)
}

/// Where the blank line starts that the `nth` room above the block at
/// `start` stands for (see [`extra_blank_lines_before`]), counted from the
/// top one: where a caret put into that room goes. `None` where there is no
/// such line.
pub fn blank_line_start(source: &str, start: usize, nth: usize) -> Option<usize> {
    let start = start.min(source.len());
    let content_end = source[..start].trim_end().len();
    if nth >= extra_blank_lines_before(source, start) {
        return None;
    }
    if content_end == 0 {
        // At the top every line is a room: the first one, and the one
        // after each break.
        return match nth {
            0 => Some(0),
            _ => source[..start]
                .match_indices('\n')
                .nth(nth - 1)
                .map(|(at, _)| at + 1),
        };
    }
    // The first break ends the line with content and the second the blank
    // line between blocks; the rooms are the lines after that.
    source[content_end..start]
        .match_indices('\n')
        .nth(nth + 1)
        .map(|(at, _)| content_end + at + 1)
}

/// How many blank lines end the document that can be written on: the lines
/// under the last block, as an editor of the source shows them, but for the
/// first, which is what would set a block written there apart. The line
/// after the last break is one of them. In a document of nothing but blank
/// lines every line is one.
pub fn blank_lines_at_end(source: &str) -> usize {
    let content_end = source.trim_end().len();
    let breaks = source[content_end..].matches('\n').count();
    if content_end == 0 {
        breaks + 1
    } else {
        breaks.saturating_sub(1)
    }
}

/// Where the `nth` of those lines starts (see [`blank_lines_at_end`]),
/// counted from the top one. `None` where there is no such line.
pub fn blank_line_at_end(source: &str, nth: usize) -> Option<usize> {
    if nth >= blank_lines_at_end(source) {
        return None;
    }
    let content_end = source.trim_end().len();
    if content_end == 0 {
        return match nth {
            0 => Some(0),
            _ => source
                .match_indices('\n')
                .nth(nth - 1)
                .map(|(at, _)| at + 1),
        };
    }
    // The first break ends the line with content, and the line after it is
    // the one that sets apart.
    source[content_end..]
        .match_indices('\n')
        .nth(nth + 1)
        .map(|(at, _)| content_end + at + 1)
}

/// Shrinks `range` so it neither starts nor ends with a blank line.
pub fn trim_blank_lines(source: &str, range: Range<usize>) -> Range<usize> {
    let text = &source[range.clone()];
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        if !line.trim().is_empty() {
            break;
        }
        start += line.len();
    }
    // Walk back over blank lines. The last line with content keeps its
    // trailing spaces, which may be a hard line break being typed.
    let mut end = text.len();
    loop {
        let body = text[start..end].trim_end_matches(['\n', '\r']);
        let last_line = body.rfind('\n').map_or(0, |ix| ix + 1);
        if !body[last_line..].trim().is_empty() {
            end = start + body.len();
            break;
        }
        end = start + last_line;
        if last_line == 0 {
            break;
        }
    }
    range.start + start..range.start + end
}

/// Tidies up after a stretch of the source was edited on its own.
///
/// Blank lines at its edges are dropped where the lines around it already
/// set it apart from its neighbours. A stretch left empty is removed along
/// with the gap it would leave. Text that was apart stays apart: tidying
/// never joins two blocks. Returns `None` when there is nothing to tidy.
pub fn settle(source: &str, range: Range<usize>) -> Option<TextEdit> {
    settle_with(source, range, false)
}

/// As [`settle`], but a stretch left empty stays as the empty paragraph it
/// was while the caret was in it: a blank line, with the blank lines left
/// above and below it on purpose. Only the line break that made room for
/// writing in it goes. So Return on an empty line leaves a line, and a caret
/// put into a blank line and taken away again leaves the lines as they were.
/// That holds at the top and at the end of the document as between blocks:
/// a blank line is something the user wrote, wherever it is.
pub fn settle_keeping_room(source: &str, range: Range<usize>) -> Option<TextEdit> {
    settle_with(source, range, true)
}

fn settle_with(source: &str, range: Range<usize>, keep_room: bool) -> Option<TextEdit> {
    let is_break = |ch: char| ch == '\n' || ch == '\r';
    let before = source[..range.start].trim_end_matches(is_break);
    let after = source[range.end..].trim_start_matches(is_break);
    let breaks_before = source[before.len()..range.start].matches('\n').count();
    let breaks_after = source[range.end..source.len() - after.len()]
        .matches('\n')
        .count();
    let (has_before, has_after) = (!before.trim().is_empty(), !after.trim().is_empty());

    let kept = trim_blank_lines(source, range.clone());
    let (range, replacement) = if !kept.is_empty() {
        // A blank line trimmed off an edge may have been all that set the
        // text apart from its neighbour; that much of it stays.
        let lead = if kept.start > range.start && has_before {
            2usize.saturating_sub(breaks_before)
        } else {
            0
        };
        let trail = if kept.end < range.end && has_after {
            2usize.saturating_sub(breaks_after)
        } else {
            0
        };
        let replacement = format!(
            "{}{}{}",
            "\n".repeat(lead),
            &source[kept],
            "\n".repeat(trail)
        );
        (range, replacement)
    } else if !has_before || !has_after {
        // At the top or the end of the document, where nothing has to be
        // set apart on that side, every line is one left on purpose. Lines
        // of nothing but spaces are blank lines too.
        let gap_start = if has_before { before.len() } else { 0 };
        let gap_end = if has_after {
            source.len() - after.len()
        } else {
            source.len()
        };
        let above = source[gap_start..range.start].matches('\n').count();
        let below = source[range.end..gap_end].matches('\n').count();
        // The breaks that leave the stretch standing as a blank line: all
        // of them but the one that ends its own line, which is there for
        // what would be written on it.
        let as_a_line = if has_after {
            (above + below).saturating_sub(1)
        } else {
            above + below.saturating_sub(1)
        };
        // Given up, it goes as a line.
        let lines = if keep_room {
            as_a_line
        } else {
            as_a_line.saturating_sub(1)
        };
        // The text above keeps the break that ends its last line.
        let keep = if has_before {
            lines.max((above + below).min(1))
        } else {
            lines
        };
        (gap_start..gap_end, "\n".repeat(keep))
    } else if keep_room && breaks_before >= 2 {
        // The blank lines above it, itself, and those below it beyond the
        // two breaks that set what is written in it apart from what follows.
        let keep = breaks_before + 1 + breaks_after.saturating_sub(2);
        (before.len()..source.len() - after.len(), "\n".repeat(keep))
    } else if breaks_before >= 2 && breaks_after >= 2 {
        // Given up, it goes with the two breaks that were its own; the
        // blank lines left around it on purpose are not its to take.
        let keep = breaks_before + breaks_after - 2;
        (before.len()..source.len() - after.len(), "\n".repeat(keep))
    } else {
        let breaks = breaks_before + breaks_after;
        let keep = if starts_block(after.lines().next().unwrap_or_default()) {
            // Neighbours such as list items stay as close as they were.
            breaks.min(breaks_before.max(breaks_after)).min(2)
        } else {
            // Plain text one line break below other text would join it.
            breaks.min(2)
        };
        (before.len()..source.len() - after.len(), "\n".repeat(keep))
    };
    if source[range.clone()] == replacement {
        return None;
    }
    let caret = range.start + replacement.len();
    Some(TextEdit {
        range,
        replacement,
        selection: caret..caret,
    })
}

/// Whether a line starts a block by itself, so that it cannot be read as
/// carrying on the paragraph above it.
fn starts_block(line: &str) -> bool {
    opens_with_marker(line) || line.trim_start().starts_with('#') || Fence::open(line).is_some()
}

/// Whether the source of a block opens with a list or quote marker.
pub fn opens_with_marker(text: &str) -> bool {
    has_container_marker(text.lines().next().unwrap_or_default())
}

/// Where the text above the caret can be handed back to the renderer.
///
/// After Enter left the caret at `cursor`, at the start of a line below a
/// blank one, everything above is complete: returns the offset the edited
/// stretch should start at from now on. `None` while the caret's line still
/// belongs with the text above, as inside a code block.
pub fn completed_above(text: &str, cursor: usize) -> Option<usize> {
    let line = line_range_at(text, cursor);
    if line.start == 0 || cursor != line.start {
        return None;
    }
    let above = &text[..line.start];
    let previous = &text[line_range_at(text, line.start - 1)];
    if !previous.trim().is_empty() || above.trim().is_empty() {
        return None;
    }
    let verbatim = in_fenced_code(text, line.start)
        || in_math_block(text, line.start)
        || line.start < frontmatter_end(text);
    (!verbatim).then_some(line.start)
}

/// Where the item of a list the caret is in begins, if it is the next item
/// of the list `text` opens with an item of: one set in no further than
/// that first one, and so not one of its own.
///
/// After Enter began a new item under the one being written, what is above
/// the new one is complete: returns the offset the edited stretch should
/// start at from now on. Items of one list are blocks of their own, so the
/// one above can be handed back to the renderer though no blank line sets
/// the two apart.
pub fn item_begun_at(text: &str, cursor: usize) -> Option<usize> {
    let line = line_range_at(text, cursor);
    if line.start == 0 {
        return None;
    }
    let first = super::item_lead(text)?;
    let lead = super::item_lead(&text[line.clone()])?;
    if lead.indent > first.indent || cursor < line.start + lead.len {
        return None;
    }
    let verbatim = in_fenced_code(text, line.start)
        || in_math_block(text, line.start)
        || line.start < frontmatter_end(text);
    (!verbatim).then_some(line.start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heading_opens_with_its_signs_and_the_space_after_them() {
        let lead = |source: &str| heading_lead(source).map(|lead| (lead.len, lead.level));
        assert_eq!(lead("# 标题"), Some((2, 1)));
        assert_eq!(lead("### Title\n"), Some((4, 3)));
        assert_eq!(lead("###### 六"), Some((7, 6)));
        // However much space was left after the signs is none of the text.
        assert_eq!(lead("##   标题"), Some((5, 2)));
        assert_eq!(lead("##\t标题"), Some((3, 2)));
        // A heading that says nothing yet.
        assert_eq!(lead("## "), Some((3, 2)));
        assert_eq!(lead("##  "), Some((4, 2)));
        // Signs that close the heading are after its text, and stay there.
        assert_eq!(lead("## 标题 ##"), Some((3, 2)));
        // What is no heading: signs with no space after them, too many of
        // them, a line under the heading, and anything else.
        assert_eq!(lead("#标题"), None);
        assert_eq!(lead("##"), None);
        assert_eq!(lead("####### 七"), None);
        assert_eq!(lead("# 标题\n下一行"), None);
        assert_eq!(lead("正文 # 不是标题"), None);
        assert_eq!(lead("- # 列表里的"), None);
        assert_eq!(lead(""), None);
        // The signs are where the source starts, or the lead is not what
        // the source opens with.
        assert_eq!(lead("\n# 标题"), None);
        // Whatever is a lead is the start of a heading of that level.
        for source in ["# 一", "####  四", "###### "] {
            let found = heading_lead(source).unwrap();
            assert_eq!(source_kind(source), SourceKind::Heading(found.level));
            assert!(source[..found.len].trim_end().bytes().all(|b| b == b'#'));
        }
    }

    #[test]
    fn an_item_begun_under_another_is_where_the_stretch_starts_from_then_on() {
        // The caret is after the marker Enter wrote.
        assert_eq!(item_begun_at("- 一\n- ", 8), Some(6));
        assert_eq!(item_begun_at("1. 一\n2. 二", 10), Some(7));
        assert_eq!(item_begun_at("- [ ] 一\n- [ ] ", 16), Some(10));
        // Under an item that holds more than a line.
        assert_eq!(item_begun_at("- 一\n  二\n- ", 14), Some(12));
        // In the first item, in the marker of the new one, in an item that
        // is the first one's own, and under what is no item.
        assert_eq!(item_begun_at("- 一\n- ", 2), None);
        assert_eq!(item_begun_at("- 一\n- 二", 7), None);
        assert_eq!(item_begun_at("- 一\n  - ", 10), None);
        assert_eq!(item_begun_at("一\n- ", 6), None);
        // Inside a fence it is a line of code.
        assert_eq!(item_begun_at("- 一\n  ```\n- ", 14), None);
        // A list set in by a space, as pasted notes have them: the next
        // item is set in as far or less, and one set in further is the
        // item's own.
        assert_eq!(item_begun_at(" - 一\n - ", 10), Some(7));
        assert_eq!(item_begun_at(" - 一\n- ", 9), Some(7));
        assert_eq!(item_begun_at(" - 一\n   - ", 12), None);
    }

    #[test]
    fn an_empty_paragraph_left_between_blocks_stays_with_the_room_around_it() {
        let settled = |source: &str, at: usize| match settle_keeping_room(source, at..at) {
            Some(edit) => {
                let mut text = source.to_string();
                text.replace_range(edit.range, &edit.replacement);
                text
            }
            None => source.to_string(),
        };
        // Return at the end of a paragraph made room below it: left empty,
        // it is one blank line more.
        assert_eq!(settled("a\n\n\n\nb", 3), "a\n\n\nb");
        // Return again on the empty line: one more.
        assert_eq!(settled("a\n\n\n\n\nb", 4), "a\n\n\n\nb");
        // A caret put into the first of two rooms, with the break that
        // made the line writable, and taken away: as it was.
        assert_eq!(settled("a\n\n\n\n\nb", 3), "a\n\n\n\nb");
        // At the end of the document it is a line all the same.
        assert_eq!(settled("a\n\n", 3), "a\n\n");
        // The plain tidying still leaves no trace.
        let edit = settle("a\n\n\n\nb", 3..3).unwrap();
        assert_eq!(edit.replacement, "\n\n");
        // Given up under a blank line or over one, it goes and they stay.
        assert_eq!(left("a\n\n\n\n\nb", 4, false), "a\n\n\nb");
        assert_eq!(left("a\n\n\n\n\nb", 3, false), "a\n\n\nb");
    }

    #[test]
    fn a_room_above_a_block_is_a_line_of_the_source() {
        // a, blank, two rooms, b.
        let text = "a\n\n\n\nb";
        assert_eq!(blank_line_start(text, 5, 0), Some(3));
        assert_eq!(blank_line_start(text, 5, 1), Some(4));
        assert_eq!(blank_line_start(text, 5, 2), None);
        assert_eq!(blank_line_start("a\n\nb", 3, 0), None);
        // At the top every line is one.
        assert_eq!(blank_line_start("\n\nb", 2, 0), Some(0));
        assert_eq!(blank_line_start("\n\nb", 2, 1), Some(1));
        assert_eq!(blank_line_start("\n\nb", 2, 2), None);
        assert_eq!(blank_line_start("b", 0, 0), None);
    }

    /// `source` with the stretch at `at` settled, kept as a line or given up.
    fn left(source: &str, at: usize, keep: bool) -> String {
        let edit = if keep {
            settle_keeping_room(source, at..at)
        } else {
            settle(source, at..at)
        };
        match edit {
            Some(edit) => {
                let mut text = source.to_string();
                text.replace_range(edit.range, &edit.replacement);
                text
            }
            None => source.to_string(),
        }
    }

    #[test]
    fn the_lines_that_end_the_document_are_counted_as_an_editor_shows_them() {
        // The break that ends the last line of text, and the line that
        // would set a block written below apart, are no room.
        assert_eq!(blank_lines_at_end("a"), 0);
        assert_eq!(blank_lines_at_end("a\n"), 0);
        assert_eq!(blank_lines_at_end("a\n\n"), 1);
        assert_eq!(blank_lines_at_end("a\n\n\n"), 2);
        assert_eq!(blank_lines_at_end("a  \n \n\n"), 2);
        // The last of them is the line after the last break.
        assert_eq!(blank_line_at_end("a\n\n", 0), Some(3));
        assert_eq!(blank_line_at_end("a\n\n\n", 0), Some(3));
        assert_eq!(blank_line_at_end("a\n\n\n", 1), Some(4));
        assert_eq!(blank_line_at_end("a\n\n\n", 2), None);
        assert_eq!(blank_line_at_end("a\n", 0), None);
        // Nothing but blank lines: each is one, the last too.
        assert_eq!(blank_lines_at_end(""), 1);
        assert_eq!(blank_lines_at_end("\n\n"), 3);
        assert_eq!(blank_line_at_end("\n\n", 0), Some(0));
        assert_eq!(blank_line_at_end("\n\n", 1), Some(1));
        assert_eq!(blank_line_at_end("\n\n", 2), Some(2));
        assert_eq!(blank_line_at_end("\n\n", 3), None);
    }

    #[test]
    fn an_empty_paragraph_left_at_the_end_stays_a_line() {
        // Return at the end of the last paragraph, and the caret taken
        // away: the line it was on is there still.
        assert_eq!(left("a\n\n\n", 3, true), "a\n\n");
        assert_eq!(blank_lines_at_end("a\n\n"), 1);
        // Return again: one more, the line above it untouched.
        assert_eq!(left("a\n\n\n\n", 4, true), "a\n\n\n");
        // In a file that does not end with a break the line is the last.
        assert_eq!(left("a\n\n\n", 4, true), "a\n\n\n");
        // A caret put on one of the lines there, with the break that made
        // it writable, and taken away: as it was.
        assert_eq!(left("a\n\n\n\n", 3, true), "a\n\n\n");
        // Given up, it goes, and only it.
        assert_eq!(left("a\n\n\n", 3, false), "a\n");
        assert_eq!(left("a\n\n\n\n", 4, false), "a\n\n");
        assert_eq!(left("a\n\n\n\n", 3, false), "a\n\n");
        // The text above keeps the break that ends it.
        assert_eq!(left("a\n", 2, true), "a\n");
        assert_eq!(left("a\n", 2, false), "a\n");
        // An item of a list taken out above lines left on purpose.
        assert_eq!(left("- a\n\n\n\n", 4, true), "- a\n\n\n");
    }

    #[test]
    fn an_empty_paragraph_left_at_the_top_stays_a_line() {
        // A caret put on the first or the second of two lines above the
        // text, and taken away: as it was.
        assert_eq!(left("\n\n\nb", 0, true), "\n\nb");
        assert_eq!(left("\n\n\nb", 1, true), "\n\nb");
        // Given up, the line goes.
        assert_eq!(left("\n\n\nb", 0, false), "\nb");
        assert_eq!(left("\n\n\nb", 1, false), "\nb");
        // The first paragraph emptied: its line stays where it was seen.
        assert_eq!(left("\n\nb", 0, true), "\nb");
        assert_eq!(left("\n\nb", 0, false), "b");
        // Nothing but blank lines: they are what the document holds.
        assert_eq!(left("\n\n\n", 3, true), "\n\n\n");
        assert_eq!(left("\n\n\n", 3, false), "\n\n");
        assert_eq!(left("\n\n\n\n", 1, true), "\n\n\n");
        assert_eq!(left("", 0, true), "");
    }

    #[test]
    fn blank_lines_beyond_the_one_between_blocks_are_counted() {
        let text = "a\n\nb\n\n\n\nc\n";
        let at = |needle: &str| text.find(needle).unwrap();
        assert_eq!(extra_blank_lines_before(text, at("a")), 0);
        assert_eq!(extra_blank_lines_before(text, at("b")), 0);
        assert_eq!(extra_blank_lines_before(text, at("c")), 2);
        // Lines holding only spaces are blank too.
        assert_eq!(extra_blank_lines_before("a\n  \n \n\nb", 8), 2);
        // At the top, every blank line is one left on purpose.
        assert_eq!(extra_blank_lines_before("\n\nb", 2), 2);
        // Where the caret is just after a line break: the line it is on.
        assert_eq!(extra_blank_lines_before("a\n\n\n", 4), 1);
    }

    #[test]
    fn classifies_a_block_by_its_opening() {
        assert_eq!(source_kind("# 标题"), SourceKind::Heading(1));
        assert_eq!(source_kind("### Title\n"), SourceKind::Heading(3));
        assert_eq!(source_kind("#hashtag"), SourceKind::Prose);
        assert_eq!(source_kind("####### seven"), SourceKind::Prose);
        assert_eq!(source_kind("# title\nand a paragraph"), SourceKind::Prose);
        assert_eq!(source_kind("plain *text*"), SourceKind::Prose);
        assert_eq!(source_kind("- item"), SourceKind::Prose);
        assert_eq!(
            source_kind("```rust\nfn main() {}\n```"),
            SourceKind::Verbatim
        );
        assert_eq!(source_kind("| a | b |\n| - | - |"), SourceKind::Verbatim);
        assert_eq!(source_kind("$$\nx\n$$"), SourceKind::Verbatim);
        assert_eq!(source_kind("<details>"), SourceKind::Verbatim);
        assert_eq!(
            source_kind("<div align=\"center\">居中</div>"),
            SourceKind::Verbatim
        );
        assert_eq!(source_kind("<!-- 注释 -->"), SourceKind::Verbatim);
        assert_eq!(source_kind("<br>"), SourceKind::Verbatim);
        // A line that goes on after a tag is text with the tag in it: a
        // highlight at the head of a paragraph, say.
        assert_eq!(
            source_kind("<mark style=\"background-color: #fff3a3\">重点</mark>之后的话"),
            SourceKind::Prose
        );
        assert_eq!(source_kind("<u>下划线</u>开头的一段"), SourceKind::Prose);
        assert_eq!(
            source_kind("<https://example.com> 是网址"),
            SourceKind::Prose
        );
        assert_eq!(source_kind("---\ntitle: x\n---"), SourceKind::Verbatim);
        assert_eq!(source_kind("---"), SourceKind::Prose);
    }

    #[test]
    fn trims_blank_lines_but_not_trailing_spaces() {
        let source = "a\n\n \nbody  \nmore \n\n\t\nz";
        let range = 2..source.len() - 1;
        assert_eq!(&source[trim_blank_lines(source, range)], "body  \nmore ");
        assert_eq!(trim_blank_lines("\n\n", 0..2), 2..2);
        assert_eq!(trim_blank_lines("text", 0..4), 0..4);
        assert_eq!(trim_blank_lines("text", 2..2), 2..2);
    }

    /// Applies `settle` to the part of `marked` between `[` and `]`.
    fn settled(marked: &str) -> String {
        let start = marked.find('[').unwrap();
        let end = marked.find(']').unwrap() - 1;
        let source = marked.replacen('[', "", 1).replacen(']', "", 1);
        match settle(&source, start..end) {
            Some(edit) => {
                let mut text = source.clone();
                text.replace_range(edit.range, &edit.replacement);
                text
            }
            None => source,
        }
    }

    #[test]
    fn settling_drops_blank_lines_at_the_edges() {
        assert_eq!(settled("a\n\n[b\n\n]\n\nc"), "a\n\nb\n\nc");
        assert_eq!(settled("a\n\n[\nb]\n\nc"), "a\n\nb\n\nc");
        assert_eq!(settled("a\n\n[b]\n\nc"), "a\n\nb\n\nc");
    }

    #[test]
    fn settling_an_empty_stretch_closes_the_gap() {
        assert_eq!(settled("a\n\n[]\n\nc"), "a\n\nc");
        assert_eq!(settled("a\n\n[ \n]\n\nc"), "a\n\nc");
        assert_eq!(settled("a\n[]\nc"), "a\n\nc");
        assert_eq!(settled("[]\n\nc"), "c");
        assert_eq!(settled("a\n\n[]"), "a\n");
        assert_eq!(settled("a\n\n[]\n"), "a\n");
        assert_eq!(settled("a[]"), "a");
        assert_eq!(settled("[]"), "");
    }

    #[test]
    fn settling_never_joins_what_was_apart() {
        // The blank line typed in the stretch is the only one there is.
        assert_eq!(settled("- a\n[\nb]"), "- a\n\nb");
        assert_eq!(settled("a\n[\nb\n]\nc"), "a\n\nb\n\nc");
        assert_eq!(settled("a\n\n[b\n\n]c"), "a\n\nb\n\nc");
        // List items stay as close as they were, without a blank line
        // that would make the list a loose one.
        assert_eq!(settled("- a\n[]\n- c"), "- a\n- c");
        assert_eq!(settled("- a\n\n[]\n\n- c"), "- a\n\n- c");
        assert_eq!(settled("- a\n[- b]\n- c"), "- a\n- b\n- c");
    }

    #[test]
    fn recognises_lines_that_open_with_a_marker() {
        assert!(opens_with_marker("- item\nmore"));
        assert!(opens_with_marker("12. item"));
        assert!(opens_with_marker("> quote"));
        assert!(opens_with_marker("- [ ] task"));
        assert!(!opens_with_marker("plain"));
        assert!(!opens_with_marker("# heading"));
        assert!(!opens_with_marker(""));
    }

    #[test]
    fn text_above_a_blank_line_is_complete() {
        assert_eq!(completed_above("para\n\n", 6), Some(6));
        assert_eq!(completed_above("para\n\nnext", 6), Some(6));
        assert_eq!(completed_above("- a\n\n", 5), Some(5));
        // Still on the paragraph's own line break.
        assert_eq!(completed_above("para\n", 5), None);
        assert_eq!(completed_above("\n\n", 2), None);
        assert_eq!(completed_above("para\n\nne", 8), None);
        assert_eq!(completed_above("```\ncode\n\n", 10), None);
        assert_eq!(completed_above("$$\nx\n\n", 6), None);
        assert_eq!(completed_above("---\na: 1\n\nb: 2\n---", 10), None);
    }
}
