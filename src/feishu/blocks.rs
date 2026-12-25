//! A document in Feishu read back as Markdown.
//!
//! Feishu lists a document as blocks: flat, each naming its children, with
//! the page at the top. Each kind is written the way Markdown writes it, as
//! near as Markdown comes: a paragraph, a heading, a list item, a table. A
//! kind Markdown has no way to write (a board, a sheet) is left out and
//! counted, for the user to be told.
//!
//! What is written here is compared with what the same document was
//! written as before, and only the lines that differ are taken into the
//! user's own text (`workspace/feishu_pull.rs`). So it is not the same
//! document that has to come out the same each time, not the user's
//! Markdown: how a paragraph is written matters only where it changed.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde_json::Value;

/// What a picture is written as that Feishu has and this machine does not
/// yet: its token after this, as its address, until it is fetched.
pub const PICTURE_SCHEME: &str = "feishu-picture:";
/// The same for a file put into a document in Feishu, as a video is: a
/// link, `[name](feishu-file:token)`, until it is fetched.
pub const FILE_SCHEME: &str = "feishu-file:";

/// What a person mentioned in a document is written as, where their name
/// is not known: Feishu gives only a number for them.
pub(super) const SOMEONE: &str = "@某人";

/// What a group's card is written as: a link that opens the group in
/// Feishu (its AppLink), the group's number after this. Feishu gives no
/// name for the group, only the number.
pub(super) const CHAT_LINK: &str = "https://applink.feishu.cn/client/chat/open?openChatId=";
/// The words of that link, as Feishu calls such a card.
const CHAT_CARD_WORDS: &str = "群名片";

/// No one's name known.
static NOBODY: BTreeMap<String, String> = BTreeMap::new();

/// How deep blocks inside blocks are followed. Feishu nests lists, quotes
/// and tables a few levels; this is far past any of them.
const DEEPEST: usize = 32;

// What kind each block is, by Feishu's numbering.
const PAGE: i64 = 1;
const TEXT: i64 = 2;
const FIRST_HEADING: i64 = 3;
const LAST_HEADING: i64 = 11;
const BULLET: i64 = 12;
const ORDERED: i64 = 13;
const CODE: i64 = 14;
const QUOTE: i64 = 15;
const TODO: i64 = 17;
const CALLOUT: i64 = 19;
pub(super) const CHAT_CARD: i64 = 20;
const DIVIDER: i64 = 22;
const FILE: i64 = 23;
const VIEW: i64 = 33;
const IMAGE: i64 = 27;
const TABLE: i64 = 31;
const TABLE_CELL: i64 = 32;
const QUOTE_CONTAINER: i64 = 34;

/// The colors of the app's own highlights (`workspace::HIGHLIGHTS`), which
/// Feishu's colors behind text are written as.
pub const HIGHLIGHT_COLORS: [&str; 7] = [
    "#facc1566",
    "#4ade8066",
    "#60a5fa66",
    "#c084fc66",
    "#fb923c66",
    "#f8717166",
    "#9ca3af66",
];

/// A document's blocks, written as Markdown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Converted {
    pub text: String,
    /// What could not be written, by what Feishu calls it, with how many
    /// of each there are.
    pub left_out: BTreeMap<&'static str, usize>,
    /// How many people are mentioned whose names were not known. Feishu
    /// names them only by a number, and each is written as someone.
    pub mentions: usize,
}

/// Writes the blocks `items`, as Feishu listed them, as Markdown. A picture
/// is written at the address `known` has for its token, or where it has
/// none, at one of [`PICTURE_SCHEME`]; a person mentioned by the name
/// `people` has for them, or where it has none, as [`SOMEONE`].
pub fn to_markdown(
    items: &[Value],
    known: &dyn Fn(&str) -> Option<String>,
    people: &BTreeMap<String, String>,
) -> Converted {
    let mut reader = Reader::new(items, known);
    reader.people = people;
    convert(reader)
}

/// As [`to_markdown`], with a file (a video, say) `known` has no address
/// for written as a link at one of [`FILE_SCHEME`], to be fetched. Without
/// that, such a file is left out, as it was before files were brought back:
/// what Feishu had at the last push or pull is written so, and a file is
/// then told apart as new by the difference. A group's card `known` has
/// nothing for is written here too, and left out there, for the same
/// reason: one brought back is known by its group's number (see
/// [`chats_written`]).
pub fn to_markdown_fetching_files(
    items: &[Value],
    known: &dyn Fn(&str) -> Option<String>,
    people: &BTreeMap<String, String>,
) -> Converted {
    let mut reader = Reader::new(items, known);
    reader.people = people;
    reader.fetch_files = true;
    convert(reader)
}

fn convert(mut reader: Reader) -> Converted {
    let top = reader.top();
    let mut text = reader.write_blocks(&top, 0);
    // A line of `---` that opens a document would open the data some
    // writers put at the head of one.
    if text == "---" || text.starts_with("---\n") {
        text.replace_range(..3, "***");
    }
    if !text.is_empty() {
        text.push('\n');
    }
    Converted {
        text,
        left_out: reader.left_out,
        mentions: reader.mentions,
    }
}

/// A block at the top of a document, as [`write_top_level`] wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopBlock {
    pub id: String,
    /// What kind of block Feishu says it is.
    pub kind: i64,
    /// Where in the text it was written: empty for a block written as
    /// nothing, and for an empty paragraph, its blank line.
    pub bytes: std::ops::Range<usize>,
    /// Whether it is something only Feishu has, which is written as
    /// nothing and is never taken away for what the user wrote.
    pub kept: bool,
}

/// As [`to_markdown`], with where each block at the top of the document
/// was written, in the order they come: each of the page's children has
/// one, whatever it was written as.
pub fn write_top_level(
    items: &[Value],
    known: &dyn Fn(&str) -> Option<String>,
) -> (String, Vec<TopBlock>) {
    let mut reader = Reader::new(items, known);
    reader.tops = Some(Vec::new());
    let top = reader.top();
    let mut text = reader.write_blocks(&top, 0);
    if text == "---" || text.starts_with("---\n") {
        text.replace_range(..3, "***");
    }
    if !text.is_empty() {
        text.push('\n');
    }
    (text, reader.tops.unwrap_or_default())
}

/// As [`write_top_level`], for the blocks `parent` holds: what is in a
/// quote, a callout or a cell of a table, written as it would be at the
/// top, with where each of them was written.
pub(super) fn write_children_level(
    items: &[Value],
    known: &dyn Fn(&str) -> Option<String>,
    parent: &str,
) -> (String, Vec<TopBlock>) {
    let mut reader = Reader::new(items, known);
    reader.tops = Some(Vec::new());
    let Some(parent) = reader.by_id.get(parent).copied() else {
        return Default::default();
    };
    let children = reader.children(parent);
    let mut text = reader.write_blocks(&children, 0);
    if !text.is_empty() {
        text.push('\n');
    }
    (text, reader.tops.unwrap_or_default())
}

/// The title of the document whose blocks are `items`: what its page says.
pub fn title_of_document(items: &[Value]) -> String {
    let Some(page) = items.iter().find(|block| kind_of(block) == PAGE) else {
        return String::new();
    };
    elements_of(page.get("page"))
        .iter()
        .filter_map(|element| element.get("text_run")?.get("content")?.as_str())
        .collect::<String>()
        .trim()
        .to_string()
}

/// The people mentioned in `items`, by the numbers Feishu has for them.
pub fn people_mentioned(items: &[Value]) -> BTreeSet<String> {
    items
        .iter()
        .flat_map(elements_anywhere)
        .filter_map(|element| element.get("mention_user")?.get("user_id")?.as_str())
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect()
}

/// The words of `block`, whatever kind it is: the elements of whatever it
/// holds that has them.
pub(super) fn elements_anywhere(block: &Value) -> impl Iterator<Item = &Value> {
    block
        .as_object()
        .into_iter()
        .flat_map(|fields| fields.values())
        .filter_map(|held| held.get("elements")?.as_array())
        .flatten()
}

/// What the person Feishu numbers `id` is written as, mentioned: `@` and
/// their name where `people` has it.
pub(super) fn mention_written(id: &str, people: &BTreeMap<String, String>) -> String {
    match people.get(id).filter(|name| !name.trim().is_empty()) {
        Some(name) => format!("@{name}"),
        None => SOMEONE.to_string(),
    }
}

