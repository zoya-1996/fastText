//! Pushing a document that was pushed before: the document already in
//! Feishu is changed to say what the user's text says now, and no other
//! is made.
//!
//! Only what the user changed is changed there. The blocks of the document
//! are lined up with the text they stood for (written as Markdown the way
//! bringing back writes them, [`super::blocks`]); the lines the user
//! changed since are found; and the blocks those lines are in are taken
//! away and replaced by what Feishu makes of the lines as they are now (its
//! own conversion of Markdown into blocks). Every other block is left as it
//! is, with the comments on it, and so is what only Feishu has, a board or
//! a sheet, wherever it is.
//!
//! A quote, a callout and a table are each one block at the top with
//! blocks of their own in them. Where the lines changed are all in one of
//! those, the same is done among the blocks it holds: a line of a quote
//! changed replaces that line's block in the quote, and a cell changed
//! what is in that cell, so that the rest of it stays as it is in Feishu,
//! with its comments, and with what only Feishu has in it (a group's card
//! in a quote).

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, bail};
use futures::AsyncReadExt as _;
use gpui_kit::http_client::{AsyncBody, HttpClient, HttpRequestExt as _, RedirectPolicy, Request};
use serde_json::{Value, json};
use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

use super::{
    OPEN, Refusal,
    blocks::{
        CHAT_CARD, TopBlock, chat_of_link, elements_anywhere, feishu_highlight, mention_written,
        write_children_level, write_top_level,
    },
    pictures::{
        Attached, BETWEEN_PICTURES, LARGEST_PICTURE, LocalPicture, show_request, upload_request,
    },
    wire::{self, Pause, authorized},
};

/// How long lining up the lines of two texts may take; past it the lines
/// found so far are taken, which only makes the changes larger.
const PATIENCE: Duration = Duration::from_secs(2);
/// How many blocks Feishu takes in one request to put them in, and how many
/// pictures among them.
const BLOCKS_AT_ONCE: usize = 1000;
const PICTURES_AT_ONCE: usize = 20;
/// How often a change Feishu turned away for coming too fast is tried.
const TRIES: u32 = 4;
/// How long a fetched picture from the network may take.
const FETCH_PATIENCE: Duration = Duration::from_secs(60);

/// What kind a paragraph is, and a line of a quote, as Feishu makes them.
const TEXT: i64 = 2;
const QUOTE: i64 = 15;
/// What kind of block an item of a numbered list is.
const ORDERED: i64 = 13;
/// What kind a picture is, and a table.
const IMAGE: i64 = 27;
const TABLE: i64 = 31;
/// What kind the blocks are that hold others the user's text says line by
/// line: a callout, a quote, and (in a table) a cell.
const CALLOUT: i64 = 19;
const TABLE_CELL: i64 = 32;
const QUOTE_CONTAINER: i64 = 34;

/// A change to the blocks at the top of a document, or to those a block
/// of it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// The block whose blocks are changed: a quote, a callout, or a cell
    /// of a table; none for the document itself.
    pub within: Option<String>,
    /// The blocks that go, by where they are among their like now. What
    /// only Feishu has among them stays (see [`TopBlock::kept`]).
    pub remove: Range<usize>,
    /// The Markdown whose blocks take their place; empty for none.
    pub markdown: String,
}

/// An edit made ready to send: its Markdown with the pictures of this
/// machine under names of their own (as in a push), and those pictures.
#[derive(Debug, Clone, Default)]
pub struct Prepared {
    pub within: Option<String>,
    pub remove: Range<usize>,
    pub markdown: String,
    /// Each picture from this machine by the name the Markdown has for it.
    pub files: Vec<(String, Vec<u8>)>,
}

/// How an update went.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Updated {
    /// In how many places the document was changed.
    pub places: usize,
    /// How the pictures in what was put in went.
    pub pictures: Attached,
}

/// Whether the document is as it was when it was `then`: the same blocks
/// at the top, saying the same.
pub fn is_unchanged(now: &[Value], then: &[Value], known: &dyn Fn(&str) -> Option<String>) -> bool {
    let (now_text, now_tops) = write_top_level(now, known);
    let (then_text, then_tops) = write_top_level(then, known);
    let ids = |tops: &[TopBlock]| tops.iter().map(|top| top.id.clone()).collect::<Vec<_>>();
    now_text == then_text && ids(&now_tops) == ids(&then_tops)
}

/// The edits that make `blocks`, which stood for the text `stood_for`,
/// stand for `text`: in the order they come in the document. A picture is
/// written by the address `known` has for its token, as in `stood_for`.
pub fn plan_update(
    blocks: &[Value],
    known: &dyn Fn(&str) -> Option<String>,
    stood_for: &str,
    text: &str,
) -> Vec<Edit> {
    let (written, tops) = write_top_level(blocks, known);
    let was: Vec<&str> = stood_for.split_inclusive('\n').collect();
    let now: Vec<&str> = text.split_inclusive('\n').collect();
    let by_id: HashMap<&str, &Value> = blocks
        .iter()
        .filter_map(|block| Some((block.get("block_id")?.as_str()?, block)))
        .collect();
    let mut edits = Vec::new();
    for planned in plan(&written, &tops, stood_for, text) {
        // All in one block that holds others: changed among those.
        let within = match &tops[planned.edit.remove.clone()] {
            [top] => by_id.get(top.id.as_str()).and_then(|block| {
                let (was, now) = (&was[planned.was.clone()], &now[planned.now.clone()]);
                plan_within(blocks, &by_id, known, block, was, now)
            }),
            _ => None,
        };
        match within {
            Some(within) => edits.extend(within),
            None => edits.push(planned.edit),
        }
    }
    edits
}

/// An edit [`plan`] came to, with the lines it is of: those of the text
/// the blocks stood for, and those of the text now.
#[derive(Debug, Clone)]
struct Planned {
    edit: Edit,
    was: Range<usize>,
    now: Range<usize>,
}

/// `lines` without the blank ones it begins and ends with.
fn within_blank_lines<'l, 't>(lines: &'l [&'t str]) -> &'l [&'t str] {
    let blank = |line: &&str| line.trim().is_empty();
    let start = lines
        .iter()
        .position(|line| !blank(line))
        .unwrap_or(lines.len());
    let end = lines
        .iter()
        .rposition(|line| !blank(line))
        .map_or(start, |end| end + 1);
    &lines[start..end]
}

/// The lines of a quote as they are without its marks; none where a line
/// of `lines` is not marked as one of a quote.
fn unquoted(lines: &[&str]) -> Option<Vec<String>> {
    lines
        .iter()
        .map(|line| {
            let line = line.trim_start_matches(' ');
            let said = line.strip_prefix('>')?;
            Some(said.strip_prefix(' ').unwrap_or(said).to_string())
        })
        .collect()
}

/// The edits among the blocks `block` holds that make it say `now` where
/// it said `was`, where it is a block that holds others and both are
/// written as one is: none where it is not, and the block is to be made
/// again whole.
fn plan_within(
    blocks: &[Value],
    by_id: &HashMap<&str, &Value>,
    known: &dyn Fn(&str) -> Option<String>,
    block: &Value,
    was: &[&str],
    now: &[&str],
) -> Option<Vec<Edit>> {
    let id = block.get("block_id")?.as_str()?;
    let kind = block.get("block_type")?.as_i64()?;
    let (was, now) = (within_blank_lines(was), within_blank_lines(now));
    match kind {
        QUOTE_CONTAINER | CALLOUT => {
            let (mut was, mut now) = (unquoted(was)?, unquoted(now)?);
            if kind == CALLOUT {
                // What kind of callout it is, on a line of its own: the
                // callout's own, and another one is another callout.
                let head = |lines: &[String]| {
                    let head = lines.first()?.trim().to_string();
                    head.starts_with("[!").then_some(head)
                };
                if head(&was)? != head(&now)? {
                    return None;
                }
                was.remove(0);
                now.remove(0);
            }
            let (was, now) = (was.concat(), now.concat());
            if now.trim().is_empty() {
                return None;
            }
            let (written, held) = write_children_level(blocks, known, id);
            let edits = plan(&written, &held, &was, &now)
                .into_iter()
                .map(|planned| Edit {
                    within: Some(id.to_string()),
                    ..planned.edit
                })
                .collect();
            Some(edits)
        }
        TABLE => plan_in_table(blocks, by_id, known, block, was, now),
        _ => None,
    }
}

/// What the cells of a row of a table written as Markdown say; none for a
/// line that is not a row.
fn cells_of(line: &str) -> Option<Vec<String>> {
    let row = line.trim().strip_prefix('|')?;
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut escaped = false;
    for c in row.chars() {
        if c == '|' && !escaped {
            cells.push(std::mem::take(&mut cell).trim().to_string());
        } else {
            cell.push(c);
        }
        escaped = c == '\\' && !escaped;
    }
    // After the last bar there is nothing.
    cell.trim().is_empty().then_some(cells)
}

