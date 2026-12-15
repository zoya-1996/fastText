use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};

use markdown::{ParseOptions, mdast::Node};

/// The source lines each top-level block of a document covers.
///
/// The preview lays out one row per top-level block, so this is what ties a
/// line of the source to a position in the preview and back.
#[derive(Debug, Clone, Default)]
pub struct BlockMap {
    /// Zero-based first and last line of each block, in document order.
    lines: Vec<(usize, usize)>,
    /// What each block is written as, hashed: two maps of a document
    /// before and after a change tell by it which blocks the change left
    /// alone. See [`Self::rows_replaced_in`].
    written: Vec<u64>,
    /// The stretches the document was parsed in, and the lines of each
    /// block counted from where its stretch starts: what the next map
    /// takes from this one where a stretch reads as it did. See
    /// [`Self::parse_spaced`].
    stretches: Vec<Stretch>,
    within: Vec<(u32, u32)>,
}

/// A stretch of a document as it was parsed: what it read, hashed, and how
/// many blocks it came to.
#[derive(Debug, Clone, Copy)]
struct Stretch {
    key: u64,
    blocks: u32,
}

/// Two maps are the same when they say the same of the document, however
/// it was cut to find that out.
impl PartialEq for BlockMap {
    fn eq(&self, other: &Self) -> bool {
        self.lines == other.lines && self.written == other.written
    }
}

impl Eq for BlockMap {}

impl BlockMap {
    /// Parses `source` with the constructs the preview enables, as the
    /// preview is shown it: with an empty paragraph for each blank line
    /// left on purpose (see [`super::show_blank_lines`]), which is a block
    /// of the preview like any other and stands here for its blank line.
    pub fn parse(source: &str) -> Self {
        Self::parse_spaced(&super::show_blank_lines(source), None)
    }

    /// As [`Self::parse`], of a source whose blank lines are shown
    /// already: whoever hands the preview that text has it at hand.
    ///
    /// The document is read a stretch at a time (see
    /// [`super::stretches`]): the parser makes the same blocks of a
    /// stretch alone as of the whole, and takes far longer over a long
    /// document than over its parts. And `before`, the map of the document
    /// as it was a moment ago, has the blocks of every stretch that reads
    /// now as it did then, which is nearly all of them: those are taken
    /// from it, and only what changed is parsed.
    pub fn parse_spaced(spaced: &super::Spaced, before: Option<&BlockMap>) -> Self {
        let shown = spaced.text.as_str();
        // A document nested past reason takes the parser minutes; one it
        // has panicked on before, no time. Either way it simply has no map.
        if super::is_nested_too_deeply(shown) {
            return Self::default();
        }
        // The blocks there were, by the stretch they came from.
        let mut known: HashMap<u64, Range<usize>> = HashMap::new();
        if let Some(before) = before {
            let mut at = 0;
            for stretch in &before.stretches {
                let blocks = at..at + stretch.blocks as usize;
                at = blocks.end;
                known.entry(stretch.key).or_insert(blocks);
            }
        }

        let cuts = super::stretches(shown).cuts;
        let starts = std::iter::once(0).chain(cuts.iter().copied());
        let ends = cuts.iter().copied().chain([shown.len()]);
        let mut map = Self::default();
        // The line of what is shown that the stretch starts on.
        let mut line = 0;
        for (from, to) in starts.zip(ends) {
            let text = &shown[from..to];
            // Only what opens the document can be frontmatter.
            let opens = from == 0;
            let mut hasher = DefaultHasher::new();
            (text, opens).hash(&mut hasher);
            let key = hasher.finish();
            let blocks = map.within.len();
            match (known.get(&key), before) {
                (Some(kept), Some(before)) => {
                    map.within.extend_from_slice(&before.within[kept.clone()]);
                    map.written.extend_from_slice(&before.written[kept.clone()]);
                }
                _ => {
                    if !map.read(text, opens) {
                        return Self::default();
                    }
                }
            }
            for (start, end) in &map.within[blocks..] {
                map.lines.push((
                    spaced.source_line(line + *start as usize),
                    spaced.source_line(line + *end as usize),
                ));
            }
            map.stretches.push(Stretch {
                key,
                blocks: (map.within.len() - blocks) as u32,
            });
            line += text.bytes().filter(|byte| *byte == b'\n').count();
        }
        map
    }

