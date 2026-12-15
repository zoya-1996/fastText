//! Line-level scanning helpers shared by the outline and editing code.

/// An open fenced code block: its fence character and length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fence {
    marker: u8,
    len: usize,
}

impl Fence {
    /// Recognizes the opening line of a fenced code block.
    pub(crate) fn open(line: &str) -> Option<Self> {
        let (marker, len, rest) = fence_run(line)?;
        // The info string of a backtick fence cannot contain backticks.
        if marker == b'`' && rest.contains('`') {
            return None;
        }
        Some(Self { marker, len })
    }

    /// Whether `line` closes this fence: the same character, at least as
    /// long, with nothing but whitespace after it.
    pub(crate) fn is_closed_by(&self, line: &str) -> bool {
        fence_run(line).is_some_and(|(marker, len, rest)| {
            marker == self.marker && len >= self.len && rest.trim().is_empty()
        })
    }
}

/// Splits a line into its fence character, fence length and the text after it.
fn fence_run(line: &str) -> Option<(u8, usize, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let marker = *rest.as_bytes().first()?;
    if marker != b'`' && marker != b'~' {
        return None;
    }
    let len = rest.bytes().take_while(|b| *b == marker).count();
    (len >= 3).then(|| (marker, len, &rest[len..]))
}

/// How many containers, quotes and list items, a line may open at its start
/// before the document is taken to be nested past reason. Nobody writes a
/// quote in a quote sixty-four deep; the parser, given one tens of
/// thousands deep, takes seconds and then minutes over it.
const MAX_NESTING: usize = 64;

/// Whether a line of `source` opens more containers than [`MAX_NESTING`].
/// Such a document is shown as source rather than given to the parser.
pub fn is_nested_too_deeply(source: &str) -> bool {
    source.lines().any(|line| {
        let mut depth = 0;
        let mut rest = line.as_bytes();
        loop {
            match rest {
                [b' ' | b'\t', tail @ ..] => rest = tail,
                [b'>', tail @ ..] => {
                    depth += 1;
                    rest = tail;
                }
                // A bullet only where a space follows: `---` is a rule.
                [b'-' | b'*' | b'+', b' ' | b'\t', tail @ ..] => {
                    depth += 1;
                    rest = tail;
                }
                _ => break,
            }
            if depth > MAX_NESTING {
                return true;
            }
        }
        false
    })
}

/// Byte offset just past the YAML frontmatter that opens the document, or 0
/// when there is none.
pub(crate) fn frontmatter_end(source: &str) -> usize {
    let mut lines = source.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return 0;
    };
    if first.trim_end() != "---" {
        return 0;
    }
    let mut offset = first.len();
    for line in lines {
        offset += line.len();
        if matches!(line.trim_end(), "---" | "...") {
            return offset;
        }
    }
    0
}

/// `text` as the YAML frontmatter that opens it, with the blank lines after
/// it, and the rest: the document itself. Without frontmatter, the first is
/// empty. The two together are `text`.
pub fn split_frontmatter(text: &str) -> (&str, &str) {
    let end = frontmatter_end(text);
    if end == 0 {
        return ("", text);
    }
    let blank: usize = text[end..]
        .split_inclusive('\n')
        .take_while(|line| line.trim().is_empty() && line.ends_with('\n'))
        .map(str::len)
        .sum();
    text.split_at(end + blank)
}

/// `text` as the Markdown parser is to be given it: a document, or a stretch
/// of one, which `opens_document` says is its beginning.
///
/// A document may open with a rule, `---`. The parser takes that for the
/// start of frontmatter, and where no second `---` ends it, goes back to
/// reading a rule; but from there on it knows no lists and no quotes, and
/// every item of the document comes out as a line of plain text. `***` is
/// a rule as well, as long, and the start of nothing: given that in its
/// place, the parser reads the document as it is written. Nothing moves, so
/// what the parser says of places holds for `text` itself.
pub fn for_parser(text: &str, opens_document: bool) -> std::borrow::Cow<'_, str> {
    let first = text.split_inclusive('\n').next().unwrap_or_default();
    if first.trim_end() != "---" {
        return text.into();
    }
    // Frontmatter as the parser tells it, which is by a later line of three
    // dashes and nothing else. A stretch from further down has none.
    let frontmatter = opens_document
        && text[first.len()..]
            .split_inclusive('\n')
            .any(|line| line.trim_end() == "---");
    if frontmatter {
        return text.into();
    }
    let mut text = text.to_string();
    text.replace_range(..3, "***");
    text.into()
}

/// Byte range of the line containing `offset`, without its line break.
pub(crate) fn line_range_at(source: &str, offset: usize) -> std::ops::Range<usize> {
    let offset = offset.min(source.len());
    let start = source[..offset].rfind('\n').map_or(0, |ix| ix + 1);
    let end = source[offset..]
        .find('\n')
        .map_or(source.len(), |ix| offset + ix);
    let end = if source[start..end].ends_with('\r') {
        end - 1
    } else {
        end
    };
    start..end
}

