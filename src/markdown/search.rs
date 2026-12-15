//! Finding text in a document, for searching a folder of them.

use std::ops::Range;

/// How many characters of a line are shown before the match: few, so that
/// the match itself shows in a narrow sidebar.
const LEAD: usize = 6;

/// How many more characters an excerpt reaches back for, so as not to start
/// in the middle of a word.
const WORD: usize = 12;

/// The most characters of a line an excerpt holds.
const EXCERPT: usize = 120;

/// A line of a document that holds what was searched for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineMatch {
    /// Zero-based line of the document.
    pub line: usize,
    /// The first match on the line, in bytes of the document.
    pub range: Range<usize>,
    /// The line around the match, cut short so that it fits a row.
    pub excerpt: String,
    /// The match within `excerpt`, in bytes.
    pub highlight: Range<usize>,
}

/// The lines of `source` that contain `query`, at most `limit` of them.
///
/// Letters match whatever their case. A line is reported once, for its first
/// match; a query of nothing but whitespace finds nothing.
pub fn find_lines(source: &str, query: &str, limit: usize) -> Vec<LineMatch> {
    let mut matches = Vec::new();
    if query.trim().is_empty() {
        return matches;
    }
    let (needle, _) = fold_case(query);

    let mut line_start = 0;
    for (line, text) in source.split('\n').enumerate() {
        if matches.len() >= limit {
            break;
        }
        let next_line = line_start + text.len() + 1;
        let text = text.strip_suffix('\r').unwrap_or(text);
        if let Some(found) = find_in_line(text, &needle) {
            let (excerpt, highlight) = excerpt(text, found.clone());
            matches.push(LineMatch {
                line,
                range: line_start + found.start..line_start + found.end,
                excerpt,
                highlight,
            });
        }
        line_start = next_line;
    }
    matches
}

/// Where the already folded `needle` first is in `line`, in bytes of `line`.
fn find_in_line(line: &str, needle: &str) -> Option<Range<usize>> {
    let (folded, origins) = fold_case(line);
    let at = folded.find(needle)?;
    let start = origins[at];
    let end = origins
        .get(at + needle.len())
        .copied()
        .unwrap_or(line.len());
    // Folding can turn one character into several; a match ending inside
    // them still covers the character.
    let end = if end > start {
        end
    } else {
        start + line[start..].chars().next().map_or(0, char::len_utf8)
    };
    Some(start..end)
}

/// `text` in lower case, and for each byte of the result the offset in
/// `text` of the character it came from.
fn fold_case(text: &str) -> (String, Vec<usize>) {
    let mut folded = String::with_capacity(text.len());
    let mut origins = Vec::with_capacity(text.len());
    for (offset, character) in text.char_indices() {
        for lower in character.to_lowercase() {
            folded.push(lower);
            origins.extend(std::iter::repeat_n(offset, lower.len_utf8()));
        }
    }
    (folded, origins)
}