    /// Parses one stretch, with the constructs the preview enables, and
    /// takes down its blocks. Answers whether the parser read it.
    fn read(&mut self, text: &str, opens_document: bool) -> bool {
        #[cfg(test)]
        READ.with(|read| read.set(read.get() + 1));
        let mut options = ParseOptions::gfm();
        options.constructs.frontmatter = opens_document;
        options.constructs.math_text = true;
        options.constructs.math_flow = true;
        // As the preview is given it; see `for_parser`.
        let text = super::for_parser(text, opens_document);
        let root = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            markdown::to_mdast(&text, &options)
        }));
        let Ok(Ok(Node::Root(root))) = root else {
            return false;
        };
        for node in &root.children {
            let Some(position) = node.position() else {
                continue;
            };
            let mut hasher = DefaultHasher::new();
            text.get(position.start.offset..position.end.offset)
                .hash(&mut hasher);
            self.written.push(hasher.finish());
            self.within.push((
                position.start.line.saturating_sub(1) as u32,
                position.end.line.saturating_sub(1) as u32,
            ));
        }
        true
    }

    /// The document parsed in one piece, as the preview parses it: what a
    /// map made a stretch at a time has to come to.
    #[cfg(test)]
    fn parse_whole(source: &str) -> Self {
        let spaced = super::show_blank_lines(source);
        if super::is_nested_too_deeply(&spaced.text) {
            return Self::default();
        }
        let mut map = Self::default();
        if !map.read(&spaced.text, true) {
            return Self::default();
        }
        map.lines = map
            .within
            .iter()
            .map(|(start, end)| {
                (
                    spaced.source_line(*start as usize),
                    spaced.source_line(*end as usize),
                )
            })
            .collect();
        map
    }

    /// The first and last line of block `ix`.
    pub fn lines_of(&self, ix: usize) -> Option<(usize, usize)> {
        self.lines.get(ix).copied()
    }

    /// Which blocks of this map `new`, the map of the same document after
    /// a change, has others in place of, and how many others.
    ///
    /// The blocks before them and after them are written as they were, so
    /// a list with a row for each block is told that these rows went and
    /// that many came, and keeps the rest: what it measured of them, and
    /// its place among them.
    pub fn rows_replaced_in(&self, new: &BlockMap) -> (Range<usize>, usize) {
        let (old, new) = (&self.written, &new.written);
        let most = old.len().min(new.len());
        let before = old
            .iter()
            .zip(new)
            .take_while(|(old, new)| old == new)
            .count();
        let after = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(most - before)
            .take_while(|(old, new)| old == new)
            .count();
        (before..old.len() - after, new.len() - before - after)
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The block showing `line` and how far through it the line is, from 0
    /// to 1. A line between two blocks belongs to the end of the earlier one.
    pub fn block_at_line(&self, line: usize) -> Option<(usize, f32)> {
        let ix = self
            .lines
            .partition_point(|(start, _)| *start <= line)
            .checked_sub(1)?;
        let (start, end) = self.lines[ix];
        let span = (end - start + 1) as f32;
        let fraction = ((line - start) as f32 / span).min(1.);
        Some((ix, fraction))
    }

    /// The source line `fraction` of the way through block `ix`.
    pub fn line_in_block(&self, ix: usize, fraction: f32) -> Option<usize> {
        let (start, end) = *self.lines.get(ix)?;
        let span = (end - start + 1) as f32;
        Some(start + (span * fraction.clamp(0., 1.)) as usize)
    }
}

