//! Sending a document to Feishu: the Markdown goes up as a file, Feishu is
//! asked to import it as one of its documents, and is asked how that went
//! until it is done.

use std::{sync::Arc, time::Duration};

use anyhow::{Context as _, Result, bail};
use gpui_kit::http_client::{AsyncBody, HttpClient, Request};
use serde_json::{Value, json};

use super::{
    OPEN,
    wire::{self, Part, Pause, authorized},
};

/// How long Feishu is left alone between two questions about an import.
const ASK_EVERY: Duration = Duration::from_secs(1);
/// How often it is asked before the import is taken to be stuck.
const ASK_AT_MOST: usize = 90;

/// How long the name of a document may be, in characters. Feishu takes 250
/// for the file's name, which has `.md` after this.
const TITLE_LENGTH: usize = 200;

/// What the file sent up is called where a name of plain letters is wanted.
const FILE_NAME: &str = "document.md";

/// Where a document is found by its token alone, whoever it belongs to.
const DOCUMENTS: &str = "https://www.feishu.cn/docx";

/// What kind of document the file is to become, and what kind of file it
/// is, as the upload is told.
const EXTRA: &str = r#"{"obj_type":"docx","file_extension":"md"}"#;

/// A document to push.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// What it is called in Feishu.
    pub title: String,
    /// Its Markdown.
    pub text: String,
    /// The token of the folder it goes to; empty for the top of the
    /// user's space.
    pub folder: String,
}

impl Document {
    /// The title as Feishu is given it: not empty, and not too long.
    fn title(&self) -> String {
        let title: String = self.title.trim().chars().take(TITLE_LENGTH).collect();
        if title.is_empty() {
            "未命名".into()
        } else {
            title
        }
    }
}

/// A document as it ended up in Feishu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pushed {
    /// Where it is, to open in a browser.
    pub url: String,
    /// What Feishu calls it, which calls about it are made with. Empty
    /// where Feishu did not say.
    pub document: String,
    /// What Feishu had to say about it though it took it: what was cut off
    /// or left out.
    pub notes: Vec<String>,
}

/// The request that sends the Markdown up as a file to be imported. Such a
/// file is no document yet and shows nowhere; Feishu drops it once it was
/// imported, or after five minutes.
fn upload_request(token: &str, document: &Document) -> Result<Request<AsyncBody>> {
    let file_name = format!("{}.md", document.title());
    let size = document.text.len().to_string();
    let (body, kind) = wire::multipart(&[
        Part::Text("file_name", &file_name),
        Part::Text("parent_type", "ccm_import_open"),
        Part::Text("size", &size),
        Part::Text("extra", EXTRA),
        // The file comes last: the fields before it say how to read it.
        Part::File("file", FILE_NAME, document.text.as_bytes()),
    ]);
    authorized(
        "POST",
        format!("{OPEN}/open-apis/drive/v1/medias/upload_all"),
        token,
    )
    .header("Content-Type", kind)
    .body(AsyncBody::from(body))
    .context("没能写出上传文档的请求")
}

/// The token of the file sent up, from the answer to [`upload_request`].
fn parse_upload(body: &str) -> Result<String> {
    let data = wire::data(body)?;
    Ok(wire::text_of(&data, "file_token")?.to_string())
}

/// The request that asks Feishu to import the file `file_token` as a
/// document.
fn import_request(
    token: &str,
    file_token: &str,
    document: &Document,
) -> Result<Request<AsyncBody>> {
    let body = json!({
        "file_extension": "md",
        "file_token": file_token,
        "type": "docx",
        "file_name": document.title(),
        "point": {
            // In the user's space, which is the only place there is.
            "mount_type": 1,
            "mount_key": document.folder.trim(),
        },
    });
    authorized(
        "POST",
        format!("{OPEN}/open-apis/drive/v1/import_tasks"),
        token,
    )
    .header("Content-Type", "application/json; charset=utf-8")
    .body(AsyncBody::from(body.to_string()))
    .context("没能写出导入文档的请求")
}