/// The paragraph `offset` is in, as it is written: the lines around it that
/// are not blank, without the line break after the last. `None` on a blank
/// line.
pub fn paragraph_at(source: &str, offset: usize) -> Option<std::ops::Range<usize>> {
    let line = line_range_at(source, offset);
    if source[line.clone()].trim().is_empty() {
        return None;
    }
    let (mut start, mut end) = (line.start, line.end);
    while start > 0 {
        let above = line_range_at(source, start - 1);
        if source[above.clone()].trim().is_empty() {
            break;
        }
        start = above.start;
    }
    while end < source.len() {
        let below = line_range_at(source, end + 1);
        if below.start <= end || source[below.clone()].trim().is_empty() {
            break;
        }
        end = below.end;
    }
    Some(start..end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paragraph_around_the_caret_is_the_lines_that_are_not_blank() {
        let text = "# 标题\n\n第一行\n第二行\n\n另一段\n";
        let at = |needle: &str| text.find(needle).unwrap();
        let first = at("第一行")..at("第二行") + "第二行".len();
        assert_eq!(paragraph_at(text, at("第一行")), Some(first.clone()));
        assert_eq!(paragraph_at(text, at("第二行") + 3), Some(first));
        assert_eq!(
            paragraph_at(text, at("另一段")),
            Some(at("另一段")..at("另一段") + "另一段".len())
        );
        assert_eq!(paragraph_at(text, 0), Some(0.."# 标题".len()));
        // On a blank line there is none.
        assert_eq!(paragraph_at(text, at("第一行") - 1), None);
        // At the very end, the last line.
        assert_eq!(paragraph_at("一\n二", "一\n二".len()), Some(0..7));
    }

    #[test]
    fn a_rule_that_opens_a_document_is_given_to_the_parser_as_one_it_cannot_mistake() {
        // Not frontmatter: no second line of three dashes ends it.
        assert_eq!(for_parser("---\n\n- item\n", true), "***\n\n- item\n");
        assert_eq!(for_parser("--- \ntext\n", true), "*** \ntext\n");
        assert_eq!(for_parser("---", true), "***");
        // Ended as the parser wants it, it is frontmatter and stays.
        for frontmatter in ["---\na: 1\n---\n# T\n", "---\n---\n", "---\na: 1\n\n--- \n"] {
            assert_eq!(for_parser(frontmatter, true), frontmatter);
        }
        // Three dots end it for some; not for the parser.
        assert_eq!(for_parser("---\na: 1\n...\n", true), "***\na: 1\n...\n");
        // Further down a document nothing is frontmatter.
        assert_eq!(for_parser("---\na\n---\n", false), "***\na\n---\n");
        // Anything else is given as it is, and nothing is copied.
        for source in [
            "",
            "# T\n---\n",
            "----\n- a\n",
            " ---\n- a\n",
            "\n---\n",
            "--- a\n",
        ] {
            assert!(matches!(
                for_parser(source, true),
                std::borrow::Cow::Borrowed(text) if text == source
            ));
        }
        // What is given is as long as what was there, byte for byte.
        let source = "---\n\n- 列表\n";
        assert_eq!(for_parser(source, true).len(), source.len());
    }

    #[test]
    fn a_document_is_split_into_its_frontmatter_and_itself() {
        let text = "---\ntitle: 周报\n---\n\n\n# 本周\n\n正文\n";
        let (front, body) = split_frontmatter(text);
        assert_eq!(front, "---\ntitle: 周报\n---\n\n\n");
        assert_eq!(body, "# 本周\n\n正文\n");
        assert_eq!(format!("{front}{body}"), text);
        // A rule that opens the document, never closed, is no frontmatter.
        assert_eq!(split_frontmatter("---\n正文\n"), ("", "---\n正文\n"));
        assert_eq!(split_frontmatter("# 标题\n"), ("", "# 标题\n"));
        // Nothing after it.
        assert_eq!(split_frontmatter("---\na: 1\n---"), ("---\na: 1\n---", ""));
    }

    #[test]
    fn frontmatter_ends_after_its_closing_line() {
        assert_eq!(
            frontmatter_end("---\na: 1\n---\n# T\n"),
            "---\na: 1\n---\n".len()
        );
        assert_eq!(frontmatter_end("---\nnever closed\n"), 0);
        assert_eq!(frontmatter_end("# T\n---\n"), 0);
    }

    #[test]
    fn fences_match_by_character_and_length() {
        let fence = Fence::open("```rust").unwrap();
        assert!(fence.is_closed_by("```"));
        assert!(fence.is_closed_by("  `````  "));
        assert!(!fence.is_closed_by("~~~"));
        assert!(!fence.is_closed_by("``` rust"));
        assert!(Fence::open("``").is_none());
        assert!(Fence::open("``` a`b").is_none());
        assert!(Fence::open("    ```").is_none());
    }

    #[test]
    fn line_range_excludes_the_line_break() {
        let source = "one\r\ntwo\nthree";
        assert_eq!(line_range_at(source, 1), 0..3);
        assert_eq!(line_range_at(source, 5), 5..8);
        assert_eq!(line_range_at(source, source.len()), 9..14);
    }
}