/// The edits that make the cells of the table `table` say `now` where
/// they said `was`: what is in each cell that changed, replaced. None
/// where the two are not the same table with other words in it (rows or
/// columns put in or taken away, another way for a column to line up),
/// and the table is to be made again whole.
fn plan_in_table(
    blocks: &[Value],
    by_id: &HashMap<&str, &Value>,
    known: &dyn Fn(&str) -> Option<String>,
    table: &Value,
    was: &[&str],
    now: &[&str],
) -> Option<Vec<Edit>> {
    let rows_of = |lines: &[&str]| {
        lines
            .iter()
            .map(|line| cells_of(line))
            .collect::<Option<Vec<_>>>()
    };
    let (mut was, mut now) = (rows_of(was)?, rows_of(now)?);
    // Under the first row, how the columns line up: to which side, which
    // the colons say. How many dashes there are says nothing, and changes
    // with how wide a column is written.
    let sides = |row: &[String]| -> Vec<(bool, bool)> {
        row.iter()
            .map(|cell| (cell.starts_with(':'), cell.ends_with(':')))
            .collect()
    };
    if was.len() < 2 || now.len() != was.len() || sides(&was[1]) != sides(&now[1]) {
        return None;
    }
    was.remove(1);
    now.remove(1);
    let property = table.get("table")?.get("property")?;
    let size = |name: &str| {
        property
            .get(name)
            .and_then(Value::as_u64)
            .map(|size| size as usize)
    };
    let (rows, columns) = (size("row_size")?, size("column_size")?);
    let cells: Vec<&str> = match table.get("table")?.get("cells").and_then(Value::as_array) {
        Some(cells) => cells.iter().filter_map(Value::as_str).collect(),
        None => table
            .get("children")?
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .collect(),
    };
    let fits = |table: &Vec<Vec<String>>| {
        table.len() == rows && table.iter().all(|row| row.len() == columns)
    };
    if !fits(&was) || !fits(&now) || cells.len() != rows * columns {
        return None;
    }
    let mut edits = Vec::new();
    for (at, (was, now)) in was.iter().flatten().zip(now.iter().flatten()).enumerate() {
        if was == now {
            continue;
        }
        let cell = cells[at];
        if by_id.get(cell)?.get("block_type")?.as_i64()? != TABLE_CELL {
            return None;
        }
        // Each block of a cell is written apart from the next by a break;
        // what only Feishu has among them stays, and is not written again.
        let (written, held) = write_children_level(blocks, known, cell);
        let kept: Vec<&str> = held
            .iter()
            .filter(|block| block.kept && !block.bytes.is_empty())
            .filter_map(|block| written.get(block.bytes.clone()))
            .collect();
        let said: Vec<String> = now
            .split("<br>")
            .map(|part| format!("{}\n", part.trim().replace("\\|", "|")))
            .collect();
        let said: Vec<&str> = said.iter().map(String::as_str).collect();
        let markdown = without_kept(&said, &kept)
            .into_iter()
            .filter(|part| !part.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        edits.push(Edit {
            within: Some(cell.to_string()),
            remove: 0..held.len(),
            markdown,
        });
    }
    Some(edits)
}

/// Blocks that go together: the ones whose lines in the text they stood
/// for overlap, as where that text was written another way than Feishu's.
#[derive(Debug, Clone)]
struct Unit {
    blocks: Range<usize>,
    lines: Range<usize>,
}

/// A stretch of lines changed from one text to the other.
#[derive(Debug, Clone)]
struct Hunk {
    was: Range<usize>,
    now: Range<usize>,
}

/// Changes that go together, with the units they touch.
#[derive(Debug, Clone)]
struct Group {
    lines: Range<usize>,
    hunks: Range<usize>,
    units: Option<Range<usize>>,
}

fn plan(written: &str, tops: &[TopBlock], stood_for: &str, text: &str) -> Vec<Planned> {
    let shown: Vec<&str> = written.split_inclusive('\n').collect();
    let was: Vec<&str> = stood_for.split_inclusive('\n').collect();
    let now: Vec<&str> = text.split_inclusive('\n').collect();

    // Where each block's lines are in the text it stood for: where Feishu's
    // way of writing them meets the user's, line for line, or between the
    // lines that meet around them where the two ways differ.
    let mut starts = Vec::with_capacity(shown.len() + 1);
    let mut at = 0;
    for line in &shown {
        starts.push(at);
        at += line.len();
    }
    starts.push(at);
    let line_of = |byte: usize| {
        starts
            .partition_point(|&start| start <= byte)
            .saturating_sub(1)
    };
    let line_from = |byte: usize| starts.partition_point(|&start| start < byte);
    let mut in_was = common_lines(&shown, &was);
    // Lines Feishu writes another way than the user do not meet: an item
    // after `-` for one after `*`, a row of a table lined up with spaces.
    // Where there are as many of them on both sides between two lines that
    // meet, blank where the others are blank, they are the same lines one
    // for one, and each block has its own: an item changed is then that
    // item, not all the items written another way with it.
    let (mut shown_from, mut was_from) = (0, 0);
    loop {
        let next = (shown_from..shown.len()).find_map(|line| Some((line, in_was[line]?)));
        let (shown_to, was_to) = next.unwrap_or((shown.len(), was.len()));
        let pairs = || (shown_from..shown_to).zip(was_from..was_to);
        let blank = |line: &str| line.trim().is_empty();
        if shown_to - shown_from == was_to.saturating_sub(was_from)
            && pairs().all(|(a, b)| blank(shown[a]) == blank(was[b]))
        {
            for (a, b) in pairs() {
                in_was[a] = Some(b);
            }
        }
        match next {
            Some((line, met)) => (shown_from, was_from) = (line + 1, met + 1),
            None => break,
        }
    }
    let mut after_met = vec![0; shown.len() + 1];
    for line in 0..shown.len() {
        after_met[line + 1] = in_was[line].map_or(after_met[line], |met| met + 1);
    }
    let mut next_met = vec![was.len(); shown.len() + 1];
    for line in (0..shown.len()).rev() {
        next_met[line] = in_was[line].unwrap_or(next_met[line + 1]);
    }
    let mut units: Vec<Unit> = Vec::new();
    for (ix, top) in tops.iter().enumerate() {
        let mut lines = if top.bytes.is_empty() {
            // Written as nothing, it is after all that comes before it.
            let at = after_met[line_from(top.bytes.start).min(shown.len())]
                .max(units.last().map_or(0, |unit| unit.lines.end));
            at..at
        } else {
            let first = line_of(top.bytes.start);
            let last = line_of(top.bytes.end - 1);
            let start = in_was[first].unwrap_or(after_met[first]);
            let end = in_was[last].map_or(next_met[last + 1], |met| met + 1);
            start..end.max(start)
        };
        if let Some(unit) = units.last() {
            lines.start = lines.start.max(unit.lines.start);
            lines.end = lines.end.max(lines.start);
        }
        match units.last_mut() {
            Some(unit) if lines.start < unit.lines.end => {
                unit.blocks.end = ix + 1;
                unit.lines.end = unit.lines.end.max(lines.end);
            }
            _ => units.push(Unit {
                blocks: ix..ix + 1,
                lines,
            }),
        }
    }

    // What is written for something that stays in Feishu as it is, as a
    // file brought back is written as a link: never sent as text of its
    // own, which would put the link beside the file.
    let kept_lines: Vec<&str> = tops
        .iter()
        .filter(|top| top.kept && !top.bytes.is_empty())
        .filter_map(|top| written.get(top.bytes.clone()))
        .collect();

    let hunks = changes(&was, &now);
    // Lines put in right under or right over a quote, a callout or a
    // table, and marked as its lines are, are lines of it: a row more of
    // the table, a line more of the quote. (Put in as a block of their
    // own they would be a table or a quote beside it.)
    let goes_on = |hunk: &Hunk| -> Option<usize> {
        if !hunk.was.is_empty() || hunk.now.is_empty() {
            return None;
        }
        let mark_of = |unit: &Unit| match tops[unit.blocks.end - 1].kind {
            QUOTE_CONTAINER | CALLOUT => Some('>'),
            TABLE => Some('|'),
            _ => None,
        };
        let marked = |line: &str, mark: char| line.trim_start().starts_with(mark);
        units.iter().position(|unit| {
            let Some(mark) = mark_of(unit).filter(|_| unit.blocks.len() == 1) else {
                return false;
            };
            (hunk.was.start == unit.lines.end && marked(now[hunk.now.start], mark))
                || (hunk.was.start == unit.lines.start
                    && !unit.lines.is_empty()
                    && marked(now[hunk.now.end - 1], mark))
        })
    };
    let touches = |unit: &Unit, lines: &Range<usize>| {
        if lines.is_empty() {
            unit.lines.start < lines.start && lines.start < unit.lines.end
        } else {
            unit.lines.start < lines.end && lines.start < unit.lines.end
        }
    };
    // Each change grows to the whole of the units it touches, and changes
    // that then meet are one.
    let mut groups: Vec<Group> = Vec::new();
    for (ix, hunk) in hunks.iter().enumerate() {
        let mut group = Group {
            lines: hunk.was.clone(),
            hunks: ix..ix + 1,
            units: None,
        };
        if let Some(unit) = goes_on(hunk) {
            group.lines = units[unit].lines.clone();
            group.units = Some(unit..unit + 1);
        }
        loop {
            if let Some(last) = groups.last()
                && (group.lines.start <= last.lines.end
                    || matches!((&last.units, &group.units), (Some(a), Some(b)) if b.start < a.end))
            {
                let last = groups.pop().unwrap();
                group.lines =
                    last.lines.start.min(group.lines.start)..last.lines.end.max(group.lines.end);
                group.hunks = last.hunks.start..group.hunks.end;
                group.units = match (last.units, group.units) {
                    (Some(a), Some(b)) => Some(a.start.min(b.start)..a.end.max(b.end)),
                    (a, b) => a.or(b),
                };
            }
            let touched: Vec<usize> = (0..units.len())
                .filter(|&unit| touches(&units[unit], &group.lines))
                .collect();
            let grown = match (touched.first(), touched.last()) {
                (Some(&first), Some(&last)) => {
                    let units_now = match &group.units {
                        Some(units) => units.start.min(first)..units.end.max(last + 1),
                        None => first..last + 1,
                    };
                    let lines = units[units_now.start].lines.start.min(group.lines.start)
                        ..units[units_now.end - 1].lines.end.max(group.lines.end);
                    Some((units_now, lines))
                }
                _ => None,
            };
            match grown {
                Some((units_now, lines))
                    if Some(&units_now) != group.units.as_ref() || lines != group.lines =>
                {
                    group.units = Some(units_now);
                    group.lines = lines;
                }
                _ => break,
            }
        }
        groups.push(group);
    }

    // Each group as an edit: its blocks, and the lines it is now.
    let delta = |hunk: &Hunk| hunk.now.len() as isize - hunk.was.len() as isize;
    let mut edits = Vec::new();
    let mut shift = 0isize;
    for group in groups {
        let grown: isize = hunks[group.hunks.clone()].iter().map(delta).sum();
        let start = (group.lines.start as isize + shift) as usize;
        let end = (group.lines.end as isize + shift + grown) as usize;
        shift += grown;
        let (start, end) = (start.min(now.len()), end.min(now.len()));
        let lines = without_kept(&now[start..end], &kept_lines);
        let markdown = without_blank_edges(&lines);
        let remove = match &group.units {
            Some(touched) => units[touched.start].blocks.start..units[touched.end - 1].blocks.end,
            None => {
                let at = units
                    .iter()
                    .take_while(|unit| unit.lines.end <= group.lines.start)
                    .last()
                    .map_or(0, |unit| unit.blocks.end);
                at..at
            }
        };
        // Nothing to put in, and nothing to take away but what stays all
        // the same: the link of a file or a card called something else.
        let only_kept = tops[remove.clone()].iter().all(|top| top.kept);
        if only_kept && markdown.is_empty() {
            continue;
        }
        edits.push(Planned {
            edit: Edit {
                within: None,
                remove,
                markdown,
            },
            was: group.lines.start.min(was.len())..group.lines.end.min(was.len()),
            now: start..end,
        });
    }
    edits
}

/// What the links of a line made of nothing but links are to, in the
/// order they come; none for any other line.
fn link_targets(line: &str) -> Option<Vec<&str>> {
    let mut rest = line.trim();
    let mut targets = Vec::new();
    while !rest.is_empty() {
        let named = rest.strip_prefix('[')?;
        let target = &named[named.find("](")? + 2..];
        // An address with spaces in it is between angle brackets.
        let end = match target.strip_prefix('<') {
            Some(inside) => inside.find(">)")? + 2,
            None => target.find(')')?,
        };
        targets.push(target[..end].trim_matches(['<', '>']));
        rest = target[end + 1..].trim_start();
    }
    (!targets.is_empty()).then_some(targets)
}

/// `lines` without those that are one of `kept` (each with the blank line
/// after it, where one went before it too). A line is one of them too
/// where it is the same links called something else: what stays in Feishu
/// is a file or a card, which the name the user gives its link here does
/// not change, and sent as text the line would be a link beside it.
fn without_kept<'t>(lines: &[&'t str], kept: &[&str]) -> Vec<&'t str> {
    let blank = |line: &str| line.trim().is_empty();
    let kept_targets: Vec<Vec<&str>> = kept.iter().filter_map(|line| link_targets(line)).collect();
    let is_kept = |line: &str| {
        kept.contains(&line) || link_targets(line).is_some_and(|to| kept_targets.contains(&to))
    };
    let mut out: Vec<&str> = Vec::with_capacity(lines.len());
    let mut skip_blank = false;
    for line in lines {
        if is_kept(line.trim_end_matches(['\n', '\r'])) {
            skip_blank = out.last().is_none_or(|last| blank(last));
            continue;
        }
        if skip_blank && blank(line) {
            skip_blank = false;
            continue;
        }
        skip_blank = false;
        out.push(line);
    }
    out
}