/// The part of `line` to show for a match at `found`, and the match in it.
/// What is left out at either end is marked with an ellipsis.
fn excerpt(line: &str, found: Range<usize>) -> (String, Range<usize>) {
    let indent = line.len() - line.trim_start().len();
    let line_end = line.trim_end().len().max(found.end);
    // Start a few characters before the match, or where the text starts.
    let text_start = indent.min(found.start);
    let mut from = line[text_start..found.start]
        .char_indices()
        .rev()
        .nth(LEAD - 1)
        .map_or(text_start, |(offset, _)| text_start + offset);
    // A word written in Latin letters is not cut in two.
    let is_word = |character: char| character.is_ascii_alphanumeric();
    for _ in 0..WORD {
        let before = line[text_start..from].chars().next_back();
        let at = line[from..].chars().next();
        match (before, at) {
            (Some(before), Some(at)) if is_word(before) && is_word(at) => {
                from -= before.len_utf8();
            }
            _ => break,
        }
    }
    let to = line[from..line_end]
        .char_indices()
        .nth(EXCERPT)
        .map_or(line_end, |(offset, _)| (from + offset).max(found.end));

    let mut excerpt = String::new();
    if from > indent {
        excerpt.push('…');
    }
    let shift = excerpt.len();
    excerpt.push_str(&line[from..to]);
    if to < line_end {
        excerpt.push('…');
    }
    (
        excerpt,
        shift + found.start - from..shift + found.end - from,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matched<'a>(source: &'a str, found: &LineMatch) -> &'a str {
        &source[found.range.clone()]
    }

    #[test]
    fn reports_each_line_once_with_its_place_in_the_document() {
        let source = "# 笔记\n\n第一段提到搜索，又提到搜索。\n没有。\n最后也有搜索";
        let found = find_lines(source, "搜索", 10);

        assert_eq!(found.len(), 2);
        assert_eq!((found[0].line, found[1].line), (2, 4));
        for line in &found {
            assert_eq!(matched(source, line), "搜索");
            assert_eq!(&line.excerpt[line.highlight.clone()], "搜索");
        }
        // The first of the two on the line.
        assert_eq!(found[0].range.start, source.find("搜索").unwrap());
    }

    #[test]
    fn ignores_case_and_keeps_what_the_document_says() {
        let source = "Markdown and MARKDOWN\nmarkDown";
        let found = find_lines(source, "markdown", 10);

        assert_eq!(found.len(), 2);
        assert_eq!(matched(source, &found[0]), "Markdown");
        assert_eq!(matched(source, &found[1]), "markDown");
        assert_eq!(find_lines(source, "MARKdown", 10).len(), 2);
    }

    #[test]
    fn finds_nothing_for_an_empty_query_and_stops_at_the_limit() {
        let source = "a\na\na\na";
        assert!(find_lines(source, "", 10).is_empty());
        assert!(find_lines(source, "  ", 10).is_empty());
        assert_eq!(find_lines(source, "a", 3).len(), 3);
        assert!(find_lines(source, "b", 10).is_empty());
    }

    #[test]
    fn handles_windows_line_endings() {
        let source = "one\r\ntwo words\r\nthree";
        let found = find_lines(source, "words", 10);

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line, 1);
        assert_eq!(matched(source, &found[0]), "words");
        assert_eq!(found[0].excerpt, "two words");
    }

    #[test]
    fn cuts_a_long_line_down_to_the_match() {
        let head = "前".repeat(40);
        let tail = "后".repeat(200);
        let source = format!("    {head}目标{tail}");
        let found = &find_lines(&source, "目标", 10)[0];

        assert_eq!(matched(&source, found), "目标");
        assert!(found.excerpt.starts_with('…'));
        assert!(found.excerpt.ends_with('…'));
        assert_eq!(&found.excerpt[found.highlight.clone()], "目标");
        // An ellipsis, the lead, and no more than the excerpt's length.
        assert_eq!(
            found.highlight.start,
            '…'.len_utf8() + LEAD * '前'.len_utf8()
        );
        assert!(found.excerpt.chars().count() <= EXCERPT + 2);

        // A short line is shown whole, without its indentation.
        let found = &find_lines("    - [ ] 买菜", "买菜", 10)[0];
        assert_eq!(found.excerpt, "- [ ] 买菜");
    }

    #[test]
    fn starts_an_excerpt_at_a_word() {
        let source = "pub(crate) struct MarkdownDocument {";
        let found = &find_lines(source, "markdown", 10)[0];
        assert_eq!(found.excerpt, "…struct MarkdownDocument {");
        assert_eq!(&found.excerpt[found.highlight.clone()], "Markdown");

        // Reaching the start of the line this way leaves nothing out.
        let found = &find_lines("title: Markdown 语法速览", "markdown", 10)[0];
        assert_eq!(found.excerpt, "title: Markdown 语法速览");
    }
}
