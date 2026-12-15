//! Formatting commands as pure text edits.
//!
//! Each function maps the source and the current selection to one
//! [`TextEdit`]; the editor applies it as a single undoable change.

use std::ops::Range;

use super::scan::{Fence, frontmatter_end, line_range_at};

/// A replacement of `range` in the source, and the selection to leave behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    /// Byte range of the source to replace.
    pub range: Range<usize>,
    pub replacement: String,
    /// Selection after the edit, as byte offsets into the edited text.
    pub selection: Range<usize>,
}

/// A block marker that leads a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinePrefix {
    /// `#` to `######`.
    Heading(u8),
    Quote,
    Bullet,
    Ordered,
    Task,
}

/// Wraps the selection in an inline `marker` such as `**`, or removes the
/// marker when the selection already carries it.
pub fn toggle_wrap(source: &str, selection: Range<usize>, marker: &str) -> TextEdit {
    let selection = clamp(source, selection);
    let selected = &source[selection.clone()];
    let width = marker.len();
    if marker == "`" && !selected.is_empty() {
        return toggle_code(source, selection);
    }

    if selected.is_empty() {
        let before = &source[..selection.start];
        let after = &source[selection.start..];
        if is_wrapped(before, after, marker) {
            // `**|**`: an empty pair the caret sits in is removed again.
            let start = selection.start - width;
            return TextEdit {
                range: start..selection.start + width,
                replacement: String::new(),
                selection: start..start,
            };
        }
        let caret = selection.start + width;
        return TextEdit {
            range: selection,
            replacement: format!("{marker}{marker}"),
            selection: caret..caret,
        };
    }

    // The markers are part of the selection: `**bold**`. Whether they are
    // this marker is told by the whole run of them at each end, as outside
    // the selection: `*` around `**bold**` is a run of two, which is bold.
    let leading = run_length(selected.chars(), marker);
    let trailing = run_length(selected.chars().rev(), marker);
    if leading >= width && trailing >= width && leading + trailing < selected.len() {
        let inner = &selected[width..selected.len() - width];
        if is_wrapped(
            &selected[..leading],
            &selected[selected.len() - trailing..],
            marker,
        ) {
            return TextEdit {
                range: selection.clone(),
                replacement: inner.to_string(),
                selection: selection.start..selection.start + inner.len(),
            };
        }
    }

    // The markers sit just outside the selection: `**[bold]**`.
    if is_wrapped(&source[..selection.start], &source[selection.end..], marker) {
        let start = selection.start - width;
        return TextEdit {
            range: start..selection.end + width,
            replacement: selected.to_string(),
            selection: start..start + selected.len(),
        };
    }

    let inner_start = selection.start + width;
    TextEdit {
        range: selection,
        replacement: format!("{marker}{selected}{marker}"),
        selection: inner_start..inner_start + selected.len(),
    }
}

/// How many of `marker`'s character `chars` begins with, for a marker of
/// one character repeated; 0 for any other.
fn run_length(chars: impl Iterator<Item = char>, marker: &str) -> usize {
    let Some(ch) = marker.chars().next() else {
        return 0;
    };
    if !marker.chars().all(|c| c == ch) || !ch.is_ascii() {
        return 0;
    }
    chars.take_while(|c| *c == ch).count()
}

/// Makes the selection inline code, or code back into text.
///
/// The fence is one backtick longer than the longest run of them in the
/// text, so that none inside ends the code. A space goes between fence and
/// text where the text starts or ends with a backtick, or with a space at
/// both ends: the code span takes one such space off each end.
fn toggle_code(source: &str, selection: Range<usize>) -> TextEdit {
    let selected = &source[selection.clone()];
    let unwrapped = |range: Range<usize>, inner: &str| TextEdit {
        range: range.clone(),
        replacement: inner.to_string(),
        selection: range.start..range.start + inner.len(),
    };

    // The fences are part of the selection.
    if let Some(inner) = code_span_content(selected) {
        return unwrapped(selection, inner);
    }
    // The fences, and the spaces inside them, are just outside it.
    let (before, after) = (&source[..selection.start], &source[selection.end..]);
    for pad in [0, 1] {
        let padded = pad == 0 || (before.ends_with(' ') && after.starts_with(' '));
        if !padded || before.len() < pad || after.len() < pad {
            continue;
        }
        let (before, after) = (&before[..before.len() - pad], &after[pad..]);
        let fence = before.bytes().rev().take_while(|b| *b == b'`').count();
        let closing = after.bytes().take_while(|b| *b == b'`').count();
        if fence > 0 && fence == closing && longest_backtick_run(selected) != fence {
            let range = selection.start - pad - fence..selection.end + pad + fence;
            return unwrapped(range, selected);
        }
    }

    let fence = "`".repeat(longest_backtick_run(selected) + 1);
    let pad = if needs_code_padding(selected) {
        " "
    } else {
        ""
    };
    let start = selection.start + fence.len() + pad.len();
    TextEdit {
        range: selection,
        replacement: format!("{fence}{pad}{selected}{pad}{fence}"),
        selection: start..start + selected.len(),
    }
}

/// The text of `source` if it is one code span and nothing else, without
/// its fences and the spaces they keep apart from it.
fn code_span_content(source: &str) -> Option<&str> {
    let fence = source.bytes().take_while(|b| *b == b'`').count();
    let closing = source.bytes().rev().take_while(|b| *b == b'`').count();
    if fence == 0 || fence != closing || source.len() <= fence * 2 {
        return None;
    }
    let inner = &source[fence..source.len() - fence];
    // A run as long as the fence inside would have ended the code there.
    if longest_backtick_run(inner) == fence || has_backtick_run(inner, fence) {
        return None;
    }
    let padded = inner.len() >= 2
        && inner.starts_with(' ')
        && inner.ends_with(' ')
        && !inner.trim().is_empty();
    Some(if padded {
        &inner[1..inner.len() - 1]
    } else {
        inner
    })
}

/// Whether a run of exactly `length` backticks is in `text`.
fn has_backtick_run(text: &str, length: usize) -> bool {
    text.split(|c| c != '`').any(|run| run.len() == length)
}

fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

/// Whether text set in code needs a space between it and the fences.
fn needs_code_padding(text: &str) -> bool {
    text.starts_with('`')
        || text.ends_with('`')
        || (text.starts_with(' ') && text.ends_with(' ') && !text.trim().is_empty())
}

/// Whether `before` ends and `after` starts with `marker`, telling `*` from
/// `**` by the length of the run: an odd run carries emphasis, a run of two
/// or more carries strong emphasis.
fn is_wrapped(before: &str, after: &str, marker: &str) -> bool {
    let Some(ch) = marker.chars().next() else {
        return false;
    };
    if !marker.chars().all(|c| c == ch) {
        return before.ends_with(marker) && after.starts_with(marker);
    }
    let run_before = before.chars().rev().take_while(|c| *c == ch).count();
    let run_after = after.chars().take_while(|c| *c == ch).count();
    let run = run_before.min(run_after);
    let width = marker.chars().count();
    if width == 1 && matches!(ch, '*' | '_') {
        run % 2 == 1
    } else {
        run >= width
    }
}

