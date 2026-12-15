//! The pictures of a document that are files on this machine, sent after
//! it.
//!
//! Feishu imports one file of text, and a picture that text names by a
//! path on this machine it has no way to fetch. What it leaves in the
//! document for each picture is a place for one: an image block, empty
//! where it could not get the picture. So once the document is there, its
//! blocks are listed, the places for pictures are told apart from the
//! rest, and each picture from this machine is sent up to its place.

use std::{collections::HashMap, sync::Arc, time::Duration};

use anyhow::{Context as _, Result, bail};
use gpui_kit::http_client::{AsyncBody, HttpClient, Request};
use serde_json::{Value, json};

use super::{
    OPEN,
    pull::list_blocks,
    wire::{self, Part, Pause, authorized},
};

/// What kind of block a picture is, by Feishu's numbering.
const IMAGE_BLOCK: i64 = 27;
/// What kind the block is that holds all the others.
const PAGE_BLOCK: i64 = 1;

/// How long is waited between two pictures. Feishu takes three changes to
/// a document in a second, and each picture is one.
pub(super) const BETWEEN_PICTURES: Duration = Duration::from_millis(400);

/// The largest picture Feishu takes, in bytes.
pub const LARGEST_PICTURE: usize = 20 * 1024 * 1024;

/// A picture of the document that is a file on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalPicture {
    /// Which of the document's pictures it is, the first being 0, counting
    /// the ones on the network too.
    pub position: usize,
    /// What its file is called.
    pub name: String,
    /// What its file holds.
    pub bytes: Vec<u8>,
}

/// How sending the pictures went.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attached {
    /// How many are in the document now.
    pub attached: usize,
    /// How many are not, with why the first of those is not.
    pub failed: usize,
    pub trouble: Option<String>,
}

/// A block of a document, as far as finding the places for pictures needs
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Block {
    id: String,
    kind: i64,
    children: Vec<String>,
    /// Whether it is a place for a picture that has none yet.
    empty: bool,
}

impl Block {
    /// The block as Feishu listed it, as far as is needed here.
    fn read(item: &Value) -> Option<Self> {
        let text = |value: &Value| value.as_str().map(str::to_string);
        Some(Self {
            id: item.get("block_id").and_then(text)?,
            kind: item.get("block_type").and_then(Value::as_i64)?,
            children: item
                .get("children")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(text)
                .collect(),
            empty: item
                .get("image")
                .and_then(|image| image.get("token"))
                .and_then(Value::as_str)
                .is_none_or(str::is_empty),
        })
    }
}

/// The places for pictures among `blocks`, in the order they come in the
/// document, each with whether it is empty.
///
/// The blocks are listed flat, each naming its children; the order of the
/// document is the page's children in turn, each followed by its own. A
/// list that does not hang together that way is taken in the order it
/// came.
fn picture_places(blocks: &[Block]) -> Vec<(&str, bool)> {
    let by_id: HashMap<&str, &Block> = blocks
        .iter()
        .map(|block| (block.id.as_str(), block))
        .collect();
    let mut places = Vec::new();
    let mut seen = 0;
    if let Some(page) = blocks.iter().find(|block| block.kind == PAGE_BLOCK) {
        let mut ahead = vec![page];
        while let Some(block) = ahead.pop() {
            seen += 1;
            // More than there are means it goes round in a circle.
            if seen > blocks.len() {
                break;
            }
            if block.kind == IMAGE_BLOCK {
                places.push((block.id.as_str(), block.empty));
            }
            ahead.extend(
                block
                    .children
                    .iter()
                    .rev()
                    .filter_map(|child| by_id.get(child.as_str()).copied()),
            );
        }
    }
    if seen != blocks.len() {
        places = blocks
            .iter()
            .filter(|block| block.kind == IMAGE_BLOCK)
            .map(|block| (block.id.as_str(), block.empty))
            .collect();
    }
    places
}

/// The place of each of `pictures`, in their order, among `places`.
///
/// A document of `total` pictures that became as many places has them in
/// the same order, so each picture goes to the place it has in the count.
/// Where the count is another, as when Feishu left out a picture it could
/// make nothing of, the empty places are the ones it could not fill, and
/// if there are as many of those as pictures from this machine, those are
/// theirs. Otherwise nothing tells which place is whose, and no picture is
/// put where it may not belong.
fn places_for<'a>(
    places: &[(&'a str, bool)],
    total: usize,
    pictures: &[LocalPicture],
) -> Result<Vec<&'a str>> {
    if places.len() == total
        && pictures
            .iter()
            .all(|picture| picture.position < places.len())
    {
        return Ok(pictures
            .iter()
            .map(|picture| places[picture.position].0)
            .collect());
    }
    let empty: Vec<&str> = places
        .iter()
        .filter(|(_, empty)| *empty)
        .map(|(id, _)| *id)
        .collect();
    if empty.len() == pictures.len() {
        return Ok(empty);
    }
    bail!(
        "文档里有 {total} 张图片，飞书导入之后留了 {} 个图片的位置（其中 {} 个空着），对不上，没法确定哪张放哪里",
        places.len(),
        empty.len()
    )
}

