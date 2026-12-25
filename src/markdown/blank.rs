//! Blank lines left on purpose, for a renderer that would close them up.
//!
//! Markdown sets blocks apart with one blank line and takes any more as the
//! same. Someone who pressed Return three times meant three lines of room,
//! and sees them in the source. So what a renderer is given is the source
//! with a paragraph holding one no-break space where each blank line beyond
//! the first stands: an empty paragraph, which it draws as room.
//!
//! Where the paragraph is put decides what the renderer makes of the lines
//! after it. At the edge of the page it would end a list, and turn what
//! follows in an item into text of its own, or into code. So inside an item
//! of a list it is indented to where the text of the item starts, which
//! makes it a paragraph of the item, and between two items it is the last
//! paragraph of the upper one: the list stays one list, and its numbers
//! count on. Inside code, formulas, raw HTML and the frontmatter nothing is
//! put in at all.

use super::format::{indent_width, item_opening};
use super::scan::{Fence, frontmatter_end};

/// The text of the paragraph put in for a blank line.
const SPACE: &str = "\u{00A0}";
/// What follows it: the line break that ends it, and the blank line that
/// sets it apart from what comes next.
const SPACER_END: &str = "\n\n";

/// Whether `text` is all there is to the paragraph put in for a blank line.
pub fn is_blank_line_shown(text: &str) -> bool {
    text == SPACE
}

/// Which of the blank lines left on purpose are shown as empty paragraphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rooms {
    /// All of them: for a renderer given the whole document, as the
    /// preview is.
    Everywhere,
    /// Only those inside a block: in an item of a list, between its
    /// paragraphs or the items of a list in it. For the live view, which
    /// lays the blocks out itself, an item of a list at the edge of the page
    /// being one, and leaves the room between them itself.
    InsideBlocks,
}

/// The source as a renderer is given it, and the way back from it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spaced {
    /// The source with a spacer for each blank line beyond the one between
    /// blocks.
    pub text: String,
    /// Where in the source each spacer was put in, and how long it is, in
    /// order.
    inserts: Vec<(usize, usize)>,
    /// The lines of the source they were put in before, in order.
    insert_lines: Vec<usize>,
}

impl Spaced {
    /// Where in the source the byte at `shown` of [`Self::text`] is from. A
    /// place in a spacer is where the spacer was put in.
    pub fn source_offset(&self, shown: usize) -> usize {
        let mut added = 0;
        for (at, len) in &self.inserts {
            let starts = at + added;
            if shown < starts {
                break;
            }
            if shown < starts + len {
                return *at;
            }
            added += len;
        }
        shown - added
    }

    /// Which line of the source the line `shown` of [`Self::text`] is. The
    /// lines of a spacer are the blank line it stands for.
    pub fn source_line(&self, shown: usize) -> usize {
        // A spacer is two lines: the paragraph, and the blank line after.
        const LINES: usize = 2;
        // How many spacers start at or above the line: each starts where
        // it was put in, further down by those before it. Asked of every
        // block of a long document, so not by going through them all.
        let (mut above, mut below) = (0, self.insert_lines.len());
        while above < below {
            let middle = above + (below - above) / 2;
            if self.insert_lines[middle] + middle * LINES <= shown {
                above = middle + 1;
            } else {
                below = middle;
            }
        }
        match above.checked_sub(1) {
            Some(last) if shown < self.insert_lines[last] + last * LINES + LINES => {
                self.insert_lines[last]
            }
            _ => shown - above * LINES,
        }
    }

    /// How many spacers there are.
    pub fn spacers(&self) -> usize {
        self.inserts.len()
    }

    /// Puts a spacer in at `at` of `source`, which is the start of `line`,
    /// indented to `column`. What was not yet copied of the source up to
    /// there goes in before it.
    fn put(&mut self, source: &str, copied: &mut usize, at: usize, line: usize, column: usize) {
        self.text.push_str(&source[*copied..at]);
        self.text.extend(std::iter::repeat_n(' ', column));
        self.text.push_str(SPACE);
        self.text.push_str(SPACER_END);
        *copied = at;
        self.inserts
            .push((at, column + SPACE.len() + SPACER_END.len()));
        self.insert_lines.push(line);
    }
}

/// Something the lines under its first line belong to while they are
/// indented far enough: an item of a list, or the text of a footnote.
#[derive(Debug, Clone, Copy)]
struct Container {
    /// How far into the page its text starts.
    text: usize,
    /// Whether room is shown inside it. Not in a footnote, which is drawn
    /// by a plugin of its own.
    shows: bool,
    /// An item of a list that is its marker and nothing else, so far. It
    /// ends at the first blank line: nothing under one is part of it.
    bare: bool,
}

/// Where the blank lines above a line with content are shown.
#[derive(Debug, Clone, Copy)]
enum Room {
    /// As paragraphs at the edge of the page.
    Page,
    /// As paragraphs of an item of a list, indented to where its text
    /// starts. `between_blocks` says that the item is at the edge of the
    /// page and ends above the blank lines, which then stand between it and
    /// the next block there.
    Item { text: usize, between_blocks: bool },
    /// Not at all: they are inside code, or inside a footnote.
    None,
}

/// `source` with a spacer for each blank line beyond the one that sets two
/// blocks apart. Blank lines in code and formulas are part of those, and
/// the ones in the frontmatter are its own: these stay as they are. At the
/// top of the document every blank line is one left on purpose, and so is
/// each line that ends it, but for the first.
pub fn show_blank_lines(source: &str) -> Spaced {
    spaced(source, Rooms::Everywhere)
}