/// Turns the selection into a link or an image, leaving the caret where the
/// missing part goes.
pub fn wrap_link(source: &str, selection: Range<usize>, image: bool) -> TextEdit {
    let selection = clamp(source, selection);
    let selected = &source[selection.clone()];
    let bang = if image { "!" } else { "" };
    let open = selection.start + bang.len() + 1;

    if selected.starts_with("http://") || selected.starts_with("https://") {
        // A selected URL becomes the target; the caret waits in the label.
        return TextEdit {
            range: selection,
            replacement: format!("{bang}[]({selected})"),
            selection: open..open,
        };
    }

    let target = open + selected.len() + 2;
    TextEdit {
        range: selection.clone(),
        replacement: format!("{bang}[{selected}]()"),
        selection: if selected.is_empty() {
            open..open
        } else {
            target..target
        },
    }
}

/// The address of the link or picture that `offset` is in or right beside:
/// `[text](address "title")`, `![alt](address)` or `<img src="address">`.
/// The title, and the angle brackets an address with spaces is written in,
/// are left out.
pub fn link_target_at(source: &str, offset: usize) -> Option<String> {
    // A caret is always between characters; anything else is taken for the
    // place just before.
    let mut offset = offset.min(source.len());
    while !source.is_char_boundary(offset) {
        offset -= 1;
    }
    let line = line_range_at(source, offset);
    let text = &source[line.clone()];
    let at = offset - line.start;
    // Markdown links: every `](` of the line, with what it closes and what
    // closes it.
    let mut from = 0;
    while let Some(found) = text[from..].find("](") {
        let middle = from + found;
        from = middle + 2;
        let rest = &text[middle + 2..];
        let (address, length) = match rest.strip_prefix('<') {
            Some(angled) => {
                let Some(end) = angled.find('>') else {
                    continue;
                };
                let Some(close) = angled[end..].find(')') else {
                    continue;
                };
                (&angled[..end], 1 + end + close + 1)
            }
            None => {
                let Some(close) = rest.find(')') else {
                    continue;
                };
                let inside = &rest[..close];
                let end = inside.find([' ', '\t']).unwrap_or(inside.len());
                (&inside[..end], close + 1)
            }
        };
        // Back to the bracket this one closes.
        let mut depth = 0usize;
        let mut open = None;
        for (ix, character) in text[..middle].char_indices().rev() {
            match character {
                ']' => depth += 1,
                '[' if depth > 0 => depth -= 1,
                '[' => {
                    open = Some(ix);
                    break;
                }
                _ => {}
            }
        }
        let Some(mut start) = open else { continue };
        if text[..start].ends_with('!') {
            start -= 1;
        }
        let end = middle + 2 + length;
        if (start..=end).contains(&at) && !address.is_empty() {
            return Some(address.to_string());
        }
    }
    // A picture written as HTML, as one with a width is.
    let mut from = 0;
    while let Some(found) = text[from..].find("<img") {
        let start = from + found;
        let Some(length) = text[start..].find('>') else {
            break;
        };
        let end = start + length + 1;
        from = end;
        if !(start..=end).contains(&at) {
            continue;
        }
        let tag = &text[start..end];
        let src = tag.find("src=")?;
        let value = &tag[src + 4..];
        let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let value = &value[1..];
        return Some(value[..value.find(quote)?].to_string());
    }
    None
}