/// A name for the file part of a form: the ending of `name` after
/// something every server reads the same way.
fn plain_name(name: &str) -> String {
    let ending: String = name
        .rsplit_once('.')
        .map(|(_, ending)| ending)
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect();
    if ending.is_empty() {
        "picture".into()
    } else {
        format!("picture.{}", ending.to_ascii_lowercase())
    }
}

/// The request that sends `picture` up as what the block `place` of
/// `document` is to show.
pub(super) fn upload_request(
    token: &str,
    document: &str,
    place: &str,
    picture: &LocalPicture,
) -> Result<Request<AsyncBody>> {
    let size = picture.bytes.len().to_string();
    // Which document the block is in, which Feishu wants said again.
    let extra = json!({ "drive_route_token": document }).to_string();
    let (body, kind) = wire::multipart(&[
        Part::Text("file_name", &picture.name),
        Part::Text("parent_type", "docx_image"),
        Part::Text("parent_node", place),
        Part::Text("size", &size),
        Part::Text("extra", &extra),
        Part::File("file", &plain_name(&picture.name), &picture.bytes),
    ]);
    authorized(
        "POST",
        format!("{OPEN}/open-apis/drive/v1/medias/upload_all"),
        token,
    )
    .header("Content-Type", kind)
    .body(AsyncBody::from(body))
    .context("没能写出上传图片的请求")
}

/// The request that makes the block `place` of `document` show the picture
/// sent up as `file_token`. Its size is left to Feishu, which takes the
/// picture's own for a place that was empty.
pub(super) fn show_request(
    token: &str,
    document: &str,
    place: &str,
    file_token: &str,
) -> Result<Request<AsyncBody>> {
    let body = json!({ "replace_image": { "token": file_token } });
    authorized(
        "PATCH",
        format!(
            "{OPEN}/open-apis/docx/v1/documents/{}/blocks/{}?document_revision_id=-1",
            wire::percent(document),
            wire::percent(place)
        ),
        token,
    )
    .header("Content-Type", "application/json; charset=utf-8")
    .body(AsyncBody::from(body.to_string()))
    .context("没能写出放置图片的请求")
}

/// Sends `pictures` to their places in `document`, which was imported from
/// a text of `total` pictures. A picture that does not go leaves the
/// others to go; that none can be placed at all is an error.
pub async fn attach_pictures(
    client: Arc<dyn HttpClient>,
    token: &str,
    document: &str,
    total: usize,
    pictures: &[LocalPicture],
    pause: &Pause,
) -> Result<Attached> {
    if pictures.is_empty() {
        return Ok(Attached::default());
    }
    if document.is_empty() {
        bail!("飞书没有说新文档的编号，图片没法放进去");
    }
    let blocks: Vec<Block> = list_blocks(&client, token, document, pause)
        .await?
        .iter()
        .filter_map(Block::read)
        .collect();
    let places = picture_places(&blocks);
    let places = places_for(&places, total, pictures)?;

    let mut attached = Attached::default();
    for (ix, (picture, place)) in pictures.iter().zip(places).enumerate() {
        if ix > 0 {
            pause(BETWEEN_PICTURES).await;
        }
        let sent = async {
            let request = upload_request(token, document, place, picture)?;
            let uploaded = wire::ask_slowly(&client, request, pause).await?;
            let file_token = wire::text_of(&wire::data(&uploaded)?, "file_token")?.to_string();
            let request = show_request(token, document, place, &file_token)?;
            wire::data(&wire::ask(&client, request, pause).await?)?;
            anyhow::Ok(())
        };
        match sent.await {
            Ok(()) => attached.attached += 1,
            Err(error) => {
                attached.failed += 1;
                attached
                    .trouble
                    .get_or_insert_with(|| format!("“{}”：{error:#}", picture.name));
            }
        }
    }
    Ok(attached)
}

#[cfg(test)]
mod tests {
    use gpui_kit::http_client::RedirectPolicy;

    use super::*;

    fn picture(position: usize, name: &str) -> LocalPicture {
        LocalPicture {
            position,
            name: name.into(),
            bytes: b"\x89PNG....".to_vec(),
        }
    }

