//! The names of the people mentioned in a document, read from its plain
//! text.
//!
//! A block names the people mentioned in it only by the numbers Feishu has
//! for them. The document's plain text, which Feishu gives with the same
//! permission as its blocks, writes each of them as `@` and their name, a
//! line to a block. The blocks are laid along that text one after the
//! other; where a block's words fit a line, what stands in the line where
//! a person is mentioned is their name.
//!
//! What does not fit is passed over: a person whose name is not found this
//! way is written as someone, never as someone else.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use anyhow::{Context as _, Result};
use gpui_kit::http_client::{AsyncBody, HttpClient, Request};
use serde_json::Value;

use super::{
    OPEN,
    blocks::people_mentioned,
    wire::{self, Pause, authorized},
};

/// How many lines on from where the last block fitted the next one is
/// looked for: a block the plain text writes otherwise is passed over, and
/// those after it are still found.
const LINES_AHEAD: usize = 256;
/// How many ways of fitting a block to a line are tried before it is taken
/// not to fit there.
const TRIES: usize = 1024;
/// The longest name taken for one, in characters.
const LONGEST_NAME: usize = 64;

/// The request for the plain text of `document`, with the people mentioned
/// in it by their names.
fn plain_text_request(token: &str, document: &str) -> Result<Request<AsyncBody>> {
    authorized(
        "GET",
        format!(
            "{OPEN}/open-apis/docx/v1/documents/{}/raw_content?lang=0",
            wire::percent(document)
        ),
        token,
    )
    .body(AsyncBody::empty())
    .context("没能写出查询文档纯文本的请求")
}

/// The plain text of `document` as it is now.
pub async fn plain_text(
    client: &Arc<dyn HttpClient>,
    token: &str,
    document: &str,
    pause: &Pause,
) -> Result<String> {
    let data = wire::data(&wire::ask(client, plain_text_request(token, document)?, pause).await?)?;
    Ok(wire::text_of(&data, "content")?.to_string())
}

/// What a block's words are, laid along its line of plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece<'a> {
    /// Words written in the line as they are in the block.
    Words(String),
    /// Someone mentioned, by their number: `@` and their name.
    Person(&'a str),
    /// Something whose words in the line are not known (a reminder, a
    /// file): any words, on the same line.
    Unknown,
}

/// The names of the people mentioned in `items` (a document's blocks, as
/// listed) that `plain`, its plain text, writes: each by the number
/// Feishu has for them. Someone found under two names is left out.
pub fn names_in_plain_text(items: &[Value], plain: &str) -> BTreeMap<String, String> {
    let mentioned = people_mentioned(items);
    let mut found: HashMap<&str, HashSet<&str>> = HashMap::new();
    let line_starts: Vec<usize> = std::iter::once(0)
        .chain(plain.match_indices('\n').map(|(at, _)| at + 1))
        .filter(|&at| at < plain.len())
        .collect();
    let mut next_line = 0;
    for block in in_document_order(items) {
        if mentioned
            .iter()
            .all(|person| found.contains_key(person.as_str()))
        {
            break;
        }
        let Some(pieces) = pieces_of(block) else {
            continue;
        };
        let has_person = pieces.iter().any(|piece| matches!(piece, Piece::Person(_)));
        // Unknown words without a person in them: nothing to find, and
        // costly to fit.
        if !has_person && pieces.contains(&Piece::Unknown) {
            continue;
        }
        let ahead = next_line..line_starts.len().min(next_line + LINES_AHEAD);
        for line in ahead {
            let mut names = Vec::new();
            let mut tries = 0;
            let Some(end) = fit(&pieces, plain, line_starts[line], &mut tries, &mut names) else {
                continue;
            };
            for (person, name) in names {
                found.entry(person).or_default().insert(name);
            }
            next_line = line_starts.partition_point(|&start| start <= end);
            break;
        }
    }
    found
        .into_iter()
        .filter_map(|(person, names)| {
            let mut names = names.into_iter();
            match (names.next(), names.next()) {
                (Some(name), None) => Some((person.to_string(), name.to_string())),
                _ => None,
            }
        })
        .collect()
}