/// Whether `address` is somewhere on the network, or a place in the same
/// document, and not a file.
pub fn is_web_address(address: &str) -> bool {
    let address = address.trim();
    address.starts_with('#')
        || ["http://", "https://", "mailto:", "data:", "tel:"]
            .iter()
            .any(|scheme| {
                address
                    .get(..scheme.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
            })
}

/// Puts the selection between the tags `open` and `close`, or takes them
/// away where it is between them already: with the tags selected along
/// with it, or standing right outside it. Markdown has no mark of its own
/// for an underline, which is written `<u>…</u>`.
pub fn toggle_tag(source: &str, selection: Range<usize>, open: &str, close: &str) -> TextEdit {
    let selection = clamp(source, selection);
    let selected = &source[selection.clone()];
    // The tags are part of what is selected.
    if let Some(inner) = selected
        .strip_prefix(open)
        .and_then(|rest| rest.strip_suffix(close))
    {
        return TextEdit {
            range: selection.clone(),
            replacement: inner.to_string(),
            selection: selection.start..selection.start + inner.len(),
        };
    }
    // They stand right outside it.
    if source[..selection.start].ends_with(open) && source[selection.end..].starts_with(close) {
        let start = selection.start - open.len();
        return TextEdit {
            range: start..selection.end + close.len(),
            replacement: selected.to_string(),
            selection: start..start + selected.len(),
        };
    }
    let start = selection.start + open.len();
    TextEdit {
        range: selection.clone(),
        replacement: format!("{open}{selected}{close}"),
        selection: start..start + selected.len(),
    }
}

const MARK_CLOSE: &str = "</mark>";

/// Where the `<mark …>` that ends right before `at` begins, if one does.
fn mark_opening_before(source: &str, at: usize) -> Option<usize> {
    let before = source[..at].strip_suffix('>')?;
    let start = before.rfind('<')?;
    let tag = &before[start..];
    let named = tag.strip_prefix("<mark")?;
    (named.is_empty() || named.starts_with(char::is_whitespace)).then_some(start)
}

/// Where the `<mark …>` that `text` opens with ends, if it opens with one.
fn mark_opening_len(text: &str) -> Option<usize> {
    let named = text.strip_prefix("<mark")?;
    if !(named.starts_with('>') || named.starts_with(char::is_whitespace)) {
        return None;
    }
    let end = text.find('>')?;
    (!text[1..end].contains('<')).then_some(end + 1)
}

/// Highlights the selection in `color`, a color as CSS writes it, or with
/// `None` takes away the highlight it has. A selection that is highlighted
/// already changes its color instead of being highlighted twice.
///
/// It is written `<mark style="background-color: …">…</mark>`: Markdown
/// has no mark for it, and this one every renderer of Markdown shows.
pub fn highlight(source: &str, selection: Range<usize>, color: Option<&str>) -> TextEdit {
    let selection = clamp(source, selection);
    let selected = &source[selection.clone()];
    let opening = |color: &str| format!("<mark style=\"background-color: {color}\">");
    // The highlight there is, as the range it takes up with its tags and
    // the text inside them.
    let marked = match (
        mark_opening_len(selected),
        selected.strip_suffix(MARK_CLOSE),
    ) {
        (Some(opened), Some(_)) if opened + MARK_CLOSE.len() <= selected.len() => Some((
            selection.clone(),
            &selected[opened..selected.len() - MARK_CLOSE.len()],
        )),
        _ => mark_opening_before(source, selection.start)
            .filter(|_| source[selection.end..].starts_with(MARK_CLOSE))
            .map(|start| (start..selection.end + MARK_CLOSE.len(), selected)),
    };
    match (marked, color) {
        (Some((range, inner)), Some(color)) => {
            let open = opening(color);
            let start = range.start + open.len();
            TextEdit {
                replacement: format!("{open}{inner}{MARK_CLOSE}"),
                selection: start..start + inner.len(),
                range,
            }
        }
        (Some((range, inner)), None) => TextEdit {
            replacement: inner.to_string(),
            selection: range.start..range.start + inner.len(),
            range,
        },
        (None, Some(color)) => {
            let open = opening(color);
            let start = selection.start + open.len();
            TextEdit {
                range: selection.clone(),
                replacement: format!("{open}{selected}{MARK_CLOSE}"),
                selection: start..start + selected.len(),
            }
        }
        // Nothing to take away.
        (None, None) => TextEdit {
            range: selection.clone(),
            replacement: selected.to_string(),
            selection,
        },
    }
}

/// Puts pictures where the selection is, each as `(title, address)`: one
/// after the other on lines of their own where there are several. What was
/// selected is what they take the place of, and the caret is left after
/// the last.
pub fn insert_pictures(
    source: &str,
    selection: Range<usize>,
    pictures: &[(String, String)],
) -> TextEdit {
    let selection = clamp(source, selection);
    let replacement = pictures
        .iter()
        .map(|(title, address)| format!("![{title}]({address})"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let end = selection.start + replacement.len();
    TextEdit {
        range: selection,
        replacement,
        selection: end..end,
    }
}

/// Adds `prefix` to every line the selection touches, or removes it when all
/// of them already carry it.
pub fn toggle_line_prefix(source: &str, selection: Range<usize>, prefix: LinePrefix) -> TextEdit {
    let selection = clamp(source, selection);
    let start = line_range_at(source, selection.start).start;
    // A selection ending at the start of a line does not include that line.
    let last = if selection.end > selection.start && source[..selection.end].ends_with('\n') {
        selection.end - 1
    } else {
        selection.end
    };
    let end = line_range_at(source, last).end;
    let block = &source[start..end];

    let lines: Vec<ParsedLine> = block.split('\n').map(ParsedLine::parse).collect();
    let all_prefixed = lines
        .iter()
        .filter(|line| !line.is_blank())
        .all(|line| line.has(prefix));
    let any_content = lines.iter().any(|line| !line.is_blank());
    let remove = all_prefixed && any_content;

    let mut replacement = String::with_capacity(block.len() + lines.len() * 4);
    let mut number = 0;
    for (ix, line) in lines.iter().enumerate() {
        if ix > 0 {
            replacement.push('\n');
        }
        if line.is_blank() && lines.len() > 1 {
            replacement.push_str(line.raw);
            continue;
        }
        number += 1;
        line.write_with(prefix, remove, number, &mut replacement);
        // A file written with CRLF keeps it, line by line.
        if line.raw.ends_with('\r') {
            replacement.push('\r');
        }
    }

    let new_end = start + replacement.len();
    let selection = if selection.is_empty() {
        // Keep the caret on the same text, shifted by the prefix change.
        let delta = replacement.len() as isize - block.len() as isize;
        let caret = (selection.start as isize + delta).clamp(start as isize, new_end as isize);
        caret as usize..caret as usize
    } else {
        start..new_end
    };
    TextEdit {
        range: start..end,
        replacement,
        selection,
    }
}

/// A source line split into indentation, block markers and content.
struct ParsedLine<'a> {
    raw: &'a str,
    indent: &'a str,
    quote: &'a str,
    marker: Marker,
    content: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marker {
    None,
    Heading(u8),
    Bullet,
    Ordered,
    Task,
}

impl<'a> ParsedLine<'a> {
    fn parse(raw: &'a str) -> Self {
        let line = raw.trim_end_matches('\r');
        let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
        let (indent, mut rest) = line.split_at(indent_len);

        let quote_len = quote_prefix_len(rest);
        let quote = &rest[..quote_len];
        rest = &rest[quote_len..];

        let (marker, content) = split_marker(rest);
        Self {
            raw,
            indent,
            quote,
            marker,
            content,
        }
    }

    fn is_blank(&self) -> bool {
        self.raw.trim().is_empty()
    }

    fn has(&self, prefix: LinePrefix) -> bool {
        match prefix {
            LinePrefix::Heading(level) => self.marker == Marker::Heading(level),
            LinePrefix::Quote => !self.quote.is_empty(),
            LinePrefix::Bullet => self.marker == Marker::Bullet,
            LinePrefix::Ordered => self.marker == Marker::Ordered,
            LinePrefix::Task => self.marker == Marker::Task,
        }
    }

    fn write_with(&self, prefix: LinePrefix, remove: bool, number: usize, out: &mut String) {
        out.push_str(self.indent);
        if prefix == LinePrefix::Quote {
            let rest = &self.raw.trim_end_matches('\r')[self.indent.len()..];
            if remove {
                // One level only: `> > text` becomes `> text`.
                let rest = rest.strip_prefix('>').unwrap_or(rest);
                out.push_str(rest.strip_prefix(' ').unwrap_or(rest));
            } else {
                out.push_str("> ");
                out.push_str(rest);
            }
            return;
        }

        out.push_str(self.quote);
        if !remove {
            match prefix {
                LinePrefix::Heading(level) => {
                    out.push_str(&"#".repeat(level.clamp(1, 6) as usize));
                    out.push(' ');
                }
                LinePrefix::Bullet => out.push_str("- "),
                LinePrefix::Ordered => out.push_str(&format!("{number}. ")),
                LinePrefix::Task => out.push_str("- [ ] "),
                LinePrefix::Quote => {}
            }
        }
        out.push_str(self.content);
    }
}

/// Length of the leading `> > ` run of a line.
fn quote_prefix_len(line: &str) -> usize {
    let mut len = 0;
    loop {
        let rest = &line[len..];
        if let Some(after) = rest.strip_prefix('>') {
            len += 1 + usize::from(after.starts_with(' '));
        } else {
            return len;
        }
    }
}

/// Splits the heading or list marker off the start of a line.
fn split_marker(line: &str) -> (Marker, &str) {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) {
        let after = &line[hashes..];
        if after.is_empty() {
            return (Marker::Heading(hashes as u8), "");
        }
        if let Some(content) = after.strip_prefix(' ') {
            return (Marker::Heading(hashes as u8), content.trim_start());
        }
    }

    if let Some(after) = line.strip_prefix(['-', '*', '+'])
        && let Some(content) = after.strip_prefix(' ')
    {
        for task in ["[ ] ", "[x] ", "[X] "] {
            if let Some(content) = content.strip_prefix(task) {
                return (Marker::Task, content);
            }
        }
        if matches!(content, "[ ]" | "[x]" | "[X]") {
            return (Marker::Task, "");
        }
        return (Marker::Bullet, content);
    }

    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits)
        && let Some(after) = line[digits..].strip_prefix(['.', ')'])
        && let Some(content) = after.strip_prefix(' ')
    {
        return (Marker::Ordered, content);
    }

    (Marker::None, line)
}

/// Inserts a block-level `snippet` on lines of its own, separated from the
/// surrounding text by blank lines. `select` is the selection to leave
/// behind, relative to the snippet.
pub fn insert_block(source: &str, cursor: usize, snippet: &str, select: Range<usize>) -> TextEdit {
    let cursor = clamp(source, cursor..cursor).start;
    let line = line_range_at(source, cursor);
    let line_is_blank = source[line.clone()].trim().is_empty();
    // A blank line is replaced; otherwise the block goes below the current line.
    let range = if line_is_blank {
        line.clone()
    } else {
        line.end..line.end
    };

    let before = &source[..range.start];
    let after = &source[range.end..];
    let lead = if before.is_empty() || before.ends_with("\n\n") {
        ""
    } else if before.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let trail = if after.is_empty() {
        "\n"
    } else if after.starts_with("\n\n") {
        ""
    } else if after.starts_with('\n') {
        "\n"
    } else {
        "\n\n"
    };

    let origin = range.start + lead.len();
    TextEdit {
        range,
        replacement: format!("{lead}{snippet}{trail}"),
        selection: origin + select.start..origin + select.end,
    }
}

/// Continues a list or quote after Enter.
///
/// `cursor` is the caret on the line the editor just opened. Returns the edit
/// that repeats the previous line's marker, or ends the list when that line
/// was an empty item. `None` leaves the plain line break as it is.
pub fn continue_list(source: &str, cursor: usize) -> Option<TextEdit> {
    let cursor = clamp(source, cursor..cursor).start;
    let line = line_range_at(source, cursor);
    if line.start == 0 || !source[line.start..cursor].trim().is_empty() {
        return None;
    }
    let previous = line_range_at(source, line.start - 1);
    if in_fenced_code(source, previous.start) || in_indented_code(source, previous.start) {
        return None;
    }

    let parsed = ParsedLine::parse(&source[previous.clone()]);
    let marker = match parsed.marker {
        Marker::Bullet => {
            let bullet = &source[previous.start + parsed.indent.len() + parsed.quote.len()..][..1];
            format!("{bullet} ")
        }
        Marker::Task => "- [ ] ".to_string(),
        Marker::Ordered => {
            let digits: String = source
                [previous.start + parsed.indent.len() + parsed.quote.len()..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            let delimiter = source
                [previous.start + parsed.indent.len() + parsed.quote.len() + digits.len()..]
                .chars()
                .next()
                .unwrap_or('.');
            format!("{}{delimiter} ", digits.parse::<u64>().unwrap_or(0) + 1)
        }
        Marker::Heading(_) => return None,
        Marker::None if parsed.quote.is_empty() => return None,
        Marker::None => String::new(),
    };

    let rest_of_line = source[cursor..line.end].trim();
    if parsed.content.trim().is_empty() && rest_of_line.is_empty() {
        // Enter on an empty item leaves it: a nested item moves out one
        // level, an outermost one ends the list.
        let replacement = match outdent(parsed.indent) {
            Some(indent) if !marker.is_empty() => format!("{indent}{}{marker}", parsed.quote),
            _ => {
                // Without a blank line the next text would still belong to
                // the item above.
                let follows_text = previous.start > 0
                    && !source[line_range_at(source, previous.start - 1)]
                        .trim()
                        .is_empty();
                if follows_text { "\n" } else { "" }.to_string()
            }
        };
        let caret = previous.start + replacement.len();
        return Some(TextEdit {
            range: previous.start..cursor,
            replacement,
            selection: caret..caret,
        });
    }

    let replacement = format!("{}{}{marker}", parsed.indent, parsed.quote);
    let caret = line.start + replacement.len();
    Some(TextEdit {
        range: line.start..cursor,
        replacement,
        selection: caret..caret,
    })
}

/// Ends a paragraph after Enter.
///
/// `cursor` is the caret on the line the editor just opened. Below a paragraph
/// or a heading a single line break only wraps the source, so the edit
/// returned adds the blank line that starts a new block. `None` where one
/// line break is what was meant: in lists and quotes (see [`continue_list`]),
/// in code, math, tables, HTML and frontmatter.
pub fn break_paragraph(source: &str, cursor: usize) -> Option<TextEdit> {
    let cursor = clamp(source, cursor..cursor).start;
    let line = line_range_at(source, cursor);
    if line.start == 0 || cursor != line.start {
        return None;
    }
    let previous = &source[line_range_at(source, line.start - 1)];
    if previous.trim().is_empty()
        || in_fenced_code(source, line.start)
        || in_math_block(source, line.start)
        || line.start < frontmatter_end(source)
    {
        return None;
    }

    let parsed = ParsedLine::parse(previous);
    let wraps = !parsed.indent.is_empty()
        || !parsed.quote.is_empty()
        || !matches!(parsed.marker, Marker::None | Marker::Heading(_))
        || previous.starts_with(['|', '<']);
    if wraps {
        return None;
    }
    Some(TextEdit {
        range: cursor..cursor,
        replacement: "\n".to_string(),
        selection: cursor + 1..cursor + 1,
    })
}

/// Whether a line opens with a list or quote marker.
pub(super) fn has_container_marker(line: &str) -> bool {
    let parsed = ParsedLine::parse(line);
    !parsed.quote.is_empty() || !matches!(parsed.marker, Marker::None | Marker::Heading(_))
}

/// Whether the line starting at `line_start` lies between the `$$` lines of
/// a math block.
pub(super) fn in_math_block(source: &str, line_start: usize) -> bool {
    let (fence, math) = verbatim_before(source, line_start);
    fence.is_none() && math
}

/// What the lines above `line_start` leave open: a code fence, or a math
/// block. A `$$` in code is code, and a fence in a formula is part of it.
fn verbatim_before(source: &str, line_start: usize) -> (Option<Fence>, bool) {
    let (mut fence, mut math): (Option<Fence>, bool) = (None, false);
    for line in source[..line_start.min(source.len())].lines() {
        match fence {
            Some(open) => {
                if open.is_closed_by(line) {
                    fence = None;
                }
            }
            None if math => math = line.trim() != "$$",
            None => match Fence::open(line) {
                Some(open) => fence = Some(open),
                None => math = line.trim() == "$$",
            },
        }
    }
    (fence, math)
}

/// A line that opens an item of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ItemOpening {
    /// How far into the page the text of the item starts. Lines indented
    /// that far under it, or further, belong to the item.
    pub text_column: usize,
    /// Where in the line that text starts.
    pub text_at: usize,
    /// Whether the line is the marker and nothing else. Such an item holds
    /// what stands right under the marker, and nothing under a blank line.
    pub bare: bool,
    /// Whether such a line may come right under a line of a paragraph and
    /// still open an item. One with nothing after its marker may not, nor
    /// one numbered anything but 1: there it is more of the paragraph.
    pub interrupts: bool,
}

/// Reads `line` as the first line of an item of a list, outside of any
/// quote. A rule drawn with its marks spaced out, `* * *`, is not one.
pub(super) fn item_opening(line: &str) -> Option<ItemOpening> {
    let line = line.trim_end_matches(['\n', '\r']);
    let rest = line.trim_start_matches([' ', '\t']);
    let (marker, first) = match *rest.as_bytes().first()? {
        b'-' | b'*' | b'+' => (1, true),
        b'0'..=b'9' => {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 9 || !matches!(rest.as_bytes().get(digits), Some(b'.' | b')')) {
                return None;
            }
            (digits + 1, rest[..digits].parse() == Ok(1u32))
        }
        _ => return None,
    };
    // After the marker comes a space, or the end of the line.
    let after = &rest[marker..];
    if !(after.is_empty() || after.starts_with([' ', '\t'])) {
        return None;
    }
    let mark = rest.as_bytes()[0];
    let marks = rest.bytes().filter(|byte| *byte == mark).count();
    let is_rule = matches!(mark, b'-' | b'*')
        && marks >= 3
        && rest
            .bytes()
            .all(|byte| byte == mark || byte == b' ' || byte == b'\t');
    if is_rule {
        return None;
    }
    // The text starts after the spaces that follow the marker, up to four
    // of them; with more, or with nothing after them, after one.
    let empty = after.trim().is_empty();
    let spaces = after.len() - after.trim_start_matches(' ').len();
    let spaces = if (1..=4).contains(&spaces) && !empty {
        spaces
    } else {
        1
    };
    Some(ItemOpening {
        text_column: indent_width(line) + marker + spaces,
        text_at: (line.len() - rest.len() + marker + spaces).min(line.len()),
        bare: empty,
        interrupts: first && !empty,
    })
}

/// Whether the source of a block opens as an item of a list does.
pub fn opens_item(text: &str) -> bool {
    item_opening(text.lines().next().unwrap_or_default()).is_some()
}

/// What an item of a list opens with: the spaces it is set in by, if any,
/// its marker, the box of a task after it, and the spaces that set the
/// text off. A view that draws the marker itself leaves these bytes out
/// of what is written in, and what is written in is the rest of the
/// source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemLead {
    /// How many bytes of the source it is, the spaces before the marker
    /// among them.
    pub len: usize,
    /// How many spaces the marker is set in by: up to three, which leave
    /// an item of the page's own list what it is, as ` - 一` is. Whether
    /// the item is that, or one under another item that happens to be set
    /// in no further, is for the caller to know: a line does not say.
    pub indent: usize,
    pub mark: ItemMark,
}