#[cfg(test)]
thread_local! {
    /// How many stretches this thread has had the parser read.
    static READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_made_a_stretch_at_a_time_is_the_map_of_the_whole() {
        // The preview parses the document in one piece, and has a row for
        // each block of that. The map has to have the same.
        let fixed = [
            SOURCE,
            "---\ntitle: x\n---\n\n# T\n\ntext\n",
            "---\n\n- a\n- b\n\n> quote\n\ntext\n",
            "text\n\n---\ntitle: not frontmatter\n---\n\nmore\n",
            "a\n\n\n\nb\n\n\n- one\n\n\n- two\n\n\n\ntext\n",
            "[^1]: a note\n\ntext[^1] and [link]\n\n[link]: https://example.com\n",
            "```\ncode\n\n\nmore code\n```\n\n$$\nx\n\ny\n$$\n\n<div>\n\ntext\n\n</div>\n",
            "| a | b |\n| - | - |\n| 1 | 2 |\n\ntext\nmore\n===\n\n    code\n\n    more\n",
            fasttext_guide(),
        ];
        let random = crate::markdown::random_documents(1500);
        let mut compared = 0;
        for source in fixed
            .iter()
            .copied()
            .chain(random.iter().map(String::as_str))
        {
            // What the parser itself gives up on has no map either way.
            let shown = crate::markdown::show_blank_lines(source);
            if !crate::markdown::parser_reads(source) || !crate::markdown::parser_reads(&shown.text)
            {
                continue;
            }
            let (mut cut, mut whole) = (
                BlockMap::parse(source).lines,
                BlockMap::parse_whole(source).lines,
            );
            // The parser is of two minds about the line break that ends
            // the document, after a fence left open: it is the fence's
            // read alone, and not the fence's below a list. So the last
            // line of the last block may be either. The rows, and where
            // each starts, are what the preview is followed by.
            if let (Some(cut), Some(whole)) = (cut.last_mut(), whole.last_mut())
                && cut.0 == whole.0
                && cut.1.abs_diff(whole.1) == 1
            {
                cut.1 = whole.1;
            }
            assert_eq!(cut, whole, "{source:?}");
            compared += 1;
        }
        assert!(compared > 1000, "only {compared} documents were compared");
    }

    fn fasttext_guide() -> &'static str {
        crate::SYNTAX_GUIDE
    }

    #[test]
    fn a_map_takes_from_the_one_before_what_reads_as_it_did() {
        let read = || READ.with(|read| read.replace(0));
        let before = "# Title\n\nfirst\n\nsecond\n\n- a\n- b\n\nlast\n";
        let spaced = crate::markdown::show_blank_lines(before);
        let first = BlockMap::parse_spaced(&spaced, None);
        assert_eq!(read(), 5);
        assert_eq!(first.len(), 5);

        // A word more in one paragraph: that stretch is read again, and
        // no other. The map is the one reading all of it gives.
        let after = before.replace("second", "second and more");
        let spaced = crate::markdown::show_blank_lines(&after);
        let next = BlockMap::parse_spaced(&spaced, Some(&first));
        assert_eq!(read(), 1);
        assert_eq!(next, BlockMap::parse(&after));
        assert_eq!(first.rows_replaced_in(&next), (2..3, 1));
        read();

        // Blank lines left on purpose above the list: they are read with
        // the paragraph they are under, and what is below is the same
        // further down.
        let after = before.replace("second\n\n", "second\n\n\n\n");
        let spaced = crate::markdown::show_blank_lines(&after);
        let next = BlockMap::parse_spaced(&spaced, Some(&first));
        assert_eq!(read(), 1);
        assert_eq!(next, BlockMap::parse_whole(&after));
        // The list is two lines further down. (The parser gives a list
        // the blank line under it.)
        assert_eq!(first.lines[3], (6, 8));
        assert_eq!(next.lines[5], (8, 10));
        assert_eq!(first.rows_replaced_in(&next), (3..3, 2));
        read();

        // Nothing changed: nothing read.
        let spaced = crate::markdown::show_blank_lines(before);
        assert_eq!(BlockMap::parse_spaced(&spaced, Some(&first)), first);
        assert_eq!(read(), 0);
    }

    const SOURCE: &str = "# Title\n\nfirst\nparagraph\n\n```rust\nfn main() {}\n```\n\n- a\n- b\n";

    #[test]
    fn blank_lines_left_on_purpose_are_blocks_of_their_own() {
        // Lines: a, blank, blank, blank, b. The preview shows two empty
        // paragraphs between them, for the second and third blank line.
        let map = BlockMap::parse("a\n\n\n\nb\n");
        assert_eq!(map.lines, vec![(0, 0), (2, 2), (3, 3), (4, 4)]);
    }

    #[test]
    fn a_document_that_opens_with_a_rule_has_its_lists_as_blocks() {
        // The rule, the list of two items, the quote, the text: read as
        // the same document with a rule of another kind is. Given to the
        // parser as it stands, the list would be a paragraph, of the two
        // lines it has and no more.
        let read =
            |rule: &str| BlockMap::parse(&format!("{rule}\n\n- a\n- b\n\n> quote\n\ntext\n"));
        let map = read("---");
        assert_eq!(map.len(), 4);
        assert_eq!(map.lines[0], (0, 0));
        assert_eq!(map.lines[1].0, 2);
        assert_eq!(map, read("***"));
        // Frontmatter is one block still.
        let map = BlockMap::parse("---\ntitle: x\n---\n\n- a\n- b\n");
        assert_eq!(map.lines, vec![(0, 2), (4, 5)]);
    }

    #[test]
    fn a_change_replaces_the_rows_it_touches_and_no_others() {
        let rows =
            |old: &str, new: &str| BlockMap::parse(old).rows_replaced_in(&BlockMap::parse(new));
        // Blank lines left on purpose between two paragraphs: two rows
        // come between them, and both paragraphs are the rows they were.
        assert_eq!(rows("a\n\nb\n", "a\n\n\n\nb\n"), (1..1, 2));
        // And go again.
        assert_eq!(rows("a\n\n\n\nb\n", "a\n\nb\n"), (1..3, 0));
        // A paragraph typed at the end, one in the middle, one at the
        // start.
        assert_eq!(rows("a\n\nb\n", "a\n\nb\n\nc\n"), (2..2, 1));
        assert_eq!(rows("a\n\nc\n", "a\n\nb\n\nc\n"), (1..1, 1));
        assert_eq!(rows("b\n\nc\n", "a\n\nb\n\nc\n"), (0..0, 1));
        // A paragraph broken in two, and two joined: the rows of that
        // text, for as many as there are now.
        assert_eq!(rows("a\n\nb c\n\nd\n", "a\n\nb\n\nc\n\nd\n"), (1..2, 2));
        assert_eq!(rows("a\n\nb\n\nc\n\nd\n", "a\n\nb\nc\n\nd\n"), (1..3, 1));
        // Text changed where it stands is the row it was, written anew.
        assert_eq!(rows("a\n\nb\n\nc\n", "a\n\nB\n\nc\n"), (1..2, 1));
        // The same text over again is told from the one before it by
        // where it stands: one row comes, whichever of the two it is.
        assert_eq!(rows("a\n\na\n", "a\n\na\n\na\n"), (2..2, 1));
        // A fence opened above takes in all there is below it.
        assert_eq!(rows("a\n\nb\n\nc\n", "a\n\n```\nb\n\nc\n"), (1..3, 1));
        // Nothing changed, nothing replaced; and from nothing, all of it.
        assert_eq!(rows("a\n\nb\n", "a\n\nb\n"), (2..2, 0));
        assert_eq!(rows("", "a\n\nb\n"), (0..0, 2));
        assert_eq!(rows("a\n\nb\n", ""), (0..2, 0));
    }

    #[test]
    fn maps_each_top_level_block_to_its_lines() {
        let map = BlockMap::parse(SOURCE);
        assert_eq!(map.lines, vec![(0, 0), (2, 3), (5, 7), (9, 10)]);
    }

    #[test]
    fn finds_the_block_and_fraction_for_a_line() {
        let map = BlockMap::parse(SOURCE);
        assert_eq!(map.block_at_line(0), Some((0, 0.)));
        assert_eq!(map.block_at_line(3), Some((1, 0.5)));
        // A blank line after a block still belongs to it.
        assert_eq!(map.block_at_line(4), Some((1, 1.)));
        assert_eq!(map.block_at_line(99), Some((3, 1.)));
    }

    #[test]
    fn maps_a_block_fraction_back_to_a_line() {
        let map = BlockMap::parse(SOURCE);
        assert_eq!(map.line_in_block(2, 0.), Some(5));
        assert_eq!(map.line_in_block(2, 0.5), Some(6));
        assert_eq!(map.line_in_block(9, 0.), None);
    }

    #[test]
    fn frontmatter_is_a_block_of_its_own() {
        let map = BlockMap::parse("---\ntitle: x\n---\n\n# T\n");
        assert_eq!(map.lines, vec![(0, 2), (4, 4)]);
    }

    #[test]
    fn nesting_past_reason_is_not_mapped() {
        // A quote in a quote, tens of thousands deep, takes the parser
        // longer the deeper it goes: seconds, then minutes.
        let deep = format!("{}body\n", "> ".repeat(32_768));
        let started = std::time::Instant::now();
        assert!(BlockMap::parse(&deep).is_empty());
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        assert!(super::super::is_nested_too_deeply(&deep));
        assert!(super::super::is_nested_too_deeply(&format!(
            "{}x",
            "- ".repeat(200)
        )));

        // What people write is nowhere near it.
        for ordinary in [
            SOURCE,
            "> > > deep enough\n",
            "---------------------------------------------------------------------------------------------",
            "- - -\n",
        ] {
            assert!(
                !super::super::is_nested_too_deeply(ordinary),
                "{ordinary:?}"
            );
        }
    }

    #[test]
    fn empty_source_has_no_blocks() {
        let map = BlockMap::parse("");
        assert!(map.is_empty());
        assert_eq!(map.block_at_line(0), None);
    }
}