/// What Feishu calls the import it began, from the answer to
/// [`import_request`].
fn parse_ticket(body: &str) -> Result<String> {
    let data = wire::data(body)?;
    Ok(wire::text_of(&data, "ticket")?.to_string())
}

/// The request that asks how the import `ticket` is going.
fn result_request(token: &str, ticket: &str) -> Result<Request<AsyncBody>> {
    authorized(
        "GET",
        format!(
            "{OPEN}/open-apis/drive/v1/import_tasks/{}",
            wire::percent(ticket)
        ),
        token,
    )
    .body(AsyncBody::empty())
    .context("没能写出查询导入结果的请求")
}

/// How an import is going.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Progress {
    Working,
    Done(Pushed),
    Failed(String),
}

/// How the import is going, from the answer to [`result_request`].
fn parse_result(body: &str) -> Result<Progress> {
    let data = wire::data(body)?;
    let result = data.get("result").unwrap_or(&Value::Null);
    let Some(status) = result.get("job_status").and_then(Value::as_i64) else {
        bail!("飞书的回答里没有导入的进度：{}", wire::excerpt(body));
    };
    let text = |name: &str| {
        result
            .get(name)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
    };
    Ok(match status {
        0 => {
            // Feishu may say it is done a moment before it says where the
            // document is; until then it is as good as not done. Its
            // address alone is missing now and again, and can be made up
            // from its token: Feishu sends that on to where it really is.
            let url = match (text("url"), text("token")) {
                (Some(url), _) => url.to_string(),
                (None, Some(token)) => format!("{DOCUMENTS}/{}", wire::percent(token)),
                (None, None) => return Ok(Progress::Working),
            };
            // Its address ends in what it is called.
            let document = text("token")
                .or_else(|| {
                    let path = url.split(['?', '#']).next().unwrap_or_default();
                    path.trim_end_matches('/').rsplit('/').next()
                })
                .unwrap_or_default()
                .to_string();
            Progress::Done(Pushed {
                url,
                document,
                notes: result
                    .get("extra")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(note)
                    .collect(),
            })
        }
        // Begun, and under way.
        1 | 2 => Progress::Working,
        failed => {
            let said = result
                .get("job_error_msg")
                .and_then(Value::as_str)
                .unwrap_or_default();
            Progress::Failed(failure(failed, said))
        }
    })
}

/// Why an import that ended with `status` failed, in words; `said` is what
/// Feishu itself said, for the ones there are no words for here.
fn failure(status: i64, said: &str) -> String {
    let why = match status {
        104 => "飞书的空间满了",
        105 => "那个文件夹里放的东西太多了",
        108 => "飞书处理超时了，再试一次",
        110 | 116 => "你不能往那个文件夹里放文档：检查设置里填的文件夹",
        112 => "飞书不认这种格式",
        115 => "文档太大了",
        117 | 119 => "设置里填的文件夹不存在，或者已经删掉了",
        121 => "上传的文件放得太久过期了，再试一次",
        7000..=7002 => "文档太大或者层级太深，超过了飞书文档的上限",
        _ if said.is_empty() || said == "success" => "飞书内部出错了，再试一次",
        _ => said,
    };
    format!("{why}（导入状态 {status}）")
}

/// What Feishu says about a document it took, by the code it says it with.
fn note(code: &str) -> String {
    match code {
        "1000" => "文档太长，超出的部分被截掉了（上限 2 万块）".into(),
        "1001" => "有表格的单元格太多，超出的被截掉了（上限 2000 个）".into(),
        "1002" => "有表格的列太多，超出的被截掉了（上限 100 列）".into(),
        "1003" => "有一段文字太长，超出的被截掉了".into(),
        "1005" => "有图片没有传上去".into(),
        other => format!("飞书的提示 {other}"),
    }
}