/// What stands at the head of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemMark {
    Bullet,
    /// With the number that is written, which need not be the one shown.
    Number(u32),
    /// The box of a task, ticked or not.
    Task(bool),
}

/// Reads what `source`, the source of a block, opens with as an item of a
/// list. `None` for anything else; for a marker set in by a tab, or by
/// four spaces and more, which is code where it is not under an item; and
/// for a marker with not even a space after it: what was typed next would
/// run on from it, and it would be no marker any more.
pub fn item_lead(source: &str) -> Option<ItemLead> {
    let line = source.lines().next().unwrap_or_default();
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 || line[indent..].starts_with('\t') {
        return None;
    }
    let opening = item_opening(line)?;
    let marked = &line[indent..];
    let digits = marked.bytes().take_while(u8::is_ascii_digit).count();
    let marker = if digits == 0 { 1 } else { digits + 1 };
    if marked.len() <= marker {
        return None;
    }
    // Counted from the start of the line, the spaces before the marker in.
    let mut len = opening.text_at;
    let mut mark = match marked[..digits].parse() {
        Ok(number) => ItemMark::Number(number),
        Err(_) => ItemMark::Bullet,
    };
    // The box of a task, with a space after it: without one it is text.
    let rest = &line[len..];
    let ticked = match rest.get(..3) {
        Some("[ ]") => Some(false),
        Some("[x]" | "[X]") => Some(true),
        _ => None,
    };
    if let Some(ticked) = ticked
        && rest[3..].starts_with([' ', '\t'])
    {
        mark = ItemMark::Task(ticked);
        len += 4;
        // The spaces before the text are not shown either. Where nothing
        // follows them they are the text, such as it is.
        let after = &line[len..];
        let text = after.trim_start_matches(' ');
        if !text.is_empty() {
            len += after.len() - text.len();
        }
    }
    Some(ItemLead { len, indent, mark })
}

