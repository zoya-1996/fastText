//! Bringing back what was done in Feishu to a pushed document: its blocks
//! as they are now, and the pictures in it this machine does not have.
//!
//! What a document became is compared with what it was when it was pushed,
//! or last brought back, and kept for that in a [`Counterpart`]: the text
//! it stood for, and the blocks Feishu had made of it then.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use gpui_kit::http_client::{AsyncBody, HttpClient, Request};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    OPEN,
    wire::{self, Pause, authorized},
};

/// How many blocks are asked for at a time, which is as many as Feishu
/// gives.
const PAGE_SIZE: usize = 500;
/// How often more are asked for before the document is taken to have no
/// end.
const PAGES_AT_MOST: usize = 60;

/// How long is waited between two pictures: Feishu gives out five files a
/// second.
const BETWEEN_PICTURES: Duration = Duration::from_millis(250);

/// A document pushed to Feishu, as it was the last time it and the user's
/// own text said the same.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counterpart {
    /// What Feishu calls it, which calls about it are made with.
    pub document: String,
    /// Where it is, to open in a browser.
    pub url: String,
    /// The user's text it stood for: as it was pushed, with what was
    /// brought back since.
    pub text: String,
    /// The blocks Feishu had made of that text, as it listed them.
    pub blocks: Vec<Value>,
    /// The pictures of the text known by their tokens in Feishu, each with
    /// the address the text has for it.
    pub pictures: BTreeMap<String, String>,
}

/// The request that lists the blocks of `document`, from `page` on where
/// there is more than was listed before.
pub(super) fn blocks_request(
    token: &str,
    document: &str,
    page: Option<&str>,
) -> Result<Request<AsyncBody>> {
    let mut url = format!(
        "{OPEN}/open-apis/docx/v1/documents/{}/blocks?page_size={PAGE_SIZE}&document_revision_id=-1",
        wire::percent(document)
    );
    if let Some(page) = page {
        url.push_str(&format!("&page_token={}", wire::percent(page)));
    }
    authorized("GET", url, token)
        .body(AsyncBody::empty())
        .context("没能写出查询文档内容的请求")
}

/// The blocks in the answer to [`blocks_request`], as Feishu wrote them,
/// and where to go on from if there are more.
pub(super) fn page_of_blocks(body: &str) -> Result<(Vec<Value>, Option<String>)> {
    let mut data = wire::data(body)?;
    let blocks = match data.get_mut("items").map(Value::take) {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    let more = data
        .get("has_more")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let next = data
        .get("page_token")
        .and_then(Value::as_str)
        .filter(|token| more && !token.is_empty())
        .map(str::to_string);
    Ok((blocks, next))
}

/// All the blocks of `document` as they are now, a page at a time.
pub async fn list_blocks(
    client: &Arc<dyn HttpClient>,
    token: &str,
    document: &str,
    pause: &Pause,
) -> Result<Vec<Value>> {
    let mut blocks = Vec::new();
    let mut page = None;
    for _ in 0..PAGES_AT_MOST {
        let request = blocks_request(token, document, page.as_deref())?;
        let (listed, next) = page_of_blocks(&wire::ask(client, request, pause).await?)?;
        blocks.extend(listed);
        page = next;
        if page.is_none() {
            break;
        }
    }
    Ok(blocks)
}

/// A picture of a document in Feishu, as fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedPicture {
    pub bytes: Vec<u8>,
    /// What the name of a file of it ends with.
    pub ending: &'static str,
}

/// The request for the picture Feishu knows as `file_token`.
fn picture_request(token: &str, file_token: &str) -> Result<Request<AsyncBody>> {
    authorized(
        "GET",
        format!(
            "{OPEN}/open-apis/drive/v1/medias/{}/download",
            wire::percent(file_token)
        ),
        token,
    )
    .body(AsyncBody::empty())
    .context("没能写出下载图片的请求")
}

/// Fetches the pictures `tokens`, one after the other. Each comes with
/// what became of it: a picture that does not come leaves the others to.
pub async fn fetch_pictures(
    client: &Arc<dyn HttpClient>,
    token: &str,
    tokens: &[String],
    pause: &Pause,
) -> Vec<(String, Result<FetchedPicture>)> {
    let mut fetched = Vec::with_capacity(tokens.len());
    for (ix, file_token) in tokens.iter().enumerate() {
        if ix > 0 {
            pause(BETWEEN_PICTURES).await;
        }
        let picture = async {
            let (bytes, kind) =
                wire::fetch(client, picture_request(token, file_token)?, pause).await?;
            let ending = ending_of(kind.as_deref(), &bytes);
            anyhow::Ok(FetchedPicture { bytes, ending })
        };
        fetched.push((file_token.clone(), picture.await));
    }
    fetched
}

