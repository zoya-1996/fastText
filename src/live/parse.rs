//! The blocks of a document, and how they are told from its text.
//!
//! A document is parsed a stretch at a time, and of a stretch that reads
//! as it did the blocks are kept: see [`parse_stretches`]. Here are the
//! block itself, the parsing, and the small things both go by.

use super::*;

/// A rendered block and the source it came from.
pub(super) struct Block {
    /// Stable while the source is unchanged; names the row's element state.
    pub(super) id: u64,
    pub(super) node: BlockNode,
    /// Bytes of the document, without the blank lines around the block.
    pub(super) range: Range<usize>,
    /// Hash of the source, to recognise the block after parsing again.
    pub(super) fingerprint: u64,
    pub(super) flow: FlowPosition,
    /// The source itself, for a block that would otherwise show nothing.
    pub(super) raw: Option<SharedString>,
    /// One item of a list. Lists are rows item by item, so that editing an
    /// item does not turn the whole list into source.
    pub(super) item: bool,
    /// The source opens with a list or quote marker.
    pub(super) marked: bool,
    /// For a task item: where its `[ ]` is in the document, and whether it
    /// is checked.
    pub(super) task: Option<(Range<usize>, bool)>,
    /// Whether the row above and the row below belong to the same list, in
    /// which case no paragraph gap sets them apart.
    pub(super) tight: (bool, bool),
    /// Whether this is an item of a list under another item: the blank
    /// lines left between the two are lines of a list then, each as high
    /// as a line of text, and not the empty paragraphs they are between
    /// other blocks. See [`LiveEditor::room_above`].
    pub(super) in_list: bool,
    /// How many blank lines were left above it on purpose: beyond the one
    /// that sets it apart from the row above. Counted as the document is
    /// parsed, and not as each row is drawn.
    pub(super) rooms: usize,
    /// For a table: its cells, which this view lays out itself.
    pub(super) table: Option<TableCells>,
    /// For a block that is a picture and nothing else: the picture, which
    /// this view draws itself, see [`picture`].
    pub(super) picture: Option<markdown::PictureBlock>,
}

/// The stretches of rows that differ between two lists of row ids, as the
/// rows to replace in `old` and the rows of `new` that replace them.
///
/// Rows keep their order, so a row in both lists stays where it is. The
/// region's row is never one of them: its id says nothing of what it shows.
pub(super) fn changed_rows(old: &[u64], new: &[u64]) -> Vec<(Range<usize>, Range<usize>)> {
    let places: std::collections::HashMap<u64, usize> = new
        .iter()
        .enumerate()
        .filter(|(_, id)| **id != REGION_ROW)
        .map(|(row, id)| (*id, row))
        .collect();
    let mut hunks = Vec::new();
    let (mut old_from, mut new_from) = (0, 0);
    for (old_row, id) in old.iter().enumerate() {
        let Some(&new_row) = places.get(id).filter(|row| **row >= new_from) else {
            continue;
        };
        if old_row > old_from || new_row > new_from {
            hunks.push((old_from..old_row, new_from..new_row));
        }
        (old_from, new_from) = (old_row + 1, new_row + 1);
    }
    if old_from < old.len() || new_from < new.len() {
        hunks.push((old_from..old.len(), new_from..new.len()));
    }
    hunks
}

/// A stretch of the document that was parsed by itself, and what it came
/// to. See [`markdown::Stretches`] for where a document is cut.
pub(super) struct Stretch {
    /// Tells its text, and what it was parsed with, from any other.
    pub(super) key: u64,
    /// How far into it its first block starts. Where the stretch itself
    /// is in the document is not kept: its blocks are moved along as text
    /// is typed above them, and say where it is now.
    pub(super) lead: usize,
    /// How many blocks it is.
    pub(super) blocks: usize,
}

/// The blocks of a document after it was parsed again.
pub(super) struct Reparsed {
    pub(super) blocks: Vec<Block>,
    /// How many of them are in each of the parts that were asked for.
    pub(super) blocks_in_part: Vec<usize>,
    pub(super) stretches: Vec<Stretch>,
    /// The blocks that were not kept, as the fingerprint and identity of
    /// each, in the order they stood in.
    pub(super) replaced: Vec<(u64, u64)>,
    /// How many stretches had to be parsed.
    #[cfg(test)]
    pub(super) parsed: usize,
}