/// How far into the page a line's text starts, a tab reaching to the next
/// multiple of four.
pub(super) fn indent_width(line: &str) -> usize {
    line.chars()
        .take_while(|ch| matches!(ch, ' ' | '\t'))
        .fold(0, |width, ch| {
            if ch == '\t' {
                width + 4 - width % 4
            } else {
                width + 1
            }
        })
}

/// Whether the line starting at `line_start` is indented code: four or more
/// columns past where the text of the item it belongs to starts, or past
/// the page's edge outside any list.
///
/// The item is found by walking up to the nearest line, less indented, that
/// opens one. A line less indented that does not, at the edge of the page,
/// means there is no item: the line is code (or, right under a paragraph,
/// part of it; either way it is no list).
fn in_indented_code(source: &str, line_start: usize) -> bool {
    let line = &source[line_range_at(source, line_start)];
    let indent = indent_width(line);
    if indent < 4
        || line.trim().is_empty()
        || !line.trim_start().starts_with([
            '-', '*', '+', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '>',
        ])
    {
        // Only a line that reads like a list or quote could be mistaken.
        return false;
    }
    let mut end = line_start;
    while end > 0 {
        let above = line_range_at(source, end - 1);
        end = above.start;
        let text = &source[above];
        if text.trim().is_empty() {
            continue;
        }
        let above_indent = indent_width(text);
        if above_indent >= indent {
            continue;
        }
        let parsed = ParsedLine::parse(text);
        if matches!(
            parsed.marker,
            Marker::Bullet | Marker::Ordered | Marker::Task
        ) {
            // Where the item's text starts: after its marker and one space.
            let marker =
                text.len() - parsed.indent.len() - parsed.quote.len() - parsed.content.len();
            let content_column = above_indent + parsed.quote.len() + marker;
            return indent >= content_column + 4;
        }
        if above_indent == 0 {
            return true;
        }
    }
    true
}

/// Indentation one list level shallower, or `None` at the outermost level.
fn outdent(indent: &str) -> Option<&str> {
    if let Some(rest) = indent.strip_suffix('\t') {
        return Some(rest);
    }
    let spaces = indent.len() - indent.trim_end_matches(' ').len();
    (spaces > 0).then(|| &indent[..indent.len() - spaces.min(2)])
}

/// Whether the line starting at `line_start` lies inside a fenced code
/// block, its fences included.
pub(super) fn in_fenced_code(source: &str, line_start: usize) -> bool {
    match verbatim_before(source, line_start) {
        (Some(_), _) => true,
        (None, true) => false,
        (None, false) => {
            let line = &source[line_range_at(source, line_start)];
            Fence::open(line).is_some()
        }
    }
}