/// `lines` as one text, without the blank lines it starts and ends with.
fn without_blank_edges(lines: &[&str]) -> String {
    let blank = |line: &&str| line.trim().is_empty();
    let start = lines
        .iter()
        .position(|line| !blank(line))
        .unwrap_or(lines.len());
    let end = lines
        .iter()
        .rposition(|line| !blank(line))
        .map_or(start, |end| end + 1);
    let mut text: String = lines[start..end].concat();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// For each line of `base`, where `other` has it, if it is one of the
/// lines the two have in common. (As `markdown::merge` finds them; this
/// module stands apart from the rest of the app.)
fn common_lines(base: &[&str], other: &[&str]) -> Vec<Option<usize>> {
    let mut at = vec![None; base.len()];
    let deadline = Instant::now() + PATIENCE;
    for op in capture_diff_slices_deadline(Algorithm::Patience, base, other, Some(deadline)) {
        if let DiffOp::Equal {
            old_index,
            new_index,
            len,
        } = op
        {
            for line in 0..len {
                at[old_index + line] = Some(new_index + line);
            }
        }
    }
    at
}

/// The stretches of lines changed from `was` to `now`, in order.
fn changes(was: &[&str], now: &[&str]) -> Vec<Hunk> {
    let deadline = Instant::now() + PATIENCE;
    let mut hunks: Vec<Hunk> = Vec::new();
    for op in capture_diff_slices_deadline(Algorithm::Patience, was, now, Some(deadline)) {
        let (was_lines, now_lines) = match op {
            DiffOp::Equal { .. } => continue,
            DiffOp::Delete {
                old_index,
                old_len,
                new_index,
            } => (old_index..old_index + old_len, new_index..new_index),
            DiffOp::Insert {
                old_index,
                new_index,
                new_len,
            } => (old_index..old_index, new_index..new_index + new_len),
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => (
                old_index..old_index + old_len,
                new_index..new_index + new_len,
            ),
        };
        // Changes next to each other are one.
        match hunks.last_mut() {
            Some(last) if last.was.end == was_lines.start && last.now.end == now_lines.start => {
                last.was.end = was_lines.end;
                last.now.end = now_lines.end;
            }
            _ => hunks.push(Hunk {
                was: was_lines,
                now: now_lines,
            }),
        }
    }
    hunks
}

/// The request that takes the blocks at `range` of the top of `document`
/// away.
/// The request that takes the blocks `range` of those `parent` holds
/// away; the document's own are held by the block named as it is.
fn delete_request(
    token: &str,
    document: &str,
    parent: &str,
    range: Range<usize>,
) -> Result<Request<AsyncBody>> {
    let (document, parent) = (wire::percent(document), wire::percent(parent));
    let body = json!({ "start_index": range.start, "end_index": range.end });
    authorized(
        "DELETE",
        format!(
            "{OPEN}/open-apis/docx/v1/documents/{document}/blocks/{parent}/children/batch_delete?document_revision_id=-1"
        ),
        token,
    )
    .header("Content-Type", "application/json; charset=utf-8")
    .body(AsyncBody::from(body.to_string()))
    .context("没能写出删除段落的请求")
}

/// The request that has Feishu make blocks of `markdown`.
fn convert_request(token: &str, markdown: &str) -> Result<Request<AsyncBody>> {
    let body = json!({ "content_type": "markdown", "content": markdown });
    authorized(
        "POST",
        format!("{OPEN}/open-apis/docx/v1/documents/blocks/convert"),
        token,
    )
    .header("Content-Type", "application/json; charset=utf-8")
    .body(AsyncBody::from(body.to_string()))
    .context("没能写出转换内容的请求")
}

/// What Feishu made of some Markdown: the blocks at its top, by the names
/// it gave them for now, all the blocks, and the pictures among them with
/// the address each was written with.
#[derive(Debug, Clone, Default)]
struct Made {
    first: Vec<String>,
    blocks: Vec<Value>,
    pictures: HashMap<String, String>,
}

fn parse_made(body: &str) -> Result<Made> {
    let mut data = wire::data(body)?;
    let names = |value: Option<&Value>| -> Vec<String> {
        value
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|name| name.as_str().map(str::to_string))
            .collect()
    };
    let first = names(data.get("first_level_block_ids"));
    let pictures = data
        .get("block_id_to_image_urls")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|pair| {
            Some((
                pair.get("block_id")?.as_str()?.to_string(),
                pair.get("image_url")?.as_str()?.to_string(),
            ))
        })
        .collect();
    let blocks = match data.get_mut("blocks").map(Value::take) {
        Some(Value::Array(blocks)) => blocks,
        _ => Vec::new(),
    };
    Ok(Made {
        first,
        blocks,
        pictures,
    })
}

/// Makes what Feishu made fit to be put into a document, as its
/// documentation says: a table's merged cells and its list of cells are
/// Feishu's to say, and a picture's place is made empty and filled after.
/// What tells where a block was is not needed either.
fn made_ready(block: &mut Value) {
    if let Some(fields) = block.as_object_mut() {
        fields.remove("parent_id");
        fields.remove("revision_id");
    }
    match block.get("block_type").and_then(Value::as_i64) {
        Some(TABLE) => {
            if let Some(table) = block.get_mut("table").and_then(Value::as_object_mut) {
                table.remove("cells");
                if let Some(property) = table.get_mut("property").and_then(Value::as_object_mut) {
                    property.remove("merge_info");
                }
            }
        }
        Some(IMAGE) => block["image"] = json!({}),
        _ => {}
    }
}

/// The people mentioned in the blocks `tops[range]` takes away, and all
/// the blocks under them, in the order they come: each with what they are
/// written as (see [`mention_written`]) and the number Feishu has for them.
fn mentions_taken_away(
    by_id: &HashMap<&str, &Value>,
    tops: &[TopBlock],
    range: Range<usize>,
    people: &BTreeMap<String, String>,
) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for block in blocks_taken_away(by_id, tops, range) {
        for element in elements_anywhere(block) {
            if let Some(person) = element
                .get("mention_user")
                .and_then(|mention| mention.get("user_id"))
                .and_then(Value::as_str)
                .filter(|person| !person.is_empty())
            {
                found.push((mention_written(person, people), person.to_string()));
            }
        }
    }
    found
}

/// The blocks `tops[range]` takes away and all the blocks under them, in
/// the order they come; what only Feishu has among them stays, and is not
/// one of them.
fn blocks_taken_away<'v>(
    by_id: &HashMap<&str, &'v Value>,
    tops: &[TopBlock],
    range: Range<usize>,
) -> Vec<&'v Value> {
    let range = range.start.min(tops.len())..range.end.min(tops.len());
    let mut ahead: Vec<&str> = tops[range]
        .iter()
        .filter(|top| !top.kept)
        .rev()
        .map(|top| top.id.as_str())
        .collect();
    let (mut found, mut seen) = (Vec::new(), HashSet::new());
    while let Some(id) = ahead.pop() {
        let Some(&block) = by_id.get(id).filter(|_| seen.insert(id)) else {
            continue;
        };
        found.push(block);
        let children: Vec<&str> = block
            .get("children")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        ahead.extend(children.into_iter().rev());
    }
    found
}

/// The groups whose cards the blocks `tops[range]` takes away, and all
/// the blocks under them, show: how many cards of each.
fn chat_cards_taken_away(
    by_id: &HashMap<&str, &Value>,
    tops: &[TopBlock],
    range: Range<usize>,
) -> HashMap<String, usize> {
    let mut found = HashMap::new();
    for block in blocks_taken_away(by_id, tops, range) {
        if block.get("block_type").and_then(Value::as_i64) != Some(CHAT_CARD) {
            continue;
        }
        if let Some(chat) = block
            .get("chat_card")
            .and_then(|card| card.get("chat_id"))
            .and_then(Value::as_str)
            .filter(|chat| !chat.is_empty())
        {
            *found.entry(chat.to_string()).or_default() += 1;
        }
    }
    found
}

/// Makes the links to groups in what Feishu `made` of an edit their cards
/// again: a group's card is written as a link that opens the group (see
/// [`chat_of_link`]), which Feishu would make a link. A paragraph (or a
/// line of a quote) that is that link alone is made the card of its group
/// again, as long as a card of that group was among the blocks the edit
/// takes away, as many times as there were: a link the user wrote is not
/// made a card. Answers how many were.
fn with_chat_cards(made: &mut Made, chats: &mut HashMap<String, usize>) -> usize {
    let mut cards = 0;
    for ix in in_document_order(made) {
        let block = &made.blocks[ix];
        let key = match block.get("block_type").and_then(Value::as_i64) {
            Some(TEXT) => "text",
            Some(QUOTE) => "quote",
            _ => continue,
        };
        let has_children = block
            .get("children")
            .and_then(Value::as_array)
            .is_some_and(|children| !children.is_empty());
        let elements = block
            .get(key)
            .and_then(|content| content.get("elements"))
            .and_then(Value::as_array);
        let [element] = elements.map(Vec::as_slice).unwrap_or_default() else {
            continue;
        };
        let Some(chat) = element
            .get("text_run")
            .and_then(|run| run.get("text_element_style"))
            .and_then(|style| style.get("link"))
            .and_then(|link| link.get("url"))
            .and_then(Value::as_str)
            .and_then(chat_of_link)
            .filter(|_| !has_children)
        else {
            continue;
        };
        let Some(left) = chats.get_mut(&chat).filter(|left| **left > 0) else {
            continue;
        };
        *left -= 1;
        let id = block.get("block_id").cloned().unwrap_or_default();
        made.blocks[ix] = json!({
            "block_id": id,
            "block_type": CHAT_CARD,
            "chat_card": {"chat_id": chat},
        });
        cards += 1;
    }
    cards
}