/// Parses `parts` of the document `text` into blocks, a stretch at a time.
///
/// `old` are the blocks there were, and `old_stretches` the stretches they
/// came from. A stretch whose text is found again among those is not
/// parsed: its blocks are taken over as they are and moved to where the
/// text now is. Blocks so kept have their identity; the others have none
/// yet.
///
/// The parts are parsed apart, as they are separated by what is being
/// edited. What one stretch defines, a link by `[id]: …` or a footnote by
/// `[^id]: …`, holds for all of them: `[网站][id]` above is a link because
/// the definition is written below. The parser only makes it a link while
/// it sees the definition, so each stretch is parsed with the definitions
/// it refers to written next to it, and the blocks those make are left out
/// again.
pub(super) fn parse_stretches(
    text: &str,
    parts: &[Range<usize>],
    old: Vec<Block>,
    old_stretches: Vec<Stretch>,
    extensions: &Arc<MarkdownExtensions>,
) -> Reparsed {
    use std::collections::{HashSet, VecDeque};

    // The blocks there were, by the stretch each came from.
    // Each with how far into the stretch its first block starts.
    let mut kept: HashMap<u64, VecDeque<(usize, Vec<Block>)>> = HashMap::new();
    let mut old = old.into_iter();
    for stretch in old_stretches {
        let blocks: Vec<Block> = old.by_ref().take(stretch.blocks).collect();
        kept.entry(stretch.key)
            .or_default()
            .push_back((stretch.lead, blocks));
    }

    let cut: Vec<markdown::Stretches> = parts
        .iter()
        .map(|part| markdown::stretches(&text[part.clone()]))
        .collect();
    // What is defined anywhere in what is rendered, by its name.
    let mut defined: HashMap<String, &str> = HashMap::new();
    for (part, cut) in parts.iter().zip(&cut) {
        for line in &cut.definitions {
            let line = text[part.start + line.start..part.start + line.end].trim_end();
            if let Some(name) = markdown::defined_name(line) {
                defined.entry(name).or_insert(line);
            }
        }
    }

    let mut reparsed = Reparsed {
        blocks: Vec::new(),
        blocks_in_part: Vec::with_capacity(parts.len()),
        stretches: Vec::new(),
        replaced: Vec::new(),
        #[cfg(test)]
        parsed: 0,
    };
    // First what becomes of each stretch: its blocks of before, moved to
    // where its text is now, or a parse. Then the parses, all at once,
    // and the blocks in the order of their stretches.
    let mut plan: Vec<(u64, usize, Result<Vec<Block>, usize>)> = Vec::new();
    let mut jobs: Vec<StretchJob> = Vec::new();
    let mut stretches_in_part = Vec::with_capacity(parts.len());
    for (part, cut) in parts.iter().zip(&cut) {
        let planned_before = plan.len();
        let starts = std::iter::once(0).chain(cut.cuts.iter().copied());
        let ends = cut.cuts.iter().copied().chain([part.len()]);
        for (from, to) in starts.zip(ends) {
            let start = part.start + from;
            let end = part.start + to;
            let source = &text[start..end];
            if source.trim().is_empty() {
                continue;
            }
            // The definitions it refers to and does not have itself, each
            // once, in the order it names them.
            let mut context = String::new();
            if !defined.is_empty() {
                let own = source.as_bytes().as_ptr_range();
                let mut named = HashSet::new();
                for name in markdown::names_referred_to(source) {
                    if let Some(line) = defined.get(&name)
                        && !own.contains(&line.as_ptr())
                        && named.insert(name)
                    {
                        context.push_str(line);
                        context.push('\n');
                    }
                }
            }
            // A stretch that starts at a cut starts a block at the edge of
            // the page whatever is above it, so the definitions go there:
            // a name it defines again then means what it does in the
            // document, where the first definition counts. The first
            // stretch of a part may start anywhere, on a line indented as
            // code say, which lines above it could take for their own:
            // there they go below.
            let context_above = from != 0;
            let key = {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                source.hash(&mut hasher);
                context.hash(&mut hasher);
                // The start of the document is read for its frontmatter.
                (start == 0, context_above).hash(&mut hasher);
                hasher.finish()
            };
            let work = match kept.get_mut(&key).and_then(VecDeque::pop_front) {
                Some((lead, mut blocks)) => {
                    let moved = blocks.first().map_or(0, |first| {
                        (start + lead) as isize - first.range.start as isize
                    });
                    if moved != 0 {
                        blocks.iter_mut().for_each(|block| block.move_by(moved));
                    }
                    Ok(blocks)
                }
                None => {
                    jobs.push(StretchJob {
                        range: start..end,
                        context,
                        context_above,
                    });
                    Err(jobs.len() - 1)
                }
            };
            plan.push((key, start, work));
        }
        stretches_in_part.push(plan.len() - planned_before);
    }
    #[cfg(test)]
    {
        reparsed.parsed = jobs.len();
    }

    let mut parsed: Vec<Option<Vec<Block>>> = parse_all(text, &jobs, extensions)
        .into_iter()
        .map(Some)
        .collect();
    let mut plan = plan.into_iter();
    for stretches in stretches_in_part {
        let blocks_before = reparsed.blocks.len();
        for (key, start, work) in plan.by_ref().take(stretches) {
            let blocks = match work {
                Ok(blocks) => blocks,
                Err(job) => parsed[job].take().unwrap_or_default(),
            };
            reparsed.stretches.push(Stretch {
                key,
                lead: blocks.first().map_or(0, |first| first.range.start - start),
                blocks: blocks.len(),
            });
            reparsed.blocks.extend(blocks);
        }
        reparsed
            .blocks_in_part
            .push(reparsed.blocks.len() - blocks_before);
    }

    let mut replaced: Vec<&Block> = kept
        .values()
        .flatten()
        .flat_map(|(_, blocks)| blocks)
        .collect();
    replaced.sort_by_key(|block| block.range.start);
    reparsed.replaced = replaced
        .into_iter()
        .map(|block| (block.fingerprint, block.id))
        .collect();
    reparsed
}

