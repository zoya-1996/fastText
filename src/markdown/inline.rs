//! The inline elements of a text, and the marks they are written with.
//!
//! Rendered, `**稿**` is one word set in bold. As source it is that word
//! between four asterisks, which push what follows along the line. The
//! live view shows a block that is open without the marks of its inline
//! elements, but for those the caret is at: this is where it learns which
//! they are ([`inline_spans`]), and how a text shown without some of its
//! marks goes back to its source, place for place ([`Concealed`]).
//!
//! The elements are read by the parser the renderer reads them with, so
//! that what is a mark here is what the renderer does not draw.

use std::ops::Range;

use markdown::{ParseOptions, mdast::Node};

/// What an inline element makes of the text it is written around.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineKind {
    Strong,
    Emphasis,
    Strikethrough,
    Underline,
    Code,
    Link,
    /// Highlighted, in the color its opening tag names: see [`mark_color`].
    Highlight,
}

/// An inline element: where it is written, and where in that what it
/// says is. Its marks are what is written before that and after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineSpan {
    pub kind: InlineKind,
    /// All of it, marks included.
    pub range: Range<usize>,
    /// What it says, between its marks.
    pub content: Range<usize>,
}

impl InlineSpan {
    /// The mark it opens with. Empty for a web address written out, which
    /// is a link without any.
    pub fn opens(&self) -> Range<usize> {
        self.range.start..self.content.start
    }

    /// The mark it closes with.
    pub fn closes(&self) -> Range<usize> {
        self.content.end..self.range.end
    }

    /// Whether a caret at `caret` is at it, so that its marks are to be
    /// seen: in it, or right after it. A caret right before it is at what
    /// is written there, and what is typed there is no part of it; one
    /// right after it has just written its last mark, or come out of it.
    pub fn holds(&self, caret: usize) -> bool {
        self.range.start < caret && caret <= self.range.end
    }
}

/// What is written in a source beside its text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inline {
    /// The inline elements, each before those written inside it.
    pub spans: Vec<InlineSpan>,
    /// The marks of blocks: the `>` of the lines of a quote, the markers
    /// of the items of a list, the number signs of a heading. They are
    /// shown as they are written, in a quieter color.
    pub quiet: Vec<Range<usize>>,
}

/// The inline elements of `source`, a block or several, as the renderer
/// reads them. `defined` are the names the document defines a link for
/// elsewhere, `[name]: address`: `[text][name]` is a link only by one.
///
/// What the renderer draws as something other than its text, a picture or
/// a formula or the number of a footnote, is no element here: it stays as
/// it is written.
pub fn inline_spans<'a>(source: &str, defined: impl IntoIterator<Item = &'a str>) -> Inline {
    let mut inline = Inline::default();
    // Nothing to find where nothing could be a mark, of an element or of
    // a block or of an address written out: most paragraphs.
    if !source.bytes().any(|byte| b"*_`~[<>#-+.:".contains(&byte)) {
        return inline;
    }
    // The parser makes a link of `[text][name]` only while it sees the
    // name defined: the definitions the source refers to are written
    // under it, and what they are read as is left out again.
    let mut text = String::from(source);
    let referred: Vec<String> = super::names_referred_to(source).collect();
    if !referred.is_empty() {
        for name in defined {
            if referred.contains(&name.trim().to_lowercase()) {
                text.push_str("\n\n[");
                text.push_str(name);
                text.push_str("]: #");
            }
        }
    }
    let mut options = ParseOptions::gfm();
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    // The parser panics on some inputs, see `BlockMap`.
    let root = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        markdown::to_mdast(&text, &options)
    }));
    let Ok(Ok(Node::Root(root))) = root else {
        return inline;
    };
    read_blocks(&root.children, source, false, &mut inline);
    inline.quiet.sort_by_key(|range| range.start);
    inline
}

/// The color a `<mark>` tag names, as CSS writes it: its `color`, or the
/// `background-color` of its `style`. `None` for a tag that names none.
pub fn mark_color(tag: &str) -> Option<&str> {
    let attributes = tag
        .trim()
        .strip_prefix('<')?
        .strip_suffix('>')?
        .trim_start_matches(|c: char| c.is_ascii_alphanumeric());
    if let Some(color) = attribute(attributes, "color") {
        return Some(color.trim());
    }
    attribute(attributes, "style")?
        .split(';')
        .find_map(|declaration| {
            let (property, value) = declaration.split_once(':')?;
            property
                .trim()
                .eq_ignore_ascii_case("background-color")
                .then(|| value.trim())
        })
}

/// The value of the attribute `name` among `attributes`, as a tag writes
/// them: `name="value"`, with either kind of quote or none.
fn attribute<'a>(attributes: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = attributes;
    loop {
        rest = rest.trim_start();
        let key_len = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '=' | '/' | '>'))
            .unwrap_or(rest.len());
        if key_len == 0 {
            return None;
        }
        let key = &rest[..key_len];
        rest = rest[key_len..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            rest = after.trim_start();
            match rest.chars().next().filter(|c| matches!(c, '"' | '\'')) {
                Some(quote) => {
                    let end = rest[1..].find(quote)?;
                    value = &rest[1..1 + end];
                    rest = &rest[end + 2..];
                }
                None => {
                    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                    value = &rest[..end];
                    rest = &rest[end..];
                }
            }
        }
        if key.eq_ignore_ascii_case(name) {
            return Some(value);
        }
    }
}