    fn body_of(request: Request<AsyncBody>) -> String {
        use futures::AsyncReadExt as _;
        let mut body = Vec::new();
        futures::executor::block_on(request.into_body().read_to_end(&mut body)).unwrap();
        String::from_utf8_lossy(&body).into_owned()
    }

    fn block(id: &str, kind: i64, children: &[&str], token: Option<&str>) -> Value {
        let mut block = json!({
            "block_id": id,
            "block_type": kind,
            "parent_id": "doc1",
            "children": children,
        });
        if let Some(token) = token {
            block["image"] = json!({"token": token, "width": 100, "height": 100});
        }
        block
    }

    fn listed(items: Vec<Value>) -> Vec<Block> {
        items.iter().filter_map(Block::read).collect()
    }

    #[test]
    fn the_places_for_pictures_are_taken_in_the_order_of_the_document() {
        // Listed flat and out of order; the page says what comes first, and
        // a table's cell holds a picture of its own.
        let blocks = listed(vec![
            block("late", 27, &[], Some("")),
            block("doc1", 1, &["text", "early", "table", "late"], None),
            block("text", 2, &[], None),
            block("cell", 32, &["inside"], None),
            block("table", 31, &["cell"], None),
            block("inside", 27, &[], Some("tok")),
            block("early", 27, &[], None),
        ]);
        assert_eq!(
            picture_places(&blocks),
            [("early", true), ("inside", false), ("late", true)]
        );
        // A list that does not hang together is taken as it came.
        let loose = listed(vec![
            block("b", 27, &[], Some("")),
            block("doc1", 1, &["a"], None),
            block("a", 27, &[], Some("tok")),
        ]);
        assert_eq!(picture_places(&loose), [("b", true), ("a", false)]);
    }

    #[test]
    fn each_picture_goes_to_the_place_it_has_in_the_count() {
        let places = [("a", true), ("b", false), ("c", true)];
        let pictures = [picture(0, "one.png"), picture(2, "three.png")];
        assert_eq!(places_for(&places, 3, &pictures).unwrap(), ["a", "c"]);
        // Feishu left one out; the empty places are still as many as the
        // pictures from this machine.
        assert_eq!(places_for(&places, 4, &pictures).unwrap(), ["a", "c"]);
        // Nothing tells which is whose: none is placed.
        let error = places_for(&places, 4, &[picture(1, "two.png")]).unwrap_err();
        assert!(format!("{error:#}").contains("对不上"));
        assert!(places_for(&[], 2, &pictures).is_err());
    }

    #[test]
    fn a_picture_is_sent_up_to_its_place_and_shown_there() {
        let request = upload_request("u-1", "doc1", "blk1", &picture(0, "截屏 1.PNG")).unwrap();
        assert_eq!(
            request.uri().to_string(),
            "https://open.feishu.cn/open-apis/drive/v1/medias/upload_all"
        );
        assert_eq!(request.headers()["Authorization"], "Bearer u-1");
        assert_eq!(
            request.extensions().get::<RedirectPolicy>(),
            Some(&RedirectPolicy::NoFollow)
        );
        let body = body_of(request);
        for part in [
            "name=\"file_name\"\r\n\r\n截屏 1.PNG\r\n",
            "name=\"parent_type\"\r\n\r\ndocx_image\r\n",
            "name=\"parent_node\"\r\n\r\nblk1\r\n",
            "name=\"size\"\r\n\r\n8\r\n",
            "name=\"extra\"\r\n\r\n{\"drive_route_token\":\"doc1\"}\r\n",
            "name=\"file\"; filename=\"picture.png\"\r\n",
        ] {
            assert!(body.contains(part), "{part:?} is not in the upload");
        }

        let request = show_request("u-1", "doc1", "blk1", "box9").unwrap();
        assert_eq!(request.method(), "PATCH");
        assert_eq!(
            request.uri().to_string(),
            "https://open.feishu.cn/open-apis/docx/v1/documents/doc1/blocks/blk1\
             ?document_revision_id=-1"
        );
        assert_eq!(
            serde_json::from_str::<Value>(&body_of(request)).unwrap(),
            json!({"replace_image": {"token": "box9"}})
        );
    }

    #[test]
    fn the_file_of_a_form_is_called_something_plain() {
        assert_eq!(plain_name("截屏 1.PNG"), "picture.png");
        assert_eq!(plain_name("a.b.jpeg"), "picture.jpeg");
        assert_eq!(plain_name("没有后缀"), "picture");
        assert_eq!(plain_name("坏\".\"png"), "picture.png");
    }
}