/// A stretch to be parsed: where it is in the document, and the
/// definitions it refers to, to be written above or below it.
struct StretchJob {
    range: Range<usize>,
    context: String,
    context_above: bool,
}

impl StretchJob {
    fn parse(&self, text: &str, extensions: &Arc<MarkdownExtensions>) -> Vec<Block> {
        let start = self.range.start;
        let source = &text[self.range.clone()];
        let context = &self.context;
        let mut blocks = Vec::new();
        if context.is_empty() {
            parse_blocks(source, start, extensions, &mut blocks);
        } else if self.context_above {
            let with_context = format!("{context}\n{source}");
            let above = context.len() + 1;
            parse_blocks(&with_context, start, extensions, &mut blocks);
            blocks.retain(|block| block.range.start >= start + above);
            blocks
                .iter_mut()
                .for_each(|block| block.move_by(-(above as isize)));
        } else {
            let with_context = format!("{source}\n\n{context}");
            parse_blocks(&with_context, start, extensions, &mut blocks);
            blocks.retain(|block| block.range.start < start + source.len());
        }
        blocks
    }
}

/// How much text there must be to parse before it is shared out among
/// threads: below it, starting them costs more than they save.
pub(super) const PARSED_TOGETHER_FROM: usize = 32 * 1024;

/// The most threads a parse is shared out among. On a Mac with five fast
/// cores and ten slow ones, a 426 KB document parsed in 52 ms on one
/// thread, 21 ms on eight and 16 ms on fifteen (2026-12-14).
const PARSE_THREADS: usize = 16;