/// Clamps a selection to the source and snaps it to character boundaries.
fn clamp(source: &str, selection: Range<usize>) -> Range<usize> {
    let snap = |mut offset: usize| {
        offset = offset.min(source.len());
        while !source.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    };
    let (start, end) = (snap(selection.start), snap(selection.end));
    start.min(end)..start.max(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Applies an edit and renders the result with `{` `}` around the selection.
    fn apply(source: &str, edit: &TextEdit) -> String {
        let mut text = source.to_string();
        text.replace_range(edit.range.clone(), &edit.replacement);
        text.insert(edit.selection.end, '}');
        text.insert(edit.selection.start, '{');
        text
    }

    /// Reads `{` `}` selection markers out of a test string.
    fn marked(input: &str) -> (String, Range<usize>) {
        let start = input.find('{').unwrap();
        let end = input.find('}').unwrap() - 1;
        (input.replace(['{', '}'], ""), start..end)
    }

    fn wrap(input: &str, marker: &str) -> String {
        let (source, selection) = marked(input);
        apply(&source, &toggle_wrap(&source, selection, marker))
    }

    fn link(input: &str, image: bool) -> String {
        let (source, selection) = marked(input);
        apply(&source, &wrap_link(&source, selection, image))
    }

    fn prefix(input: &str, prefix: LinePrefix) -> String {
        let (source, selection) = marked(input);
        apply(&source, &toggle_line_prefix(&source, selection, prefix))
    }

    fn block(input: &str, snippet: &str, select: Range<usize>) -> String {
        let (source, selection) = marked(input);
        apply(
            &source,
            &insert_block(&source, selection.start, snippet, select),
        )
    }

    fn enter(input: &str) -> Option<String> {
        let (source, selection) = marked(input);
        continue_list(&source, selection.start).map(|edit| apply(&source, &edit))
    }

    #[test]
    fn wraps_and_unwraps_a_selection() {
        assert_eq!(wrap("a {重点} b", "**"), "a **{重点}** b");
        assert_eq!(wrap("a **{重点}** b", "**"), "a {重点} b");
        assert_eq!(wrap("a {**重点**} b", "**"), "a {重点} b");
        assert_eq!(wrap("a {code} b", "`"), "a `{code}` b");
        assert_eq!(wrap("a ~~{old}~~ b", "~~"), "a {old} b");
    }

    #[test]
    fn empty_selection_inserts_a_pair_and_removes_it_again() {
        assert_eq!(wrap("a {} b", "**"), "a **{}** b");
        assert_eq!(wrap("a **{}** b", "**"), "a {} b");
    }

    #[test]
    fn italic_and_bold_do_not_confuse_each_other() {
        // Bold text gains italics instead of losing a star.
        assert_eq!(wrap("**{bold}**", "*"), "***{bold}***");
        assert_eq!(wrap("***{both}***", "*"), "**{both}**");
        assert_eq!(wrap("*{em}*", "**"), "***{em}***");
        assert_eq!(wrap("***{both}***", "**"), "*{both}*");
    }

    #[test]
    fn link_places_the_caret_in_the_missing_part() {
        assert_eq!(link("see {docs} here", false), "see [docs]({}) here");
        assert_eq!(link("see {} here", false), "see [{}]() here");
        assert_eq!(link("{https://a.b/c}", false), "[{}](https://a.b/c)");
        assert_eq!(link("{cat}", true), "![cat]({})");
    }

    #[test]
    fn heading_toggles_and_replaces_other_levels() {
        assert_eq!(prefix("ti{}tle", LinePrefix::Heading(2)), "## ti{}tle");
        assert_eq!(prefix("## ti{}tle", LinePrefix::Heading(2)), "ti{}tle");
        assert_eq!(prefix("# ti{}tle", LinePrefix::Heading(3)), "### ti{}tle");
        assert_eq!(prefix("- it{}em", LinePrefix::Heading(1)), "# it{}em");
    }

    #[test]
    fn list_prefixes_apply_to_every_selected_line() {
        assert_eq!(
            prefix("{one\ntwo\n\nthree}", LinePrefix::Bullet),
            "{- one\n- two\n\n- three}"
        );
        assert_eq!(prefix("{- one\n- two}", LinePrefix::Bullet), "{one\ntwo}");
        assert_eq!(
            prefix("{- one\n* two}", LinePrefix::Ordered),
            "{1. one\n2. two}"
        );
        assert_eq!(
            prefix("{1. one\n2. two}", LinePrefix::Task),
            "{- [ ] one\n- [ ] two}"
        );
        assert_eq!(prefix("  - [x] do{}ne", LinePrefix::Task), "  do{}ne");
    }

    #[test]
    fn a_selection_ending_at_a_line_start_excludes_that_line() {
        assert_eq!(prefix("{one\n}two", LinePrefix::Bullet), "{- one}\ntwo");
    }

    #[test]
    fn quote_wraps_existing_markers_and_unwraps_one_level() {
        assert_eq!(prefix("{- a\ntext}", LinePrefix::Quote), "{> - a\n> text}");
        assert_eq!(prefix("{> - a\n> text}", LinePrefix::Quote), "{- a\ntext}");
        assert_eq!(prefix("> > de{}ep", LinePrefix::Quote), "> de{}ep");
    }

    #[test]
    fn block_is_separated_by_blank_lines() {
        assert_eq!(block("te{}xt", "---", 3..3), "text\n\n---{}\n");
        assert_eq!(
            block("a\n{}\nb", "```\n\n```", 4..4),
            "a\n\n```\n{}\n```\n\nb"
        );
        assert_eq!(block("{}", "---", 3..3), "---{}\n");
    }

    #[test]
    fn enter_repeats_list_markers() {
        assert_eq!(enter("- one\n{}").as_deref(), Some("- one\n- {}"));
        assert_eq!(enter("* one\n{}").as_deref(), Some("* one\n* {}"));
        assert_eq!(enter("  - one\n  {}").as_deref(), Some("  - one\n  - {}"));
        assert_eq!(enter("9. one\n{}").as_deref(), Some("9. one\n10. {}"));
        assert_eq!(enter("1) one\n{}").as_deref(), Some("1) one\n2) {}"));
        assert_eq!(
            enter("- [x] done\n{}").as_deref(),
            Some("- [x] done\n- [ ] {}")
        );
        assert_eq!(enter("> quote\n{}").as_deref(), Some("> quote\n> {}"));
        assert_eq!(enter("> - a\n{}").as_deref(), Some("> - a\n> - {}"));
    }

    #[test]
    fn enter_splits_an_item_and_keeps_the_tail() {
        assert_eq!(enter("- one\n{}two").as_deref(), Some("- one\n- {}two"));
    }

    #[test]
    fn enter_on_an_empty_item_ends_the_list() {
        // A blank line keeps what follows out of the last item.
        assert_eq!(enter("- one\n- \n{}").as_deref(), Some("- one\n\n{}"));
        assert_eq!(enter("> quote\n> \n{}").as_deref(), Some("> quote\n\n{}"));
        assert_eq!(enter("- [ ] \n{}\nnext").as_deref(), Some("{}\nnext"));
        assert_eq!(enter("text\n\n1. \n{}").as_deref(), Some("text\n\n{}"));
        assert_eq!(enter("> \n{}").as_deref(), Some("{}"));
    }

    #[test]
    fn enter_on_an_empty_nested_item_moves_out_one_level() {
        assert_eq!(enter("- a\n  - \n  {}").as_deref(), Some("- a\n- {}"));
        assert_eq!(
            enter("- a\n    - [ ] \n    {}").as_deref(),
            Some("- a\n  - [ ] {}")
        );
        assert_eq!(enter("1. a\n\t2. \n\t{}").as_deref(), Some("1. a\n3. {}"));
    }

    #[test]
    fn enter_leaves_plain_text_headings_and_code_alone() {
        assert_eq!(enter("plain\n{}"), None);
        assert_eq!(enter("# title\n{}"), None);
        assert_eq!(enter("```\n- in code\n{}"), None);
        assert_eq!(
            enter("```\ncode\n```\n- item\n{}").as_deref(),
            Some("```\ncode\n```\n- item\n- {}")
        );
    }

    /// Runs `break_paragraph` with the caret where `{}` stands.
    fn paragraph(marked: &str) -> Option<String> {
        let cursor = marked.find("{}").unwrap();
        let source = marked.replace("{}", "");
        break_paragraph(&source, cursor).map(|edit| apply(&source, &edit))
    }

    #[test]
    fn enter_below_a_paragraph_or_heading_opens_a_new_block() {
        assert_eq!(paragraph("plain\n{}").as_deref(), Some("plain\n\n{}"));
        assert_eq!(paragraph("# 标题\n{}").as_deref(), Some("# 标题\n\n{}"));
        assert_eq!(
            paragraph("first\n{}second").as_deref(),
            Some("first\n\n{}second")
        );
        // A closed code or math block is complete; what follows is a new block.
        assert_eq!(
            paragraph("```\ncode\n```\n{}").as_deref(),
            Some("```\ncode\n```\n\n{}")
        );
        assert_eq!(
            paragraph("$$\nx\n$$\n{}").as_deref(),
            Some("$$\nx\n$$\n\n{}")
        );
    }

    #[test]
    fn enter_keeps_a_single_line_break_where_lines_belong_together() {
        assert_eq!(paragraph("{}"), None);
        assert_eq!(paragraph("plain\n\n{}"), None);
        assert_eq!(paragraph("- item\n{}"), None);
        assert_eq!(paragraph("> quote\n{}"), None);
        assert_eq!(paragraph("- item\n  continued\n{}"), None);
        assert_eq!(paragraph("```\ncode\n{}"), None);
        assert_eq!(paragraph("$$\nx\n{}"), None);
        assert_eq!(paragraph("| a | b |\n{}"), None);
        assert_eq!(paragraph("<details>\n{}"), None);
        assert_eq!(paragraph("---\ntitle: x\n{}\n---\n"), None);
    }

    /// What the crate the preview is built on makes of `source`.
    fn html(source: &str) -> String {
        markdown::to_html_with_options(source, &markdown::Options::gfm()).unwrap()
    }

    #[test]
    fn the_link_the_caret_is_in_is_found() {
        let source =
            "看 [报告](report%202026.pdf) 和 ![图](<my pics/a.png> \"题\")。\n下一行 https://x.y";
        let report = source.find("[报告]").unwrap();
        // Anywhere in it, and right at either end.
        for at in [report, report + 4, source.find(".pdf)").unwrap() + 5] {
            assert_eq!(
                link_target_at(source, at).as_deref(),
                Some("report%202026.pdf"),
                "at {at}"
            );
        }
        let picture = source.find("![图]").unwrap();
        assert_eq!(
            link_target_at(source, picture + 3).as_deref(),
            Some("my pics/a.png")
        );
        // Between the two, and on another line, there is none.
        assert_eq!(
            link_target_at(source, source.find(" 和 ").unwrap() + 2),
            None
        );
        assert_eq!(link_target_at(source, source.len()), None);
        assert_eq!(link_target_at(source, 0), None);
        // A picture with a width is HTML.
        let sized = "<img src=\"assets/a.png\" alt=\"图\" width=\"320\" />";
        assert_eq!(link_target_at(sized, 10).as_deref(), Some("assets/a.png"));
        // Text whose bytes are not all characters' first.
        assert_eq!(link_target_at("图片和文字", 4), None);
        // A wide space in a name does not end the address.
        assert_eq!(
            link_target_at("[a](截屏\u{3000}一.png)", 2).as_deref(),
            Some("截屏\u{3000}一.png")
        );

        assert!(is_web_address("https://example.com/a.png"));
        assert!(is_web_address("HTTP://example.com"));
        assert!(is_web_address("#heading") && is_web_address("mailto:a@b.c"));
        assert!(!is_web_address("report.pdf") && !is_web_address("/abs/a.png"));
        assert!(!is_web_address("图.png"));
    }

    #[test]
    fn an_underline_is_a_pair_of_tags_put_on_and_taken_off() {
        let edit = toggle_tag("a word here", 2..6, "<u>", "</u>");
        assert_eq!(edit.replacement, "<u>word</u>");
        assert_eq!(edit.selection, 5..9);
        // Taken off with the word alone selected, and with the tags too.
        let on = "a <u>word</u> here";
        let off = toggle_tag(on, 5..9, "<u>", "</u>");
        assert_eq!(
            (off.range.clone(), off.replacement.as_str()),
            (2..13, "word")
        );
        assert_eq!(off.selection, 2..6);
        let off = toggle_tag(on, 2..13, "<u>", "</u>");
        assert_eq!((off.range, off.replacement.as_str()), (2..13, "word"));
        // With nothing selected the caret is left between them.
        let empty = toggle_tag("ab", 1..1, "<u>", "</u>");
        assert_eq!(
            (empty.replacement.as_str(), empty.selection),
            ("<u></u>", 4..4)
        );
    }

    #[test]
    fn a_highlight_is_put_on_recolored_and_taken_off() {
        let yellow = "<mark style=\"background-color: #facc1566\">";
        let on = highlight("a word here", 2..6, Some("#facc1566"));
        assert_eq!(on.replacement, format!("{yellow}word</mark>"));
        assert_eq!(on.selection, 2 + yellow.len()..2 + yellow.len() + 4);
        let source = format!("a {yellow}word</mark> here");
        let word = 2 + yellow.len()..2 + yellow.len() + 4;
        // Another color changes the one there is: it is not put on twice.
        let green = highlight(&source, word.clone(), Some("#4ade8066"));
        assert_eq!(
            green.replacement,
            "<mark style=\"background-color: #4ade8066\">word</mark>"
        );
        assert_eq!(green.range, 2..word.end + MARK_CLOSE.len());
        // Taken off, with the word alone selected or the tags along with it.
        let off = highlight(&source, word.clone(), None);
        assert_eq!(
            (off.range.clone(), off.replacement.as_str()),
            (green.range.clone(), "word")
        );
        assert_eq!(off.selection, 2..6);
        let off = highlight(&source, green.range.clone(), None);
        assert_eq!((off.range, off.replacement.as_str()), (green.range, "word"));
        // A plain mark, as written by hand, is one as well.
        let plain = highlight("a <mark>word</mark>", 8..12, None);
        assert_eq!((plain.range, plain.replacement.as_str()), (2..19, "word"));
        // Where there is none, taking it off changes nothing.
        let none = highlight("a word", 2..6, None);
        assert_eq!((none.range, none.replacement.as_str()), (2..6, "word"));
    }

    #[test]
    fn pictures_take_the_place_of_the_selection() {
        let one = [("图".to_string(), "assets/a.png".to_string())];
        let edit = insert_pictures("前后", 3..3, &one);
        assert_eq!(edit.replacement, "![图](assets/a.png)");
        assert_eq!(edit.range, 3..3);
        assert_eq!(edit.selection, 23..23);
        // Several are a paragraph each, and what was selected gives way.
        let two = [
            ("a".to_string(), "a.png".to_string()),
            ("b".to_string(), "https://img.example.com/b.png".to_string()),
        ];
        let edit = insert_pictures("x old y", 2..5, &two);
        assert_eq!(
            edit.replacement,
            "![a](a.png)\n\n![b](https://img.example.com/b.png)"
        );
        assert_eq!(edit.range, 2..5);
        assert_eq!(edit.selection.start, 2 + edit.replacement.len());
    }

    #[test]
    fn italics_on_a_selection_that_is_bold_keeps_it_bold() {
        // The stars are part of the selection, as they are when the whole
        // bold word is selected in the source.
        assert_eq!(wrap("{**重点**}", "*"), "*{**重点**}*");
        assert!(html("***重点***").contains("<em><strong>重点</strong></em>"));
        assert_eq!(wrap("{***重点***}", "*"), "{**重点**}");
        assert_eq!(wrap("{***重点***}", "**"), "{*重点*}");
        assert_eq!(wrap("{*重点*}", "**"), "**{*重点*}**");
        assert_eq!(wrap("{*重点*}", "*"), "{重点}");
    }

    #[test]
    fn code_around_text_with_backticks_takes_more_of_them() {
        assert_eq!(wrap("{a`b}", "`"), "``{a`b}``");
        assert!(html("``a`b``").contains("<code>a`b</code>"));
        // A backtick at an edge needs a space between it and the fence,
        // which the code span then leaves out.
        assert_eq!(wrap("{`tick}", "`"), "`` {`tick} ``");
        assert!(html("`` `tick ``").contains("<code>`tick</code>"));
        // So would spaces at both edges, which would be taken off otherwise.
        assert_eq!(wrap("{ a }", "`"), "` { a } `");
        assert!(html("`  a  `").contains("<code> a </code>"));
        // And all of that comes off again, selected or not.
        assert_eq!(wrap("{``a`b``}", "`"), "{a`b}");
        assert_eq!(wrap("``{a`b}``", "`"), "{a`b}");
        assert_eq!(wrap("`` {`tick} ``", "`"), "{`tick}");
        assert_eq!(wrap("{`` `tick ``}", "`"), "{`tick}");
        // Plain text is wrapped as it always was.
        assert_eq!(wrap("a {code} b", "`"), "a `{code}` b");
        assert_eq!(wrap("a `{code}` b", "`"), "a {code} b");
    }

    #[test]
    fn lines_keep_the_line_breaks_they_had() {
        assert_eq!(
            prefix("{foo\r\nbar}\r\nlast\r\n", LinePrefix::Bullet),
            "{- foo\r\n- bar}\r\nlast\r\n"
        );
        assert_eq!(
            prefix("{- foo\r\n\r\n- bar}\r\n", LinePrefix::Bullet),
            "{foo\r\n\r\nbar}\r\n"
        );
        assert_eq!(prefix("{a\r\nb}", LinePrefix::Quote), "{> a\r\n> b}");
    }

    #[test]
    fn enter_in_indented_code_is_a_line_break() {
        // Four spaces at the top level are code, whatever the line says.
        assert_eq!(enter("    - \n    {}"), None);
        assert_eq!(enter("    - copied\n    {}"), None);
        assert_eq!(enter("text\n\n    1. one\n    {}"), None);
        // Inside an item it is four past where the item's text starts.
        assert_eq!(enter("1. a\n\n       - c\n       {}"), None);
        // An item of a list nested four spaces deep is still one.
        assert_eq!(
            enter("- a\n    - b\n    {}").as_deref(),
            Some("- a\n    - b\n    - {}")
        );
        assert_eq!(
            enter("1. a\n\n   text\n    - b\n    {}").as_deref(),
            Some("1. a\n\n   text\n    - b\n    - {}")
        );
        assert_eq!(
            enter("- a\n  - b\n    - c\n    {}").as_deref(),
            Some("- a\n  - b\n    - c\n    - {}")
        );
    }

    #[test]
    fn dollars_in_code_open_no_formula() {
        assert_eq!(
            paragraph("```sh\n$$\n```\n\n正文\n{}").as_deref(),
            Some("```sh\n$$\n```\n\n正文\n\n{}")
        );
        // Nor does a fence written inside a formula open code.
        assert_eq!(
            paragraph("$$\n```\n$$\n\n正文\n{}").as_deref(),
            Some("$$\n```\n$$\n\n正文\n\n{}")
        );
        assert_eq!(paragraph("```\n$$\n{}"), None);
        assert_eq!(paragraph("$$\n```\n{}"), None);
    }

    #[test]
    fn offsets_inside_a_character_snap_to_its_start() {
        let edit = toggle_wrap("重点", 1..4, "**");
        assert_eq!(edit.range, 0..3);
    }

    /// What `source` opens with as an item, as the text of it and its kind.
    fn lead(source: &str) -> Option<(&str, ItemMark)> {
        item_lead(source).map(|lead| (&source[..lead.len], lead.mark))
    }

    #[test]
    fn what_an_item_opens_with_is_its_marker_and_the_spaces_after_it() {
        assert_eq!(lead("- 一"), Some(("- ", ItemMark::Bullet)));
        assert_eq!(lead("* 一\n* 二"), Some(("* ", ItemMark::Bullet)));
        assert_eq!(lead("+   一"), Some(("+   ", ItemMark::Bullet)));
        assert_eq!(lead("-\t一"), Some(("-\t", ItemMark::Bullet)));
        assert_eq!(lead("3. 一"), Some(("3. ", ItemMark::Number(3))));
        assert_eq!(lead("12) 一"), Some(("12) ", ItemMark::Number(12))));
        // Under it whatever the item holds, which is not looked at.
        assert_eq!(lead("- 一\n  - 二"), Some(("- ", ItemMark::Bullet)));
        // An item with nothing in it yet: the space is what makes the
        // next letter its text.
        assert_eq!(lead("- "), Some(("- ", ItemMark::Bullet)));
        assert_eq!(lead("-"), None);
        assert_eq!(lead("1."), None);
        // More than four spaces, and the text is code inside the item:
        // the first of them ends the marker.
        assert_eq!(lead("-      一"), Some(("- ", ItemMark::Bullet)));
    }

    #[test]
    fn the_box_of_a_task_is_part_of_what_an_item_opens_with() {
        assert_eq!(lead("- [ ] 一"), Some(("- [ ] ", ItemMark::Task(false))));
        assert_eq!(lead("- [x] 一"), Some(("- [x] ", ItemMark::Task(true))));
        assert_eq!(lead("- [X]   一"), Some(("- [X]   ", ItemMark::Task(true))));
        assert_eq!(lead("1. [ ] 一"), Some(("1. [ ] ", ItemMark::Task(false))));
        assert_eq!(lead("- [ ] "), Some(("- [ ] ", ItemMark::Task(false))));
        // Not a box: nothing sets it off from the text, or it is no box.
        assert_eq!(lead("- [ ]一"), Some(("- ", ItemMark::Bullet)));
        assert_eq!(lead("- [ ]"), Some(("- ", ItemMark::Bullet)));
        assert_eq!(lead("- [一](二)"), Some(("- ", ItemMark::Bullet)));
    }

    #[test]
    fn what_is_no_item_opens_with_nothing() {
        for source in [
            "一",
            "",
            "# 一",
            "> - 一",
            "\t- 一",
            "-一",
            "1.一",
            "- - -",
            "* * *",
            "---",
            "***",
            "1234567890. 一",
            "```\n- 一\n```",
            // Set in by four spaces it is code, at the edge of the page.
            "    - 一",
            " \t- 一",
            "  ---",
        ] {
            assert_eq!(item_lead(source), None, "{source:?}");
        }
    }

    #[test]
    fn an_item_set_in_by_a_space_or_three_opens_with_them_and_its_marker() {
        // As a note pasted from elsewhere often has it: the item is one of
        // the page's own list all the same.
        let indent = |source: &str| item_lead(source).map(|lead| lead.indent);
        assert_eq!(lead(" - 一"), Some((" - ", ItemMark::Bullet)));
        assert_eq!(indent(" - 一"), Some(1));
        assert_eq!(lead("   3. 一"), Some(("   3. ", ItemMark::Number(3))));
        assert_eq!(indent("   3. 一"), Some(3));
        assert_eq!(lead("  - [x] 一"), Some(("  - [x] ", ItemMark::Task(true))));
        assert_eq!(lead("  - "), Some(("  - ", ItemMark::Bullet)));
        assert_eq!(lead("  -"), None);
        assert_eq!(indent("- 一"), Some(0));
    }
}
