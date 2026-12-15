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

use std::{
    collections::HashMap,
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
    blocks::{TopBlock, write_top_level},
    pictures::{Attached, BETWEEN_PICTURES, LARGEST_PICTURE, LocalPicture, show_request, upload_request},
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

/// What kind of block an item of a numbered list is.
const ORDERED: i64 = 13;
/// What kind a picture is, and a table.
const IMAGE: i64 = 27;
const TABLE: i64 = 31;

/// A change to the blocks at the top of a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// The blocks that go, by where they are in the document now. What
    /// only Feishu has among them stays (see [`TopBlock::kept`]).
    pub remove: Range<usize>,
    /// The Markdown whose blocks take their place; empty for none.
    pub markdown: String,
}

/// An edit made ready to send: its Markdown with the pictures of this
/// machine under names of their own (as in a push), and those pictures.
#[derive(Debug, Clone, Default)]
pub struct Prepared {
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
    plan(&written, &tops, stood_for, text)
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

fn plan(written: &str, tops: &[TopBlock], stood_for: &str, text: &str) -> Vec<Edit> {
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
    let line_of = |byte: usize| starts.partition_point(|&start| start <= byte).saturating_sub(1);
    let line_from = |byte: usize| starts.partition_point(|&start| start < byte);
    let in_was = common_lines(&shown, &was);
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

    let hunks = changes(&was, &now);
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
        loop {
            if let Some(last) = groups.last()
                && (group.lines.start <= last.lines.end
                    || matches!((&last.units, &group.units), (Some(a), Some(b)) if b.start < a.end))
            {
                let last = groups.pop().unwrap();
                group.lines = last.lines.start.min(group.lines.start)..last.lines.end.max(group.lines.end);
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
        let markdown = without_blank_edges(&now[start.min(now.len())..end.min(now.len())]);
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
        if remove.is_empty() && markdown.is_empty() {
            continue;
        }
        edits.push(Edit { remove, markdown });
    }
    edits
}

/// `lines` as one text, without the blank lines it starts and ends with.
fn without_blank_edges(lines: &[&str]) -> String {
    let blank = |line: &&str| line.trim().is_empty();
    let start = lines.iter().position(|line| !blank(line)).unwrap_or(lines.len());
    let end = lines.iter().rposition(|line| !blank(line)).map_or(start, |end| end + 1);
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
            } => (old_index..old_index + old_len, new_index..new_index + new_len),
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
fn delete_request(token: &str, document: &str, range: Range<usize>) -> Result<Request<AsyncBody>> {
    let document = wire::percent(document);
    let body = json!({ "start_index": range.start, "end_index": range.end });
    authorized(
        "DELETE",
        format!(
            "{OPEN}/open-apis/docx/v1/documents/{document}/blocks/{document}/children/batch_delete?document_revision_id=-1"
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

/// The request that puts `descendants` at `index` of the top of
/// `document`, with `children` the first of them.
fn insert_request(
    token: &str,
    document: &str,
    index: usize,
    children: &[String],
    descendants: &[Value],
) -> Result<Request<AsyncBody>> {
    let document = wire::percent(document);
    let body = json!({ "index": index, "children_id": children, "descendants": descendants });
    authorized(
        "POST",
        format!(
            "{OPEN}/open-apis/docx/v1/documents/{document}/blocks/{document}/descendant?document_revision_id=-1"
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
            Ok(body) => wire::data(body)
                .err()
                .and_then(|error| error.downcast_ref::<Refusal>().map(|refusal| refusal.code))
                == Some(99991400),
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
async fn fetch_from_network(client: &Arc<dyn HttpClient>, address: &str, pause: &Pause) -> Result<Vec<u8>> {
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
    pause: &Pause,
) -> (Result<Updated>, bool) {
    let (_, tops) = write_top_level(blocks, &|_| None);
    let kinds: Vec<i64> = {
        let by_id: HashMap<&str, &Value> = blocks
            .iter()
            .filter_map(|block| Some((block.get("block_id")?.as_str()?, block)))
            .collect();
        tops.iter()
            .map(|top| {
                by_id
                    .get(top.id.as_str())
                    .and_then(|block| block.get("block_type"))
                    .and_then(Value::as_i64)
                    .unwrap_or_default()
            })
            .collect()
    };
    let mut changed = false;
    let outcome = async {
        // What Feishu makes of each edit, before anything is changed.
        let mut made_for = Vec::with_capacity(edits.len());
        for edit in edits {
            if edit.markdown.trim().is_empty() {
                made_for.push(None);
                continue;
            }
            let mut made =
                parse_made(&change(client, || convert_request(token, &edit.markdown), pause).await?)?;
            for block in &mut made.blocks {
                made_ready(block);
            }
            made_for.push(Some(made));
        }

        let mut pictures: Vec<(String, String, usize)> = Vec::new();
        let mut made_once = false;
        for (ix, edit) in edits.iter().enumerate().rev() {
            // The new blocks, where the old ones begin.
            let mut inserted = 0;
            if let Some(made) = made_for[ix].as_mut() {
                // A numbered item put after one of the document's own goes
                // on counting from it.
                let before = edit.remove.start.checked_sub(1).and_then(|at| kinds.get(at));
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
                        || insert_request(token, document, at, &children, &descendants),
                        pause,
                    )
                    .await?;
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
                change(client, || delete_request(token, document, stretch.clone()), pause).await?;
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
                change(client, || show_request(token, document, place, &file_token), pause).await?;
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
        blocks.insert(0, json!({"block_id": "doc", "block_type": 1, "children": children}));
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
                remove: 5..6,
                markdown: "第二段，改过\n".into(),
            }]
        );
        // Written the user's way, and changed: the block the bold is in.
        let edits = plan_for("# 本周\n\n* 一\n* 二\n\n这是 __重点__ 的一段，补充\n\n第二段\n");
        assert_eq!(
            edits,
            [Edit {
                remove: 3..4,
                markdown: "这是 __重点__ 的一段，补充\n".into(),
            }]
        );
    }

    #[test]
    fn an_item_changed_replaces_the_items_written_another_way_with_it() {
        // `*` against `-`: the two items are one stretch Feishu writes
        // otherwise, and go together.
        let edits = plan_for("# 本周\n\n* 一\n* 二，改过\n\n这是 __重点__ 的一段\n\n第二段\n");
        assert_eq!(
            edits,
            [Edit {
                remove: 1..3,
                markdown: "* 一\n* 二，改过\n".into(),
            }]
        );
    }

    #[test]
    fn what_is_added_goes_where_it_is_and_what_is_taken_away_goes() {
        let edits = plan_for("新的开头\n\n# 本周\n\n* 一\n* 二\n\n这是 __重点__ 的一段\n\n第二段\n\n新的结尾\n");
        assert_eq!(
            edits,
            [
                Edit {
                    remove: 0..0,
                    markdown: "新的开头\n".into(),
                },
                Edit {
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
    fn what_only_feishu_has_is_in_the_stretch_but_kept() {
        // Both paragraphs around the board changed: one edit from the first
        // to the last, the board among what it covers; `update` keeps it.
        let edits = plan_for("# 本周\n\n* 一\n* 二\n\n这是 __重点__ 的一段，改\n第二段，也改\n");
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].remove, 3..6);
        let (_, tops) = write_top_level(&feishu(), &|_| None);
        assert!(tops[4].kept && !tops[3].kept && !tops[5].kept);
    }

    #[test]
    fn a_document_that_was_empty_gets_all_of_the_text() {
        let empty = document(&[], Vec::new());
        assert_eq!(
            plan_update(&empty, &|_| None, "", "# 标题\n\n正文\n"),
            [Edit {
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
        assert!(ready.blocks[0]["table"]["property"].get("merge_info").is_none());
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
        let delete = delete_request("u-1", "doc1", 2..5).unwrap();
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
        let insert = insert_request("u-1", "doc1", 3, &["a".into()], &[json!({"block_id": "a"})]).unwrap();
        assert_eq!(insert.method(), "POST");
        assert!(insert.uri().to_string().ends_with("/blocks/doc1/descendant?document_revision_id=-1"));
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
}