/// Reads blocks: what is in them is looked into, and the marks they are
/// written with themselves are noted as quiet.
fn read_blocks(children: &[Node], source: &str, in_quote: bool, inline: &mut Inline) {
    for node in children {
        let Some(position) = node.position() else {
            continue;
        };
        let range = position.start.offset..position.end.offset;
        // What was written under the source to read it is not of it.
        if range.end > source.len() {
            continue;
        }
        let first_child = node
            .children()
            .and_then(|children| children.first())
            .and_then(Node::position)
            .map(|position| position.start.offset);
        match node {
            Node::Paragraph(_) | Node::TableCell(_) => {
                read_phrasing(node.children().map_or(&[], Vec::as_slice), source, inline);
            }
            Node::Heading(heading) => {
                // Number signs and the space after them, where it is
                // written with those.
                if let Some(first) = first_child.filter(|first| *first > range.start) {
                    inline.quiet.push(range.start..first);
                }
                read_phrasing(&heading.children, source, inline);
            }
            Node::Blockquote(quote) => {
                // Every `>` its lines open with, those of the quotes in
                // it too: noted once, for the outermost.
                if !in_quote {
                    let set_in = position.start.column.saturating_sub(1);
                    quote_marks(source, range, set_in, &mut inline.quiet);
                }
                read_blocks(&quote.children, source, true, inline);
            }
            Node::ListItem(item) => {
                if let Some(first) = first_child.filter(|first| *first > range.start) {
                    inline.quiet.push(range.start..first);
                }
                read_blocks(&item.children, source, in_quote, inline);
            }
            _ => {
                if let Some(children) = node.children() {
                    read_blocks(children, source, in_quote, inline);
                }
            }
        }
    }
}

/// The `>` marks at the head of each line of the quote written in
/// `range`, which starts `set_in` columns into its line, as one in an item
/// of a list does. A line of it that goes on without a mark has none.
fn quote_marks(source: &str, range: Range<usize>, set_in: usize, quiet: &mut Vec<Range<usize>>) {
    let Some(quote) = source.get(range.clone()) else {
        return;
    };
    let mut line_start = range.start;
    for (ix, line) in quote.split_inclusive('\n').enumerate() {
        let bytes = line.as_bytes();
        // The first line starts where the quote does, the others at the
        // edge of the page.
        let mut room = if ix == 0 { 3 } else { set_in + 3 };
        let mut at = 0;
        loop {
            let spaces = bytes[at..].iter().take_while(|byte| **byte == b' ').count();
            if spaces > room || bytes.get(at + spaces) != Some(&b'>') {
                break;
            }
            let mark = at + spaces;
            at = mark + 1 + usize::from(bytes.get(mark + 1) == Some(&b' '));
            quiet.push(line_start + mark..line_start + at);
            room = 3;
        }
        line_start += line.len();
    }
}

/// Reads what a paragraph is made of: text and the elements in it. Tags
/// the renderer knows, `<mark>` say, come as a node each, the one that
/// opens and the one that closes, with what is marked between them: they
/// are paired as the renderer pairs them.
fn read_phrasing(children: &[Node], source: &str, inline: &mut Inline) {
    let mut ix = 0;
    while ix < children.len() {
        if let Some((false, name)) = tag_of(&children[ix])
            && let Some(kind) = kind_of_tag(&name)
            && let Some(close) = closing_tag(children, ix, &name)
        {
            if let (Some(opens), Some(closes)) =
                (children[ix].position(), children[close].position())
            {
                push_span(
                    kind,
                    opens.start.offset..closes.end.offset,
                    opens.end.offset..closes.start.offset,
                    source,
                    inline,
                );
            }
            read_phrasing(&children[ix + 1..close], source, inline);
            ix = close + 1;
            continue;
        }
        read_inline(&children[ix], source, inline);
        ix += 1;
    }
}