/// As [`show_blank_lines`], with spacers only for the blank lines inside a
/// block; see [`Rooms::InsideBlocks`].
pub fn show_blank_lines_inside_blocks(source: &str) -> Spaced {
    spaced(source, Rooms::InsideBlocks)
}

fn spaced(source: &str, rooms: Rooms) -> Spaced {
    scan(source, Some(rooms), None)
}

/// Where a document can be cut into stretches that a Markdown parser reads
/// the same apart as it reads them together, and the lines in it that
/// define what is referred to from elsewhere.
///
/// Parsing is by far the slowest thing done to a document, and nearly all
/// of a document is as it was from one moment to the next. Cut like this,
/// only the stretches that changed have to be parsed again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stretches {
    /// Where each stretch after the first starts. A stretch starts on a
    /// line at the edge of the page that has a blank line above it and is
    /// in nothing that began further up: no code, formula or raw HTML, and
    /// no list, whose next item belongs with the ones above it.
    pub cuts: Vec<usize>,
    /// The lines that define a link or a footnote, `[name]: …`: text
    /// anywhere in the document may refer to them by that name.
    pub definitions: Vec<std::ops::Range<usize>>,
}

/// Finds the stretches of `source`; see [`Stretches`].
pub fn stretches(source: &str) -> Stretches {
    let mut found = Stretches::default();
    scan(source, None, Some(&mut found));
    found
}