/// The tokens of the files in `items` (a video, an attachment): what a
/// file brought back is known by while Feishu still has it.
pub fn file_tokens(items: &[Value]) -> HashSet<String> {
    items
        .iter()
        .filter(|block| kind_of(block) == FILE)
        .filter_map(|block| block.get("file")?.get("token")?.as_str())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

/// The numbers of the groups whose cards are in `items`: what a card
/// brought back is known by while Feishu still has it.
pub fn chat_cards(items: &[Value]) -> HashSet<String> {
    items
        .iter()
        .filter(|block| kind_of(block) == CHAT_CARD)
        .filter_map(|block| block.get("chat_card")?.get("chat_id")?.as_str())
        .filter(|chat| !chat.is_empty())
        .map(str::to_string)
        .collect()
}

/// The tokens of the pictures in `items`, in the order they come in the
/// document; a place Feishu left empty has an empty one, so that each
/// picture of the text pushed has the place in the count it had there.
pub fn picture_tokens(items: &[Value]) -> Vec<String> {
    let reader = Reader::new(items, &|_| None);
    let mut tokens = Vec::new();
    let mut seen = HashSet::new();
    let mut ahead: Vec<&Value> = reader.top().into_iter().rev().collect();
    while let Some(block) = ahead.pop() {
        if !seen.insert(id_of(block)) {
            continue;
        }
        if kind_of(block) == IMAGE {
            tokens.push(image_token(block).unwrap_or_default().to_string());
        }
        ahead.extend(reader.children(block).into_iter().rev());
    }
    tokens
}

/// The tokens of the pictures `text` has yet to fetch, each once, in the
/// order they come.
pub fn pictures_to_fetch(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for (_, token) in placeholders(text) {
        if !tokens.iter().any(|known| known == token) {
            tokens.push(token.to_string());
        }
    }
    tokens
}

/// The files `text` has yet to fetch, each once, in the order they come:
/// their tokens, with the names they are written with.
pub fn files_to_fetch(text: &str) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = Vec::new();
    for (link, token) in links_to_fetch(text, FILE_SCHEME, "[") {
        if !files.iter().any(|(known, _)| known == token) {
            let name = text[link.start + 1..]
                .split_once("](")
                .map_or("", |(name, _)| name);
            files.push((token.to_string(), name.to_string()));
        }
    }
    files
}

/// `text` with each file still to fetch at the address `fetched` has for
/// it, and taken out where it has none.
pub fn with_files(text: &str, fetched: &dyn Fn(&str) -> Option<String>) -> String {
    with_fetched(text, FILE_SCHEME, "[", fetched, true)
}

/// `text` with each picture still to fetch at the address `fetched` has
/// for it, and taken out where it has none.
pub fn with_pictures(text: &str, fetched: &dyn Fn(&str) -> Option<String>) -> String {
    with_fetched(text, PICTURE_SCHEME, "![", fetched, false)
}

fn with_fetched(
    text: &str,
    scheme: &str,
    opener: &str,
    fetched: &dyn Fn(&str) -> Option<String>,
    with_its_line: bool,
) -> String {
    let mut written = String::with_capacity(text.len());
    let mut from = 0;
    for (picture, token) in links_to_fetch(text, scheme, opener) {
        match fetched(token) {
            Some(address) => {
                let at = picture.end - 1 - scheme.len() - token.len();
                written.push_str(&text[from..at]);
                written.push_str(&address);
                written.push(')');
            }
            None => {
                written.push_str(&text[from..picture.start]);
                // A link on a line of its own goes with the blank line
                // that set it apart, leaving no gap where it would be.
                let alone = written.ends_with('\n')
                    && (picture.end == text.len() || text[picture.end..].starts_with('\n'));
                if with_its_line && alone && written.ends_with("\n\n") {
                    written.truncate(written.len() - 2);
                }
            }
        }
        from = picture.end;
    }
    written.push_str(&text[from..]);
    written
}

/// Each picture still to fetch in `text`, as where all of it is, `![…](…)`,
/// and its token.
fn placeholders(text: &str) -> Vec<(std::ops::Range<usize>, &str)> {
    links_to_fetch(text, PICTURE_SCHEME, "![")
}

/// Each link at an address of `scheme` in `text`, as where all of it is,
/// from the `opener` of its text (`![` for a picture, `[` for a file) to
/// its `)`, and its token.
fn links_to_fetch<'t>(
    text: &'t str,
    scheme: &str,
    opener: &str,
) -> Vec<(std::ops::Range<usize>, &'t str)> {
    let marker = format!("]({scheme}");
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(&marker).map(|at| from + at) {
        let token_start = at + marker.len();
        let token_len = text[token_start..]
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
            .unwrap_or(text.len() - token_start);
        let token_end = token_start + token_len;
        from = token_end;
        // What it says of the picture is written with its brackets taken
        // out (`caption`), so the nearest `![` before it is its start.
        if token_len == 0 || !text[token_end..].starts_with(')') {
            continue;
        }
        if let Some(start) = text[..at].rfind(opener) {
            found.push((start..token_end + 1, &text[token_start..token_end]));
        }
    }
    found
}

fn id_of(block: &Value) -> &str {
    block
        .get("block_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

fn kind_of(block: &Value) -> i64 {
    block
        .get("block_type")
        .and_then(Value::as_i64)
        .unwrap_or_default()
}

fn is_list_item(kind: i64) -> bool {
    matches!(kind, BULLET | ORDERED | TODO)
}

fn image_token(block: &Value) -> Option<&str> {
    block
        .get("image")?
        .get("token")?
        .as_str()
        .filter(|token| !token.is_empty())
}

/// Where in a block what it says is kept: under the name of its kind.
fn content_key(kind: i64) -> Option<&'static str> {
    Some(match kind {
        PAGE => "page",
        TEXT => "text",
        3 => "heading1",
        4 => "heading2",
        5 => "heading3",
        6 => "heading4",
        7 => "heading5",
        8 => "heading6",
        9 => "heading7",
        10 => "heading8",
        11 => "heading9",
        BULLET => "bullet",
        ORDERED => "ordered",
        CODE => "code",
        QUOTE => "quote",
        TODO => "todo",
        _ => return None,
    })
}

/// What Feishu calls a kind of block that cannot be written, as it says
/// it to its users.
fn name_of(kind: i64) -> &'static str {
    match kind {
        18 => "多维表格",
        20 => "群名片",
        21 => "流程图",
        23 => "文件",
        26 => "内嵌网页",
        28 | 40 => "小组件",
        29 => "思维笔记",
        30 => "电子表格",
        35 => "任务",
        36..=39 => "OKR",
        41 => "Jira 问题",
        42 | 51 => "子页面列表",
        43 => "画板",
        48 => "链接预览",
        50 => "同步块",
        52 => "AI 模板",
        _ => "飞书特有的内容",
    }
}

/// Where a piece of text is written, which says what in it has to be
/// escaped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// On lines of its own, as a paragraph or after a marker.
    Lines,
    /// In a cell of a table, which is one line, between bars.
    Cell,
}

struct Reader<'a> {
    by_id: HashMap<&'a str, &'a Value>,
    items: &'a [Value],
    known: &'a dyn Fn(&str) -> Option<String>,
    /// The blocks written so far, so that a list that names one twice or
    /// goes round in a circle does not write it again.
    written: HashSet<&'a str>,
    left_out: BTreeMap<&'static str, usize>,
    mentions: usize,
    /// The names of the people mentioned that are known, by their numbers.
    people: &'a BTreeMap<String, String>,
    /// Where each block at the top of the document was written, when that
    /// is asked for: see [`write_top_level`].
    tops: Option<Vec<TopBlock>>,
    /// Whether what was not brought back yet is written: a file with no
    /// address yet, to be fetched, and a group's card not known.
    fetch_files: bool,
}

impl<'a> Reader<'a> {
    fn new(items: &'a [Value], known: &'a dyn Fn(&str) -> Option<String>) -> Self {
        Self {
            by_id: items.iter().map(|block| (id_of(block), block)).collect(),
            items,
            known,
            written: HashSet::new(),
            left_out: BTreeMap::new(),
            mentions: 0,
            people: &NOBODY,
            tops: None,
            fetch_files: false,
        }
    }