/// The blocks of the document in the order its plain text has them: the
/// page (its title), then each block and what is under it.
fn in_document_order(items: &[Value]) -> Vec<&Value> {
    let by_id: HashMap<&str, &Value> = items
        .iter()
        .filter_map(|block| Some((block.get("block_id")?.as_str()?, block)))
        .collect();
    fn children_of(block: &Value) -> Vec<&str> {
        block
            .get("children")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect()
    }
    let roots: Vec<&Value> = match items
        .iter()
        .find(|block| block.get("block_type").and_then(Value::as_i64) == Some(1))
    {
        Some(page) => vec![page],
        None => {
            let children: HashSet<&str> = items.iter().flat_map(children_of).collect();
            items
                .iter()
                .filter(|block| {
                    block
                        .get("block_id")
                        .and_then(Value::as_str)
                        .is_none_or(|id| !children.contains(id))
                })
                .collect()
        }
    };
    let (mut order, mut seen) = (Vec::new(), HashSet::new());
    let mut ahead: Vec<&Value> = roots.into_iter().rev().collect();
    while let Some(block) = ahead.pop() {
        let id = block.get("block_id").and_then(Value::as_str).unwrap_or("");
        if !id.is_empty() && !seen.insert(id) {
            continue;
        }
        order.push(block);
        ahead.extend(
            children_of(block)
                .into_iter()
                .rev()
                .filter_map(|child| by_id.get(child).copied()),
        );
    }
    order
}

/// What the words of `block` are, piece by piece; `None` for a block with
/// no words, which has no line of its own to be found by.
fn pieces_of(block: &Value) -> Option<Vec<Piece<'_>>> {
    let elements = block
        .as_object()?
        .values()
        .find_map(|held| held.get("elements")?.as_array())?;
    let mut pieces: Vec<Piece> = Vec::new();
    for element in elements {
        let piece = if let Some(content) = element
            .get("text_run")
            .and_then(|run| run.get("content"))
            .and_then(Value::as_str)
        {
            Piece::Words(content.to_string())
        } else if let Some(title) = element
            .get("mention_doc")
            .and_then(|mention| mention.get("title"))
            .and_then(Value::as_str)
            .filter(|title| !title.is_empty())
        {
            Piece::Words(title.to_string())
        } else if let Some(person) = element
            .get("mention_user")
            .and_then(|mention| mention.get("user_id"))
            .and_then(Value::as_str)
            .filter(|person| !person.is_empty())
        {
            Piece::Person(person)
        } else {
            Piece::Unknown
        };
        match (pieces.last_mut(), piece) {
            (_, Piece::Words(words)) if words.is_empty() => {}
            (Some(Piece::Words(before)), Piece::Words(words)) => before.push_str(&words),
            (Some(Piece::Unknown), Piece::Unknown) => {}
            (_, piece) => pieces.push(piece),
        }
    }
    (!pieces.is_empty()).then_some(pieces)
}