fn read_inline(node: &Node, source: &str, inline: &mut Inline) {
    let Some(position) = node.position() else {
        return;
    };
    let range = position.start.offset..position.end.offset;
    let kind = match node {
        Node::Strong(_) => InlineKind::Strong,
        Node::Emphasis(_) => InlineKind::Emphasis,
        Node::Delete(_) => InlineKind::Strikethrough,
        Node::Link(_) | Node::LinkReference(_) => InlineKind::Link,
        Node::InlineCode(_) => {
            let Some(written) = source.get(range.clone()) else {
                return;
            };
            let ticks = written.bytes().take_while(|byte| *byte == b'`').count();
            if ticks == 0 || written.len() <= ticks * 2 {
                return;
            }
            let inside = &written[ticks..written.len() - ticks];
            // A space on either side sets the code off from its backticks
            // and is not of it, unless it is nothing but spaces.
            let set_off = inside.len() > 2
                && inside.starts_with(' ')
                && inside.ends_with(' ')
                && !inside.trim_matches(' ').is_empty();
            let marks = ticks + usize::from(set_off);
            let content = range.start + marks..range.end - marks;
            push_span(InlineKind::Code, range, content, source, inline);
            return;
        }
        // Text, and what is drawn as something else than its text.
        _ => return,
    };
    let children = node.children().map_or(&[][..], Vec::as_slice);
    let first = children.first().and_then(Node::position);
    let last = children.last().and_then(Node::position);
    if let (Some(first), Some(last)) = (first, last) {
        let content = first.start.offset..last.end.offset;
        push_span(kind, range, content, source, inline);
    }
    read_phrasing(children, source, inline);
}

/// Notes an element, if it is written where it is said to be and says
/// something: one with nothing between its marks is only marks.
fn push_span(
    kind: InlineKind,
    range: Range<usize>,
    content: Range<usize>,
    source: &str,
    inline: &mut Inline,
) {
    let sound = range.start <= content.start
        && content.start < content.end
        && content.end <= range.end
        && source.is_char_boundary(range.start)
        && source.is_char_boundary(content.start)
        && source.is_char_boundary(content.end)
        && source.get(range.clone()).is_some();
    if sound {
        inline.spans.push(InlineSpan {
            kind,
            range,
            content,
        });
    }
}

/// A tag written in the text, as the renderer reads one: whether it
/// closes, and its name in lower case.
fn tag_of(node: &Node) -> Option<(bool, String)> {
    let Node::Html(html) = node else {
        return None;
    };
    let inner = html.value.trim().strip_prefix('<')?.strip_suffix('>')?;
    if inner.ends_with('/') {
        return None;
    }
    let (closing, rest) = match inner.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, inner),
    };
    let name: String = rest
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    (!name.is_empty()).then_some((closing, name))
}

/// What the renderer makes of the text inside a tag of this name.
fn kind_of_tag(name: &str) -> Option<InlineKind> {
    Some(match name {
        "strong" | "b" => InlineKind::Strong,
        "em" | "i" => InlineKind::Emphasis,
        "u" => InlineKind::Underline,
        "s" | "del" | "strike" => InlineKind::Strikethrough,
        "mark" => InlineKind::Highlight,
        _ => return None,
    })
}