/// What a picture's file is called after: by the kind the answer says it
/// is, or by how it begins, and as the common kind where neither tells.
fn ending_of(kind: Option<&str>, bytes: &[u8]) -> &'static str {
    let kind = kind.unwrap_or_default().to_ascii_lowercase();
    let by_kind = [
        ("image/png", "png"),
        ("image/jpeg", "jpg"),
        ("image/jpg", "jpg"),
        ("image/gif", "gif"),
        ("image/webp", "webp"),
        ("image/svg", "svg"),
        ("image/bmp", "bmp"),
    ];
    if let Some((_, ending)) = by_kind.iter().find(|(named, _)| kind.starts_with(named)) {
        return ending;
    }
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xff, 0xd8, 0xff, ..] => "jpg",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        [b'B', b'M', ..] => "bmp",
        _ if bytes.starts_with(b"<svg") || bytes.starts_with(b"<?xml") => "svg",
        _ => "png",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_blocks_of_a_document_are_asked_for_a_page_at_a_time() {
        let request = blocks_request("u-1", "doc1", None).unwrap();
        assert_eq!(request.method(), "GET");
        assert_eq!(
            request.uri().to_string(),
            "https://open.feishu.cn/open-apis/docx/v1/documents/doc1/blocks\
             ?page_size=500&document_revision_id=-1"
        );
        assert_eq!(request.headers()["Authorization"], "Bearer u-1");
        let request = blocks_request("u-1", "doc1", Some("next+1")).unwrap();
        assert!(request.uri().to_string().ends_with("&page_token=next%2B1"));

        let body = json!({"code": 0, "data": {
            "items": [{"block_id": "doc1", "block_type": 1}, {"block_id": "a", "block_type": 27}],
            "has_more": true,
            "page_token": "next+1",
        }})
        .to_string();
        let (blocks, next) = page_of_blocks(&body).unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[1]["block_id"], "a");
        assert_eq!(next.as_deref(), Some("next+1"));
        // A token for more is only one while there is more.
        let last = json!({"code": 0, "data": {"items": [], "has_more": false, "page_token": "x"}});
        assert_eq!(page_of_blocks(&last.to_string()).unwrap().1, None);
        assert!(page_of_blocks(r#"{"code":99991679,"msg":"Unauthorized"}"#).is_err());
    }

    #[test]
    fn a_picture_is_asked_for_by_its_token_and_named_by_its_kind() {
        let request = picture_request("u-1", "boxcn+1").unwrap();
        assert_eq!(request.method(), "GET");
        assert_eq!(
            request.uri().to_string(),
            "https://open.feishu.cn/open-apis/drive/v1/medias/boxcn%2B1/download"
        );
        assert_eq!(request.headers()["Authorization"], "Bearer u-1");
        assert_eq!(ending_of(Some("image/jpeg"), b""), "jpg");
        assert_eq!(ending_of(Some("IMAGE/PNG; charset=binary"), b""), "png");
        assert_eq!(ending_of(Some("application/octet-stream"), b"GIF89a.."), "gif");
        assert_eq!(ending_of(None, b"RIFF....WEBPVP8 "), "webp");
        assert_eq!(ending_of(None, b"<svg xmlns"), "svg");
        assert_eq!(ending_of(None, b"what is this"), "png");
    }

    #[test]
    fn what_is_kept_of_a_counterpart_reads_back_as_it_was() {
        let counterpart = Counterpart {
            document: "doc1".into(),
            url: "https://example.feishu.cn/docx/doc1".into(),
            text: "# 标题\n\n![](assets/a.png)\n".into(),
            blocks: vec![json!({"block_id": "doc1", "block_type": 1})],
            pictures: BTreeMap::from([("tok".into(), "assets/a.png".into())]),
        };
        let written = serde_json::to_string(&counterpart).unwrap();
        assert_eq!(
            serde_json::from_str::<Counterpart>(&written).unwrap(),
            counterpart
        );
        // A field that an older app did not write is empty.
        let older: Counterpart = serde_json::from_str(r#"{"document":"doc1"}"#).unwrap();
        assert!(older.blocks.is_empty() && older.pictures.is_empty());
    }
}