/// Reads `source` a line at a time, keeping track of what each line is in.
/// With `rooms`, the text with its blank lines shown is made; with
/// `stretches`, where it can be cut is noted.
fn scan(source: &str, rooms: Option<Rooms>, mut stretches: Option<&mut Stretches>) -> Spaced {
    let mut spaced = Spaced {
        text: String::with_capacity(if rooms.is_some() { source.len() } else { 0 }),
        ..Spaced::default()
    };
    let frontmatter = frontmatter_end(source);
    // What the lines are in that keeps its blank lines to itself: fenced
    // code, with the column its lines are read from; a formula; raw HTML
    // that runs on over blank lines, as what ends it.
    let mut fence: Option<(Fence, usize)> = None;
    let mut math = false;
    let mut html: Option<&'static str> = None;
    // Raw HTML of the kind that ends at the next blank line.
    let mut html_lines = false;
    // The items of lists the lines are in, each inside the one before.
    let mut containers: Vec<Container> = Vec::new();
    // The blank lines since the last line with content, as where each
    // starts and which line it is; and whether there was such a line.
    let mut run: Vec<(usize, usize)> = Vec::new();
    let mut after_content = false;
    // For the line with content above: whether it was indented as code is,
    // and from which column that was counted; and whether a line right
    // under it would carry its paragraph on.
    let mut code_above: Option<usize> = None;
    let mut text_above = false;
    // Whether that line was one of a quote, and whether it defined a link
    // or a footnote: another definition may come right under one.
    let mut quote_above = false;
    let mut definition_above = false;
    let mut copied = 0;
    let mut offset = 0;
    let mut lines = 0;
    for (number, line) in source.split_inclusive('\n').enumerate() {
        let start = offset;
        offset += line.len();
        lines = number + 1;
        let blank = line.trim().is_empty();
        let indent = indent_width(line);
        // Code in an item of a list ends where the item does.
        if fence.is_some_and(|(_, column)| !blank && indent < column) {
            fence = None;
        }
        if start < frontmatter || fence.is_some() || math || html.is_some() {
            if let Some((open, column)) = fence {
                if open.is_closed_by(from_column(line, column)) {
                    fence = None;
                }
            } else if math {
                math = line.trim() != "$$";
            } else if let Some(close) = html
                && line.to_ascii_lowercase().contains(close)
            {
                html = None;
            }
            (after_content, text_above, code_above, quote_above) = (true, false, None, false);
            continue;
        }
        if blank {
            run.push((start, number));
            (text_above, html_lines, quote_above) = (false, false, false);
            definition_above = false;
            continue;
        }
        if html_lines {
            // More of the HTML, whatever it looks like.
            after_content = true;
            continue;
        }
        // An item that is only its marker ended at the blank line, and so
        // did everything it was in the way of.
        let in_a_list = !containers.is_empty();
        let mut bare_above = false;
        if !run.is_empty() {
            if let Some(bare) = containers.iter().position(|container| container.bare) {
                containers.truncate(bare);
                bare_above = true;
            }
        } else if let Some(container) = containers.last_mut()
            && indent >= container.text
        {
            // Right under the marker, and far enough in: its text.
            container.bare = false;
        }

        // A line with content. First, what it is in: the items it stands
        // left of have ended, if a blank line is above it or it opens an
        // item itself. Right under their text, a line further left only
        // carries the paragraph on.
        let inside = containers
            .iter()
            .take_while(|container| indent >= container.text)
            .count();
        let base = match inside {
            0 => 0,
            _ => containers[inside - 1].text,
        };
        let footnote = inside == 0 && indent < 4 && is_footnote_definition(line);
        let item = item_opening(line)
            // Four columns in, it is code, or more of a paragraph.
            .filter(|_| indent < base + 4)
            .filter(|item| {
                item.interrupts || !containers.is_empty() || !run.is_empty() || !text_above
            });
        let opens = item
            .map(|item| Container {
                text: item.text_column,
                shows: true,
                bare: item.bare,
            })
            .or(footnote.then_some(Container {
                text: 4,
                shows: false,
                bare: false,
            }));
        // Nor does a line carry a paragraph on that begins a block of its
        // own, or that has no paragraph above it to carry on. One tag of
        // HTML alone on its line is more of a paragraph at the edge of the
        // page; left of the text of an item, or under a line of a quote,
        // the parser lets it end the item or the quote.
        // Four columns in, it begins nothing: there it is code, which a
        // paragraph does not give way to.
        let alone = !text_above || inside < containers.len() || quote_above;
        let begins = !text_above
            || (indent < base + 4
                && (begins_a_block(line) || raw_html(line.trim(), alone).is_some()));
        let ended = if !run.is_empty() || opens.is_some() || begins {
            let ended = containers.get(inside).copied();
            containers.truncate(inside);
            ended
        } else {
            None
        };
        let inner = containers.last().copied();
        let base = inner.map_or(0, |container| container.text);
        let quiet = containers.iter().any(|container| !container.shows);

        // Then, where the blank lines above it are shown.
        let room = match (inner, ended) {
            _ if quiet => Room::None,
            // The next item after one that is only its marker: nothing can
            // be put into that one, and a paragraph at the edge of the page
            // would part the list.
            _ if bare_above && opens.is_some() => Room::None,
            // Blank lines between lines indented as code are the code's.
            _ if indent >= base + 4 && code_above == Some(base) => Room::None,
            // The next item of a list: the room is the end of the item
            // above, so that the list is not parted.
            (_, Some(above)) if opens.is_some() && above.shows => Room::Item {
                text: above.text,
                between_blocks: inner.is_none(),
            },
            (Some(inner), _) => Room::Item {
                text: inner.text,
                between_blocks: false,
            },
            (None, _) => Room::Page,
        };
        if let Some(stretches) = stretches.as_deref_mut() {
            // A line at the edge of the page, in nothing. Under a blank
            // line it starts a stretch of its own, unless it is the next
            // item of a list: that belongs with the items above.
            let next_item = item.is_some() && (in_a_list || bare_above);
            if inner.is_none() && indent < 4 && after_content && !run.is_empty() && !next_item {
                stretches.cuts.push(start);
            }
            // What a line defines it defines for the whole document, in an
            // item of a list or a quote as much as at the edge of the
            // page. A link is not defined by a line that carries a
            // paragraph on; a footnote is, wherever its line stands.
            let written = line.trim_start_matches([' ', '\t', '>']);
            let defines = indent < base + 4
                && is_definition(written)
                && (!text_above || definition_above || written.starts_with("[^"));
            if defines {
                let at = start + line.len() - written.len();
                stretches.definitions.push(at..start + line.len());
            }
            definition_above = defines;
        }
        let kept = usize::from(after_content);
        for (at, line) in run.drain(..).skip(kept) {
            let column = match (room, rooms) {
                (Room::Page, Some(Rooms::Everywhere)) => 0,
                (Room::Item { text, .. }, Some(Rooms::Everywhere)) => text,
                (
                    Room::Item {
                        text,
                        between_blocks: false,
                    },
                    Some(Rooms::InsideBlocks),
                ) => text,
                _ => continue,
            };
            spaced.put(source, &mut copied, at, line, column);
        }

        // Last, what it starts. A line left of the text of the item above
        // it is here as more of a paragraph, and starts nothing.
        let text = from_column(line, base);
        let mut raw = None;
        if indent < base {
        } else if let Some(open) = Fence::open(text) {
            fence = Some((open, base));
        } else if text.trim() == "$$" {
            math = true;
        } else if indent < base + 4 {
            raw = raw_html(line.trim(), alone);
            match raw {
                Some(RawHtml::Until(close)) => html = Some(close),
                Some(RawHtml::ToBlankLine) => html_lines = true,
                Some(RawHtml::Ended) | None => {}
            }
        }
        if let Some(container) = opens {
            // Code may open on the line of the marker itself.
            if let Some(open) = item.and_then(|item| Fence::open(&line[item.text_at..])) {
                fence = Some((open, container.text));
            }
            containers.push(container);
        }
        // Four columns in is code, unless it is more of a paragraph.
        let is_code = opens.is_none() && indent >= base + 4 && !text_above;
        code_above = is_code.then_some(base);
        // A line right under this one is more of its paragraph, if it
        // leaves one open: not code, raw HTML, a heading or a rule, nor a
        // marker with nothing after it.
        text_above = fence.is_none()
            && !math
            && raw.is_none()
            && !is_code
            && !ends_a_paragraph(line)
            && !item.is_some_and(|item| item.bare);
        quote_above = line.trim_start().starts_with('>');
        after_content = true;
    }

    // The lines that end the document: each is one left on purpose, but
    // for the first. The line after the last break is one of them.
    let open_ended = fence.is_some() || math || html.is_some();
    if rooms.is_none() {
        return spaced;
    }
    if rooms == Some(Rooms::Everywhere) && after_content && !open_ended && !run.is_empty() {
        let last = source.ends_with('\n').then_some((source.len(), lines));
        for (at, line) in run.drain(..).skip(1).chain(last) {
            spaced.put(source, &mut copied, at, line, 0);
        }
    }
    spaced.text.push_str(&source[copied..]);
    spaced
}

/// `line` from `column` on, or from where its text starts if that is
/// further left: the line as what stands at that column reads it.
fn from_column(line: &str, column: usize) -> &str {
    let mut width = 0;
    for (at, ch) in line.char_indices() {
        let next = match ch {
            ' ' => width + 1,
            '\t' => width + 4 - width % 4,
            _ => return &line[at..],
        };
        if width >= column {
            return &line[at..];
        }
        width = next;
    }
    ""
}

/// Whether `line` defines what text elsewhere refers to by a name in
/// brackets: a link, `[name]: address`, or a footnote, `[^name]: text`.
fn is_definition(line: &str) -> bool {
    line.trim_start()
        .strip_prefix('[')
        .and_then(|rest| rest.split_once("]:"))
        .is_some_and(|(name, _)| !name.is_empty() && !name.contains(['[', ']']))
}