/// Makes the words written for the people `mentions` has, in what Feishu
/// `made` of an edit, mentions of them again: what was a mention in the
/// blocks the edit takes away is one in those that take their place, as
/// long as its words are still there. Each is taken once, in the order
/// they come; words like them that were not a mention stay words, so that
/// no one is mentioned who was not before.
fn with_mentions(made: &mut Made, mentions: &[(String, String)]) {
    if mentions.is_empty() {
        return;
    }
    let mut waiting: HashMap<&str, VecDeque<&str>> = HashMap::new();
    for (written, person) in mentions {
        waiting
            .entry(written.as_str())
            .or_default()
            .push_back(person.as_str());
    }
    for ix in in_document_order(made) {
        let Some(fields) = made.blocks[ix].as_object_mut() else {
            continue;
        };
        for held in fields.values_mut() {
            let Some(elements) = held.get_mut("elements").and_then(Value::as_array_mut) else {
                continue;
            };
            let words = std::mem::take(elements);
            *elements = words
                .into_iter()
                .flat_map(|element| mentions_among(element, &mut waiting))
                .collect();
        }
    }
}

/// Where each block of `made` is in it, in the order the blocks come in
/// the document: each at the top, then what is under it.
fn in_document_order(made: &Made) -> Vec<usize> {
    let at: HashMap<&str, usize> = made
        .blocks
        .iter()
        .enumerate()
        .filter_map(|(ix, block)| Some((block.get("block_id")?.as_str()?, ix)))
        .collect();
    let mut order = Vec::new();
    let mut seen = HashSet::new();
    let mut ahead: Vec<&str> = made.first.iter().rev().map(String::as_str).collect();
    while let Some(id) = ahead.pop() {
        let Some(&ix) = at.get(id).filter(|_| seen.insert(id)) else {
            continue;
        };
        order.push(ix);
        let children: Vec<&str> = made.blocks[ix]
            .get("children")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        ahead.extend(children.into_iter().rev());
    }
    order
}

/// `element`, with the words in it for someone `waiting` has a mention for
/// made that mention, each taking the first of those for its words.
fn mentions_among(element: Value, waiting: &mut HashMap<&str, VecDeque<&str>>) -> Vec<Value> {
    let Some(content) = element
        .get("text_run")
        .and_then(|run| run.get("content"))
        .and_then(Value::as_str)
    else {
        return vec![element];
    };
    let style = element["text_run"].get("text_element_style").cloned();
    let styled = |mut item: Value| {
        if let Some(style) = &style {
            item["text_element_style"] = style.clone();
        }
        item
    };
    let mut pieces = Vec::new();
    let mut rest = content;
    loop {
        // The first words for anyone still waiting; the longest, where
        // two begin at the same place.
        let next = waiting
            .iter()
            .filter(|(_, people)| !people.is_empty())
            .filter_map(|(written, _)| Some((rest.find(written)?, *written)))
            .min_by(|a, b| a.0.cmp(&b.0).then(b.1.len().cmp(&a.1.len())));
        let Some((at, written)) = next else {
            break;
        };
        let person = waiting
            .get_mut(written)
            .and_then(VecDeque::pop_front)
            .unwrap_or_default();
        if at > 0 {
            pieces.push(json!({ "text_run": styled(json!({ "content": &rest[..at] })) }));
        }
        pieces.push(json!({ "mention_user": styled(json!({ "user_id": person })) }));
        rest = &rest[at + written.len()..];
    }
    if pieces.is_empty() {
        return vec![element];
    }
    if !rest.is_empty() {
        pieces.push(json!({ "text_run": styled(json!({ "content": rest })) }));
    }
    pieces
}

/// Where a highlight ends, in Markdown sent to be made blocks of. Feishu
/// leaves out `<mark>` and what it says, and keeps the words inside; so
/// each tag is sent as a character of the private use area instead, which
/// it keeps as it is, and its color is put back where the characters are
/// in what it made ([`with_highlights`]). A highlight of Feishu's color `n`
/// (1 to 15) starts with the character this many after this one.
///
/// Next to `_`, as in `<mark>__bold__</mark>`, the character is not enough:
/// Markdown takes `__` for emphasis only with a space or a punctuation mark
/// on its other side, which the tag was and the character is not. There
/// [`PADDED`] marks it instead, with [`PAD`] between it and the `_`, and
/// both are taken out after.
const HIGHLIGHT_END: char = '\u{E010}';
/// Where [`HIGHLIGHT_END`] and the characters after it stand for a tag
/// next to `_`, this many further on.
const PADDED: u32 = 0x10;
/// The punctuation mark put between such a character and the `_`.
const PAD: char = '\'';

/// What `ch` stands for in what Feishu made of Markdown with its highlights
/// marked: where a highlight starts (`Some(color)`) or ends (`None`), and
/// whether [`PAD`] was put next to it; `None` for a character that is only
/// itself.
fn highlight_marker(ch: char) -> Option<(Option<i64>, bool)> {
    let offset = (ch as u32).checked_sub(HIGHLIGHT_END as u32)?;
    let (offset, padded) = match offset {
        0..PADDED => (offset, false),
        PADDED..0x20 => (offset - PADDED, true),
        _ => return None,
    };
    Some(((offset > 0).then_some(i64::from(offset)), padded))
}

/// `markdown` with each `<mark …>` and `</mark>` in it, outside code,
/// written as the characters [`HIGHLIGHT_END`] tells of; `None` where it
/// has none, or has such characters of its own and is better sent as it
/// is.
fn highlights_marked(markdown: &str) -> Option<String> {
    if markdown.chars().any(|ch| highlight_marker(ch).is_some()) {
        return None;
    }
    let found = highlight_tags(markdown)?;
    let mut marked = String::with_capacity(markdown.len());
    let mut copied = 0;
    for (range, color) in found {
        // Only where the parser said, and in order.
        let Some(before) = markdown.get(copied..range.start) else {
            continue;
        };
        let Some(after) = markdown.get(range.end..) else {
            continue;
        };
        marked.push_str(before);
        let padded = match color {
            Some(_) => after.starts_with('_'),
            None => markdown[..range.start].ends_with('_'),
        };
        let offset = color.unwrap_or_default() as u32 + if padded { PADDED } else { 0 };
        let marker = char::from_u32(HIGHLIGHT_END as u32 + offset)?;
        match (color, padded) {
            (Some(_), true) => marked.extend([marker, PAD]),
            (None, true) => marked.extend([PAD, marker]),
            _ => marked.push(marker),
        }
        copied = range.end;
    }
    if copied == 0 {
        return None;
    }
    marked.push_str(&markdown[copied..]);
    Some(marked)
}

/// `markdown` without the `<mark …>` and `</mark>` in it, outside code:
/// as Feishu's import of Markdown takes it, which leaves them out and
/// keeps the words between. `None` where it has none.
fn without_highlights(markdown: &str) -> Option<String> {
    let found = highlight_tags(markdown)?;
    let mut plain = String::with_capacity(markdown.len());
    let mut copied = 0;
    for (range, _) in found {
        let Some(before) = markdown.get(copied..range.start) else {
            continue;
        };
        plain.push_str(before);
        copied = range.end;
    }
    if copied == 0 {
        return None;
    }
    plain.push_str(markdown.get(copied..)?);
    Some(plain)
}

/// The edits that give a document Feishu has just made of `text`, whose
/// blocks are `blocks`, the highlights of `text`. Feishu's import leaves
/// them out; made again as a push of a change makes them, the blocks that
/// say something highlighted have them. None where nothing is.
pub fn highlights_left_out(blocks: &[Value], text: &str) -> Vec<Edit> {
    match without_highlights(text) {
        Some(imported) => plan_update(blocks, &|_| None, &imported, text),
        None => Vec::new(),
    }
}

/// Where each `<mark …>` and `</mark>` is in `markdown`, outside code, in
/// the order they come: one that opens with the color of Feishu's it
/// stands for. `None` where there is none, or the text cannot be read.
fn highlight_tags(markdown: &str) -> Option<Vec<(Range<usize>, Option<i64>)>> {
    use markdown::{ParseOptions, mdast::Node};

    fn tags(node: &Node, found: &mut Vec<(Range<usize>, Option<i64>)>) {
        if let (Node::Html(html), Some(position)) = (node, node.position()) {
            let tag = html.value.trim().to_ascii_lowercase();
            let range = position.start.offset..position.end.offset;
            let opens = tag
                .strip_prefix("<mark")
                .is_some_and(|rest| rest.starts_with(|ch: char| ch == '>' || ch.is_whitespace()));
            if opens {
                found.push((range, Some(feishu_highlight(&html.value))));
            } else if tag.starts_with("</mark") {
                found.push((range, None));
            }
        }
        for child in node.children().into_iter().flatten() {
            tags(child, found);
        }
    }

    if !markdown.to_ascii_lowercase().contains("<mark") {
        return None;
    }
    let mut options = ParseOptions::gfm();
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    let root = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        markdown::to_mdast(markdown, &options)
    }))
    .ok()?
    .ok()?;
    let mut found = Vec::new();
    tags(&root, &mut found);
    found.sort_by_key(|(range, _)| range.start);
    (!found.is_empty()).then_some(found)
}

/// Gives the words between the characters [`highlights_marked`] wrote in
/// what Feishu `made` of the Markdown the color they stand for, and takes
/// the characters out. A highlight not ended goes on to the end of its
/// block, as a `<mark>` not closed does.
fn with_highlights(made: &mut Made) {
    let has_marker = |element: &Value| {
        element
            .get("text_run")
            .and_then(|run| run.get("content"))
            .and_then(Value::as_str)
            .is_some_and(|content| content.chars().any(|ch| highlight_marker(ch).is_some()))
    };
    for block in &mut made.blocks {
        let Some(fields) = block.as_object_mut() else {
            continue;
        };
        for held in fields.values_mut() {
            let Some(elements) = held.get_mut("elements").and_then(Value::as_array_mut) else {
                continue;
            };
            if elements.iter().any(has_marker) {
                *elements = highlighted(std::mem::take(elements));
            }
        }
    }
}

/// `elements`, the words of a block, with the characters that mark where
/// highlights are made the color of the words between them.
fn highlighted(elements: Vec<Value>) -> Vec<Value> {
    let mut color: Option<i64> = None;
    let mut out = Vec::with_capacity(elements.len());
    for mut element in elements {
        let Some(content) = element
            .get("text_run")
            .and_then(|run| run.get("content"))
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            // Someone mentioned, a formula: highlighted as words are.
            if let Some(color) = color
                && let Some(inner) = element
                    .as_object_mut()
                    .and_then(|fields| fields.values_mut().next())
                    .filter(|inner| inner.is_object())
            {
                inner["text_element_style"]["background_color"] = json!(color);
            }
            out.push(element);
            continue;
        };
        let style = element["text_run"].get("text_element_style").cloned();
        let push = |words: &mut String, color: Option<i64>, out: &mut Vec<Value>| {
            if words.is_empty() {
                return;
            }
            let mut run = json!({ "content": std::mem::take(words) });
            if let Some(style) = &style {
                run["text_element_style"] = style.clone();
            }
            if let Some(color) = color {
                run["text_element_style"]["background_color"] = json!(color);
            }
            out.push(json!({ "text_run": run }));
        };
        let mut words = String::new();
        let mut chars = content.chars().peekable();
        while let Some(ch) = chars.next() {
            let Some((next, padded)) = highlight_marker(ch) else {
                words.push(ch);
                continue;
            };
            if padded && next.is_none() && words.ends_with(PAD) {
                words.pop();
            }
            push(&mut words, color, &mut out);
            color = next;
            if padded && next.is_some() && chars.peek() == Some(&PAD) {
                chars.next();
            }
        }
        push(&mut words, color, &mut out);
    }
    out
}