/// Parses the stretches of `jobs`, each into its blocks, in their order.
///
/// Stretches are parsed apart, so a long document's are parsed side by
/// side on several cores. The caller waits for all of them, as it would
/// for one thread: what it gets is the same either way.
fn parse_all(
    text: &str,
    jobs: &[StretchJob],
    extensions: &Arc<MarkdownExtensions>,
) -> Vec<Vec<Block>> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let bytes: usize = jobs.iter().map(|job| job.range.len()).sum();
    let threads = std::thread::available_parallelism()
        .map_or(1, |threads| threads.get())
        .min(PARSE_THREADS)
        .min(jobs.len());
    if bytes < PARSED_TOGETHER_FROM || threads < 2 {
        return jobs.iter().map(|job| job.parse(text, extensions)).collect();
    }
    // Stretches differ a lot in length: each thread takes the next one
    // there is, until there are none.
    let next = AtomicUsize::new(0);
    let mut parsed: Vec<Vec<Block>> = Vec::new();
    parsed.resize_with(jobs.len(), Vec::new);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let job = next.fetch_add(1, Ordering::Relaxed);
                        let Some(stretch) = jobs.get(job) else {
                            break done;
                        };
                        done.push((job, stretch.parse(text, extensions)));
                    }
                })
            })
            .collect();
        for worker in workers {
            // The parser's own panics are caught where it is called; one
            // that gets here is of this code, and goes on up.
            let done = worker
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            for (job, blocks) in done {
                parsed[job] = blocks;
            }
        }
    });
    parsed
}

/// Parses `text`, which starts at `offset` of the document, into blocks.
pub(super) fn parse_blocks(
    text: &str,
    offset: usize,
    extensions: &Arc<MarkdownExtensions>,
    blocks: &mut Vec<Block>,
) {
    // Blank lines left on purpose inside a block, between the paragraphs
    // of an item of a list say, are given to the parser as empty
    // paragraphs, so that the block shows them: the room between blocks is
    // this view's own to leave, the room inside one is the renderer's.
    // What was parsed is then of `shown`, and where each block is in the
    // source is read off through it.
    let shown = markdown::show_blank_lines_inside_blocks(text);
    let spaced = shown.spacers() > 0;
    // A rule that opens the document is not the start of frontmatter; see
    // `markdown::for_parser`, which moves nothing.
    let parsed_text = markdown::for_parser(if spaced { &shown.text } else { text }, offset == 0);
    let parsed_text = parsed_text.as_ref();
    let in_source = |range: Range<usize>| {
        if spaced {
            shown.source_offset(range.start)..shown.source_offset(range.end)
        } else {
            range
        }
    };
    // The Markdown parser has panicked on malformed input before, and takes
    // minutes over nesting tens of thousands deep. A stretch it cannot
    // handle is shown as one block of source.
    let parsed = if markdown::is_nested_too_deeply(text) {
        Err(())
    } else {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            parse_markdown(parsed_text, extensions.clone())
        }))
        .map_err(|_| ())
    };
    let nodes = match parsed {
        Ok(Ok(nodes)) => nodes,
        _ => {
            if !text.trim().is_empty() {
                let range = markdown::trim_blank_lines(text, 0..text.len());
                blocks.push(Block::new(BlockNode::Unknown, text, range, offset));
            }
            return;
        }
    };
    // A block of `node`, which is from `span` of what was parsed.
    let block = |node: BlockNode, span: Range<usize>| {
        let range = markdown::trim_blank_lines(text, in_source(span));
        let mut block = Block::new(node, text, range, offset);
        // The box of a task was found in what was parsed.
        if let Some((marker, _)) = block.task.as_mut().filter(|_| spaced) {
            let start = in_source(marker.start - offset..marker.start - offset).start + offset;
            *marker = start..start + marker.len();
        }
        block
    };
    let mut end = 0;
    for node in nodes {
        if let Some(items) = split_list(&node, parsed_text) {
            for (item, span) in items {
                let block = block(item, span);
                end = (block.range.end - offset).max(end);
                blocks.push(block);
            }
            continue;
        }
        let span = node
            .span()
            .filter(|span| span.start <= span.end && span.end <= parsed_text.len())
            .map(|span| span.start..span.end);
        let mut block = match span {
            Some(span) => block(node, span),
            // Without a place in the source the block can be shown, but not
            // opened.
            None => Block::new(node, text, end..end, offset),
        };
        // An empty paragraph that was put in and came out as a block of its
        // own, where the parser took the lines otherwise than was thought,
        // is no block of the document.
        if spaced && block.range.is_empty() && matches!(block.node, BlockNode::Paragraph { .. }) {
            continue;
        }
        let range = block.range.start - offset..block.range.end - offset;
        end = range.end.max(end);
        if block.table.is_some()
            && let Some(cells) = TableCells::with_unnamed_columns(&text[range], extensions)
        {
            block.table = Some(cells);
        }
        blocks.push(block);
    }
}