/// The name `line` defines, as text refers to it: without regard to case.
/// `None` for a line that defines nothing.
pub fn defined_name(line: &str) -> Option<String> {
    let (name, _) = line.trim_start().strip_prefix('[')?.split_once("]:")?;
    (!name.is_empty() && !name.contains(['[', ']'])).then(|| name.trim().to_lowercase())
}

/// The names in brackets that `text` refers to, each as [`defined_name`]
/// gives the name a line defines: what the text may need defined to read
/// as it does in the whole document.
pub fn names_referred_to(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split('[').skip(1).filter_map(|after| {
        let name = &after[..after.find(']')?];
        (!name.is_empty() && name.len() <= 200 && !name.contains('\n'))
            .then(|| name.trim().to_lowercase())
    })
}

/// Whether `line` gives a footnote its text: `[^name]: …`. Lines indented
/// by four columns under it are more of that text.
fn is_footnote_definition(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("[^")
        .and_then(|rest| rest.split_once("]:"))
        .is_some_and(|(name, _)| !name.is_empty() && !name.contains(char::is_whitespace))
}

/// Raw HTML, as a line begins it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RawHtml {
    /// It ends on the same line.
    Ended,
    /// It runs on, over blank lines too, until this text comes, which is
    /// in lower case.
    Until(&'static str),
    /// It ends at the next blank line.
    ToBlankLine,
}

/// Whether `line`, the first of a block, begins raw HTML, which is kept
/// as it is written: a tag that makes up the structure of a page, or one
/// tag alone on its line. A line that goes on after a tag such as
/// `<mark>` is text with that tag in it.
pub(crate) fn begins_raw_html(line: &str) -> bool {
    raw_html(line.trim_end(), true).is_some()
}

/// Reads `line`, which has nothing before its text, as the beginning of raw
/// HTML. One tag alone on its line begins it only where the line is not
/// more of a paragraph, which `alone` says.
fn raw_html(line: &str, alone: bool) -> Option<RawHtml> {
    /// The elements that make up the structure of a page. One of them
    /// begins raw HTML that ends at the next blank line.
    const STRUCTURE: &[&str] = &[
        "address",
        "article",
        "aside",
        "base",
        "basefont",
        "blockquote",
        "body",
        "caption",
        "center",
        "col",
        "colgroup",
        "dd",
        "details",
        "dialog",
        "dir",
        "div",
        "dl",
        "dt",
        "fieldset",
        "figcaption",
        "figure",
        "footer",
        "form",
        "frame",
        "frameset",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "head",
        "header",
        "hr",
        "html",
        "iframe",
        "legend",
        "li",
        "link",
        "main",
        "menu",
        "menuitem",
        "nav",
        "noframes",
        "ol",
        "optgroup",
        "option",
        "p",
        "param",
        "search",
        "section",
        "summary",
        "table",
        "tbody",
        "td",
        "tfoot",
        "th",
        "thead",
        "title",
        "tr",
        "track",
        "ul",
    ];
    /// The elements whose text is kept as it is, to their end.
    const KEPT: &[(&str, &str)] = &[
        ("pre", "</pre>"),
        ("script", "</script>"),
        ("style", "</style>"),
        ("textarea", "</textarea>"),
    ];
    let rest = line.strip_prefix('<')?;
    let lower = line.to_ascii_lowercase();
    let until = |close: &'static str, from: usize| {
        Some(if lower[from.min(lower.len())..].contains(close) {
            RawHtml::Ended
        } else {
            RawHtml::Until(close)
        })
    };
    // Comments, instructions, declarations and character data.
    if rest.starts_with("!--") {
        return until("-->", 4);
    }
    if rest.starts_with('?') {
        return until("?>", 2);
    }
    if lower.starts_with("<![cdata[") {
        return until("]]>", 9);
    }
    if rest.starts_with('!') {
        return rest[1..]
            .starts_with(|ch: char| ch.is_ascii_alphabetic())
            .then(|| until(">", 2))
            .flatten();
    }
    let closing = rest.starts_with('/');
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    let name = rest
        .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-'))
        .next()
        .unwrap_or_default();
    if !name.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
        return None;
    }
    let after = &rest[name.len()..];
    let name_ends = after.is_empty() || after.starts_with([' ', '\t', '>', '\n', '\r']);
    if let Some((_, close)) = KEPT
        .iter()
        .find(|(kept, _)| !closing && name_ends && kept.eq_ignore_ascii_case(name))
    {
        return until(close, 0);
    }
    let structure = STRUCTURE
        .iter()
        .any(|element| element.eq_ignore_ascii_case(name))
        && (name_ends || after.starts_with("/>"));
    // One whole tag and nothing after it.
    let one_tag = alone && rest.find('>').is_some_and(|end| end + 1 == rest.len());
    (structure || one_tag).then_some(RawHtml::ToBlankLine)
}

/// Whether nothing right under `line` can be more of a paragraph of it: a
/// heading, or a rule.
fn ends_a_paragraph(line: &str) -> bool {
    let line = line.trim();
    is_heading(line) || is_rule(line)
}

/// Whether `line` begins a block of its own even right under the text of a
/// paragraph, where a line of plain text would be more of that paragraph:
/// code, a formula, a quote, a heading, a rule, or raw HTML of the kind
/// that may come there.
fn begins_a_block(line: &str) -> bool {
    let line = line.trim();
    Fence::open(line).is_some()
        || line == "$$"
        || line.starts_with('>')
        || is_heading(line)
        || is_rule(line)
        || raw_html(line, false).is_some()
}

fn is_heading(line: &str) -> bool {
    let hashes = line.bytes().take_while(|byte| *byte == b'#').count();
    (1..=6).contains(&hashes) && (line.len() == hashes || line[hashes..].starts_with([' ', '\t']))
}