/// The request that puts `descendants` at `index` of the top of
/// `document`, with `children` the first of them.
fn insert_request(
    token: &str,
    document: &str,
    parent: &str,
    index: usize,
    children: &[String],
    descendants: &[Value],
) -> Result<Request<AsyncBody>> {
    let (document, parent) = (wire::percent(document), wire::percent(parent));
    let body = json!({ "index": index, "children_id": children, "descendants": descendants });
    authorized(
        "POST",
        format!(
            "{OPEN}/open-apis/docx/v1/documents/{document}/blocks/{parent}/descendant?document_revision_id=-1"
        ),
        token,
    )
    .header("Content-Type", "application/json; charset=utf-8")
    .body(AsyncBody::from(body.to_string()))
    .context("没能写出插入段落的请求")
}

/// The blocks Feishu made of the ones put in, by the names they were put
/// in under.
fn parse_inserted(body: &str) -> Result<HashMap<String, String>> {
    let data = wire::data(body)?;
    Ok(data
        .get("block_id_relations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|pair| {
            Some((
                pair.get("temporary_block_id")?.as_str()?.to_string(),
                pair.get("block_id")?.as_str()?.to_string(),
            ))
        })
        .collect())
}

/// The blocks at the top of `made` in batches Feishu takes at once, each
/// with all the blocks under its own.
fn batches(made: &Made) -> Vec<(Vec<String>, Vec<Value>)> {
    let by_id: HashMap<&str, &Value> = made
        .blocks
        .iter()
        .filter_map(|block| Some((block.get("block_id")?.as_str()?, block)))
        .collect();
    let mut batches: Vec<(Vec<String>, Vec<Value>)> = Vec::new();
    let mut pictures_in_last = 0;
    for first in &made.first {
        // The block and every block under it, once each.
        let mut tree = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut ahead = vec![first.as_str()];
        while let Some(id) = ahead.pop() {
            let Some(block) = by_id.get(id) else {
                continue;
            };
            if !seen.insert(id) {
                continue;
            }
            tree.push((*block).clone());
            ahead.extend(
                block
                    .get("children")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            );
        }
        if tree.is_empty() {
            continue;
        }
        let pictures = tree
            .iter()
            .filter(|block| block.get("block_type").and_then(Value::as_i64) == Some(IMAGE))
            .count();
        let fits = batches.last().is_some_and(|(_, descendants)| {
            descendants.len() + tree.len() <= BLOCKS_AT_ONCE
                && pictures_in_last + pictures <= PICTURES_AT_ONCE
        });
        if fits {
            let (children, descendants) = batches.last_mut().unwrap();
            children.push(first.clone());
            descendants.extend(tree);
            pictures_in_last += pictures;
        } else {
            batches.push((vec![first.clone()], tree));
            pictures_in_last = pictures;
        }
    }
    batches
}

/// Asks Feishu for a change to a document, again where it says the changes
/// come too fast, and reads what it says.
async fn change(
    client: &Arc<dyn HttpClient>,
    request: impl Fn() -> Result<Request<AsyncBody>>,
    pause: &Pause,
) -> Result<String> {
    let mut tried = 0;
    loop {
        tried += 1;
        let answer = wire::ask(client, request()?, pause).await;
        let too_fast = match &answer {
            Ok(body) => {
                wire::data(body)
                    .err()
                    .and_then(|error| error.downcast_ref::<Refusal>().map(|refusal| refusal.code))
                    == Some(99991400)
            }
            Err(error) => format!("{error:#}").contains("HTTP 429"),
        };
        if !too_fast || tried >= TRIES {
            let body = answer?;
            wire::data(&body)?;
            return Ok(body);
        }
        pause(Duration::from_secs(u64::from(tried))).await;
    }
}

/// Fetches the picture at `address` on the network.
async fn fetch_from_network(
    client: &Arc<dyn HttpClient>,
    address: &str,
    pause: &Pause,
) -> Result<Vec<u8>> {
    let request = Request::builder()
        .method("GET")
        .uri(address)
        .follow_redirects(RedirectPolicy::FollowLimit(5))
        .body(AsyncBody::empty())
        .context("图片的地址不对")?;
    let read = async {
        let mut response = client.send(request).await.context("没能取到网上的图片")?;
        if !response.status().is_success() {
            bail!("网上的图片取不到（HTTP {}）", response.status().as_u16());
        }
        let mut bytes = Vec::new();
        response
            .body_mut()
            .take(LARGEST_PICTURE as u64 + 1)
            .read_to_end(&mut bytes)
            .await
            .context("网上的图片没有读完")?;
        if bytes.len() > LARGEST_PICTURE {
            bail!("图片超过 20 MB，飞书不收");
        }
        anyhow::Ok(bytes)
    };
    match futures::future::select(Box::pin(read), pause(FETCH_PATIENCE)).await {
        futures::future::Either::Left((bytes, _)) => bytes,
        futures::future::Either::Right(_) => bail!("网上的图片一直没取到"),
    }
}

/// The blocks an edit is among, in the order they come: what each is, and
/// the block that holds them.
struct Level<'a> {
    tops: Vec<TopBlock>,
    kinds: Vec<i64>,
    parent: &'a str,
    /// Whether that block is a cell of a table.
    cell: bool,
}

/// An empty paragraph, as what Feishu makes of Markdown is kept.
fn empty_paragraph() -> Made {
    Made {
        first: vec!["empty".to_string()],
        blocks: vec![json!({
            "block_id": "empty",
            "block_type": TEXT,
            "text": {"elements": [{"text_run": {"content": ""}}]},
            "children": [],
        })],
        pictures: HashMap::new(),
    }
}