    /// The blocks of the document itself: the page's children, or where
    /// there is no page, the blocks that are no other block's child.
    fn top(&self) -> Vec<&'a Value> {
        if let Some(page) = self.items.iter().find(|block| kind_of(block) == PAGE) {
            return self.children(page);
        }
        let children: HashSet<&str> = self
            .items
            .iter()
            .flat_map(|block| self.child_ids(block))
            .collect();
        self.items
            .iter()
            .filter(|block| !children.contains(id_of(block)))
            .collect()
    }

    fn child_ids(&self, block: &'a Value) -> impl Iterator<Item = &'a str> {
        block
            .get("children")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
    }

    fn children(&self, block: &'a Value) -> Vec<&'a Value> {
        self.child_ids(block)
            .filter_map(|id| self.by_id.get(id).copied())
            .collect()
    }

    /// Blocks one after the other, as Markdown: apart by a blank line, and
    /// the items of a list by none.
    fn write_blocks(&mut self, blocks: &[&'a Value], depth: usize) -> String {
        let mut out = String::new();
        // Empty paragraphs not yet written: a blank line each, once
        // something comes after them.
        let mut blank_lines = 0;
        let mut after_item = false;
        // The number of the last item of a numbered list, and whether the
        // block before was one.
        let (mut number, mut after_numbered) = (0, false);
        // Where in `out` each block at the top went, if that is kept; the
        // empty paragraphs not yet written are found again by their place
        // among them.
        let record = depth == 0 && self.tops.is_some();
        let mut unplaced = Vec::new();
        for &block in blocks {
            if !self.written.insert(id_of(block)) {
                continue;
            }
            let kind = kind_of(block);
            if kind == ORDERED {
                let sequence = self
                    .content(block, kind)
                    .and_then(|content| content.get("style"))
                    .and_then(|style| style.get("sequence"))
                    .and_then(Value::as_str);
                number = match sequence.and_then(|sequence| sequence.parse().ok()) {
                    Some(set) => set,
                    // Feishu goes on counting where it says to, after
                    // something that is not the list as well.
                    None if after_numbered || (sequence == Some("auto") && number > 0) => {
                        number + 1
                    }
                    None => 1,
                };
            }
            after_numbered = kind == ORDERED;
            let at = self.tops.as_ref().map_or(0, Vec::len);
            if record {
                let kept =
                    matches!(kind, FILE | CHAT_CARD) || (kind == TEXT && self.only_files(block));
                self.tops.as_mut().unwrap().push(TopBlock {
                    id: id_of(block).to_string(),
                    kind,
                    bytes: out.len()..out.len(),
                    // A file or a group's card brought back is a link
                    // here, and in Feishu still the file or the card: what
                    // the link says is not put back in its place.
                    kept,
                });
            }
            let Some(written) = self.write_block(block, kind, number, depth) else {
                // Written as nothing at all, it is not the user's to take
                // away: a picture's empty place aside, it is something only
                // Feishu has, as a board.
                if record {
                    self.tops.as_mut().unwrap()[at].kept = kind != IMAGE;
                }
                continue;
            };
            if written.is_empty() {
                blank_lines += 1;
                after_item = false;
                if record {
                    unplaced.push(at);
                }
                continue;
            }
            let item = is_list_item(kind);
            if !out.is_empty() {
                out.push_str(if item && after_item && blank_lines == 0 {
                    "\n"
                } else {
                    "\n\n"
                });
            }
            for _ in 0..blank_lines {
                if let Some(empty) = (!unplaced.is_empty()).then(|| unplaced.remove(0)) {
                    self.tops.as_mut().unwrap()[empty].bytes = out.len()..out.len() + 1;
                }
                out.push('\n');
            }
            blank_lines = 0;
            if record {
                self.tops.as_mut().unwrap()[at].bytes.start = out.len();
            }
            out.push_str(&written);
            if record {
                self.tops.as_mut().unwrap()[at].bytes.end = out.len();
            }
            after_item = item;
        }
        out
    }

    /// What one block says, as Markdown; empty for an empty paragraph, and
    /// `None` for a block that is not written at all.
    fn write_block(
        &mut self,
        block: &'a Value,
        kind: i64,
        number: usize,
        depth: usize,
    ) -> Option<String> {
        if depth > DEEPEST {
            return None;
        }
        let content = self.content(block, kind);
        Some(match kind {
            TEXT => self.write_paragraph(content),
            FIRST_HEADING..=LAST_HEADING => {
                let level = (kind - FIRST_HEADING + 1).min(6) as usize;
                let text = self.inline(content, Place::Lines).replace('\n', " ");
                format!("{} {}", "#".repeat(level), text.trim())
            }
            BULLET | ORDERED | TODO => self.write_item(block, kind, content, number, depth),
            CODE => write_code(content),
            QUOTE => {
                let text = escape_line_starts(&self.inline(content, Place::Lines));
                quoted(&text)
            }
            QUOTE_CONTAINER => {
                let inner = self.write_blocks(&self.children(block), depth + 1);
                if inner.is_empty() {
                    return None;
                }
                quoted(&inner)
            }
            CALLOUT => {
                let inner = self.write_blocks(&self.children(block), depth + 1);
                let kind = callout_kind(block.get("callout"));
                if inner.is_empty() {
                    format!("> [!{kind}]")
                } else {
                    format!("> [!{kind}]\n{}", quoted(&inner))
                }
            }
            DIVIDER => "---".into(),
            IMAGE => {
                let token = image_token(block)?;
                let caption = block
                    .get("image")
                    .and_then(|image| image.get("caption"))
                    .and_then(|caption| caption.get("content"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .replace(['[', ']', '\n'], " ");
                let address =
                    (self.known)(token).unwrap_or_else(|| format!("{PICTURE_SCHEME}{token}"));
                format!("![{}]({address})", caption.trim())
            }
            FILE => self.file_link(block)?,
            CHAT_CARD => self.chat_card_link(block)?,
            TABLE => self.write_table(block, depth)?,
            // A container: its children are what it holds, and a kind not
            // known that says something says it the way text does.
            _ => {
                let own = block
                    .as_object()
                    .and_then(|fields| {
                        fields
                            .values()
                            .find(|field| field.get("elements").is_some())
                    })
                    .map(|text| self.write_paragraph(Some(text)))
                    .filter(|own| !own.is_empty());
                let children = self.children(block);
                let inner = self.write_blocks(&children, depth + 1);
                if own.is_none() && inner.is_empty() {
                    if children.is_empty() {
                        *self.left_out.entry(name_of(kind)).or_default() += 1;
                    }
                    return None;
                }
                [own.unwrap_or_default(), inner]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n")
            }
        })
    }

    fn content(&self, block: &'a Value, kind: i64) -> Option<&'a Value> {
        block.get(content_key(kind)?)
    }

    /// A file, as a link: at the address `known` has for it, or, when
    /// files are fetched, at one of [`FILE_SCHEME`]; `None` for one that
    /// is left out, and counted.
    fn file_link(&mut self, block: &Value) -> Option<String> {
        let file = block.get("file");
        let token = file
            .and_then(|file| file.get("token"))
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty());
        let address = token.and_then(|token| (self.known)(token)).or_else(|| {
            token
                .filter(|_| self.fetch_files)
                .map(|token| format!("{FILE_SCHEME}{token}"))
        });
        let Some(address) = address else {
            *self.left_out.entry(name_of(FILE)).or_default() += 1;
            return None;
        };
        let name = file
            .and_then(|file| file.get("name"))
            .and_then(Value::as_str)
            .map(|name| name.replace(['[', ']', '\n'], " "))
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "文件".into());
        Some(format!("[{}]({address})", name.trim()))
    }

    /// A group's card, as a link that opens the group in Feishu (see
    /// [`CHAT_LINK`]); `None` for one that names no group, or one not
    /// brought back yet where only those are written, and counted.
    fn chat_card_link(&mut self, block: &Value) -> Option<String> {
        let chat = block
            .get("chat_card")
            .and_then(|card| card.get("chat_id"))
            .and_then(Value::as_str)
            .filter(|chat| is_chat_id(chat))
            .filter(|chat| self.fetch_files || (self.known)(chat).is_some());
        let Some(chat) = chat else {
            *self.left_out.entry(name_of(CHAT_CARD)).or_default() += 1;
            return None;
        };
        Some(format!("[{CHAT_CARD_WORDS}]({CHAT_LINK}{chat})"))
    }

    /// The file block `id` names: itself, or the file a view holds. A file
    /// put among the words of a paragraph is named so, by the view it is
    /// shown in or by itself.
    fn file_block(&self, id: &str) -> Option<&'a Value> {
        let block = self.by_id.get(id).copied()?;
        match kind_of(block) {
            FILE => Some(block),
            VIEW => self
                .children(block)
                .into_iter()
                .find(|child| kind_of(child) == FILE),
            _ => None,
        }
    }

    /// The file an element of text puts among its words, if it is one.
    fn inline_file(&self, element: &Value) -> Option<&'a Value> {
        let id = element
            .get("inline_block")
            .and_then(|inline| inline.get("block_id"))
            .or_else(|| {
                element
                    .get("file")
                    .and_then(|file| file.get("source_block_id"))
            })
            .and_then(Value::as_str)?;
        self.file_block(id)
    }

    /// Whether a paragraph says nothing but files put in it: Feishu keeps
    /// it as it keeps a file of its own.
    fn only_files(&self, block: &'a Value) -> bool {
        let elements = elements_of(self.content(block, TEXT));
        let mut files = 0;
        for element in elements {
            if self.inline_file(element).is_some() {
                files += 1;
                continue;
            }
            let blank = element
                .get("text_run")
                .and_then(|run| run.get("content"))
                .and_then(Value::as_str)
                .is_some_and(|content| content.trim().is_empty());
            if !blank {
                return false;
            }
        }
        files > 0
    }

    fn write_paragraph(&mut self, content: Option<&Value>) -> String {
        let elements = elements_of(content);
        // A formula on its own is one that stands apart, as a block.
        if let [element] = elements
            && let Some(formula) = element.get("equation")
        {
            let formula = formula
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            return format!("$$\n{formula}\n$$");
        }
        let text = self.inline(content, Place::Lines);
        let lines: Vec<String> = text
            .split('\n')
            .map(|line| escape_line_starts(line.trim_start_matches([' ', '\t'])))
            .collect();
        lines.join("\n").trim_end().to_string()
    }

    fn write_item(
        &mut self,
        block: &'a Value,
        kind: i64,
        content: Option<&Value>,
        number: usize,
        depth: usize,
    ) -> String {
        let marker = match kind {
            ORDERED => format!("{number}. "),
            TODO => {
                let done = content
                    .and_then(|content| content.get("style"))
                    .and_then(|style| style.get("done"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if done { "- [x] " } else { "- [ ] " }.to_string()
            }
            _ => "- ".to_string(),
        };
        // What goes under the item lines up with its text; a task's box is
        // part of its text.
        let indent = if kind == TODO { 2 } else { marker.len() };
        let text = self.inline(content, Place::Lines);
        let text = text
            .split('\n')
            .enumerate()
            .map(|(ix, line)| {
                if ix == 0 {
                    line.to_string()
                } else {
                    escape_line_starts(line.trim_start_matches([' ', '\t']))
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let mut out = format!("{marker}{}", indented(&text, indent, false));
        let children = self.children(block);
        let inner = self.write_blocks(&children, depth + 1);
        if !inner.is_empty() {
            let tight = children
                .first()
                .is_some_and(|child| is_list_item(kind_of(child)));
            out.push_str(if tight { "\n" } else { "\n\n" });
            out.push_str(&indented(&inner, indent, true));
        }
        out.trim_end().to_string()
    }

    fn write_table(&mut self, block: &'a Value, depth: usize) -> Option<String> {
        let table = block.get("table")?;
        let property = table.get("property");
        let size = |name: &str| {
            property
                .and_then(|property| property.get(name))
                .and_then(Value::as_u64)
                .unwrap_or_default() as usize
        };
        let (rows, columns) = (size("row_size"), size("column_size"));
        let cells: Vec<&str> = table
            .get("cells")
            .and_then(Value::as_array)
            .map(|cells| cells.iter().filter_map(Value::as_str).collect())
            .unwrap_or_else(|| self.child_ids(block).collect());
        if rows == 0 || columns == 0 {
            return None;
        }
        let mut lines = Vec::with_capacity(rows + 1);
        let mut aligns = vec![0; columns];
        for row in 0..rows {
            let mut written = Vec::with_capacity(columns);
            for column in 0..columns {
                let cell = cells
                    .get(row * columns + column)
                    .and_then(|id| self.by_id.get(id).copied());
                if row == 0 {
                    aligns[column] = cell.map(|cell| self.align_of(cell)).unwrap_or_default();
                }
                written.push(
                    cell.map(|cell| self.write_cell(cell, depth))
                        .unwrap_or_default(),
                );
            }
            lines.push(table_line(&written));
            if row == 0 {
                let delimiters: Vec<String> = aligns
                    .iter()
                    .map(|align| {
                        match align {
                            2 => ":---:",
                            3 => "---:",
                            _ => "---",
                        }
                        .to_string()
                    })
                    .collect();
                lines.push(table_line(&delimiters));
            }
        }
        Some(lines.join("\n"))
    }

    /// How the text of a cell is aligned: as its first paragraph is.
    fn align_of(&self, cell: &'a Value) -> i64 {
        self.children(cell)
            .first()
            .and_then(|first| self.content(first, kind_of(first)))
            .and_then(|content| content.get("style"))
            .and_then(|style| style.get("align"))
            .and_then(Value::as_i64)
            .unwrap_or(1)
    }

    /// What a cell holds, on one line: each block in it apart by a break.
    fn write_cell(&mut self, cell: &'a Value, depth: usize) -> String {
        if kind_of(cell) != TABLE_CELL || !self.written.insert(id_of(cell)) {
            return String::new();
        }
        let mut parts = Vec::new();
        for child in self.children(cell) {
            if !self.written.insert(id_of(child)) {
                continue;
            }
            let kind = kind_of(child);
            let part = match kind {
                IMAGE | CHAT_CARD => self
                    .write_block(child, kind, 0, depth + 1)
                    .unwrap_or_default(),
                _ => match self.content(child, kind) {
                    Some(content) => {
                        let text = self.inline(Some(content), Place::Cell);
                        match kind {
                            BULLET | ORDERED => format!("• {text}"),
                            TODO => format!("☐ {text}"),
                            _ => text,
                        }
                    }
                    None => {
                        // A table in a cell, and the like: what it says,
                        // run together.
                        let inner = self.write_blocks(&self.children(child), depth + 1);
                        inner.replace('|', "\\|").replace('\n', " ")
                    }
                },
            };
            if !part.trim().is_empty() {
                parts.push(part.trim().to_string());
            }
        }
        parts.join("<br>")
    }

    /// The text of a block, as Markdown written inline.
    fn inline(&mut self, content: Option<&Value>, place: Place) -> String {
        let pieces: Vec<Piece> = elements_of(content)
            .iter()
            .filter_map(|element| self.piece(element, place))
            .filter(|piece| {
                !(piece.body.is_empty() && piece.lead.is_empty() && piece.trail.is_empty())
            })
            .collect();
        let mut out = String::new();
        for (ix, piece) in pieces.iter().enumerate() {
            // Markdown's marks for bold and the like only work where what
            // they wrap does not start or end with punctuation, and where
            // they do not run into the marks of the piece beside them.
            // Elsewhere the tags of HTML say the same.
            let before = ix.checked_sub(1).and_then(|ix| pieces.get(ix));
            let after = pieces.get(ix + 1);
            let touches = |other: Option<&Piece>, between: bool| {
                !between && other.is_some_and(Piece::is_emphasized)
            };
            let space_before =
                !piece.lead.is_empty() || before.is_some_and(|b| !b.trail.is_empty());
            let space_after = !piece.trail.is_empty() || after.is_some_and(|a| !a.lead.is_empty());
            let tags = piece.edges_are_punctuation
                || touches(before, space_before)
                || touches(after, space_after);
            out.push_str(&piece.lead);
            out.push_str(&piece.write(tags));
            out.push_str(&piece.trail);
        }
        out
    }

    fn piece(&mut self, element: &Value, place: Place) -> Option<Piece> {
        if let Some(run) = element.get("text_run") {
            let content = run.get("content").and_then(Value::as_str)?;
            return Some(Piece::of(
                content,
                run.get("text_element_style"),
                place,
                false,
            ));
        }
        if let Some(mention) = element.get("mention_doc") {
            let address = mention
                .get("url")
                .and_then(Value::as_str)
                .map(decoded)
                .unwrap_or_default();
            let title = mention
                .get("title")
                .and_then(Value::as_str)
                .filter(|title| !title.trim().is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| address.clone());
            let mut piece = Piece::of(&title, mention.get("text_element_style"), place, false);
            if !address.is_empty() {
                piece.link = Some(address);
            }
            return Some(piece);
        }
        if let Some(mention) = element.get("mention_user") {
            let id = mention
                .get("user_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let written = mention_written(id, self.people);
            if written == SOMEONE {
                self.mentions += 1;
            }
            return Some(Piece::of(
                &written,
                mention.get("text_element_style"),
                place,
                false,
            ));
        }
        if let Some(formula) = element.get("equation") {
            let formula = formula
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .replace('\n', " ");
            let mut piece = Piece::of(&formula, None, place, true);
            piece.body = format!("${formula}$");
            return Some(piece);
        }
        if let Some(file) = self.inline_file(element) {
            // Written where it is, once: the view and the file it names are
            // not written again as blocks of their own.
            self.written.insert(id_of(file));
            if let Some(view) = element
                .get("inline_block")
                .and_then(|inline| inline.get("block_id"))
                .and_then(Value::as_str)
                .and_then(|id| self.by_id.get_key_value(id).map(|(id, _)| *id))
            {
                self.written.insert(view);
            }
            let link = self.file_link(file)?;
            let mut piece = Piece::of(&link, None, place, true);
            piece.body = link;
            return Some(piece);
        }
        for (field, name) in [
            ("reminder", "日期提醒"),
            ("file", "文件"),
            ("inline_block", "内嵌的块"),
        ] {
            if element.get(field).is_some() {
                *self.left_out.entry(name).or_default() += 1;
                return None;
            }
        }
        None
    }
}

fn elements_of(content: Option<&Value>) -> &[Value] {
    content
        .and_then(|content| content.get("elements"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// A run of text with one style, written as Markdown inline.
#[derive(Debug, Clone, Default)]
struct Piece {
    /// The white space before and after it, which goes outside its marks.
    lead: String,
    trail: String,
    /// It, escaped, or as code.
    body: String,
    edges_are_punctuation: bool,
    bold: bool,
    italic: bool,
    strikethrough: bool,
    underline: bool,
    highlight: Option<&'static str>,
    link: Option<String>,
}

impl Piece {
    fn of(content: &str, style: Option<&Value>, place: Place, verbatim: bool) -> Self {
        let flag = |name: &str| {
            style
                .and_then(|style| style.get(name))
                .and_then(Value::as_bool)
                .unwrap_or(false)
        };
        let trimmed = content.trim_matches([' ', '\t', '\n']);
        let (lead, trail) = if trimmed.is_empty() {
            (content, "")
        } else {
            let start = content.find(trimmed).unwrap_or_default();
            (&content[..start], &content[start + trimmed.len()..])
        };
        let edge = |text: &str| -> String {
            match place {
                Place::Cell => text.replace('\n', "<br>"),
                Place::Lines => text.to_string(),
            }
        };
        let code = flag("inline_code");
        let body = if verbatim {
            trimmed.to_string()
        } else if code {
            code_span(trimmed)
        } else {
            escape(trimmed, place)
        };
        let edges_are_punctuation = code
            || trimmed.chars().next().is_some_and(is_punctuation)
            || trimmed.chars().last().is_some_and(is_punctuation);
        Self {
            lead: edge(lead),
            trail: edge(trail),
            body,
            edges_are_punctuation,
            bold: flag("bold"),
            italic: flag("italic"),
            strikethrough: flag("strikethrough"),
            underline: flag("underline"),
            highlight: style
                .and_then(|style| style.get("background_color"))
                .and_then(Value::as_i64)
                .and_then(highlight_of),
            link: style
                .and_then(|style| style.get("link"))
                .and_then(|link| link.get("url"))
                .and_then(Value::as_str)
                .map(decoded)
                .filter(|address| !address.is_empty()),
        }
    }

    fn is_emphasized(&self) -> bool {
        !self.body.is_empty() && (self.bold || self.italic || self.strikethrough)
    }

    /// It with its marks, with Markdown's or, with `tags`, HTML's.
    fn write(&self, tags: bool) -> String {
        let mut written = self.body.clone();
        if written.is_empty() {
            return written;
        }
        let wrap = |written: &mut String, markdown: &str, tag: &str| {
            *written = if tags {
                format!("<{tag}>{written}</{tag}>")
            } else {
                format!("{markdown}{written}{markdown}")
            };
        };
        if self.italic {
            wrap(&mut written, "*", "i");
        }
        if self.bold {
            wrap(&mut written, "**", "b");
        }
        if self.strikethrough {
            wrap(&mut written, "~~", "s");
        }
        if self.underline {
            written = format!("<u>{written}</u>");
        }
        if let Some(color) = self.highlight {
            written = format!("<mark style=\"background-color: {color}\">{written}</mark>");
        }
        if let Some(address) = &self.link {
            written = format!("[{written}]({})", destination(address));
        }
        written
    }
}

/// The app's highlight for one of Feishu's colors behind text: the light
/// and the strong of a color are the same color here, and grey is none of
/// the app's, so it is written as the plain highlight.
fn highlight_of(color: i64) -> Option<&'static str> {
    let [yellow, green, blue, purple, orange, red, gray] = HIGHLIGHT_COLORS;
    Some(match color {
        1 | 8 => red,
        2 | 9 => orange,
        3 | 10 => yellow,
        4 | 11 => green,
        5 | 12 => blue,
        6 | 13 => purple,
        // Feishu's three grays; the notes it makes of a meeting have the
        // people who were there on the middle one.
        7 | 14 | 15 => gray,
        _ => return None,
    })
}

/// The color behind text in Feishu that a highlight written as `tag` (a
/// whole `<mark …>`) goes back as: the one [`highlight_of`] writes as the
/// app's color the tag names, the light one where Feishu has two; and
/// yellow, the plain highlighter's, where it names none of them.
pub(super) fn feishu_highlight(tag: &str) -> i64 {
    let tag = tag.to_ascii_lowercase();
    let named: Option<String> = tag.split("background-color").nth(1).and_then(|rest| {
        let rest = rest.trim_start().strip_prefix(':')?;
        Some(rest.trim_start().chars().take(7).collect())
    });
    let [_, green, blue, purple, orange, red, gray] = HIGHLIGHT_COLORS;
    let is = |color: &str| named.as_deref() == Some(&color[..7]);
    match () {
        _ if is(green) => 4,
        _ if is(blue) => 5,
        _ if is(purple) => 6,
        _ if is(orange) => 2,
        _ if is(red) => 1,
        _ if is(gray) => 7,
        _ => 3,
    }
}

/// Which of Markdown's notes a callout is written as, by its color.
fn callout_kind(callout: Option<&Value>) -> &'static str {
    let color = callout
        .and_then(|callout| callout.get("background_color"))
        .and_then(Value::as_i64)
        .unwrap_or_default();
    match color {
        1 | 8 => "CAUTION",
        2 | 3 | 9 | 10 => "WARNING",
        4 | 11 => "TIP",
        6 | 13 => "IMPORTANT",
        _ => "NOTE",
    }
}

fn write_code(content: Option<&Value>) -> String {
    let code: String = elements_of(content)
        .iter()
        .filter_map(|element| element.get("text_run")?.get("content")?.as_str())
        .collect();
    let code = code.strip_suffix('\n').unwrap_or(&code);
    let language = content
        .and_then(|content| content.get("style"))
        .and_then(|style| style.get("language"))
        .and_then(Value::as_i64)
        .map(language_name)
        .unwrap_or_default();
    let longest = longest_run(code, '`');
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{language}\n{code}\n{fence}")
}

/// What a fence says a block of code is written in, for each of the
/// languages Feishu knows.
fn language_name(language: i64) -> &'static str {
    const NAMES: [&str; 75] = [
        "",
        "abap",
        "ada",
        "apache",
        "apex",
        "asm",
        "bash",
        "csharp",
        "cpp",
        "c",
        "cobol",
        "css",
        "coffeescript",
        "d",
        "dart",
        "delphi",
        "django",
        "dockerfile",
        "erlang",
        "fortran",
        "foxpro",
        "go",
        "groovy",
        "html",
        "htmlbars",
        "http",
        "haskell",
        "json",
        "java",
        "javascript",
        "julia",
        "kotlin",
        "latex",
        "lisp",
        "logo",
        "lua",
        "matlab",
        "makefile",
        "markdown",
        "nginx",
        "objectivec",
        "openedge",
        "php",
        "perl",
        "postscript",
        "powershell",
        "prolog",
        "protobuf",
        "python",
        "r",
        "rpg",
        "ruby",
        "rust",
        "sas",
        "scss",
        "sql",
        "scala",
        "scheme",
        "scratch",
        "shell",
        "swift",
        "thrift",
        "typescript",
        "vbscript",
        "vbnet",
        "xml",
        "yaml",
        "cmake",
        "diff",
        "gherkin",
        "graphql",
        "glsl",
        "properties",
        "solidity",
        "toml",
    ];
    usize::try_from(language - 1)
        .ok()
        .and_then(|ix| NAMES.get(ix))
        .copied()
        .unwrap_or_default()
}

fn longest_run(text: &str, of: char) -> usize {
    let (mut longest, mut run) = (0, 0);
    for character in text.chars() {
        run = if character == of { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}

fn code_span(code: &str) -> String {
    let ticks = "`".repeat(longest_run(code, '`') + 1);
    if code.starts_with('`') || code.ends_with('`') {
        format!("{ticks} {code} {ticks}")
    } else {
        format!("{ticks}{code}{ticks}")
    }
}

/// `text` with what Markdown would read as more than text escaped.
fn escape(text: &str, place: Place) -> String {
    let characters: Vec<char> = text.chars().collect();
    let mut escaped = String::with_capacity(text.len());
    for (ix, &character) in characters.iter().enumerate() {
        let before = ix.checked_sub(1).map(|ix| characters[ix]);
        let after = characters.get(ix + 1).copied();
        let word = |side: Option<char>| side.is_some_and(char::is_alphanumeric);
        match character {
            '\\' | '`' | '*' | '[' | ']' | '$' => escaped.push('\\'),
            // Inside a word, it is part of it, as in names_like_this.
            '_' if !(word(before) && word(after)) => escaped.push('\\'),
            '<' if after.is_some_and(|after| {
                after.is_ascii_alphabetic() || matches!(after, '/' | '!' | '?')
            }) =>
            {
                escaped.push('\\')
            }
            '~' if before == Some('~') || after == Some('~') => escaped.push('\\'),
            '&' if after.is_some_and(|after| after.is_ascii_alphanumeric() || after == '#') => {
                escaped.push('\\')
            }
            '|' if place == Place::Cell => escaped.push('\\'),
            '\n' if place == Place::Cell => {
                escaped.push_str("<br>");
                continue;
            }
            _ => {}
        }
        escaped.push(character);
    }
    escaped
}

/// A line of text with what would make it a heading, a quote, a list or a
/// rule escaped.
fn escape_line_starts(line: &str) -> String {
    let marker_then_space = |marker: &str| {
        line.strip_prefix(marker)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
    };
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let numbered = digits > 0
        && digits <= 9
        && line[digits..].starts_with(['.', ')'])
        && line[digits + 1..]
            .chars()
            .next()
            .is_none_or(|next| next == ' ' || next == '\t');
    let rule = |character: char| {
        let marks = line.chars().filter(|&c| c == character).count();
        marks >= 3 && line.chars().all(|c| c == character || c == ' ')
    };
    if numbered {
        format!("{}\\{}", &line[..digits], &line[digits..])
    } else if line.starts_with('#')
        && marker_then_space(&"#".repeat(line.chars().take_while(|&c| c == '#').count()))
        || line.starts_with('>')
        || marker_then_space("-")
        || marker_then_space("+")
        || rule('-')
        || rule('=')
        || line.starts_with("~~~")
    {
        format!("\\{line}")
    } else {
        line.to_string()
    }
}

/// `text` with each line but the empty ones moved in by `by` spaces; with
/// `first` false, all but the first line.
fn indented(text: &str, by: usize, first: bool) -> String {
    let padding = " ".repeat(by);
    text.split('\n')
        .enumerate()
        .map(|(ix, line)| {
            if line.is_empty() || (ix == 0 && !first) {
                line.to_string()
            } else {
                format!("{padding}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `text` as a quote: each line after `> `, and an empty one as `>`.
fn quoted(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            if line.is_empty() {
                ">".to_string()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn table_line(cells: &[String]) -> String {
    let mut line = String::from("|");
    for cell in cells {
        line.push(' ');
        line.push_str(cell);
        line.push_str(" |");
    }
    line
}

/// Whether Markdown counts `character` as punctuation, where it decides
/// whether a mark of emphasis opens or closes: the ASCII marks, and the
/// marks of other scripts, Chinese among them.
fn is_punctuation(character: char) -> bool {
    character.is_ascii_punctuation()
        || matches!(
            character,
            '\u{00a1}'..='\u{00bf}'
                | '\u{2010}'..='\u{2027}'
                | '\u{2030}'..='\u{205e}'
                | '\u{3001}'..='\u{303f}'
                | '\u{fe10}'..='\u{fe1f}'
                | '\u{fe30}'..='\u{fe6f}'
                | '\u{ff01}'..='\u{ff0f}'
                | '\u{ff1a}'..='\u{ff20}'
                | '\u{ff3b}'..='\u{ff40}'
                | '\u{ff5b}'..='\u{ff65}'
        )
}

/// Whether `chat` can be the number of a group: Feishu's are `oc_` and
/// letters and digits, and nothing that would end a link.
fn is_chat_id(chat: &str) -> bool {
    !chat.is_empty()
        && chat
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
}

/// The groups whose cards `text` has links for (see [`CHAT_LINK`]), each
/// once, with the link: what a record of the text keeps of them, as it
/// keeps a file brought back, so that a card already brought back is not
/// taken for one new in Feishu.
pub fn chats_written(text: &str) -> Vec<(String, String)> {
    let mut chats: Vec<(String, String)> = Vec::new();
    for (at, _) in text.match_indices(CHAT_LINK) {
        let rest = &text[at + CHAT_LINK.len()..];
        let end = rest
            .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'))
            .unwrap_or(rest.len());
        let chat = &rest[..end];
        if is_chat_id(chat) && !chats.iter().any(|(known, _)| known == chat) {
            chats.push((chat.to_string(), format!("{CHAT_LINK}{chat}")));
        }
    }
    chats
}

/// The group a link opens, if it is one written for a group's card (see
/// [`CHAT_LINK`]): `address` as Feishu gives it, `%` and all.
pub(super) fn chat_of_link(address: &str) -> Option<String> {
    let address = decoded(address);
    let chat = address.trim().strip_prefix(CHAT_LINK)?;
    is_chat_id(chat).then(|| chat.to_string())
}

/// An address as Feishu gives it, with what it spelled out in `%`
/// spelled as it is.
fn decoded(address: &str) -> String {
    let bytes = address.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut ix = 0;
    while ix < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|byte| (*byte as char).to_digit(16));
        match (bytes[ix], hex(ix + 1), hex(ix + 2)) {
            (b'%', Some(high), Some(low)) => {
                decoded.push((high * 16 + low) as u8);
                ix += 3;
            }
            (byte, _, _) => {
                decoded.push(byte);
                ix += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// An address as a link's destination: what would end it spelled out.
pub fn destination(address: &str) -> String {
    let mut written = String::with_capacity(address.len());
    for character in address.chars() {
        match character {
            ' ' => written.push_str("%20"),
            '(' => written.push_str("%28"),
            ')' => written.push_str("%29"),
            '<' => written.push_str("%3C"),
            '>' => written.push_str("%3E"),
            other => written.push(other),
        }
    }
    written
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_highlight_goes_back_to_feishu_in_the_color_it_came_as() {
        for color in HIGHLIGHT_COLORS {
            let tag = format!("<mark style=\"background-color: {color}\">");
            assert_eq!(highlight_of(feishu_highlight(&tag)), Some(color));
        }
        // Gray stays gray both ways (2026-12-23; it came back yellow, and
        // went to Feishu yellow with the line it was in).
        assert_eq!(highlight_of(7), Some("#9ca3af66"));
        assert_eq!(highlight_of(14), highlight_of(7));
        assert_eq!(highlight_of(15), highlight_of(7));
        assert_eq!(
            feishu_highlight("<mark style=\"background-color: #9ca3af66\">"),
            7
        );
        // One the app did not write is the plain highlighter's.
        assert_eq!(feishu_highlight("<mark>"), 3);
        assert_eq!(feishu_highlight("<mark style=\"color: red\">"), 3);
    }

    fn run(content: &str) -> Value {
        json!({"text_run": {"content": content}})
    }

    fn styled(content: &str, style: Value) -> Value {
        json!({"text_run": {"content": content, "text_element_style": style}})
    }

    fn text(key: &str, elements: Vec<Value>) -> Value {
        json!({ key: {"elements": elements, "style": {}} })
    }

    /// A block of `kind` called `id`, with `content` under the name of its
    /// kind and `children`.
    fn block(id: &str, kind: i64, content: Value, children: &[&str]) -> Value {
        let mut block = json!({"block_id": id, "block_type": kind, "children": children});
        if let Value::Object(fields) = content {
            for (name, field) in fields {
                block[name] = field;
            }
        }
        block
    }

    fn page(children: &[&str]) -> Value {
        block("doc", PAGE, text("page", vec![run("标题")]), children)
    }

    fn paragraph(id: &str, elements: Vec<Value>) -> Value {
        block(id, TEXT, text("text", elements), &[])
    }

    fn markdown(items: &[Value]) -> String {
        to_markdown(items, &|_| None, &NOBODY).text
    }

    #[test]
    fn paragraphs_headings_and_rules_are_written_as_markdown_writes_them() {
        let items = [
            page(&["h", "p1", "hr", "p2", "h9"]),
            block("h", 3, text("heading1", vec![run("一级标题")]), &[]),
            paragraph("p1", vec![run("第一段")]),
            block("hr", DIVIDER, json!({"divider": {}}), &[]),
            paragraph("p2", vec![run("第二段")]),
            block("h9", 11, text("heading9", vec![run("九级")]), &[]),
        ];
        assert_eq!(
            markdown(&items),
            "# 一级标题\n\n第一段\n\n---\n\n第二段\n\n###### 九级\n"
        );
        // The page's title is the document's name, not part of its text.
        assert!(!markdown(&items).contains("标题\n\n# "));
    }

    #[test]
    fn empty_paragraphs_are_blank_lines_and_none_are_left_at_the_end() {
        let items = [
            page(&["e0", "a", "e1", "b", "e2", "e3"]),
            paragraph("e0", vec![]),
            paragraph("a", vec![run("一")]),
            paragraph("e1", vec![run("")]),
            paragraph("b", vec![run("二")]),
            paragraph("e2", vec![]),
            paragraph("e3", vec![]),
        ];
        assert_eq!(markdown(&items), "\n一\n\n\n二\n");
    }

    #[test]
    fn styles_are_marked_and_marks_that_would_not_work_are_tags() {
        let items = [
            page(&["p"]),
            paragraph(
                "p",
                vec![
                    run("普通 "),
                    styled("加粗", json!({"bold": true})),
                    run("、"),
                    styled("斜体", json!({"italic": true})),
                    run(" "),
                    styled("删除", json!({"strikethrough": true})),
                    run(" "),
                    styled("code", json!({"inline_code": true})),
                    run(" "),
                    styled("下划线", json!({"underline": true})),
                    run(" "),
                    styled("高亮", json!({"background_color": 4})),
                    run(" "),
                    styled(
                        "链接",
                        json!({"link": {"url": "https%3A%2F%2Fopen.feishu.cn%2F"}}),
                    ),
                ],
            ),
        ];
        assert_eq!(
            markdown(&items),
            "普通 **加粗**、*斜体* ~~删除~~ `code` <u>下划线</u> \
             <mark style=\"background-color: #4ade8066\">高亮</mark> [链接](https://open.feishu.cn/)\n"
        );

        // Punctuation at the edge, and two styled runs that meet: Markdown's
        // marks would not be read as such there.
        let items = [
            page(&["p"]),
            paragraph(
                "p",
                vec![
                    styled("注意：", json!({"bold": true})),
                    run("这里，"),
                    styled("粗", json!({"bold": true})),
                    styled("粗斜", json!({"bold": true, "italic": true})),
                    run(" 尾"),
                ],
            ),
        ];
        assert_eq!(
            markdown(&items),
            "<b>注意：</b>这里，<b>粗</b><b><i>粗斜</i></b> 尾\n"
        );

        // White space stays outside the marks.
        let items = [
            page(&["p"]),
            paragraph(
                "p",
                vec![run("前"), styled(" 粗 ", json!({"bold": true})), run("后")],
            ),
        ];
        assert_eq!(markdown(&items), "前 **粗** 后\n");
    }

    #[test]
    fn what_markdown_would_read_as_more_than_text_is_escaped() {
        let items = [
            page(&["p", "q", "r", "s"]),
            paragraph(
                "p",
                vec![run("2*3 = 6, a_b, _x_, [链接], $5, <div>, a < b")],
            ),
            paragraph("q", vec![run("# 不是标题")]),
            paragraph("r", vec![run("1. 不是列表")]),
            paragraph("s", vec![run("- 也不是")]),
        ];
        assert_eq!(
            markdown(&items),
            "2\\*3 = 6, a_b, \\_x\\_, \\[链接\\], \\$5, \\<div>, a < b\n\n\
             \\# 不是标题\n\n1\\. 不是列表\n\n\\- 也不是\n"
        );
    }

    #[test]
    fn lists_are_written_with_their_numbers_boxes_and_what_is_under_them() {
        let items = [
            page(&["b1", "b2", "p", "o1", "o2", "t1", "t2"]),
            block("b1", BULLET, text("bullet", vec![run("一")]), &["b1a"]),
            block("b1a", BULLET, text("bullet", vec![run("一下面")]), &[]),
            block("b2", BULLET, text("bullet", vec![run("二")]), &[]),
            paragraph("p", vec![run("中间")]),
            block(
                "o1",
                ORDERED,
                json!({"ordered": {"elements": [run("第一")], "style": {"sequence": "3"}}}),
                &[],
            ),
            block(
                "o2",
                ORDERED,
                json!({"ordered": {"elements": [run("第二")], "style": {"sequence": "auto"}}}),
                &["o2p"],
            ),
            paragraph("o2p", vec![run("第二的下一段")]),
            block(
                "t1",
                TODO,
                json!({"todo": {"elements": [run("做完的")], "style": {"done": true}}}),
                &[],
            ),
            block("t2", TODO, text("todo", vec![run("没做的")]), &[]),
        ];
        assert_eq!(
            markdown(&items),
            "- 一\n  - 一下面\n- 二\n\n中间\n\n3. 第一\n4. 第二\n\n   第二的下一段\n- [x] 做完的\n- [ ] 没做的\n"
        );
    }

    #[test]
    fn code_quotes_and_callouts_are_written_as_blocks() {
        let items = [
            page(&["c", "q", "qc", "co"]),
            block(
                "c",
                CODE,
                json!({"code": {"elements": [run("fn main() {\n    ```\n}\n")], "style": {"language": 53}}}),
                &[],
            ),
            block("q", QUOTE, text("quote", vec![run("一句话")]), &[]),
            block(
                "qc",
                QUOTE_CONTAINER,
                json!({"quote_container": {}}),
                &["qc1", "qc2"],
            ),
            paragraph("qc1", vec![run("引用一")]),
            paragraph("qc2", vec![run("引用二")]),
            block(
                "co",
                CALLOUT,
                json!({"callout": {"background_color": 4}}),
                &["co1"],
            ),
            paragraph("co1", vec![run("小提示")]),
        ];
        assert_eq!(
            markdown(&items),
            "````rust\nfn main() {\n    ```\n}\n````\n\n> 一句话\n\n> 引用一\n>\n> 引用二\n\n> [!TIP]\n> 小提示\n"
        );
    }

    #[test]
    fn a_table_is_written_a_row_a_line() {
        let cell = |id: &str, children: &[&str]| {
            block(id, TABLE_CELL, json!({"table_cell": {}}), children)
        };
        let items = [
            page(&["t"]),
            block(
                "t",
                TABLE,
                json!({"table": {
                    "cells": ["c1", "c2", "c3", "c4"],
                    "property": {"row_size": 2, "column_size": 2},
                }}),
                &["c1", "c2", "c3", "c4"],
            ),
            cell("c1", &["c1t"]),
            json!({"block_id": "c1t", "block_type": 2,
                   "text": {"elements": [run("名字")], "style": {"align": 2}}}),
            cell("c2", &["c2t"]),
            paragraph("c2t", vec![run("说明")]),
            cell("c3", &["c3t", "c3u"]),
            paragraph("c3t", vec![run("a|b")]),
            paragraph("c3u", vec![run("第二行")]),
            cell("c4", &[]),
        ];
        assert_eq!(
            markdown(&items),
            "| 名字 | 说明 |\n| :---: | --- |\n| a\\|b<br>第二行 |  |\n"
        );
    }

    #[test]
    fn pictures_are_known_by_their_tokens_or_left_to_fetch() {
        let picture = |id: &str, token: &str| {
            block(
                id,
                IMAGE,
                json!({"image": {"token": token, "width": 10, "height": 10}}),
                &[],
            )
        };
        let items = [
            page(&["a", "b", "empty"]),
            picture("a", "tokenA"),
            picture("b", "tokenB"),
            picture("empty", ""),
        ];
        let known = |token: &str| (token == "tokenA").then(|| "assets/a.png".to_string());
        let converted = to_markdown(&items, &known, &NOBODY);
        assert_eq!(
            converted.text,
            "![](assets/a.png)\n\n![](feishu-picture:tokenB)\n"
        );
        assert_eq!(picture_tokens(&items), ["tokenA", "tokenB", ""]);
        assert_eq!(pictures_to_fetch(&converted.text), ["tokenB"]);
        let fetched = with_pictures(&converted.text, &|token| {
            (token == "tokenB").then(|| "assets/feishu-b.png".to_string())
        });
        assert_eq!(fetched, "![](assets/a.png)\n\n![](assets/feishu-b.png)\n");
        // One that could not be fetched is taken out.
        let unfetched = with_pictures("前\n\n![说明](feishu-picture:tokenB)\n\n后\n", &|_| {
            None
        });
        assert_eq!(unfetched, "前\n\n\n\n后\n");
    }

    #[test]
    fn a_documents_title_is_what_its_page_says() {
        assert_eq!(title_of_document(&[page(&[])]), "标题");
        let mut untitled = page(&[]);
        untitled["page"] = json!({"elements": []});
        assert_eq!(title_of_document(&[untitled]), "");
        assert_eq!(title_of_document(&[]), "");
    }

    #[test]
    fn files_are_links_once_known_and_fetched_only_when_asked() {
        let file = |id: &str, token: &str, name: &str| {
            block(
                id,
                FILE,
                json!({"file": {"token": token, "name": name, "view_type": 2}}),
                &[],
            )
        };
        let items = [
            page(&["p", "v", "w"]),
            paragraph("p", vec![run("前")]),
            file("v", "tokV", "演示 [一].mp4"),
            file("w", "tokW", "附件.pdf"),
        ];
        let known = |token: &str| (token == "tokV").then(|| "assets/演示.mp4".to_string());
        // As Feishu was at the last push or pull: one not known yet is left
        // out, as before files were brought back.
        let converted = to_markdown(&items, &known, &NOBODY);
        assert_eq!(converted.text, "前\n\n[演示  一 .mp4](assets/演示.mp4)\n");
        assert_eq!(converted.left_out.get("文件"), Some(&1));
        // As it is now: written to be fetched.
        let converted = to_markdown_fetching_files(&items, &known, &NOBODY);
        assert_eq!(
            converted.text,
            "前\n\n[演示  一 .mp4](assets/演示.mp4)\n\n[附件.pdf](feishu-file:tokW)\n"
        );
        assert!(converted.left_out.is_empty());
        assert_eq!(
            files_to_fetch(&converted.text),
            [("tokW".to_string(), "附件.pdf".to_string())]
        );
        let fetched = with_files(&converted.text, &|_| Some("assets/附件.pdf".into()));
        assert!(
            fetched.ends_with("\n\n[附件.pdf](assets/附件.pdf)\n"),
            "{fetched}"
        );
        // One that could not be fetched goes with the gap it would be in.
        let unfetched = with_files(&converted.text, &|_| None);
        assert_eq!(unfetched, "前\n\n[演示  一 .mp4](assets/演示.mp4)\n");
        // A file is Feishu's to keep, whatever it is written as.
        let (_, tops) = write_top_level(&items, &known);
        assert!(!tops[0].kept && tops[1].kept && tops[2].kept);
    }

    #[test]
    fn a_groups_card_is_a_link_that_opens_the_group() {
        let card =
            |id: &str, chat: &str| block(id, 20, json!({"chat_card": {"chat_id": chat}}), &[]);
        let quoted_text = |id: &str, words: &str| paragraph(id, vec![run(words)]);
        let items = [
            page(&["p", "c1", "q", "t"]),
            paragraph("p", vec![run("前")]),
            card("c1", "oc_one"),
            block("q", QUOTE_CONTAINER, json!({}), &["qa", "c2", "qb"]),
            quoted_text("qa", "参会人"),
            card("c2", "oc_two"),
            quoted_text("qb", "222"),
            block(
                "t",
                TABLE,
                json!({"table": {"cells": ["tc"], "property": {"row_size": 1, "column_size": 1}}}),
                &["tc"],
            ),
            block("tc", TABLE_CELL, json!({"table_cell": {}}), &["c3"]),
            card("c3", "oc_three"),
            // One that names no group, or one that could not be a link.
            card("c4", ""),
            card("c5", "oc_x) [y"),
        ];
        let link = |chat: &str| format!("[群名片]({CHAT_LINK}{chat})");
        // As Feishu is now, every card is written.
        let converted = to_markdown_fetching_files(&items, &|_| None, &NOBODY);
        let written = format!(
            "前\n\n{}\n\n> 参会人\n>\n> {}\n>\n> 222\n\n| {} |\n| --- |\n",
            link("oc_one"),
            link("oc_two"),
            link("oc_three")
        );
        assert_eq!(converted.text, written);
        assert!(converted.left_out.is_empty());
        // As Feishu was at the last push or pull, only those brought back
        // then: one that was there but not brought back is then told apart
        // as new, as a file is.
        let converted = to_markdown(&items, &|_| None, &NOBODY);
        assert_eq!(
            converted.text,
            "前\n\n> 参会人\n>\n> 222\n\n|  |\n| --- |\n"
        );
        assert_eq!(converted.left_out.get("群名片"), Some(&3));
        let known: BTreeMap<String, String> = chats_written(&written).into_iter().collect();
        assert_eq!(known.len(), 3);
        assert_eq!(known["oc_two"], format!("{CHAT_LINK}oc_two"));
        let converted = to_markdown(&items, &|chat| known.get(chat).cloned(), &NOBODY);
        assert_eq!(converted.text, written);
        let mut odd = items.to_vec();
        odd[0] = page(&["p", "c4", "c5"]);
        let converted = to_markdown_fetching_files(&odd, &|_| None, &NOBODY);
        assert_eq!(converted.text, "前\n");
        assert_eq!(converted.left_out.get("群名片"), Some(&2));
        // One at the top is Feishu's to keep, as a file is; the quote it is
        // in is the user's.
        let (_, tops) = write_top_level(&items, &|_| None);
        assert!(!tops[0].kept && tops[1].kept && !tops[2].kept);
        // And the link is known again for the group it opens, as Feishu
        // spells it.
        let spelled =
            "https%3A%2F%2Fapplink.feishu.cn%2Fclient%2Fchat%2Fopen%3FopenChatId%3Doc_two";
        assert_eq!(chat_of_link(spelled).as_deref(), Some("oc_two"));
        assert_eq!(
            chat_of_link(&format!("{CHAT_LINK}oc_two")).as_deref(),
            Some("oc_two")
        );
        assert_eq!(
            chat_of_link("https://applink.feishu.cn/client/chat/open?openId=ou_a"),
            None
        );
        assert_eq!(chat_of_link(&format!("{CHAT_LINK}oc_two&x=1")), None);
        assert_eq!(chat_of_link("https://example.com/"), None);
    }

    #[test]
    fn a_file_among_the_words_of_a_paragraph_is_a_link_there() {
        let file = |id: &str, token: &str, name: &str| {
            block(
                id,
                FILE,
                json!({"file": {"token": token, "name": name}}),
                &[],
            )
        };
        let inline = |id: &str| json!({"inline_block": {"block_id": id}});
        let mut mixed = paragraph("p", vec![run("看这段 "), inline("view"), run(" 再说")]);
        mixed["children"] = json!(["view"]);
        let mut alone = paragraph("q", vec![inline("w")]);
        alone["children"] = json!(["w"]);
        let items = [
            page(&["p", "q", "r"]),
            mixed,
            block("view", VIEW, json!({"view": {"view_type": 3}}), &["v"]),
            file("v", "tokV", "演示.mp4"),
            alone,
            file("w", "tokW", "附件.pdf"),
            // Named by the file's own place, as an attachment in the text.
            paragraph(
                "r",
                vec![json!({"file": {"file_token": "tokX", "source_block_id": "x"}})],
            ),
            file("x", "tokX", "表.xlsx"),
        ];
        // Not known and not fetched: left out, as a file of its own is.
        let converted = to_markdown(&items, &|_| None, &NOBODY);
        assert_eq!(converted.text, "看这段  再说\n");
        assert_eq!(converted.left_out.get("文件"), Some(&3));
        assert_eq!(converted.left_out.get("内嵌的块"), None);
        // Fetched: a link where it is, and its view not written again.
        let converted = to_markdown_fetching_files(&items, &|_| None, &NOBODY);
        assert_eq!(
            converted.text,
            "看这段 [演示.mp4](feishu-file:tokV) 再说\n\n[附件.pdf](feishu-file:tokW)\n\n[表.xlsx](feishu-file:tokX)\n"
        );
        assert!(converted.left_out.is_empty(), "{:?}", converted.left_out);
        assert_eq!(
            files_to_fetch(&converted.text),
            [
                ("tokV".to_string(), "演示.mp4".to_string()),
                ("tokW".to_string(), "附件.pdf".to_string()),
                ("tokX".to_string(), "表.xlsx".to_string())
            ]
        );
        // One that could not be fetched takes nothing else with it.
        let unfetched = with_files(&converted.text, &|_| None);
        assert_eq!(unfetched, "看这段  再说\n");
        // A paragraph that is only the file is Feishu's to keep, as a file
        // of its own is; one with words in it is the user's.
        let known = |token: &str| Some(format!("assets/{token}"));
        let (written, tops) = write_top_level(&items, &known);
        assert_eq!(
            written,
            "看这段 [演示.mp4](assets/tokV) 再说\n\n[附件.pdf](assets/tokW)\n\n[表.xlsx](assets/tokX)\n"
        );
        assert!(!tops[0].kept && tops[1].kept && tops[2].kept);
    }

    #[test]
    fn what_cannot_be_written_is_counted_and_what_it_holds_is_kept() {
        let items = [
            page(&["board", "sheet", "grid", "p"]),
            block("board", 43, json!({"board": {"token": "x"}}), &[]),
            block("sheet", 30, json!({"sheet": {"token": "y"}}), &[]),
            block(
                "grid",
                24,
                json!({"grid": {"column_size": 2}}),
                &["col1", "col2"],
            ),
            block("col1", 25, json!({"grid_column": {}}), &["g1"]),
            paragraph("g1", vec![run("左栏")]),
            block("col2", 25, json!({"grid_column": {}}), &["g2"]),
            paragraph("g2", vec![run("右栏")]),
            paragraph(
                "p",
                vec![
                    run("找 "),
                    json!({"mention_user": {"user_id": "ou_1"}}),
                    run(" 看 "),
                    json!({"mention_doc": {"title": "另一篇", "url": "https%3A%2F%2Fx.feishu.cn%2Fdocx%2Fabc"}}),
                    json!({"reminder": {"expire_time": 0}}),
                ],
            ),
        ];
        let converted = to_markdown(&items, &|_| None, &NOBODY);
        assert_eq!(
            converted.text,
            "左栏\n\n右栏\n\n找 @某人 看 [另一篇](https://x.feishu.cn/docx/abc)\n"
        );
        assert_eq!(
            converted.left_out,
            BTreeMap::from([("日期提醒", 1), ("画板", 1), ("电子表格", 1)])
        );
        assert_eq!(converted.mentions, 1);
    }

    #[test]
    fn a_person_whose_name_is_known_is_mentioned_by_it() {
        let items = [
            page(&["p", "q"]),
            paragraph(
                "p",
                vec![
                    run("参会人："),
                    json!({"mention_user": {"user_id": "ou_me"}}),
                    run(" "),
                    json!({"mention_user": {"user_id": "ou_other"}}),
                ],
            ),
            paragraph(
                "q",
                vec![json!({"mention_user": {"user_id": "ou_me",
                    "text_element_style": {"bold": true}}})],
            ),
        ];
        let people = BTreeMap::from([("ou_me".to_string(), "王小明".to_string())]);
        let converted = to_markdown(&items, &|_| None, &people);
        assert_eq!(converted.text, "参会人：@王小明 @某人\n\n<b>@王小明</b>\n");
        // Only the one not known is counted as someone.
        assert_eq!(converted.mentions, 1);
        assert_eq!(
            people_mentioned(&items),
            BTreeSet::from(["ou_me".to_string(), "ou_other".to_string()])
        );
    }

    #[test]
    fn a_formula_alone_is_a_block_and_beside_text_is_inline() {
        let items = [
            page(&["a", "b"]),
            paragraph("a", vec![json!({"equation": {"content": "E = mc^2\n"}})]),
            paragraph(
                "b",
                vec![run("面积 "), json!({"equation": {"content": "\\pi r^2"}})],
            ),
        ];
        assert_eq!(markdown(&items), "$$\nE = mc^2\n$$\n\n面积 $\\pi r^2$\n");
    }

    #[test]
    fn blocks_listed_twice_or_in_a_circle_are_written_once() {
        let items = [
            page(&["a", "a", "loop"]),
            paragraph("a", vec![run("一")]),
            block("loop", BULLET, text("bullet", vec![run("圈")]), &["loop"]),
        ];
        assert_eq!(markdown(&items), "一\n\n- 圈\n");
        // A rule that opens the document is not read as the start of data
        // about it.
        let items = [
            page(&["hr", "p"]),
            block("hr", DIVIDER, json!({"divider": {}}), &[]),
            paragraph("p", vec![run("正文")]),
        ];
        assert_eq!(markdown(&items), "***\n\n正文\n");
    }
}