fn is_rule(line: &str) -> bool {
    ['-', '*', '_'].into_iter().any(|mark| {
        line.chars().filter(|ch| *ch == mark).count() >= 3
            && line.chars().all(|ch| ch == mark || ch == ' ' || ch == '\t')
    })
}

/// Documents made at random of the kinds of line a document has, the same
/// ones every time: for tests that say something holds whatever is
/// written.
///
/// Two kinds of line are left out, for what the parser does with them
/// whatever is done here: a fence left open in an item of a list, which it
/// trips over when an item of another kind of list follows, and `<pre>`,
/// which under a list it ends at the first blank line and anywhere else at
/// `</pre>`.
#[cfg(test)]
pub(crate) fn random_documents(count: usize) -> Vec<String> {
    const LINES: &[&str] = &[
        "text",
        "more text",
        "- item",
        "- another",
        "* star",
        "1. one",
        "1. again",
        "2. two",
        "10. ten",
        "-",
        "  - nested",
        "  second paragraph",
        "   under a number",
        "    four in",
        "      six in",
        "        eight in",
        "- [ ] task",
        "> quote",
        "# Heading",
        "---",
        "* * *",
        "```",
        "    ```",
        "~~~",
        "$$",
        "| a | b |",
        "| - | - |",
        "[^1]: note",
        "</pre>",
        "<!-- note",
        "-->",
        "<div>",
        "2017. a year",
    ];
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    (0..count)
        .map(|_| {
            let mut source = String::new();
            for _ in 0..(2 + next(9)) {
                let line = LINES[next(LINES.len())];
                // A marker with nothing after it, or a number other than 1,
                // right under a line of text is more of that text. The
                // parser does not always read it so: it goes by what the
                // block above that text was. Such a line is given a blank
                // line above it, where every parser agrees.
                let opening = item_opening(line);
                if opening.is_some_and(|item| !item.interrupts) && !source.ends_with("\n\n") {
                    source.push('\n');
                }
                source.push_str(line);
                // Mostly one line break or two, now and then more.
                let breaks = match next(10) {
                    0..=2 => 1,
                    3..=5 => 2,
                    6..=8 => 3,
                    _ => 4,
                };
                source.push_str(&"\n".repeat(breaks));
            }
            source
        })
        .collect()
}