/// Splits a list into lists of one item each, with where each is in `text`,
/// which is what the list was parsed from. `None` for anything else, and
/// for a list whose items cannot be told apart there.
pub(super) fn split_list(node: &BlockNode, text: &str) -> Option<Vec<(BlockNode, Range<usize>)>> {
    let BlockNode::List {
        children,
        ordered,
        start,
        ..
    } = node
    else {
        return None;
    };
    let mut end = 0;
    let mut items = Vec::with_capacity(children.len());
    for (ix, child) in children.iter().enumerate() {
        let span = child
            .span()
            .filter(|span| end <= span.start && span.start < span.end && span.end <= text.len())?;
        end = span.end;
        let item = BlockNode::List {
            children: vec![child.clone()],
            ordered: *ordered,
            // Each item keeps the number it has in the whole list.
            start: ordered.then(|| start.unwrap_or(1) + ix as u32),
            span: Some(span),
        };
        items.push((item, span.start..span.end));
    }
    (!items.is_empty()).then_some(items)
}

impl Block {
    /// Moves the block `by` bytes, along with the text it is of.
    pub(super) fn move_by(&mut self, by: isize) {
        let moved = |range: &mut Range<usize>| {
            *range = range.start.saturating_add_signed(by)..range.end.saturating_add_signed(by);
        };
        moved(&mut self.range);
        if let Some((marker, _)) = &mut self.task {
            moved(marker);
        }
    }

    /// A block parsed from `range` of `text`, which starts at `offset` of
    /// the document.
    pub(super) fn new(node: BlockNode, text: &str, range: Range<usize>, offset: usize) -> Self {
        let source = &text[range.clone()];
        let shows_nothing = matches!(
            node,
            BlockNode::Definition { .. } | BlockNode::Break { .. } | BlockNode::Unknown
        ) || source.starts_with("<!--");
        Self {
            id: 0,
            raw: (shows_nothing && !source.is_empty())
                .then(|| SharedString::from(source.to_string())),
            fingerprint: fingerprint(source),
            flow: FlowPosition::at(&[&node], 0, false),
            item: matches!(node, BlockNode::List { .. }),
            marked: markdown::opens_with_marker(source),
            task: task_marker(&node)
                .map(|(marker, checked)| (marker.start + offset..marker.end + offset, checked)),
            tight: (false, false),
            in_list: false,
            rooms: 0,
            table: TableCells::of(&node),
            // Indented, it is code that looks like a picture.
            picture: (!source.starts_with([' ', '\t']))
                .then(|| markdown::PictureBlock::parse(source))
                .flatten(),
            node,
            range: range.start + offset..range.end + offset,
        }
    }
}

/// A hash of a block's source, to tell whether it changed.
pub(super) fn fingerprint(source: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut hasher);
    hasher.finish()
}

/// For a list of one task item: where its `[ ]` is in the parsed text, and
/// whether it is checked.
pub(super) fn task_marker(node: &BlockNode) -> Option<(Range<usize>, bool)> {
    let BlockNode::List { children, .. } = node else {
        return None;
    };
    match children.as_slice() {
        [
            BlockNode::ListItem {
                checked: Some(checked),
                task_marker: Some(marker),
                ..
            },
        ] => Some((marker.start..marker.end, *checked)),
        _ => None,
    }
}

/// Whether text can be joined onto the end of this block's source.
pub(super) fn joins_as_text(node: &BlockNode) -> bool {
    matches!(
        node,
        BlockNode::Paragraph(_)
            | BlockNode::Heading { .. }
            | BlockNode::List { .. }
            | BlockNode::Blockquote { .. }
            | BlockNode::Surface { .. }
    )
}

/// Where `offset` is after `edit` was applied.
pub(super) fn shifted(offset: usize, edit: &TextEdit) -> usize {
    if offset >= edit.range.end {
        offset + edit.replacement.len() - edit.range.len()
    } else if offset <= edit.range.start {
        offset
    } else {
        edit.range.start + (offset - edit.range.start).min(edit.replacement.len())
    }
}
