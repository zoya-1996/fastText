//! Pushing a document to Feishu, as a document in the user's own space
//! there.
//!
//! The app has no account with Feishu and no server of its own. The user
//! registers an app of their own on Feishu's open platform and gives its ID
//! and secret; they then say once, in their browser, that it may act for
//! them, and what is pushed is theirs, as if they had made it in Feishu.
//! The Markdown goes up as it is written and Feishu turns it into one of
//! its documents, the same as importing the file by hand there does.
//!
//! Nothing here knows of windows or documents. [`login`] is the user giving
//! their word and the tokens that stand for it, [`import`] the sending of a
//! document, [`pictures`] the sending of its pictures after it, and
//! [`wire`] how all of it is written to Feishu and read back.
//! The secret and the tokens are kept by [`crate::keys`].

mod blocks;
mod import;
mod link;
mod login;
mod names;
mod pictures;
mod pull;
mod update;
mod wire;

use serde::{Deserialize, Serialize};

pub use blocks::{
    Converted, FILE_SCHEME, HIGHLIGHT_COLORS, PICTURE_SCHEME, chat_cards, chats_written,
    destination as link_destination, file_tokens, files_to_fetch, people_mentioned, picture_tokens,
    pictures_to_fetch, title_of_document, to_markdown, to_markdown_fetching_files, with_files,
    with_pictures,
};
pub use import::{Document, Pushed, push};
pub use link::{Link, read_link};
pub use login::{
    App, Callback, Listening, Session, authorize_url, listen, log_in, new_state, redirect_uri,
    renew, use_callback_port,
};
pub use names::{names_in_plain_text, plain_text};
pub use pictures::{Attached, LARGEST_PICTURE, LocalPicture, attach_pictures};
pub use pull::{
    Counterpart, FetchedPicture, Person, document_of_wiki, fetch_files, fetch_pictures,
    list_blocks, logged_in,
};
pub use update::{Edit, Prepared, Updated, highlights_left_out, is_unchanged, plan_update, update};
pub use wire::{Pause, Refusal};

/// Where Feishu's calls are made.
const OPEN: &str = "https://open.feishu.cn";
/// Where the user gives their word, and tokens are had for it.
const ACCOUNTS: &str = "https://accounts.feishu.cn";

/// Where the user registers the app that pushes for them.
pub const DEVELOPER_CONSOLE: &str = "https://open.feishu.cn/app";

/// What the app has to be allowed, by the names Feishu gives them: to
/// start an import and ask how it went, to send up the file that is
/// imported and the pictures, to find the places for pictures in the new
/// document and put them there (and to read it back and change it), to
/// have Feishu make blocks of Markdown for a document pushed again, to
/// fetch the pictures put in it in Feishu, and to stay let in without
/// asking the user again every two hours.
///
/// Feishu refuses to ask the user for any the app was not granted in its
/// console (20027), so each one added here is one more for every user to
/// grant there before they can log in again.
pub const SCOPES: [&str; 6] = [
    "docs:document:import",
    "docs:document.media:upload",
    "docx:document",
    CONVERT_SCOPE,
    "docs:document.media:download",
    "offline_access",
];

/// What having Feishu make blocks of Markdown takes, which pushing a
/// document again does: added after the others, so a user let in before
/// may not have it.
pub const CONVERT_SCOPE: &str = "docx:document.block:convert";

/// What reading which document a page of a knowledge base is takes
/// (“查看知识库”). It is asked for only where the user said to
/// ([`Config::wiki`]): asked of an app that was not granted it, Feishu
/// lets no one in at all.
pub const WIKI_SCOPE: &str = "wiki:wiki:readonly";

/// What the user is asked to allow: [`SCOPES`], and with `wiki`, reading
/// knowledge bases.
pub fn scopes(wiki: bool) -> Vec<&'static str> {
    let mut scopes = SCOPES.to_vec();
    if wiki {
        scopes.push(WIKI_SCOPE);
    }
    scopes
}

/// The same as Feishu's console takes them, to allow all at once.
pub fn scopes_to_import(wiki: bool) -> String {
    serde_json::json!({ "scopes": { "tenant": [], "user": scopes(wiki) }}).to_string()
}

/// What the settings remember of the user's Feishu. The app's secret and
/// the tokens are not part of it; see [`crate::keys::KeyStore`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The ID of the app the user registered: `cli_…`.
    pub app_id: String,
    /// The folder pushed documents go to, as the user gave it: its address
    /// in the browser, or its token alone. Empty for the top of their
    /// space.
    pub folder: String,
    /// Whether leave to read knowledge bases is asked for when the user
    /// logs in, so that a document can be opened from the link of a page
    /// of one: see [`WIKI_SCOPE`].
    pub wiki: bool,
}

impl Config {
    /// The token of the folder documents go to; empty for the top of the
    /// user's space.
    pub fn folder_token(&self) -> &str {
        folder_token(&self.folder)
    }
}