/// Whether the parser reads `source` at all. It gives up on a few things
/// nobody would write, and the views show such a document as its source.
#[cfg(test)]
pub(crate) fn parser_reads(source: &str) -> bool {
    let mut options = markdown::ParseOptions::gfm();
    options.constructs.frontmatter = true;
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    let source = super::for_parser(source, true);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        markdown::to_mdast(&source, &options)
    }))
    .is_ok_and(|parsed| parsed.is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: &str = "\u{00A0}";

    #[test]
    fn each_blank_line_beyond_the_first_becomes_an_empty_paragraph() {
        let spaced = show_blank_lines("a\n\nb\n\n\n\nc\n");
        assert_eq!(spaced.text, format!("a\n\nb\n\n{S}\n\n\n{S}\n\n\nc\n"));
        assert_eq!(spaced.spacers(), 2);
        // One blank line is what sets blocks apart, and nothing more.
        assert_eq!(show_blank_lines("a\n\nb\n").text, "a\n\nb\n");
        // Lines holding only spaces are blank lines.
        assert_eq!(show_blank_lines("a\n\n  \nb").spacers(), 1);
    }

    #[test]
    fn blank_lines_at_the_top_all_count_and_at_the_end_all_but_the_first() {
        // Under the text: the line that would set a block apart, then three
        // lines, the last of them the one after the last break.
        let spaced = show_blank_lines("\n\na\n\n\n\n");
        assert_eq!(
            spaced.text,
            format!("{S}\n\n\n{S}\n\n\na\n\n{S}\n\n\n{S}\n\n\n{S}\n\n")
        );
        // A document that ends as most do has none.
        assert_eq!(show_blank_lines("a\n").text, "a\n");
        assert_eq!(show_blank_lines("a").text, "a");
        assert_eq!(show_blank_lines("a\n\n").text, format!("a\n\n{S}\n\n"));
        // Lines lead back to the lines of the source: a, blank, blank, and
        // the line after the last break.
        let spaced = show_blank_lines("a\n\n\n");
        assert_eq!(spaced.text, format!("a\n\n{S}\n\n\n{S}\n\n"));
        let lines: Vec<usize> = (0..7).map(|line| spaced.source_line(line)).collect();
        assert_eq!(lines, [0, 1, 2, 2, 2, 3, 3]);
        // The live view keeps that room itself.
        assert_eq!(show_blank_lines_inside_blocks("\n\na\n\n\n\n").spacers(), 0);
    }

    #[test]
    fn code_formulas_and_frontmatter_keep_their_blank_lines() {
        for source in [
            "```\na\n\n\n\nb\n```\n",
            "$$\na\n\n\nb\n$$\n",
            "---\ntitle: x\n\n\nauthor: y\n---\n",
            "~~~~\n```\n\n\n~~~~\n",
        ] {
            assert_eq!(show_blank_lines(source).text, source, "{source:?}");
        }
        // After them the count starts again.
        let spaced = show_blank_lines("```\na\n```\n\n\nb");
        assert_eq!(spaced.text, format!("```\na\n```\n\n{S}\n\n\nb"));
    }

    #[test]
    fn places_and_lines_lead_back_to_the_source() {
        let source = "a\n\n\n\n- [ ] b\n";
        let spaced = show_blank_lines(source);
        assert_eq!(spaced.text, format!("a\n\n{S}\n\n\n{S}\n\n\n- [ ] b\n"));
        // The checkbox, found in what is shown, is where it is in the source.
        let shown = spaced.text.find("[ ]").unwrap();
        assert_eq!(spaced.source_offset(shown), source.find("[ ]").unwrap());
        assert_eq!(spaced.source_offset(0), 0);
        // In a spacer: the blank line it stands for.
        assert_eq!(spaced.source_offset(3), 3);
        assert_eq!(spaced.source_offset(5), 3);
        // Lines: a, blank, [spacer, blank], blank, [spacer, blank], blank, item.
        let lines: Vec<usize> = (0..9).map(|line| spaced.source_line(line)).collect();
        assert_eq!(lines, [0, 1, 2, 2, 2, 3, 3, 3, 4]);
    }

    #[test]
    fn room_between_the_items_of_a_list_does_not_part_the_list() {
        // The empty paragraph is the last of the item above, so that what
        // follows is the next item of the same list, with the next number.
        let spaced = show_blank_lines("1. a\n\n\n1. b\n");
        assert_eq!(spaced.text, format!("1. a\n\n   {S}\n\n\n1. b\n"));
        let spaced = show_blank_lines("- a\n- [ ] b\n\n\n- c\n");
        assert_eq!(spaced.text, format!("- a\n- [ ] b\n\n  {S}\n\n\n- c\n"));
        // The way back counts the indentation of what was put in.
        let shown = spaced.text.find("- c").unwrap();
        assert_eq!(spaced.source_offset(shown), 14);
        assert_eq!(spaced.source_offset(shown - 2), 13);
        // After the list, room is at the edge of the page again.
        let spaced = show_blank_lines("- a\n\n\ntext\n\n\nmore\n");
        assert_eq!(
            spaced.text,
            format!("- a\n\n{S}\n\n\ntext\n\n{S}\n\n\nmore\n")
        );
    }

    #[test]
    fn room_inside_an_item_of_a_list_is_a_paragraph_of_the_item() {
        // Indented to where the text of the item starts, the empty
        // paragraph is the item's, and so is what follows it.
        let spaced = show_blank_lines("- a\n\n\n  second paragraph\n");
        assert_eq!(
            spaced.text,
            format!("- a\n\n  {S}\n\n\n  second paragraph\n")
        );
        let spaced = show_blank_lines("10. a\n\n\n    still the item\n");
        assert_eq!(
            spaced.text,
            format!("10. a\n\n    {S}\n\n\n    still the item\n")
        );
        // Above a list in the item, it is a paragraph of the item; between
        // the items of that list, of the upper one.
        let spaced = show_blank_lines("- a\n\n\n  - n1\n\n\n  - n2\n");
        assert_eq!(
            spaced.text,
            format!("- a\n\n  {S}\n\n\n  - n1\n\n    {S}\n\n\n  - n2\n")
        );
        // Back in the outer item after the list in it.
        let spaced = show_blank_lines("- a\n  - n\n\n\n  more of a\n");
        assert_eq!(
            spaced.text,
            format!("- a\n  - n\n\n  {S}\n\n\n  more of a\n")
        );
        // Above code in the item there is room; between its lines none.
        let spaced = show_blank_lines("1. a\n\n\n       code\n\n\n       more\n");
        assert_eq!(
            spaced.text,
            format!("1. a\n\n   {S}\n\n\n       code\n\n\n       more\n")
        );
        // Fenced code in an item, however far in, keeps its blank lines.
        for source in [
            "- a\n\n    ```\n    code\n\n\n    more\n    ```\n",
            "10. a\n\n    ~~~\n    code\n\n\n    more\n    ~~~\n",
            "- ```\n  code\n\n\n  more\n  ```\n",
        ] {
            assert_eq!(show_blank_lines(source).text, source, "{source:?}");
        }
        // The text of a footnote is drawn elsewhere, and left alone.
        let source = "[^1]: note\n\n\n    more of the note\n";
        assert_eq!(show_blank_lines(source).text, source);
        // Blank lines between lines of indented code are the code's.
        let source = "text\n\n    code\n\n\n    more code\n";
        assert_eq!(show_blank_lines(source).text, source);
        // Above the code they are room.
        let spaced = show_blank_lines("text\n\n\n    code\n");
        assert_eq!(spaced.text, format!("text\n\n{S}\n\n\n    code\n"));
    }

    #[test]
    fn the_live_view_is_given_only_the_room_inside_a_block() {
        // Between blocks, and between the items of a list at the edge of
        // the page, the live view leaves the room itself.
        let source = "a\n\n\nb\n\n- one\n\n\n- two\n\n\n  more of two\n";
        let spaced = show_blank_lines_inside_blocks(source);
        assert_eq!(
            spaced.text,
            format!("a\n\n\nb\n\n- one\n\n\n- two\n\n  {S}\n\n\n  more of two\n")
        );
        assert_eq!(spaced.spacers(), 1);
    }

    #[test]
    fn raw_html_that_runs_over_blank_lines_keeps_them() {
        for source in [
            "<pre>\na\n\n\nb\n</pre>\n",
            "<!--\na\n\n\nb\n-->\n",
            "<script>\nlet a;\n\n\nlet b;\n</script>\n",
        ] {
            assert_eq!(show_blank_lines(source).text, source, "{source:?}");
        }
        // Ended on its own line, it keeps nothing.
        let spaced = show_blank_lines("<!-- note -->\n\n\ntext\n");
        assert_eq!(spaced.text, format!("<!-- note -->\n\n{S}\n\n\ntext\n"));
    }

    /// The blocks `source` is parsed into, as an outline: what each is, and
    /// what it holds. The empty paragraphs put in for blank lines are left
    /// out, so that a source and what is shown of it read the same unless
    /// putting them in changed what the lines around them are. `None` for a
    /// source the parser gives up on, which it does on some that nobody
    /// would write; the views show such a document as its source.
    fn outline(source: &str) -> Option<String> {
        use markdown::{ParseOptions, mdast::Node};

        fn write(node: &Node, depth: usize, out: &mut String) {
            let label = match node {
                Node::Paragraph(paragraph) => {
                    let space = matches!(
                        paragraph.children.as_slice(),
                        [Node::Text(text)] if text.value.trim().is_empty()
                    );
                    if space {
                        return;
                    }
                    "paragraph".to_string()
                }
                Node::List(list) => format!("list ordered={} start={:?}", list.ordered, list.start),
                Node::ListItem(item) => format!("item checked={:?}", item.checked),
                // Lines indented as code, with blank lines between them,
                // are one block of code or several by what stands above
                // them; `joined` puts them together again.
                Node::Code(code) => format!("code {:?} {:?}", code.lang, code.value),
                Node::Text(text) => format!("text {:?}", text.value),
                // Whether the break that ends it is part of it is the
                // parser's affair, and depends on what stands above.
                Node::Html(html) => format!("html {:?}", html.value.trim_end()),
                Node::Math(math) => format!("math {:?}", math.value),
                Node::Yaml(yaml) => format!("yaml {:?}", yaml.value),
                Node::Heading(heading) => format!("heading {}", heading.depth),
                Node::FootnoteDefinition(note) => format!("footnote {:?}", note.identifier),
                Node::Definition(definition) => format!("definition {:?}", definition.identifier),
                Node::InlineCode(code) => format!("inline code {:?}", code.value),
                other => {
                    let debug = format!("{other:?}");
                    let name = debug.split([' ', '(', '{']).next().unwrap_or_default();
                    name.to_string()
                }
            };
            out.push_str(&"  ".repeat(depth));
            out.push_str(&label);
            out.push('\n');
            for child in node.children().into_iter().flatten() {
                write(child, depth + 1, out);
            }
        }

        let mut options = ParseOptions::gfm();
        options.constructs.frontmatter = true;
        options.constructs.math_text = true;
        options.constructs.math_flow = true;
        // As the views give it to the parser.
        let source = super::super::for_parser(source, true);
        let root = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            markdown::to_mdast(&source, &options)
        }))
        .ok()?
        .ok()?;
        let mut out = String::new();
        write(&root, 0, &mut out);
        Some(joined(&out))
    }

    /// An outline with the blocks of indented code that follow each other
    /// made one, and the blank lines in them left out.
    fn joined(outline: &str) -> String {
        let mut lines: Vec<String> = Vec::new();
        for line in outline.lines() {
            let code = |line: &str| -> Option<(String, String)> {
                let (indent, rest) = line.split_at(line.len() - line.trim_start().len());
                let value = rest.strip_prefix("code None ")?;
                Some((indent.to_string(), value.trim_matches('"').to_string()))
            };
            let without_blank_lines = |value: &str| {
                value
                    .split("\\n")
                    .filter(|line| !line.trim_matches([' ', '\t']).is_empty())
                    .collect::<Vec<_>>()
                    .join("\\n")
            };
            match (lines.last().and_then(|last| code(last)), code(line)) {
                (Some((above_indent, above)), Some((indent, value))) if above_indent == indent => {
                    let both = format!("{above}\\n{value}");
                    *lines.last_mut().unwrap() =
                        format!("{indent}code None \"{}\"", without_blank_lines(&both));
                }
                (_, Some((indent, value))) => {
                    lines.push(format!(
                        "{indent}code None \"{}\"",
                        without_blank_lines(&value)
                    ));
                }
                _ => lines.push(line.to_string()),
            }
        }
        lines.join("\n")
    }

    /// Fails if showing the blank lines of `source` changes what any of its
    /// lines is.
    fn assert_reads_the_same(source: &str) {
        let Some(read) = outline(source) else {
            return;
        };
        for rooms in [Rooms::Everywhere, Rooms::InsideBlocks] {
            let shown = spaced(source, rooms);
            // Nothing of what was put in is inside code, a formula or raw
            // HTML: the paragraphs it makes are left out of an outline.
            assert!(
                source.contains('\u{a0}')
                    || !outline(&shown.text).unwrap_or_default().contains("\\u{a0}"),
                "{rooms:?} put room into what is kept as it is:\n{source:?}\nshown as\n{:?}",
                shown.text
            );
            assert_eq!(
                outline(&shown.text).as_ref(),
                Some(&read),
                "{rooms:?} changed what the source is:\n{source:?}\nshown as\n{:?}",
                shown.text
            );
            // And the way back leads to the same places.
            let mut at = 0;
            for (ix, ch) in shown.text.char_indices() {
                let from = shown.source_offset(ix);
                assert!(from >= at && from <= source.len(), "{source:?} at {ix}");
                at = from;
                if source[from..].chars().next() != Some(ch) {
                    // Only what was put in is not from the source.
                    assert!(
                        ch == '\u{a0}' || ch == ' ' || ch == '\n',
                        "{source:?} at {ix}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_document_that_opens_with_a_rule_still_has_lists_and_quotes() {
        // Given to the parser as it stands, every list and quote of such a
        // document comes out as plain text.
        let read = outline("---\n\n- a\n- b\n\n> quote\n\n1. one\n").unwrap();
        assert!(
            read.starts_with("Root\n  ThematicBreak\n  list ordered=false"),
            "{read}"
        );
        assert!(
            read.contains("Blockquote") && read.contains("list ordered=true"),
            "{read}"
        );
        assert_eq!(
            Some(read),
            outline("***\n\n- a\n- b\n\n> quote\n\n1. one\n")
        );
        // Frontmatter is frontmatter.
        let read = outline("---\ntitle: x\n---\n\n- a\n").unwrap();
        assert!(
            read.starts_with("Root\n  yaml \"title: x\"\n  list"),
            "{read}"
        );
    }

    #[test]
    fn showing_blank_lines_never_changes_what_the_lines_are() {
        for source in [
            "- a\n\n  second\n\n\n  third\n\n- b\n\n\n  - n1\n  - n2\n\n1. one\n\n\n1. two\n\n   para\n\n\n       code\n\nend\n",
            "1. a\n\n\n1. b\n\n\n1. c\n",
            "- a\n\n\n1. b\n\n\n* c\n",
            "- a\n  - n1\n\n\n    deep\n\n\n  - n2\n\n\n- b\n\n\n\ntext\n",
            "text\n2017. not a list\n\n\n      code\n",
            "text\n-\n\n\n  under a heading\n",
            "* * *\n\n\n  text\n",
            "- [ ] task\n\n\n- [x] done\n\n\n  more\n",
            "> quote\n\n\n> another\n",
            "| a | b |\n| - | - |\n| 1 | 2 |\n\n\n\ntext\n",
            "[^1]: note\n\n\n    more\n\n\ntext[^1]\n",
            "- a\n\n\n      code in a\n\n\n      more code\n\n\n  text in a\n",
            "- a\n\n\tb\n\n\n\tc\n",
            "```\ncode\n\n\n",
            "- a\n\n  ```\n  code\n\n\n- not an item\n  ```\n\n\n- b\n",
            "---\ntitle: x\n---\n\n\n# T\n\n\n",
            "---\n\n\n- a\n\n\n  more of a\n\n\n> quote\n",
            "\n\n\n",
            "",
            crate::SYNTAX_GUIDE,
        ] {
            assert_reads_the_same(source);
        }
    }

    #[test]
    fn showing_blank_lines_keeps_what_documents_made_at_random_are() {
        // The parser's own failures are caught, and need not be printed.
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let mut failed = Vec::new();
        for source in super::random_documents(4000) {
            if std::panic::catch_unwind(|| assert_reads_the_same(&source)).is_err() {
                failed.push(source);
            }
        }
        std::panic::set_hook(hook);
        // Shown again outside the quiet, for what went wrong with it.
        if let Some(source) = failed.first() {
            eprintln!("{} of 4000 documents read differently", failed.len());
            assert_reads_the_same(source);
        }
    }

    #[test]
    fn a_document_is_cut_where_nothing_reaches_across() {
        let cuts = |source: &str| stretches(source).cuts;
        // Paragraphs, headings and rules under a blank line each start a
        // stretch of their own.
        assert_eq!(cuts("a\n\nb\n\n# T\n\n---\n"), [3, 6, 11]);
        // Without a blank line above, a line is more of what is above it.
        assert_eq!(cuts("a\nb\n# T\n"), [0usize; 0]);
        // The items of a list stay together, with what is in them; what
        // follows the list does not.
        let list = "- a\n\n- b\n\n  more of b\n\n  - inner\n\ntext\n";
        assert_eq!(cuts(list), [list.find("text").unwrap()]);
        // A list under a paragraph starts one, the paragraph being no list.
        assert_eq!(cuts("text\n\n- a\n- b\n"), [6]);
        // Code, formulas and raw HTML that run on are never cut into, nor
        // is what follows them while they are not ended.
        for source in [
            "```\na\n\nb\n",
            "$$\na\n\nb\n$$\n",
            "<!--\na\n\nb\n-->\n",
            "---\ntitle: x\n\nauthor: y\n---\n",
        ] {
            assert_eq!(cuts(source), [0usize; 0], "{source:?}");
        }
        assert_eq!(cuts("```\na\n\nb\n```\n\ntext\n"), [14]);
        // Lines indented as code may be more of the code above them.
        assert_eq!(cuts("text\n\n    code\n\n    more\n\nend\n"), [26]);
    }

    #[test]
    fn what_a_document_defines_is_found_by_the_name_it_is_referred_to_by() {
        let source =
            "see [the site][Site] and a note[^1]\n\n[site]: https://example.com\n[^1]: note\n";
        let found = stretches(source);
        let defined: Vec<_> = found
            .definitions
            .iter()
            .filter_map(|line| defined_name(&source[line.clone()]))
            .collect();
        assert_eq!(defined, ["site", "^1"]);
        // Text refers to them whatever case it writes them in.
        let named: Vec<_> = names_referred_to("see [the site][Site] and a note[^1]").collect();
        assert_eq!(named, ["the site", "site", "^1"]);
        // A line of a paragraph that only looks like a definition is none,
        // unless it is a footnote, which a paragraph gives way to.
        assert!(stretches("text\n[a]: b\n").definitions.is_empty());
        assert_eq!(stretches("text\n[^a]: b\n").definitions, [5..13]);
        // Nor is one in code. In an item of a list or in a quote it is,
        // from where its name opens.
        assert!(
            stretches("```\n[a]: b\n```\n\n    [a]: b\n")
                .definitions
                .is_empty()
        );
        assert_eq!(
            stretches("- item\n\n  [a]: b\n\n> [^c]: d\n").definitions,
            [10..17, 20..28]
        );
    }

    #[test]
    fn a_source_with_nothing_to_show_is_itself() {
        let spaced = show_blank_lines("# T\n\ntext\n");
        assert_eq!(spaced.text, "# T\n\ntext\n");
        assert_eq!(spaced.source_offset(7), 7);
        assert_eq!(spaced.source_line(2), 2);
    }
}