/// Pushes `document` to Feishu for the user whose `token` this is, and
/// waits until it is a document there.
pub async fn push(
    client: Arc<dyn HttpClient>,
    token: &str,
    document: &Document,
    pause: &Pause,
) -> Result<Pushed> {
    let uploaded = wire::ask_slowly(&client, upload_request(token, document)?, pause).await?;
    let file_token = parse_upload(&uploaded).context("文档没有传上去")?;
    let begun = wire::ask(
        &client,
        import_request(token, &file_token, document)?,
        pause,
    )
    .await?;
    let ticket = parse_ticket(&begun).context("飞书没有开始导入")?;
    for _ in 0..ASK_AT_MOST {
        pause(ASK_EVERY).await;
        let answer = wire::ask(&client, result_request(token, &ticket)?, pause).await?;
        match parse_result(&answer)? {
            Progress::Working => {}
            Progress::Done(pushed) => return Ok(pushed),
            Progress::Failed(why) => bail!("飞书没能导入：{why}"),
        }
    }
    bail!("飞书还没有转换完，过一会儿到飞书的“我的空间”里看看")
}

#[cfg(test)]
mod tests {
    use gpui_kit::http_client::RedirectPolicy;

    use super::*;

    fn document() -> Document {
        Document {
            title: " 周报 ".into(),
            text: "# 周报\n\n正文\n".into(),
            folder: "fldr1".into(),
        }
    }

    fn body_of(request: Request<AsyncBody>) -> String {
        use futures::AsyncReadExt as _;
        let mut body = String::new();
        futures::executor::block_on(request.into_body().read_to_string(&mut body)).unwrap();
        body
    }