/// The token of a folder given by its address in the browser,
/// `https://example.feishu.cn/drive/folder/TOKEN?from=…`, or by the token
/// alone.
pub fn folder_token(folder: &str) -> &str {
    let folder = folder.trim();
    let folder = folder.split(['?', '#']).next().unwrap_or_default();
    let folder = folder.trim_end_matches('/');
    match folder.rsplit_once('/') {
        Some((_, token)) => token,
        None => folder,
    }
}

/// Whether `error` is Feishu no longer taking the user's word: the tokens
/// ran out or were taken back, and the user has to give it again.
pub fn is_login_over(error: &anyhow::Error) -> bool {
    error.downcast_ref::<Refusal>().is_some_and(|refusal| {
        matches!(
            refusal.code,
            // The token to renew with: not one, run out, taken back, used.
            20026 | 20037 | 20064 | 20073
            // The token calls are made with: not one, run out.
            | 99991668 | 99991677
        )
    })
}

/// Whether `error` is Feishu saying the document asked about is not there:
/// deleted, or never was.
pub fn is_gone(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<Refusal>()
        .is_some_and(|refusal| matches!(refusal.code, 1770002 | 1770003))
}

/// What can be done about `error`, where Feishu's own words do not say:
/// most of its refusals come of something left out while setting up.
pub fn advice(error: &anyhow::Error) -> Option<&'static str> {
    let refusal = error.downcast_ref::<Refusal>()?;
    Some(match refusal.code {
        20002 => "App Secret 和 App ID 对不上，检查这两项。",
        20009 | 20048 | 20069 => "应用还没有发布或已经停用：在开发者后台发布一个版本。",
        20010 => "这个账号不在应用的可用范围里：在开发者后台的“版本管理与发布”里把自己加进去。",
        20074 => {
            "应用没有打开“刷新 user_access_token”：在开发者后台的“安全设置”里打开，再发布一个版本。"
        }
        99991672 => "应用还没有开通需要的权限：在开发者后台的“权限管理”里开通，再发布一个版本。",
        99991679 => {
            "登录时没有授予需要的权限：先确认开发者后台的“权限管理”里开通了设置里列出的几项并发布，再在设置里退出登录、重新登录一次。"
        }
        1069902 | 1069908 | 1069912 => "检查设置里填的文件夹：它得存在，而且你能往里放文档。",
        1069909 => "文档超过了 20 MB，飞书不收。",
        1061045 => "飞书那边正忙着处理上一次上传，过一会儿再试。",
        1069923 | 99991400 => "请求太频繁了，等一会儿再试。",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_taken_by_its_address_or_its_token() {
        for folder in [
            "AbqrfuRTjlJEIJduwDwcnIabcef",
            "  AbqrfuRTjlJEIJduwDwcnIabcef ",
            "https://example.feishu.cn/drive/folder/AbqrfuRTjlJEIJduwDwcnIabcef",
            "https://example.feishu.cn/drive/folder/AbqrfuRTjlJEIJduwDwcnIabcef/",
            "https://example.feishu.cn/drive/folder/AbqrfuRTjlJEIJduwDwcnIabcef?from=space_shared_folder#x",
        ] {
            assert_eq!(folder_token(folder), "AbqrfuRTjlJEIJduwDwcnIabcef");
        }
        // None given is the top of the user's space.
        assert_eq!(folder_token("  "), "");
        assert_eq!(Config::default().folder_token(), "");
    }

    #[test]
    fn the_scopes_are_written_as_feishus_console_takes_them() {
        let scopes: serde_json::Value = serde_json::from_str(&scopes_to_import(false)).unwrap();
        assert_eq!(scopes["scopes"]["user"].as_array().unwrap().len(), 6);
        assert_eq!(scopes["scopes"]["user"][0], "docs:document:import");
        assert!(scopes["scopes"]["tenant"].as_array().unwrap().is_empty());
        // With knowledge bases, one more, after the others.
        let scopes: serde_json::Value = serde_json::from_str(&scopes_to_import(true)).unwrap();
        assert_eq!(scopes["scopes"]["user"].as_array().unwrap().len(), 7);
        assert_eq!(scopes["scopes"]["user"][6], WIKI_SCOPE);
    }

    #[test]
    fn a_login_that_ran_out_is_told_from_other_refusals() {
        let refused = |code| {
            anyhow::Error::from(Refusal {
                code,
                message: String::new(),
            })
        };
        assert!(is_login_over(&refused(20037)));
        assert!(is_login_over(&refused(99991677)));
        assert!(!is_login_over(&refused(1069908)));
        assert!(!is_login_over(&anyhow::anyhow!("no network")));
        assert!(advice(&refused(1069908)).is_some());
        assert!(advice(&refused(1)).is_none());
    }
}