/// Where `pieces` fit `text` from `at`, which is where a line begins, to
/// the end of a line; with the name each person mentioned in them has
/// there pushed onto `names`. The shortest names that let the rest fit
/// are taken.
fn fit<'p, 't>(
    pieces: &[Piece<'p>],
    text: &'t str,
    at: usize,
    tries: &mut usize,
    names: &mut Vec<(&'p str, &'t str)>,
) -> Option<usize> {
    *tries += 1;
    if *tries > TRIES {
        return None;
    }
    let line_end = text[at..].find('\n').map_or(text.len(), |end| at + end);
    let Some((piece, rest)) = pieces.split_first() else {
        return (at == line_end).then_some(at);
    };
    // Where what comes after this piece may begin.
    let may_follow = |end: usize| match rest.first() {
        None => end == line_end,
        Some(Piece::Words(words)) => text[end..].starts_with(words.as_str()),
        Some(Piece::Person(_)) => text[end..].starts_with('@'),
        Some(Piece::Unknown) => true,
    };
    match piece {
        Piece::Words(words) => {
            let end = at + words.len();
            text[at..]
                .starts_with(words.as_str())
                .then(|| fit(rest, text, end, tries, names))
                .flatten()
        }
        Piece::Person(person) => {
            if !text[at..].starts_with('@') {
                return None;
            }
            let start = at + 1;
            for (count, (offset, ch)) in text[start..line_end].char_indices().enumerate() {
                if ch == '@' || count >= LONGEST_NAME {
                    break;
                }
                let end = start + offset + ch.len_utf8();
                if !may_follow(end) {
                    continue;
                }
                let name = text[start..end].trim();
                // After a person, words that are not known could be part
                // of the name: there it is not taken.
                let named = !name.is_empty() && rest.first() != Some(&Piece::Unknown);
                if named {
                    names.push((*person, name));
                }
                if let Some(end) = fit(rest, text, end, tries, names) {
                    return Some(end);
                }
                if named {
                    names.pop();
                }
            }
            None
        }
        Piece::Unknown => {
            // Taking no words at all among them: what Feishu leaves out of
            // the plain text.
            let ends = text[at..line_end]
                .char_indices()
                .map(|(offset, _)| at + offset)
                .chain(std::iter::once(line_end));
            for end in ends {
                if may_follow(end)
                    && let Some(end) = fit(rest, text, end, tries, names)
                {
                    return Some(end);
                }
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn run(content: &str) -> Value {
        json!({"text_run": {"content": content}})
    }

    fn mention(person: &str) -> Value {
        json!({"mention_user": {"user_id": person}})
    }

    fn text(id: &str, elements: Vec<Value>) -> Value {
        json!({"block_id": id, "block_type": 2, "text": {"elements": elements}})
    }

    fn page(children: &[&str], title: &str) -> Value {
        json!({"block_id": "doc", "block_type": 1, "children": children,
               "page": {"elements": [run(title)]}})
    }

    #[test]
    fn the_people_mentioned_are_named_as_the_plain_text_writes_them() {
        // As a meeting's notes in Feishu have it: two people side by
        // side, a document after them, and names that are only words.
        let items = vec![
            page(&["quote"], "纪要"),
            json!({"block_id": "quote", "block_type": 34, "children": ["who"]}),
            text(
                "who",
                vec![
                    run("参会人："),
                    mention("ou_me"),
                    mention("ou_duan"),
                    json!({"mention_doc": {"title": "智能纪要：视频会议", "url": "https://x"}}),
                    run(" @赵一凡"),
                ],
            ),
        ];
        let plain = "纪要\n\n参会人：@王小明@段智能纪要：视频会议 @赵一凡\n";
        assert_eq!(
            names_in_plain_text(&items, plain),
            BTreeMap::from([
                ("ou_duan".into(), "段".into()),
                ("ou_me".into(), "王小明".into()),
            ])
        );
    }

    #[test]
    fn blocks_alike_are_told_apart_by_where_they_come() {
        // The same words around a different person, and before them a
        // line of words alone that would fit as well.
        let items = vec![
            page(&["a", "b", "c"], "分工"),
            text("a", vec![run("负责人：@张三")]),
            text("b", vec![run("负责人："), mention("ou_li")]),
            text("c", vec![run("负责人："), mention("ou_wang")]),
        ];
        let plain = "分工\n负责人：@张三\n负责人：@李四\n负责人：@王五\n";
        assert_eq!(
            names_in_plain_text(&items, plain),
            BTreeMap::from([
                ("ou_li".into(), "李四".into()),
                ("ou_wang".into(), "王五".into()),
            ])
        );
    }

    #[test]
    fn a_name_that_cannot_be_told_is_left_out() {
        let items = vec![
            page(&["a", "b", "c", "d"], "标题"),
            // A person and after them something whose words are not
            // known: where the name ends cannot be told.
            text(
                "a",
                vec![mention("ou_a"), json!({"reminder": {"expire_time": "1"}})],
            ),
            // A line the plain text writes otherwise.
            text("b", vec![run("找"), mention("ou_b"), run("。")]),
            // Two names for one person.
            text("c", vec![mention("ou_c")]),
            text("d", vec![run("再找 "), mention("ou_c")]),
        ];
        let plain = "标题\n@甲7月1日\n找 @乙 吧\n@丙\n再找 @丁\n";
        assert_eq!(names_in_plain_text(&items, plain), BTreeMap::new());
        // With nothing to fit, nothing is named.
        assert_eq!(names_in_plain_text(&items, ""), BTreeMap::new());
    }

    #[test]
    fn a_block_written_otherwise_does_not_stop_those_after_it() {
        let items = vec![
            page(&["code", "a", "table"], "标题"),
            json!({"block_id": "code", "block_type": 14,
                   "code": {"elements": [run("let a = 1;\nlet b = 2;")]}}),
            text("a", vec![run("见 "), json!({"file": {"file_token": "f"}})]),
            json!({"block_id": "table", "block_type": 31, "children": ["cell"]}),
            json!({"block_id": "cell", "block_type": 32, "children": ["in"]}),
            text("in", vec![mention("ou_a"), run(" 跟进")]),
        ];
        let plain = "标题\nlet a = 1;\nlet b = 2;\n见 附件.pdf\n@阿明 跟进\n";
        assert_eq!(
            names_in_plain_text(&items, plain),
            BTreeMap::from([("ou_a".into(), "阿明".into())])
        );
    }

    #[test]
    fn the_plain_text_is_asked_for_with_the_names_in_it() {
        let request = plain_text_request("u-1", "doc+1").unwrap();
        assert_eq!(request.method(), "GET");
        assert_eq!(
            request.uri().to_string(),
            "https://open.feishu.cn/open-apis/docx/v1/documents/doc%2B1/raw_content?lang=0"
        );
        assert_eq!(request.headers()["Authorization"], "Bearer u-1");
    }
}