    #[test]
    fn the_markdown_goes_up_as_a_file_to_import() {
        let request = upload_request("u-1", &document()).unwrap();
        assert_eq!(request.method(), "POST");
        assert_eq!(
            request.uri().to_string(),
            "https://open.feishu.cn/open-apis/drive/v1/medias/upload_all"
        );
        assert_eq!(request.headers()["Authorization"], "Bearer u-1");
        assert_eq!(
            request.extensions().get::<RedirectPolicy>(),
            Some(&RedirectPolicy::NoFollow)
        );
        let kind = request.headers()["Content-Type"]
            .to_str()
            .unwrap()
            .to_string();
        let boundary = kind.strip_prefix("multipart/form-data; boundary=").unwrap();
        let body = body_of(request);
        let parts: Vec<&str> = body
            .split(&format!("--{boundary}"))
            .map(|part| part.trim_matches(['\r', '\n']))
            .filter(|part| !part.is_empty() && *part != "--")
            .collect();
        let field = |name: &str, value: &str| {
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}")
        };
        assert_eq!(
            parts,
            [
                field("file_name", "周报.md"),
                field("parent_type", "ccm_import_open"),
                // In bytes, not characters.
                field("size", "17"),
                field("extra", r#"{"obj_type":"docx","file_extension":"md"}"#),
                "Content-Disposition: form-data; name=\"file\"; filename=\"document.md\"\r\n\
                 Content-Type: application/octet-stream\r\n\r\n\
                 # 周报\n\n正文"
                    .to_string(),
            ]
        );
        assert_eq!(
            parse_upload(r#"{"code":0,"msg":"success","data":{"file_token":"box1"}}"#).unwrap(),
            "box1"
        );
    }

    #[test]
    fn feishu_is_asked_to_import_the_file_into_the_folder() {
        let request = import_request("u-1", "box1", &document()).unwrap();
        assert_eq!(
            request.uri().to_string(),
            "https://open.feishu.cn/open-apis/drive/v1/import_tasks"
        );
        assert_eq!(request.headers()["Authorization"], "Bearer u-1");
        let body: Value = serde_json::from_str(&body_of(request)).unwrap();
        assert_eq!(
            body,
            json!({
                "file_extension": "md",
                "file_token": "box1",
                "type": "docx",
                "file_name": "周报",
                "point": {"mount_type": 1, "mount_key": "fldr1"},
            })
        );
        assert_eq!(
            parse_ticket(r#"{"code":0,"msg":"success","data":{"ticket":"7369"}}"#).unwrap(),
            "7369"
        );

        let request = result_request("u-1", "7369").unwrap();
        assert_eq!(request.method(), "GET");
        assert_eq!(
            request.uri().to_string(),
            "https://open.feishu.cn/open-apis/drive/v1/import_tasks/7369"
        );
    }

    #[test]
    fn a_document_without_a_name_is_given_one() {
        let nameless = Document {
            title: "  ".into(),
            folder: String::new(),
            ..document()
        };
        let body: Value =
            serde_json::from_str(&body_of(import_request("u", "box", &nameless).unwrap())).unwrap();
        assert_eq!(body["file_name"], "未命名");
        // The top of the user's space is the folder with no name.
        assert_eq!(body["point"]["mount_key"], "");

        let long = Document {
            title: "长".repeat(400),
            ..document()
        };
        assert_eq!(long.title().chars().count(), TITLE_LENGTH);
    }

    #[test]
    fn how_an_import_is_going_is_read_from_its_status() {
        let result = |result: Value| json!({"code": 0, "data": {"result": result}}).to_string();
        for working in [1, 2] {
            assert_eq!(
                parse_result(&result(json!({"job_status": working}))).unwrap(),
                Progress::Working
            );
        }
        assert_eq!(
            parse_result(&result(json!({
                "job_status": 0,
                "job_error_msg": "success",
                "token": "doc1",
                "url": "https://example.feishu.cn/docx/doc1",
                "extra": ["1005", "9"],
            })))
            .unwrap(),
            Progress::Done(Pushed {
                url: "https://example.feishu.cn/docx/doc1".into(),
                document: "doc1".into(),
                notes: vec!["有图片没有传上去".into(), "飞书的提示 9".into()],
            })
        );
        // Done, but not yet anywhere: asked again. With a token and no
        // address, the address is the one every document has.
        assert_eq!(
            parse_result(&result(json!({"job_status": 0, "token": "", "url": ""}))).unwrap(),
            Progress::Working
        );
        assert_eq!(
            parse_result(&result(json!({"job_status": 0, "token": "doc1"}))).unwrap(),
            Progress::Done(Pushed {
                url: "https://www.feishu.cn/docx/doc1".into(),
                document: "doc1".into(),
                notes: Vec::new(),
            })
        );
        // Called by the end of its address, where that is all there is.
        assert_eq!(
            parse_result(&result(
                json!({"job_status": 0, "url": "https://example.feishu.cn/docx/doc2?from=x"})
            ))
            .unwrap(),
            Progress::Done(Pushed {
                url: "https://example.feishu.cn/docx/doc2?from=x".into(),
                document: "doc2".into(),
                notes: Vec::new(),
            })
        );
        let Progress::Failed(why) =
            parse_result(&result(json!({"job_status": 116, "job_error_msg": "x"}))).unwrap()
        else {
            panic!("an import without leave to the folder fails");
        };
        assert!(why.contains("文件夹") && why.contains("116"), "{why}");
        // What there are no words for here is said in Feishu's.
        let Progress::Failed(why) = parse_result(&result(
            json!({"job_status": 122, "job_error_msg": "forbidden"}),
        ))
        .unwrap() else {
            panic!("an unknown status is a failure");
        };
        assert_eq!(why, "forbidden（导入状态 122）");

        // A refusal is an error, and so is an answer with no status in it.
        assert!(parse_result(r#"{"code":1069902,"msg":"no permission"}"#).is_err());
        assert!(parse_result(r#"{"code":0,"data":{}}"#).is_err());
    }
}