/// The tag that closes the one at `open`, tags of the same name inside it
/// paired first.
fn closing_tag(children: &[Node], open: usize, name: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (ix, child) in children.iter().enumerate().skip(open + 1) {
        match tag_of(child) {
            Some((false, tag)) if tag == name => depth += 1,
            Some((true, tag)) if tag == name => {
                if depth == 0 {
                    return Some(ix);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

/// A mark that is in the source and not in the text shown.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Hidden {
    /// Where in the text shown it would stand.
    at: usize,
    mark: String,
    /// Whether it opens its element. A mark that opens one keeps to what
    /// follows it, and one that closes it to what is before it.
    opens: bool,
    /// Which element it is of, among those shown without their marks.
    element: usize,
}

/// The marks left out of a text that is shown without some of them: what
/// makes the source of the text shown, and a place in the one of a place
/// in the other.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Concealed {
    hidden: Vec<Hidden>,
}

impl Concealed {
    /// `source` as it is shown: without the marks of the elements in
    /// `spans`, but for those `shows` says are to be seen. An element
    /// whose marks run over the end of a line is seen too: without them
    /// the lines would be others.
    pub fn of(
        source: &str,
        spans: &[InlineSpan],
        mut shows: impl FnMut(&InlineSpan) -> bool,
    ) -> (String, Self) {
        let mut marks: Vec<(Range<usize>, bool, usize)> = Vec::new();
        for (element, span) in spans.iter().enumerate() {
            let (opens, closes) = (span.opens(), span.closes());
            let written = |range: &Range<usize>| source.get(range.clone());
            let (Some(opening), Some(closing)) = (written(&opens), written(&closes)) else {
                continue;
            };
            if opens.is_empty()
                || closes.is_empty()
                || opening.contains('\n')
                || closing.contains('\n')
                || shows(span)
            {
                continue;
            }
            marks.push((opens, true, element));
            marks.push((closes, false, element));
        }
        marks.sort_by_key(|(range, ..)| range.start);
        // Marks do not reach into each other. An element one of whose
        // marks did is shown with both.
        loop {
            let mut from = 0;
            let reaching = marks.iter().find_map(|(range, _, element)| {
                if range.start < from {
                    return Some(*element);
                }
                from = range.end;
                None
            });
            match reaching {
                Some(element) => marks.retain(|(.., of)| *of != element),
                None => break,
            }
        }
        let mut shown = String::with_capacity(source.len());
        let mut hidden = Vec::with_capacity(marks.len());
        let mut from = 0;
        for (range, opens, element) in marks {
            shown.push_str(&source[from..range.start]);
            hidden.push(Hidden {
                at: shown.len(),
                mark: source[range.clone()].to_string(),
                opens,
                element,
            });
            from = range.end;
        }
        shown.push_str(&source[from..]);
        (shown, Self { hidden })
    }

    /// Whether nothing is left out: the text shown is the source.
    pub fn is_empty(&self) -> bool {
        self.hidden.is_empty()
    }

    /// The source that `shown` stands for: the marks left out of it put
    /// back where they stand.
    pub fn source(&self, shown: &str) -> String {
        let extra: usize = self.hidden.iter().map(|hidden| hidden.mark.len()).sum();
        let mut source = String::with_capacity(shown.len() + extra);
        let mut from = 0;
        for hidden in &self.hidden {
            let mut at = hidden.at.clamp(from, shown.len());
            while !shown.is_char_boundary(at) {
                at -= 1;
            }
            let at = at.max(from);
            source.push_str(&shown[from..at]);
            source.push_str(&hidden.mark);
            from = at;
        }
        source.push_str(&shown[from..]);
        source
    }

    /// Where in the source a caret at `offset` of the text shown is. At a
    /// mark that is left out it is before the mark: with the letter it
    /// comes after, as a caret is taken to be wherever text is set in more
    /// ways than one. At the end of what an element says it is in the
    /// element, and before one it is outside of it.
    pub fn caret_to_source(&self, offset: usize) -> usize {
        let before: usize = self
            .hidden
            .iter()
            .filter(|hidden| hidden.at < offset)
            .map(|hidden| hidden.mark.len())
            .sum();
        offset + before
    }

    /// Where in the source the letter is that starts at `offset` of the
    /// text shown: after every mark that is left out before it, those that
    /// stand right before it too.
    pub fn letter_to_source(&self, offset: usize) -> usize {
        let before: usize = self
            .hidden
            .iter()
            .filter(|hidden| hidden.at <= offset)
            .map(|hidden| hidden.mark.len())
            .sum();
        offset + before
    }

    /// Where in the source `selection` of the text shown is. Where it
    /// starts or ends at a mark that is left out, the mark is in it if
    /// all of what its element says is: all of what an element says,
    /// selected, is the element, and a part of it is that part.
    pub fn selection_to_source(&self, selection: &Range<usize>) -> Range<usize> {
        if selection.is_empty() {
            let caret = self.caret_to_source(selection.start);
            return caret..caret;
        }
        let (start, end) = (selection.start, selection.end);
        let length = |hidden: &Hidden| hidden.mark.len();
        let before = |offset: usize| -> usize {
            let earlier = self.hidden.iter().filter(|hidden| hidden.at < offset);
            earlier.map(length).sum()
        };
        // At the start: past the marks that close what is before it, and
        // past those that open what it does not hold all of.
        let skipped: usize = self
            .hidden
            .iter()
            .filter(|hidden| hidden.at == start)
            .filter(|hidden| !hidden.opens || !self.is_within(hidden.element, selection))
            .map(length)
            .sum();
        // At the end: the marks that close what it holds all of.
        let taken: usize = self
            .hidden
            .iter()
            .filter(|hidden| hidden.at == end && !hidden.opens)
            .filter(|hidden| self.is_within(hidden.element, selection))
            .map(length)
            .sum();
        start + before(start) + skipped..end + before(end) + taken
    }

    /// What `selection` of the text `shown` is to be copied as: with the
    /// marks of the elements all of which it holds, and without those of
    /// an element it holds a part of, which would mark nothing.
    pub fn copied(&self, shown: &str, selection: &Range<usize>) -> String {
        let end = selection.end.min(shown.len());
        let mut copied = String::new();
        let mut from = selection.start.min(end);
        for hidden in &self.hidden {
            if hidden.at < from || hidden.at > end || !self.is_within(hidden.element, selection) {
                continue;
            }
            if let Some(text) = shown.get(from..hidden.at) {
                copied.push_str(text);
                from = hidden.at;
            }
            copied.push_str(&hidden.mark);
        }
        copied.push_str(shown.get(from..end).unwrap_or_default());
        copied
    }

    /// Whether all of what the element says is in `selection` of the text
    /// shown: both its marks stand within it.
    fn is_within(&self, element: usize, selection: &Range<usize>) -> bool {
        let mark = |opens: bool| {
            let found = self
                .hidden
                .iter()
                .find(|hidden| hidden.element == element && hidden.opens == opens);
            found.map(|hidden| hidden.at)
        };
        matches!(
            (mark(true), mark(false)),
            (Some(opens), Some(closes)) if selection.start <= opens && closes <= selection.end
        )
    }

    /// Where in the text shown the place `offset` of the source is; for a
    /// place in a mark that is left out, where the mark would stand.
    pub fn to_shown(&self, offset: usize) -> usize {
        let mut before = 0;
        for hidden in &self.hidden {
            let starts = hidden.at + before;
            if offset <= starts {
                break;
            }
            if offset < starts + hidden.mark.len() {
                return hidden.at;
            }
            before += hidden.mark.len();
        }
        offset - before
    }

    /// Follows a change to the text shown, from `old` to `new` with the
    /// caret left at `caret`: the marks left out stay with the text they
    /// are written around.
    ///
    /// What is written at a mark is where a caret there is (see
    /// [`Self::caret_to_source`]): after the last letter of an element it
    /// is more of the element, and before its first it is outside. What
    /// is written over the head of an element is the element's, as the
    /// rest of what was written over was; and an element with nothing
    /// left of what it said goes, marks and all.
    pub fn follow(&mut self, old: &str, new: &str, caret: usize) {
        if self.hidden.is_empty() || old == new {
            return;
        }
        let (start, old_end, new_end) = changed(old, new, caret);
        let written = new_end - start;
        let moved = |at: usize| at - (old_end - start) + written;
        for hidden in &mut self.hidden {
            let at = hidden.at;
            hidden.at = if hidden.opens {
                if at < start || (at == start && old_end > start) {
                    at
                } else if at < old_end || at == start {
                    start + written
                } else {
                    moved(at)
                }
            } else if at < start || (at == start && old_end > start) {
                at
            } else if at <= old_end {
                start + written
            } else {
                moved(at)
            };
        }
        // Elements that say nothing any more.
        let emptied: Vec<usize> = self
            .hidden
            .iter()
            .filter(|opening| opening.opens)
            .filter(|opening| {
                self.hidden.iter().any(|closing| {
                    !closing.opens && closing.element == opening.element && closing.at <= opening.at
                })
            })
            .map(|opening| opening.element)
            .collect();
        self.hidden
            .retain(|hidden| !emptied.contains(&hidden.element));
    }
}

/// The part of `old` that `new` writes otherwise: where it starts, where
/// it ends in `old`, and where in `new`. Where the same text could have
/// been changed at more than one place, as a letter typed beside its like,
/// the change is taken to end at `caret`, where typing leaves the caret.
fn changed(old: &str, new: &str, caret: usize) -> (usize, usize, usize) {
    let shorter = old.len().min(new.len());
    let prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(old, new)| old == new)
        .count();
    let suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take_while(|(old, new)| old == new)
        .count();
    // Together they may cover more than there is of the shorter text.
    let mut suffix = if prefix + suffix > shorter {
        new.len()
            .saturating_sub(caret)
            .clamp(shorter - prefix, suffix)
    } else {
        suffix
    };
    while !old.is_char_boundary(old.len() - suffix) {
        suffix -= 1;
    }
    let mut prefix = prefix.min(shorter - suffix);
    while !old.is_char_boundary(prefix) {
        prefix -= 1;
    }
    (prefix, old.len() - suffix, new.len() - suffix)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The elements of `source`, each as its kind, all of it, and what it
    /// says.
    fn spans(source: &str) -> Vec<(InlineKind, &str, &str)> {
        inline_spans(source, [])
            .spans
            .into_iter()
            .map(|span| (span.kind, &source[span.range], &source[span.content]))
            .collect()
    }

    /// `source` shown with every mark left out.
    fn bare(source: &str) -> String {
        let inline = inline_spans(source, []);
        Concealed::of(source, &inline.spans, |_| false).0
    }

    #[test]
    fn the_marks_of_emphasis_are_around_what_it_says() {
        assert_eq!(
            spans("中间有**加粗的稿**，还有*斜体*和~~删掉~~的字"),
            [
                (InlineKind::Strong, "**加粗的稿**", "加粗的稿"),
                (InlineKind::Emphasis, "*斜体*", "斜体"),
                (InlineKind::Strikethrough, "~~删掉~~", "删掉"),
            ]
        );
        assert_eq!(
            spans("__粗__ 和 _斜_"),
            [
                (InlineKind::Strong, "__粗__", "粗"),
                (InlineKind::Emphasis, "_斜_", "斜"),
            ]
        );
        // One in another: each with its own marks.
        assert_eq!(
            spans("***又粗又斜***"),
            [
                (InlineKind::Emphasis, "***又粗又斜***", "**又粗又斜**"),
                (InlineKind::Strong, "**又粗又斜**", "又粗又斜"),
            ]
        );
        assert_eq!(
            spans("**粗里有*斜*的**"),
            [
                (InlineKind::Strong, "**粗里有*斜*的**", "粗里有*斜*的"),
                (InlineKind::Emphasis, "*斜*", "斜"),
            ]
        );
        // Marks that mark nothing are text.
        assert_eq!(spans("2 * 3 * 4 和 a ** b"), []);
        assert_eq!(spans("\\*星号\\*"), []);
    }

    #[test]
    fn code_is_between_its_backticks_and_the_spaces_that_set_it_off() {
        assert_eq!(
            spans("有`代码 code`的"),
            [(InlineKind::Code, "`代码 code`", "代码 code")]
        );
        assert_eq!(
            spans("`` a`b `` 和 ` `"),
            [
                (InlineKind::Code, "`` a`b ``", "a`b"),
                (InlineKind::Code, "` `", " "),
            ]
        );
        // What is written in code is no element.
        assert_eq!(
            spans("`**不粗**`"),
            [(InlineKind::Code, "`**不粗**`", "**不粗**")]
        );
    }

    #[test]
    fn a_link_is_its_text_between_a_bracket_and_its_address() {
        assert_eq!(
            spans("一个[链接文字](https://example.com/a \"题\")和"),
            [(
                InlineKind::Link,
                "[链接文字](https://example.com/a \"题\")",
                "链接文字"
            )]
        );
        assert_eq!(
            spans("<https://example.com> 和 https://example.org/b 和 www.example.net"),
            [
                (
                    InlineKind::Link,
                    "<https://example.com>",
                    "https://example.com"
                ),
                (
                    InlineKind::Link,
                    "https://example.org/b",
                    "https://example.org/b"
                ),
                (InlineKind::Link, "www.example.net", "www.example.net"),
            ]
        );
        assert_eq!(
            spans("[**粗的**链接](a.md)"),
            [
                (InlineKind::Link, "[**粗的**链接](a.md)", "**粗的**链接"),
                (InlineKind::Strong, "**粗的**", "粗的"),
            ]
        );
        // A link with no text is only its marks, and a picture is drawn.
        assert_eq!(spans("[](a.md) 和 ![图](a.png)"), []);
    }

    #[test]
    fn a_link_by_a_name_is_one_where_the_name_is_defined() {
        let source = "见[网站][site]和[site]、[别处][nowhere]";
        let found = |defined: &[&str]| -> Vec<String> {
            inline_spans(source, defined.iter().copied())
                .spans
                .into_iter()
                .map(|span| format!("{}|{}", &source[span.range], &source[span.content]))
                .collect()
        };
        assert_eq!(found(&[]), Vec::<String>::new());
        assert_eq!(found(&["site"]), ["[网站][site]|网站", "[site]|site"]);
        // Defined in the block itself.
        let own = "见[网站][site]\n\n[site]: https://example.com";
        assert_eq!(spans(own), [(InlineKind::Link, "[网站][site]", "网站")]);
    }

    #[test]
    fn tags_the_renderer_knows_are_marks_too() {
        let source = "和<mark style=\"background-color: #fff3a3\">高亮的字</mark>、<u>下划线</u>";
        assert_eq!(
            spans(source),
            [
                (
                    InlineKind::Highlight,
                    "<mark style=\"background-color: #fff3a3\">高亮的字</mark>",
                    "高亮的字"
                ),
                (InlineKind::Underline, "<u>下划线</u>", "下划线"),
            ]
        );
        assert_eq!(
            spans("<mark>里面**粗**</mark>"),
            [
                (
                    InlineKind::Highlight,
                    "<mark>里面**粗**</mark>",
                    "里面**粗**"
                ),
                (InlineKind::Strong, "**粗**", "粗"),
            ]
        );
        // A tag that is not closed, and one the renderer does not know.
        assert_eq!(spans("<mark>没关上 和 <kbd>键</kbd>"), []);
    }

    #[test]
    fn the_color_of_a_mark_is_read_from_its_tag() {
        assert_eq!(
            mark_color("<mark style=\"background-color: #fff3a3\">"),
            Some("#fff3a3")
        );
        assert_eq!(
            mark_color("<mark style='color: red; background-color: #AABBCC;'>"),
            Some("#AABBCC")
        );
        assert_eq!(mark_color("<mark color=yellow>"), Some("yellow"));
        assert_eq!(mark_color("<mark>"), None);
        assert_eq!(mark_color("<mark class=\"x\">"), None);
    }

    #[test]
    fn elements_are_found_in_every_kind_of_block() {
        assert_eq!(
            spans("## 标题里的**粗**"),
            [(InlineKind::Strong, "**粗**", "粗")]
        );
        assert_eq!(
            spans("- 项里的`码`\n  - 子项的*斜*\n\n> 引用的**粗**\n> 第二行~~删~~"),
            [
                (InlineKind::Code, "`码`", "码"),
                (InlineKind::Emphasis, "*斜*", "斜"),
                (InlineKind::Strong, "**粗**", "粗"),
                (InlineKind::Strikethrough, "~~删~~", "删"),
            ]
        );
        assert_eq!(
            spans("| **粗** | `码` |\n| --- | --- |\n| [链](a.md) | 字 |"),
            [
                (InlineKind::Strong, "**粗**", "粗"),
                (InlineKind::Code, "`码`", "码"),
                (InlineKind::Link, "[链](a.md)", "链"),
            ]
        );
        // Nothing in code, and a formula is drawn.
        assert_eq!(spans("```\n**不是粗**\n```\n\n    *也不是*"), []);
        assert_eq!(spans("$a * b * c$"), []);
    }

    #[test]
    fn the_marks_of_blocks_are_noted_as_quiet() {
        let quiet = |source: &str| -> Vec<String> {
            inline_spans(source, [])
                .quiet
                .into_iter()
                .map(|range| source[range].to_string())
                .collect()
        };
        assert_eq!(quiet("> 引用\n> 第二行\n接着写"), ["> ", "> "]);
        assert_eq!(quiet("> 外\n> > 里"), ["> ", "> ", "> "]);
        assert_eq!(quiet("- 项\n  - 子项\n  1. 又一项"), ["- ", "- ", "1. "]);
        assert_eq!(quiet("- [ ] 任务"), ["- [ ] "]);
        assert_eq!(quiet("### 标题"), ["### "]);
        assert_eq!(quiet("一段字"), Vec::<String>::new());
    }

    #[test]
    fn a_text_is_shown_without_its_marks_and_made_whole_again() {
        let source = "有**粗**、`码`、[链](a.md)和<mark>亮</mark>，***又粗又斜***。";
        let inline = inline_spans(source, []);
        let (shown, concealed) = Concealed::of(source, &inline.spans, |_| false);
        assert_eq!(shown, "有粗、码、链和亮，又粗又斜。");
        assert_eq!(concealed.source(&shown), source);
        // With one of them to be seen.
        let (shown, concealed) =
            Concealed::of(source, &inline.spans, |span| span.kind == InlineKind::Link);
        assert_eq!(shown, "有粗、码、[链](a.md)和亮，又粗又斜。");
        assert_eq!(concealed.source(&shown), source);
        // And all of them: the source.
        let (shown, concealed) = Concealed::of(source, &inline.spans, |_| true);
        assert_eq!(shown, source);
        assert!(concealed.is_empty());
    }

    #[test]
    fn marks_that_run_over_the_end_of_a_line_are_shown() {
        let source = "一个[链接](a.md\n\"题\")和**粗**";
        assert_eq!(bare(source), "一个[链接](a.md\n\"题\")和粗");
    }

    #[test]
    fn a_place_in_the_text_shown_is_a_place_in_the_source() {
        let source = "有**粗**的";
        let inline = inline_spans(source, []);
        let (shown, concealed) = Concealed::of(source, &inline.spans, |_| false);
        assert_eq!(shown, "有粗的");
        let at = |text: &str, before: &str| text.find(before).unwrap();
        assert_eq!(concealed.caret_to_source(0), 0);
        assert_eq!(concealed.caret_to_source(shown.len()), source.len());
        // A letter: where it is written, past the marks before it.
        for letter in ["有", "粗", "的"] {
            let there = concealed.letter_to_source(at(&shown, letter));
            assert_eq!(there, at(source, letter));
            assert_eq!(concealed.to_shown(there), at(&shown, letter));
        }
        // A caret: with the letter before it, so in the element at its
        // end and outside of it at its start.
        assert_eq!(
            concealed.caret_to_source(at(&shown, "粗")),
            at(source, "**粗")
        );
        assert_eq!(
            concealed.caret_to_source(at(&shown, "的")),
            at(source, "**的")
        );
        // All of what the element says, selected, is the element.
        let said = at(&shown, "粗")..at(&shown, "的");
        assert_eq!(&source[concealed.selection_to_source(&said)], "**粗**");
        assert_eq!(concealed.copied(&shown, &said), "**粗**");
        // With what is around it, too.
        assert_eq!(
            &source[concealed.selection_to_source(&(0..shown.len()))],
            source
        );
        assert_eq!(concealed.copied(&shown, &(0..shown.len())), source);
        // And back: a place in a mark is where the mark would stand.
        assert_eq!(concealed.to_shown(at(source, "**粗")), at(&shown, "粗"));
        assert_eq!(concealed.to_shown(at(source, "**粗") + 1), at(&shown, "粗"));
        assert_eq!(concealed.to_shown(at(source, "粗")), at(&shown, "粗"));
        assert_eq!(concealed.to_shown(at(source, "的")), at(&shown, "的"));
        assert_eq!(concealed.to_shown(source.len()), shown.len());
    }

    #[test]
    fn a_part_of_what_an_element_says_is_selected_without_its_marks() {
        let source = "有**粗体**和`码`的";
        let inline = inline_spans(source, []);
        let (shown, concealed) = Concealed::of(source, &inline.spans, |_| false);
        assert_eq!(shown, "有粗体和码的");
        let of = |text: &str| {
            let start = shown.find(text).unwrap();
            start..start + text.len()
        };
        let selected = |text: &str| &source[concealed.selection_to_source(&of(text))];
        // From its first letter, to its last, and in the middle of it.
        assert_eq!(selected("粗"), "粗");
        assert_eq!(selected("体"), "体");
        assert_eq!(selected("粗体"), "**粗体**");
        // What is beside it without it.
        assert_eq!(selected("有"), "有");
        assert_eq!(selected("和"), "和");
        // Over its edge the stretch of the source has one of its marks,
        // and what is copied has neither.
        assert_eq!(selected("有粗"), "有**粗");
        assert_eq!(concealed.copied(&shown, &of("有粗")), "有粗");
        assert_eq!(concealed.copied(&shown, &of("体和码")), "体和`码`");
        assert_eq!(concealed.copied(&shown, &of("粗体和")), "**粗体**和");
    }

    #[test]
    fn a_caret_is_at_an_element_in_it_and_right_after_it() {
        let source = "有**粗**的";
        let span = &inline_spans(source, []).spans[0];
        let at = |before: &str| source.find(before).unwrap();
        assert!(!span.holds(0));
        // Right before it: at what is written there.
        assert!(!span.holds(at("**粗")));
        assert!(span.holds(at("*粗")));
        assert!(span.holds(at("粗")));
        assert!(span.holds(at("**的")));
        // Right after it: its last mark was just written, or just left.
        assert!(span.holds(at("的")));
        assert!(!span.holds(source.len()));
    }

    /// `source` shown without its marks, changed to `new` with the caret
    /// left at the `|` in it, and made whole again.
    fn after(source: &str, new: &str) -> String {
        let caret = new.find('|').expect("a | marks the caret");
        let new = new.replacen('|', "", 1);
        let inline = inline_spans(source, []);
        let (shown, mut concealed) = Concealed::of(source, &inline.spans, |_| false);
        concealed.follow(&shown, &new, caret);
        concealed.source(&new)
    }

    #[test]
    fn what_is_written_keeps_the_marks_where_their_text_is() {
        // Far from any mark: they move along.
        assert_eq!(after("有**粗**的字", "新|有粗的字"), "新有**粗**的字");
        assert_eq!(after("有**粗**的字", "有粗的字新|"), "有**粗**的字新");
        // In an element: it is the element's.
        assert_eq!(after("有**粗体**的", "有粗新|体的"), "有**粗新体**的");
        // At a mark: where a caret there is. Before the element it is
        // outside, and after its last letter more of it.
        assert_eq!(after("有**粗**的", "有新|粗的"), "有新**粗**的");
        assert_eq!(after("有**粗**的", "有粗新|的"), "有**粗新**的");
        // Between two elements: more of the first.
        assert_eq!(after("**甲**`乙`", "甲新|乙"), "**甲新**`乙`");
        // Written over what follows an element: outside, as that was.
        assert_eq!(after("有**粗**的字", "有粗新|字"), "有**粗**新字");
    }

    #[test]
    fn what_is_taken_away_takes_emptied_elements_with_it() {
        assert_eq!(after("有**粗体**的", "有粗|的"), "有**粗**的");
        assert_eq!(after("有**粗体**的", "有|体的"), "有**体**的");
        // All it said: the element goes, marks and all.
        assert_eq!(after("有**粗体**的", "有|的"), "有的");
        assert_eq!(after("有**粗体**的", "|"), "");
        // From before it into it, and from in it to after it.
        assert_eq!(after("有**粗体**的", "|体的"), "**体**的");
        assert_eq!(after("有**粗体**的", "有粗|"), "有**粗**");
        // Written over: what was the head of the element is its head.
        assert_eq!(after("有**粗体**的", "有新|体的"), "有**新体**的");
        assert_eq!(after("有**粗体**的", "有粗新|的"), "有**粗新**的");
    }

    #[test]
    fn a_letter_typed_beside_its_like_is_where_the_caret_is() {
        // `a` before the bold `a`, and after it.
        assert_eq!(after("**a**", "a|a"), "a**a**");
        assert_eq!(after("**a**", "aa|"), "**aa**");
        // One of the two taken away: the one the caret is left at.
        assert_eq!(after("a**a**", "|a"), "**a**");
        assert_eq!(after("a**a**", "a|"), "a");
    }

    #[test]
    fn any_text_shown_any_way_is_made_whole_again() {
        let pieces = [
            "字",
            "a",
            " ",
            "**",
            "*",
            "`",
            "~~",
            "[",
            "](a.md)",
            "<mark>",
            "</mark>",
            "<u>",
            "</u>",
            "\n",
            "> ",
            "- ",
            "_",
            "\\",
            "https://example.com",
            "$",
        ];
        // A small generator, the same on every run.
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % below as u64) as usize
        };
        for _ in 0..3000 {
            let source: String = (0..next(24)).map(|_| pieces[next(pieces.len())]).collect();
            let inline = inline_spans(&source, []);
            let which = next(4);
            let (shown, concealed) = Concealed::of(&source, &inline.spans, |span| match which {
                0 => false,
                1 => true,
                _ => span.range.start % 2 == which % 2,
            });
            assert_eq!(concealed.source(&shown), source, "{source:?}");
            // Places go there and back, but for those in a mark left out.
            for offset in (0..=shown.len()).filter(|at| shown.is_char_boundary(*at)) {
                let there = concealed.caret_to_source(offset);
                assert!(source.is_char_boundary(there), "{source:?} at {offset}");
                assert_eq!(concealed.to_shown(there), offset, "{source:?} at {offset}");
                // A selection from there to the end, and from the start
                // to there, is a stretch of the source.
                for selection in [offset..shown.len(), 0..offset] {
                    let within = concealed.selection_to_source(&selection);
                    assert!(source.get(within.clone()).is_some(), "{source:?}");
                    assert_eq!(concealed.to_shown(within.start), selection.start);
                    assert_eq!(concealed.to_shown(within.end), selection.end);
                }
            }
        }
    }
}