/// Makes `edits` to `document`, whose blocks are `blocks`. Answers as well
/// whether the document was changed at all, which it may have been though
/// something failed after.
///
/// Nothing is taken away before what takes its place is in: Feishu makes
/// the blocks of every edit first, which changes nothing, and each edit
/// then puts its new blocks in before the old ones go. Whatever fails, the
/// document keeps all it said, at worst twice. The edits are made from the
/// last to the first, so that where each is stays where it was found.
pub async fn update(
    client: &Arc<dyn HttpClient>,
    token: &str,
    document: &str,
    blocks: &[Value],
    edits: &[Prepared],
    people: &BTreeMap<String, String>,
    pause: &Pause,
) -> (Result<Updated>, bool) {
    let by_id: HashMap<&str, &Value> = blocks
        .iter()
        .filter_map(|block| Some((block.get("block_id")?.as_str()?, block)))
        .collect();
    let kind_of = |id: &str| {
        by_id
            .get(id)
            .and_then(|block| block.get("block_type"))
            .and_then(Value::as_i64)
            .unwrap_or_default()
    };
    // The blocks each edit is among: the document's own, or those of the
    // block it is within.
    let levels: Vec<Level> = edits
        .iter()
        .map(|edit| {
            let tops = match &edit.within {
                Some(parent) => write_children_level(blocks, &|_| None, parent).1,
                None => write_top_level(blocks, &|_| None).1,
            };
            Level {
                kinds: tops.iter().map(|top| kind_of(&top.id)).collect(),
                tops,
                parent: edit.within.as_deref().unwrap_or(document),
                cell: edit
                    .within
                    .as_deref()
                    .is_some_and(|parent| kind_of(parent) == TABLE_CELL),
            }
        })
        .collect();
    let mut changed = false;
    let outcome = async {
        // What Feishu makes of each edit, before anything is changed, and
        // how many groups' cards it makes again.
        let mut made_for = Vec::with_capacity(edits.len());
        let mut cards_for = Vec::with_capacity(edits.len());
        for (edit, level) in edits.iter().zip(&levels) {
            let tops = &level.tops;
            if edit.markdown.trim().is_empty() {
                // A cell made empty holds an empty paragraph, as Feishu
                // has it: a cell with nothing in it at all is not one.
                made_for.push((level.cell && !edit.remove.is_empty()).then(empty_paragraph));
                cards_for.push(0);
                continue;
            }
            let marked = highlights_marked(&edit.markdown);
            let sent = marked.as_deref().unwrap_or(&edit.markdown);
            let mut made =
                parse_made(&change(client, || convert_request(token, sent), pause).await?)?;
            for block in &mut made.blocks {
                made_ready(block);
            }
            // Who was mentioned in what goes is mentioned in what comes.
            let mentions = mentions_taken_away(&by_id, tops, edit.remove.clone(), people);
            with_mentions(&mut made, &mentions);
            if marked.is_some() {
                with_highlights(&mut made);
            }
            // And a group's card that goes comes back from its link.
            let mut chats = chat_cards_taken_away(&by_id, tops, edit.remove.clone());
            cards_for.push(with_chat_cards(&mut made, &mut chats));
            made_for.push(Some(made));
        }

        let mut pictures: Vec<(String, String, usize)> = Vec::new();
        let mut made_once = false;
        for (ix, edit) in edits.iter().enumerate().rev() {
            let Level {
                tops,
                kinds,
                parent,
                ..
            } = &levels[ix];
            // The new blocks, where the old ones begin.
            let mut inserted = 0;
            if let Some(made) = made_for[ix].as_mut() {
                // A numbered item put after one of the document's own goes
                // on counting from it.
                let before = edit
                    .remove
                    .start
                    .checked_sub(1)
                    .and_then(|at| kinds.get(at));
                if before == Some(&ORDERED)
                    && let Some(first) = made.first.first().cloned()
                    && let Some(block) = made
                        .blocks
                        .iter_mut()
                        .find(|block| block.get("block_id").and_then(Value::as_str) == Some(&first))
                    && block.get("block_type").and_then(Value::as_i64) == Some(ORDERED)
                {
                    block["ordered"]["style"]["sequence"] = json!("auto");
                }
                let mut at = edit.remove.start;
                for (children, descendants) in batches(made) {
                    if made_once {
                        pause(BETWEEN_PICTURES).await;
                    }
                    let body = change(
                        client,
                        || insert_request(token, document, parent, at, &children, &descendants),
                        pause,
                    )
                    .await;
                    // Feishu lets only those in a group put its card in.
                    let body = if cards_for[ix] > 0 {
                        body.context(
                            "这次要把群名片放回飞书，只有群里的人才能放。如果你不在那个群里，\
                             把那一行群名片删掉再推送，飞书上的那张名片会一起去掉",
                        )?
                    } else {
                        body?
                    };
                    made_once = true;
                    changed = true;
                    at += children.len();
                    inserted += children.len();
                    let real = parse_inserted(&body)?;
                    for (made_id, address) in &made.pictures {
                        if let Some(place) = real.get(made_id) {
                            pictures.push((place.clone(), address.clone(), ix));
                        }
                    }
                }
            }
            // Then the old ones, after the new now, but for what only
            // Feishu has, from the last of them.
            let kept: Vec<usize> = edit
                .remove
                .clone()
                .filter(|&at| tops.get(at).is_some_and(|top| top.kept))
                .collect();
            let mut stretches = Vec::new();
            let mut start = edit.remove.start;
            for &at in kept.iter().chain(std::iter::once(&edit.remove.end)) {
                if start < at {
                    stretches.push(start + inserted..at + inserted);
                }
                start = at + 1;
            }
            for stretch in stretches.into_iter().rev() {
                if made_once {
                    pause(BETWEEN_PICTURES).await;
                }
                change(
                    client,
                    || delete_request(token, document, parent, stretch.clone()),
                    pause,
                )
                .await?;
                made_once = true;
                changed = true;
            }
        }

        // The pictures of what was put in, each to its place.
        let mut attached = Attached::default();
        for (place, address, ix) in &pictures {
            if made_once {
                pause(BETWEEN_PICTURES).await;
            }
            made_once = true;
            let local = edits[*ix]
                .files
                .iter()
                .find(|(name, _)| name == address)
                .map(|(_, bytes)| bytes.clone());
            let sent = async {
                let bytes = match local {
                    Some(bytes) => bytes,
                    None if ["http://", "https://"]
                        .iter()
                        .any(|scheme| address.to_ascii_lowercase().starts_with(scheme)) =>
                    {
                        fetch_from_network(client, address, pause).await?
                    }
                    None => bail!("找不到这张图片"),
                };
                let name = address
                    .rsplit('/')
                    .next()
                    .filter(|name| !name.is_empty())
                    .unwrap_or("picture.png")
                    .to_string();
                let picture = LocalPicture {
                    position: 0,
                    name,
                    bytes,
                };
                let uploaded = wire::ask_slowly(
                    client,
                    upload_request(token, document, place, &picture)?,
                    pause,
                )
                .await?;
                let file_token = wire::text_of(&wire::data(&uploaded)?, "file_token")?.to_string();
                change(
                    client,
                    || show_request(token, document, place, &file_token),
                    pause,
                )
                .await?;
                anyhow::Ok(())
            };
            match sent.await {
                Ok(()) => attached.attached += 1,
                Err(error) => {
                    attached.failed += 1;
                    attached
                        .trouble
                        .get_or_insert_with(|| format!("“{address}”：{error:#}"));
                }
            }
        }
        anyhow::Ok(Updated {
            places: edits.len(),
            pictures: attached,
        })
    }
    .await;
    (outcome, changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(content: &str) -> Value {
        json!({"text_run": {"content": content}})
    }

    /// A paragraph, a heading or an item, by `key`, saying `text`.
    fn block(id: &str, kind: i64, key: &str, text: &str) -> Value {
        json!({"block_id": id, "block_type": kind, key: {"elements": [run(text)], "style": {}}})
    }

    fn document(children: &[&str], mut blocks: Vec<Value>) -> Vec<Value> {
        blocks.insert(
            0,
            json!({"block_id": "doc", "block_type": 1, "children": children}),
        );
        blocks
    }

    /// The document as Feishu made it of [`WAS`]: the user's list after
    /// `*` is Feishu's after `-`, and its bold between `__` is `**`.
    fn feishu() -> Vec<Value> {
        let mut bold = block("p1", 2, "text", "");
        bold["text"]["elements"] = json!([
            run("这是 "),
            {"text_run": {"content": "重点", "text_element_style": {"bold": true}}},
            run(" 的一段"),
        ]);
        document(
            &["h", "b1", "b2", "p1", "board", "p2"],
            vec![
                block("h", 3, "heading1", "本周"),
                block("b1", 12, "bullet", "一"),
                block("b2", 12, "bullet", "二"),
                bold,
                json!({"block_id": "board", "block_type": 43, "board": {"token": "x"}}),
                block("p2", 2, "text", "第二段"),
            ],
        )
    }

    const WAS: &str = "# 本周\n\n* 一\n* 二\n\n这是 __重点__ 的一段\n\n第二段\n";

    fn plan_for(now: &str) -> Vec<Edit> {
        plan_update(&feishu(), &|_| None, WAS, now)
    }

    #[test]
    fn nothing_changed_is_nothing_to_do() {
        assert!(plan_for(WAS).is_empty());
    }

    #[test]
    fn a_changed_paragraph_replaces_its_block_alone() {
        let edits = plan_for("# 本周\n\n* 一\n* 二\n\n这是 __重点__ 的一段\n\n第二段，改过\n");
        assert_eq!(
            edits,
            [Edit {
                within: None,
                remove: 5..6,
                markdown: "第二段，改过\n".into(),
            }]
        );
        // Written the user's way, and changed: the block the bold is in.
        let edits = plan_for("# 本周\n\n* 一\n* 二\n\n这是 __重点__ 的一段，补充\n\n第二段\n");
        assert_eq!(
            edits,
            [Edit {
                within: None,
                remove: 3..4,
                markdown: "这是 __重点__ 的一段，补充\n".into(),
            }]
        );
    }

    #[test]
    fn an_item_changed_is_that_item_though_feishu_writes_the_list_another_way() {
        // `*` against `-`: no line of the list is as Feishu writes it, and
        // still there is a line for each item (2026-12-23; before, the
        // items written another way all went with the one changed, and
        // with them what was said about them in Feishu).
        let edits = plan_for("# 本周\n\n* 一\n* 二，改过\n\n这是 __重点__ 的一段\n\n第二段\n");
        assert_eq!(
            edits,
            [Edit {
                within: None,
                remove: 2..3,
                markdown: "* 二，改过\n".into(),
            }]
        );
        // An item more among them: put in, and none taken away.
        let edits = plan_for("# 本周\n\n* 一\n* 一点五\n* 二\n\n这是 __重点__ 的一段\n\n第二段\n");
        assert_eq!(
            edits,
            [Edit {
                within: None,
                remove: 2..2,
                markdown: "* 一点五\n".into(),
            }]
        );
    }

    #[test]
    fn what_is_added_goes_where_it_is_and_what_is_taken_away_goes() {
        let edits = plan_for(
            "新的开头\n\n# 本周\n\n* 一\n* 二\n\n这是 __重点__ 的一段\n\n第二段\n\n新的结尾\n",
        );
        assert_eq!(
            edits,
            [
                Edit {
                    within: None,
                    remove: 0..0,
                    markdown: "新的开头\n".into(),
                },
                Edit {
                    within: None,
                    remove: 6..6,
                    markdown: "新的结尾\n".into(),
                },
            ]
        );
        // The paragraph goes, and with it the blank line after it, which
        // reaches the board: that stays all the same (`kept`), and the
        // paragraph after it is not touched.
        let edits = plan_for("# 本周\n\n* 一\n* 二\n\n第二段\n");
        assert_eq!(edits.len(), 1);
        assert!(edits[0].remove.contains(&3) && !edits[0].remove.contains(&5));
        assert!(edits[0].markdown.is_empty());
    }

    #[test]
    fn a_line_written_for_what_stays_in_feishu_is_not_sent() {
        let link = "[演示.mp4](assets/演示.mp4)";
        let lines = [
            "前面\n",
            "\n",
            "[演示.mp4](assets/演示.mp4)\n",
            "\n",
            "后面\n",
        ];
        assert_eq!(without_kept(&lines, &[link]), ["前面\n", "\n", "后面\n"]);
        assert_eq!(without_kept(&lines[2..], &[link]), ["后面\n"]);
        // Called something else here, it is the same file all the same:
        // sent as text, the line would be a link beside the file.
        let renamed = ["[我的演示](assets/演示.mp4)\n"];
        assert!(without_kept(&renamed, &[link]).is_empty());
        // A link to something else is the user's own line, and so is the
        // same link with words around it.
        let other = [
            "[演示.mp4](assets/另一个.mp4)\n",
            "看 [演示.mp4](assets/演示.mp4)\n",
        ];
        assert_eq!(without_kept(&other, &[link]), other);
        // Addresses between angle brackets, and several links in a line.
        assert_eq!(
            link_targets("[a](<assets/演示 (1).mp4>) [b](x)"),
            Some(vec!["assets/演示 (1).mp4", "x"])
        );
        assert_eq!(link_targets("[a](x) 和 [b](y)"), None);
        assert_eq!(link_targets("文字"), None);
    }

    #[test]
    fn what_only_feishu_has_is_in_the_stretch_but_kept() {
        // Both paragraphs around the board changed: one edit from the first
        // to the last, the board among what it covers; `update` keeps it.
        let edits = plan_for("# 本周\n\n* 一\n* 二\n\n这是 __重点__ 的一段，改\n第二段，也改\n");
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].remove, 3..6);
        let (_, tops) = write_top_level(&feishu(), &|_| None);
        assert!(tops[4].kept && !tops[3].kept && !tops[5].kept);
    }

    /// A block that holds `children`, and says nothing itself.
    fn holding(id: &str, kind: i64, key: &str, children: &[&str]) -> Value {
        json!({"block_id": id, "block_type": kind, key: {}, "children": children})
    }

    fn within(id: &str, remove: Range<usize>, markdown: &str) -> Edit {
        Edit {
            within: Some(id.into()),
            remove,
            markdown: markdown.into(),
        }
    }

    #[test]
    fn a_line_of_a_quote_changed_is_changed_in_the_quote() {
        // A quote as a meeting's notes have one: a paragraph, the card of
        // a group, a paragraph.
        let link = "https://applink.feishu.cn/client/chat/open?openChatId=oc_g";
        let notes = document(
            &["p", "q", "after"],
            vec![
                block("p", 2, "text", "前面"),
                holding("q", QUOTE_CONTAINER, "quote_container", &["qa", "cc", "qb"]),
                block("qa", 2, "text", "参会人"),
                json!({"block_id": "cc", "block_type": 20, "chat_card": {"chat_id": "oc_g"}}),
                block("qb", 2, "text", "222"),
                block("after", 2, "text", "后面"),
            ],
        );
        let known = |chat: &str| (chat == "oc_g").then(|| link.to_string());
        let (was, _) = write_top_level(&notes, &known);
        assert_eq!(
            was,
            format!("前面\n\n> 参会人\n>\n> [群名片]({link})\n>\n> 222\n\n后面\n")
        );
        let plan = |now: &str| plan_update(&notes, &known, &was, now);

        // One line: its block alone, among the quote's.
        assert_eq!(
            plan(&was.replace("> 222", "> 333")),
            [within("q", 2..3, "333\n")]
        );
        // A line put in, and one taken away; the card is no line to send.
        assert_eq!(
            plan(&was.replace("> 222", "> 222\n>\n> 新的一行")),
            [within("q", 3..3, "新的一行\n")]
        );
        assert_eq!(
            plan(&was.replace("> 参会人\n>\n", "")),
            [within("q", 0..1, "")]
        );
        assert_eq!(
            plan(
                &was.replace("> 参会人", "> 参会人，改")
                    .replace("> 222", "> 333")
            ),
            [
                within("q", 0..1, "参会人，改\n"),
                within("q", 2..3, "333\n")
            ]
        );
        // Written without the space after the mark, it is the same quote.
        assert_eq!(
            plan(&was.replace("> 222", ">333")),
            [within("q", 2..3, "333\n")]
        );
        // In the quote and outside it: each where it is.
        assert_eq!(
            plan(&was.replace("> 222", "> 333").replace("后面", "后面，改")),
            [
                within("q", 2..3, "333\n"),
                Edit {
                    within: None,
                    remove: 2..3,
                    markdown: "后面，改\n".into(),
                },
            ]
        );
        // The card's link called something else is nothing to change.
        assert_eq!(plan(&was.replace("[群名片]", "[产品群]")), []);

        // No longer written as a quote all through, the quote is made
        // again whole, as before.
        let whole = plan(&was.replace("> 222", "> 333\n接着写的"));
        assert_eq!(whole.len(), 1);
        assert_eq!((&whole[0].within, whole[0].remove.clone()), (&None, 1..2));
        assert!(whole[0].markdown.starts_with("> 参会人\n"));
        // And so where nothing of it is left.
        let gone = plan("前面\n\n后面\n");
        assert_eq!((&gone[0].within, gone[0].remove.clone()), (&None, 1..2));
    }

    #[test]
    fn what_is_in_a_callout_is_changed_in_it_and_its_kind_makes_it_again() {
        let noted = document(
            &["c"],
            vec![
                json!({"block_id": "c", "block_type": CALLOUT,
                       "callout": {"background_color": 5}, "children": ["ca", "cb"]}),
                block("ca", 2, "text", "第一行"),
                block("cb", 2, "text", "第二行"),
            ],
        );
        let (was, _) = write_top_level(&noted, &|_| None);
        let head = was.lines().next().unwrap().to_string();
        assert!(head.starts_with("> [!"), "{was}");
        assert_eq!(was, format!("{head}\n> 第一行\n>\n> 第二行\n"));
        let plan = |now: &str| plan_update(&noted, &|_| None, &was, now);
        assert_eq!(
            plan(&was.replace("第二行", "第二行，改")),
            [within("c", 1..2, "第二行，改\n")]
        );
        // Another kind of callout is another callout.
        let other = if head.contains("NOTE") {
            "> [!WARNING]"
        } else {
            "> [!NOTE]"
        };
        let again = plan(&was.replace(&head, other));
        assert_eq!((&again[0].within, again[0].remove.clone()), (&None, 0..1));
    }

    #[test]
    fn a_cell_changed_is_changed_in_the_table() {
        let cell = |id: &str, said: &str| {
            let text = format!("{id}t");
            [
                holding(id, TABLE_CELL, "table_cell", &[text.as_str()]),
                block(&text, 2, "text", said),
            ]
        };
        let mut blocks = vec![json!({
            "block_id": "t", "block_type": TABLE, "children": ["c1", "c2", "c3", "c4"],
            "table": {"cells": ["c1", "c2", "c3", "c4"],
                      "property": {"row_size": 2, "column_size": 2}},
        })];
        for (id, said) in [("c1", "名字"), ("c2", "数量"), ("c3", "苹果"), ("c4", "3")] {
            blocks.extend(cell(id, said));
        }
        let table = document(&["t"], blocks);
        let (shown, _) = write_top_level(&table, &|_| None);
        assert_eq!(shown, "| 名字 | 数量 |\n| --- | --- |\n| 苹果 | 3 |\n");
        // As the user keeps it: the columns lined up with spaces.
        let was = "| 名字 | 数量 |\n| ---- | ---- |\n| 苹果 | 3    |\n";
        let plan = |now: &str| plan_update(&table, &|_| None, was, now);

        assert_eq!(
            plan(&was.replace("| 3    |", "| 5    |")),
            [within("c4", 0..1, "5\n")]
        );
        // Two cells; one of several blocks, and a bar that is not one.
        assert_eq!(
            plan("| 名字 | 数量 |\n| ---- | ---- |\n| 青苹果 | 3<br>约 \\| 斤 |\n"),
            [
                within("c3", 0..1, "青苹果\n"),
                within("c4", 0..1, "3\n\n约 | 斤\n")
            ]
        );
        // Made empty: what was in it goes, and `update` puts an empty
        // paragraph there.
        assert_eq!(
            plan(&was.replace("| 3    |", "|      |")),
            [within("c4", 0..1, "")]
        );
        // Only lined up another way: nothing changed. So it is with a cell
        // that grew and the dashes under the first row grown with it, as
        // this app lines a table up when a cell of it is written.
        assert_eq!(plan("|名字|数量|\n|----|----|\n|苹果|3|\n"), []);
        assert_eq!(
            plan("| 名字   | 数量 |\n| ------ | ---- |\n| 青苹果 | 3    |\n"),
            [within("c3", 0..1, "青苹果\n")]
        );

        // A row more, or a column lined up another way: the table is made
        // again, as before.
        for now in [
            "| 名字 | 数量 |\n| ---- | ---- |\n| 苹果 | 3    |\n| 梨 | 1 |\n",
            "| 名字 | 数量 |\n| ---- | ---: |\n| 苹果 | 3    |\n",
        ] {
            let again = plan(now);
            assert_eq!(again.len(), 1, "{now}");
            assert_eq!((&again[0].within, again[0].remove.clone()), (&None, 0..1));
        }
    }

    #[test]
    fn a_file_called_something_else_is_nothing_to_change() {
        let with_file = document(
            &["p", "v", "q"],
            vec![
                block("p", 2, "text", "前面"),
                json!({"block_id": "v", "block_type": 23, "children": [],
                       "file": {"token": "tokV", "name": "演示.mp4", "view_type": 2}}),
                block("q", 2, "text", "后面"),
            ],
        );
        let known = |token: &str| (token == "tokV").then(|| "assets/演示.mp4".to_string());
        let (was, tops) = write_top_level(&with_file, &known);
        assert_eq!(was, "前面\n\n[演示.mp4](assets/演示.mp4)\n\n后面\n");
        assert!(tops[1].kept);
        // The link named otherwise: the file in Feishu is as it was, and
        // there is no edit of nothing to count as a place changed.
        let renamed = was.replace("[演示.mp4]", "[我的演示]");
        assert_eq!(plan_update(&with_file, &known, &was, &renamed), []);
        // With the paragraph after it changed as well, that alone.
        let more = renamed.replace("后面", "后面，改");
        assert_eq!(
            plan_update(&with_file, &known, &was, &more),
            [Edit {
                within: None,
                remove: 2..3,
                markdown: "后面，改\n".into(),
            }]
        );
        // And the same after a push kept the new name as what stood for it.
        assert_eq!(plan_update(&with_file, &known, &renamed, &renamed), []);
        assert_eq!(
            plan_update(&with_file, &known, &renamed, &more),
            [Edit {
                within: None,
                remove: 2..3,
                markdown: "后面，改\n".into(),
            }]
        );
        // Taken out here, the file stays in Feishu: nothing to do either.
        assert_eq!(plan_update(&with_file, &known, &was, "前面\n\n后面\n"), []);
    }

    #[test]
    fn a_document_that_was_empty_gets_all_of_the_text() {
        let empty = document(&[], Vec::new());
        assert_eq!(
            plan_update(&empty, &|_| None, "", "# 标题\n\n正文\n"),
            [Edit {
                within: None,
                remove: 0..0,
                markdown: "# 标题\n\n正文\n".into(),
            }]
        );
        // And one made empty loses all of its own, the board aside.
        let edits = plan_update(&feishu(), &|_| None, WAS, "");
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].remove, 0..6);
        assert!(edits[0].markdown.is_empty());
    }

    #[test]
    fn a_document_changed_in_feishu_is_told_from_one_that_was_not() {
        let then = feishu();
        assert!(is_unchanged(&then, &then, &|_| None));
        let mut now = feishu();
        now[6]["text"]["elements"][0]["text_run"]["content"] = json!("第二段，飞书里改的");
        assert!(!is_unchanged(&now, &then, &|_| None));
        let mut moved = feishu();
        moved[0]["children"] = json!(["h", "b1", "b2", "p2", "board", "p1"]);
        assert!(!is_unchanged(&moved, &then, &|_| None));
    }

    #[test]
    fn a_groups_card_that_goes_comes_back_from_its_link() {
        let card = |id: &str, chat: &str| json!({"block_id": id, "block_type": 20, "chat_card": {"chat_id": chat}});
        let blocks = document(
            &["q", "c0", "p"],
            vec![
                json!({"block_id": "q", "block_type": 34, "children": ["qa", "c1", "qb"],
                       "quote_container": {}}),
                block("qa", 2, "text", "参会人"),
                card("c1", "oc_one"),
                block("qb", 2, "text", "222"),
                card("c0", "oc_top"),
                block("p", 2, "text", "后面"),
            ],
        );
        let (_, tops) = write_top_level(&blocks, &|_| None);
        let by_id: HashMap<&str, &Value> = blocks
            .iter()
            .filter_map(|block| Some((block.get("block_id")?.as_str()?, block)))
            .collect();
        // The one in the quote goes with it; the one at the top is
        // Feishu's to keep, and does not.
        let mut chats = chat_cards_taken_away(&by_id, &tops, 0..3);
        assert_eq!(chats, HashMap::from([("oc_one".to_string(), 1)]));

        // What Feishu made of the quote: a line of its own each, the link
        // spelled as Feishu spells it.
        let linked = |words: &str, chat: &str| {
            let url = format!(
                "https%3A%2F%2Fapplink.feishu.cn%2Fclient%2Fchat%2Fopen%3FopenChatId%3D{chat}"
            );
            json!({"text_run": {"content": words, "text_element_style": {"link": {"url": url}}}})
        };
        let quote = |id: &str, elements: Value| json!({"block_id": id, "block_type": 15, "quote": {"elements": elements}});
        let mut made = Made {
            first: ["a", "e", "b", "c", "d"].map(String::from).to_vec(),
            blocks: vec![
                quote("a", json!([run("参会人")])),
                // Among words, the link stays a link.
                quote("e", json!([run("看 "), linked("群名片", "oc_one")])),
                // Alone, it is the card again, whatever its words now say.
                quote("b", json!([linked("我们的群", "oc_one")])),
                // But only as many times as there were cards.
                quote("c", json!([linked("群名片", "oc_one")])),
                // And one the user wrote to a group with no card is a link.
                json!({"block_id": "d", "block_type": 2,
                       "text": {"elements": [linked("群名片", "oc_other")]}}),
            ],
            pictures: HashMap::new(),
        };
        let before = made.blocks.clone();
        assert_eq!(with_chat_cards(&mut made, &mut chats), 1);
        assert_eq!(
            made.blocks[2],
            json!({"block_id": "b", "block_type": 20, "chat_card": {"chat_id": "oc_one"}})
        );
        for ix in [0, 1, 3, 4] {
            assert_eq!(made.blocks[ix], before[ix]);
        }
    }

    #[test]
    fn who_was_mentioned_in_what_goes_is_mentioned_in_what_comes() {
        let mention = |person: &str| json!({"mention_user": {"user_id": person}});
        let mut attendees = block("p", 2, "text", "");
        attendees["text"]["elements"] = json!([
            run("参会人："),
            mention("ou_me"),
            run(" "),
            mention("ou_a"),
            run(" "),
            mention("ou_b"),
        ]);
        let mut cell_text = block("ct", 2, "text", "");
        cell_text["text"]["elements"] = json!([mention("ou_c")]);
        let blocks = document(
            &["p", "t", "q"],
            vec![
                attendees,
                json!({"block_id": "t", "block_type": 31, "children": ["c"],
                       "table": {"cells": ["c"], "property": {"row_size": 1, "column_size": 1}}}),
                json!({"block_id": "c", "block_type": 32, "children": ["ct"], "table_cell": {}}),
                cell_text,
                block("q", 2, "text", "后面一段"),
            ],
        );
        let (_, tops) = write_top_level(&blocks, &|_| None);
        let by_id: HashMap<&str, &Value> = blocks
            .iter()
            .filter_map(|block| Some((block.get("block_id")?.as_str()?, block)))
            .collect();
        let people = BTreeMap::from([("ou_me".to_string(), "王小明".to_string())]);
        // The ones under a table's cells too, in the order they come.
        let taken = mentions_taken_away(&by_id, &tops, 0..2, &people);
        let named = |written: &str, person: &str| (written.to_string(), person.to_string());
        assert_eq!(
            taken,
            [
                named("@王小明", "ou_me"),
                named("@某人", "ou_a"),
                named("@某人", "ou_b"),
                named("@某人", "ou_c"),
            ]
        );
        assert!(mentions_taken_away(&by_id, &tops, 2..3, &people).is_empty());

        // The user changed the line, moved themselves to the end, and wrote
        // someone of their own, who is not mentioned for it.
        let mut made = Made {
            first: vec!["n".into()],
            blocks: vec![
                json!({"block_id": "n", "block_type": 2, "text": {"elements": [
                    {"text_run": {"content": "参会人：@某人 @某人 @王小明，还有 @某人 和 @李四",
                                  "text_element_style": {"bold": true}}},
                ]}}),
            ],
            pictures: HashMap::new(),
        };
        with_mentions(&mut made, &taken[..3]);
        let bold = json!({"bold": true});
        let words =
            |content: &str| json!({"text_run": {"content": content, "text_element_style": bold}});
        let person =
            |id: &str| json!({"mention_user": {"user_id": id, "text_element_style": bold}});
        assert_eq!(
            made.blocks[0]["text"]["elements"],
            json!([
                words("参会人："),
                person("ou_a"),
                words(" "),
                person("ou_b"),
                words(" "),
                person("ou_me"),
                words("，还有 @某人 和 @李四"),
            ])
        );

        // Nothing mentioned before, nothing mentioned now.
        let mut plain = Made {
            first: vec!["n".into()],
            blocks: vec![json!({"block_id": "n", "block_type": 2,
                                "text": {"elements": [run("找 @某人")]}})],
            pictures: HashMap::new(),
        };
        with_mentions(&mut plain, &[]);
        assert_eq!(
            plain.blocks[0]["text"]["elements"],
            json!([run("找 @某人")])
        );
    }

    #[test]
    fn what_feishu_made_is_made_ready_and_put_in_in_batches() {
        let made = parse_made(
            &json!({"code": 0, "data": {
                "first_level_block_ids": ["t", "p"],
                "blocks": [
                    {"block_id": "t", "parent_id": "", "revision_id": 0, "block_type": 31,
                     "children": ["c"],
                     "table": {"cells": ["c"], "property": {"row_size": 1, "column_size": 1,
                               "merge_info": [{"row_span": 1, "col_span": 1}]}}},
                    {"block_id": "c", "block_type": 32, "children": ["ct"], "table_cell": {}},
                    {"block_id": "ct", "block_type": 2, "text": {"elements": [run("格")]}},
                    {"block_id": "p", "block_type": 27, "image": {"token": "", "width": 100}},
                ],
                "block_id_to_image_urls": [{"block_id": "p", "image_url": "fasttext-picture-1.png"}],
            }})
            .to_string(),
        )
        .unwrap();
        assert_eq!(made.first, ["t", "p"]);
        assert_eq!(made.pictures["p"], "fasttext-picture-1.png");
        let mut ready = made.clone();
        for block in &mut ready.blocks {
            made_ready(block);
        }
        assert!(ready.blocks[0].get("parent_id").is_none());
        assert!(ready.blocks[0]["table"].get("cells").is_none());
        assert!(
            ready.blocks[0]["table"]["property"]
                .get("merge_info")
                .is_none()
        );
        assert_eq!(ready.blocks[0]["table"]["property"]["row_size"], 1);
        assert_eq!(ready.blocks[3]["image"], json!({}));
        let batched = batches(&ready);
        assert_eq!(batched.len(), 1);
        assert_eq!(batched[0].0, ["t", "p"]);
        assert_eq!(batched[0].1.len(), 4);

        // More pictures than Feishu takes at once go in more than one.
        let many = Made {
            first: (0..25).map(|ix| format!("p{ix}")).collect(),
            blocks: (0..25)
                .map(|ix| json!({"block_id": format!("p{ix}"), "block_type": 27, "image": {}}))
                .collect(),
            pictures: HashMap::new(),
        };
        let batched = batches(&many);
        assert_eq!(batched.len(), 2);
        assert_eq!(batched[0].0.len(), PICTURES_AT_ONCE);
    }

    #[test]
    fn the_requests_say_what_feishu_documents() {
        let delete = delete_request("u-1", "doc1", "doc1", 2..5).unwrap();
        assert_eq!(delete.method(), "DELETE");
        assert_eq!(
            delete.uri().to_string(),
            "https://open.feishu.cn/open-apis/docx/v1/documents/doc1/blocks/doc1/children/batch_delete?document_revision_id=-1"
        );
        let convert = convert_request("u-1", "# 标题\n").unwrap();
        assert_eq!(
            convert.uri().to_string(),
            "https://open.feishu.cn/open-apis/docx/v1/documents/blocks/convert"
        );
        let insert = |parent: &str| {
            insert_request(
                "u-1",
                "doc1",
                parent,
                3,
                &["a".into()],
                &[json!({"block_id": "a"})],
            )
            .unwrap()
        };
        assert_eq!(insert("doc1").method(), "POST");
        assert!(
            insert("doc1")
                .uri()
                .to_string()
                .ends_with("/blocks/doc1/descendant?document_revision_id=-1")
        );
        // Among the blocks a block of the document holds: that block's.
        assert!(
            insert("quote1")
                .uri()
                .to_string()
                .ends_with("/documents/doc1/blocks/quote1/descendant?document_revision_id=-1")
        );
        assert!(
            delete_request("u-1", "doc1", "quote1", 0..1)
                .unwrap()
                .uri()
                .to_string()
                .ends_with(
                    "/documents/doc1/blocks/quote1/children/batch_delete?document_revision_id=-1"
                )
        );
        let insert = insert("doc1");
        assert_eq!(insert.headers()["Authorization"], "Bearer u-1");
        let relations = parse_inserted(
            &json!({"code": 0, "data": {"block_id_relations": [
                {"temporary_block_id": "a", "block_id": "doxcnA"},
            ]}})
            .to_string(),
        )
        .unwrap();
        assert_eq!(relations["a"], "doxcnA");
    }

    #[test]
    fn highlights_are_sent_as_characters_feishu_keeps() {
        let marked = highlights_marked(
            "前 <mark style=\"background-color: #4ade8066\">绿</mark> 后 <MARK>黄</MARK> `<mark>代码</mark>`\n",
        )
        .unwrap();
        assert_eq!(
            marked,
            "前 \u{E014}绿\u{E010} 后 \u{E013}黄\u{E010} `<mark>代码</mark>`\n"
        );
        // Next to `_`, with a mark that lets `__` stay emphasis.
        assert_eq!(
            highlights_marked("<mark>__粗__</mark>和<mark>_斜_</mark>\n").unwrap(),
            "\u{E023}'__粗__'\u{E020}和\u{E023}'_斜_'\u{E020}\n"
        );
        // In code, and nowhere, there is nothing to mark.
        assert_eq!(highlights_marked("```\n<mark>代码</mark>\n```\n"), None);
        assert_eq!(highlights_marked("没有高亮\n"), None);
        // Text that has such characters of its own is sent as it is.
        assert_eq!(highlights_marked("\u{E013}<mark>黄</mark>\n"), None);
    }

    #[test]
    fn what_feishu_made_of_marked_highlights_has_their_colors() {
        let bold = json!({"bold": true});
        let mut made = Made {
            first: vec!["n".into()],
            blocks: vec![
                json!({"block_id": "n", "block_type": 2, "text": {"elements": [
                    run("前\u{E015}蓝"),
                    {"text_run": {"content": "粗", "text_element_style": bold}},
                    {"mention_user": {"user_id": "ou_a"}},
                    run("\u{E010}后\u{E011}红到头"),
                ]}}),
                // As Feishu made `<mark>__粗__</mark>'s'`: the marks put
                // next to `_` go, the user's own stay.
                json!({"block_id": "m", "block_type": 2, "text": {"elements": [
                    run("\u{E023}'"),
                    {"text_run": {"content": "粗", "text_element_style": bold}},
                    run("'\u{E020}'s'"),
                ]}}),
            ],
            pictures: HashMap::new(),
        };
        with_highlights(&mut made);
        assert_eq!(
            made.blocks[0]["text"]["elements"],
            json!([
                run("前"),
                {"text_run": {"content": "蓝", "text_element_style": {"background_color": 5}}},
                {"text_run": {"content": "粗",
                              "text_element_style": {"bold": true, "background_color": 5}}},
                {"mention_user": {"user_id": "ou_a", "text_element_style": {"background_color": 5}}},
                run("后"),
                {"text_run": {"content": "红到头", "text_element_style": {"background_color": 1}}},
            ])
        );
        assert_eq!(
            made.blocks[1]["text"]["elements"],
            json!([
                {"text_run": {"content": "粗",
                              "text_element_style": {"bold": true, "background_color": 3}}},
                run("'s'"),
            ])
        );
    }
}
