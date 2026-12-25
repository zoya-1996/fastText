//! Feishu in the window: the fields that connect it, and the user giving
//! their word in the browser. Pushing is in `feishu_push.rs`, bringing back
//! in `feishu_pull.rs`.
//!
//! What is sent and how is [`crate::feishu`]'s business. Here is what the
//! user sees of it: how far setting it up has come, and the browser being
//! waited for.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use futures::FutureExt as _;
use gpui_kit::component::{
    WindowExt as _,
    input::{InputEvent, InputState},
    notification::Notification,
};
use gpui_kit::*;

use super::{Workspace, settings_panel::SettingsPage};
use crate::{
    feishu::{self, Callback, Session},
    keys::KeyStore,
    settings::Settings,
};

/// The file the app's secret and the user's tokens are kept in, beside the
/// settings and apart from the keys to the models.
const KEYS_FILE: &str = "feishu-keys.json";
/// What the secret of the user's app is kept under in it.
const SECRET: &str = "app-secret";
/// What the tokens are kept under.
const SESSION: &str = "session";

/// How long the user is given to agree in the browser.
const LOGIN_PATIENCE: Duration = Duration::from_secs(5 * 60);
/// How often it is looked whether the browser came back.
const LOGIN_LOOK: Duration = Duration::from_millis(200);

/// How far connecting Feishu has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeishuSetup {
    NoAppId,
    NoSecret,
    /// The app is filled in; the user has not said it may act for them, or
    /// what they said has run out.
    LoggedOut,
    /// The browser is open on Feishu's page, and its answer waited for.
    Waiting,
    LoggedIn,
}

impl FeishuSetup {
    /// What has to be done before logging in can be asked for, as the
    /// settings say it beside the button that cannot be pressed yet. A
    /// button that is greyed out and says nothing of why reads as broken.
    pub fn keeps_from_logging_in(&self) -> Option<&'static str> {
        match self {
            Self::NoAppId => Some("还不能登录：先在最上面的“应用”里填上 App ID 和 App Secret"),
            Self::NoSecret => Some("还不能登录：最上面的“应用”里还缺 App Secret"),
            Self::LoggedOut | Self::Waiting | Self::LoggedIn => None,
        }
    }

    /// What has to be done before a document can be pushed.
    pub fn keeps_from_pushing(&self) -> Option<&'static str> {
        match self {
            Self::NoAppId | Self::NoSecret => Some("还不能推送：先填好最上面的“应用”，再登录飞书"),
            Self::LoggedOut => Some("还不能推送：先在上面登录飞书"),
            Self::Waiting => Some("还不能推送：登录还没有完成"),
            Self::LoggedIn => None,
        }
    }
}

/// How pushing a document went, for the one pushed last.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum FeishuPush {
    #[default]
    NotYet,
    /// One is on its way, by what it is called.
    Pushing(String),
    Done {
        title: String,
        /// Where it is in Feishu.
        url: String,
        /// Whether it changed the document pushed before, and made no new
        /// one.
        updated: bool,
        /// How many pictures from this machine went along.
        pictures: usize,
        /// What did not go over as it was written.
        notes: Vec<String>,
    },
    Failed(String),
}

/// What the settings say of Feishu, the fields that say it, and what is
/// under way.
pub(super) struct Feishu {
    pub config: feishu::Config,
    pub app_id: Entity<InputState>,
    pub secret: Entity<InputState>,
    pub folder: Entity<InputState>,
    /// Whether the secret's field holds what is kept. Until the keys were
    /// read it is empty, and says nothing about them.
    secret_shown: bool,
    /// Whether the user is let in, as far as was looked: the keys are not
    /// read before they are needed.
    logged_in: Option<bool>,
    /// The browser being waited for, and the tokens being had.
    logging_in: Option<Task<()>>,
    /// Why the last attempt to log in came to nothing.
    pub login_trouble: Option<String>,
    pub push: FeishuPush,
    /// Pushing, while it is under way.
    pub(super) pushing: Option<Task<()>>,
    /// Bringing back from Feishu, while it is under way.
    pub(super) pulling: Option<Task<()>>,
    /// The counterparts in Feishu of the documents pushed or brought back
    /// while the app ran, by document: the ones with no file have theirs
    /// nowhere else.
    pub(super) counterparts: HashMap<EntityId, Arc<super::feishu_pull::Held>>,
    /// Whether a counterpart is kept for the file at a path, as far as was
    /// looked.
    pub(super) kept_for: HashMap<PathBuf, bool>,
    _subscriptions: Vec<Subscription>,
}

impl Feishu {
    /// Whether something is being done with Feishu: one thing at a time,
    /// since a token renewed for one is used up for the other.
    pub(super) fn is_busy(&self) -> bool {
        self.pushing.is_some() || self.pulling.is_some()
    }

    pub fn new(settings: &Settings, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let config = settings.feishu.clone();
        let app_id = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("cli_…")
                .default_value(config.app_id.clone())
        });
        let secret = cx.new(|cx| InputState::new(window, cx).masked(true));
        let folder = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://….feishu.cn/drive/folder/…")
                .default_value(config.folder.clone())
        });
        let _subscriptions = vec![
            cx.subscribe_in(&app_id, window, Workspace::on_feishu_field_event),
            cx.subscribe_in(&secret, window, Workspace::on_feishu_field_event),
            cx.subscribe_in(&folder, window, Workspace::on_feishu_field_event),
        ];
        Self {
            config,
            app_id,
            secret,
            folder,
            secret_shown: false,
            logged_in: None,
            logging_in: None,
            login_trouble: None,
            push: FeishuPush::NotYet,
            pushing: None,
            pulling: None,
            counterparts: HashMap::new(),
            kept_for: HashMap::new(),
            _subscriptions,
        }
    }
}

/// The keys as their file has them now. They are read each time: the
/// tokens in it are used up by whichever window renews them, and one read
/// earlier may hold a token that is good no longer.
fn keys() -> Option<KeyStore> {
    // The settings are found on this thread; see `settings::use_file`.
    Some(KeyStore::open_file(&Settings::directory()?, KEYS_FILE))
}

/// Seconds since 1970, as tokens say until when they are good.
pub(super) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// What is said about a failure: why, and what can be done about it where
/// that is known.
pub(super) fn explain(error: &anyhow::Error) -> String {
    match feishu::advice(error) {
        Some(advice) => format!("{error:#}\n{advice}"),
        None => format!("{error:#}"),
    }
}

/// What a document is called in Feishu: its file's name without the
/// ending, or for one never saved, its first heading.
pub(super) fn title_of(file_name: &str) -> String {
    Path::new(file_name)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl Workspace {
    /// How far connecting Feishu has come. It goes by the fields as they
    /// stand, which is what the user is looking at.
    pub fn feishu_setup(&self, cx: &App) -> FeishuSetup {
        let feishu = &self.feishu;
        let filled = |field: &Entity<InputState>| !field.read(cx).value().trim().is_empty();
        if !filled(&feishu.app_id) {
            FeishuSetup::NoAppId
        } else if feishu.secret_shown && !filled(&feishu.secret) {
            FeishuSetup::NoSecret
        } else if feishu.logging_in.is_some() {
            FeishuSetup::Waiting
        } else if feishu.logged_in == Some(true) {
            FeishuSetup::LoggedIn
        } else {
            FeishuSetup::LoggedOut
        }
    }

    /// How pushing went, for the document pushed last.
    pub fn feishu_push(&self) -> &FeishuPush {
        &self.feishu.push
    }

    /// Why the last attempt to log in came to nothing, if it did.
    pub fn feishu_login_trouble(&self) -> Option<&str> {
        self.feishu.login_trouble.as_deref()
    }

    /// Opens the settings at Feishu.
    pub fn show_feishu_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_page = SettingsPage::Feishu;
        if !self.settings_open {
            self.toggle_settings(window, cx);
        }
        self.prepare_feishu_fields(window, cx);
        cx.notify();
    }

    /// Reads what is kept of Feishu the first time its settings are about
    /// to be seen: the secret into its field, and whether the user is let
    /// in.
    pub(super) fn prepare_feishu_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.feishu.secret_shown {
            let secret = keys()
                .and_then(|keys| keys.get(SECRET).map(str::to_string))
                .unwrap_or_default();
            self.feishu
                .secret
                .update(cx, |field, cx| field.set_value(secret, window, cx));
            self.feishu.secret_shown = true;
        }
        self.feishu.logged_in = Some(self.feishu_session().is_some());
    }

    /// The tokens kept, if they are still good for something.
    pub(super) fn feishu_session(&self) -> Option<Session> {
        let session = Session::from_json(keys()?.get(SESSION)?)?;
        (!session.is_over(now())).then_some(session)
    }

    /// The user's app, if both its ID and its secret are known.
    pub(super) fn feishu_app(&self) -> Option<feishu::App> {
        let id = self.feishu.config.app_id.trim().to_string();
        let secret = keys()?.get(SECRET)?.to_string();
        (!id.is_empty() && !secret.is_empty()).then_some(feishu::App { id, secret })
    }

    /// Keeps `session` as what stands for the user's word from now on, or
    /// with `None` forgets the one kept.
    pub(super) fn keep_feishu_session(
        &mut self,
        session: Option<&Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kept = keys()
            .map(|mut keys| keys.set(SESSION, &session.map(Session::to_json).unwrap_or_default()));
        if let Some(Err(error)) = kept {
            window.push_notification(
                Notification::error(format!("飞书的登录没有保存下来：{error}")),
                cx,
            );
        }
        self.feishu.logged_in = Some(session.is_some());
        cx.notify();
    }

    /// Fills in the user's app, as the settings would.
    pub fn set_feishu_app(
        &mut self,
        id: &str,
        secret: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, secret) = (id.to_string(), secret.to_string());
        self.feishu
            .app_id
            .update(cx, |field, cx| field.set_value(id, window, cx));
        self.feishu
            .secret
            .update(cx, |field, cx| field.set_value(secret, window, cx));
        self.feishu.secret_shown = true;
        self.commit_feishu_fields(window, cx);
    }

    /// Names the folder pushed documents go to, by its address or token.
    pub fn set_feishu_folder(&mut self, folder: &str, window: &mut Window, cx: &mut Context<Self>) {
        let folder = folder.to_string();
        self.feishu
            .folder
            .update(cx, |field, cx| field.set_value(folder, window, cx));
        self.commit_feishu_fields(window, cx);
    }

    /// Takes over what the fields of the settings hold: the app's ID and
    /// the folder into the settings, the secret into the file of keys.
    pub(super) fn commit_feishu_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_string();
        let (app_id, secret, folder) = (
            value(&self.feishu.app_id),
            value(&self.feishu.secret),
            value(&self.feishu.folder),
        );
        let mut another_app = app_id != self.feishu.config.app_id;
        if another_app || folder != self.feishu.config.folder {
            self.feishu.config = feishu::Config {
                app_id,
                folder,
                wiki: self.feishu.config.wiki,
            };
            Settings {
                feishu: self.feishu.config.clone(),
                ..Settings::load()
            }
            .save();
        }
        if self.feishu.secret_shown
            && let Some(mut keys) = keys()
        {
            another_app |= keys.get(SECRET).unwrap_or_default() != secret;
            if let Err(error) = keys.set(SECRET, &secret) {
                window.push_notification(
                    Notification::error(format!("App Secret 没有保存下来：{error}")),
                    cx,
                );
            }
        }
        if another_app {
            // What the user said, they said to the app that was here: its
            // tokens are no use to another, and a login under way would
            // end with tokens for the wrong one.
            self.feishu.logging_in = None;
            self.feishu.login_trouble = None;
            if self.feishu.logged_in != Some(false) {
                self.keep_feishu_session(None, window, cx);
            }
        }
        cx.notify();
    }

    fn on_feishu_field_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Typing writes no file; leaving a field does, and so does Return.
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
            self.commit_feishu_fields(window, cx);
        }
    }

    /// Sends the browser to Feishu's page, where the user says the app may
    /// act for them, and waits for it to come back with their answer.
    pub fn log_in_to_feishu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_feishu_fields(window, cx);
        let Some(app) = self.feishu_app() else {
            self.feishu.login_trouble = Some("先把 App ID 和 App Secret 填上。".into());
            cx.notify();
            return;
        };
        // One wait at a time: the one before lets go of the port.
        self.feishu.logging_in = None;
        let state = feishu::new_state();
        let listening = match feishu::listen(state.clone(), LOGIN_PATIENCE) {
            Ok(listening) => listening,
            Err(error) => {
                self.feishu.login_trouble = Some(format!("{error:#}"));
                self.feishu.logging_in = None;
                cx.notify();
                return;
            }
        };
        // The port is the shipped one unless a test waits on another.
        let redirect_uri = feishu::redirect_uri(Some(listening.port));
        let wiki = self.feishu.config.wiki;
        cx.open_url(&feishu::authorize_url(&app.id, &redirect_uri, &state, wiki));

        let client = cx.http_client();
        let pause = pause(cx);
        self.feishu.login_trouble = None;
        self.feishu.logging_in = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = loop {
                if let Some(answer) = listening.answer() {
                    break answer;
                }
                cx.background_executor().timer(LOGIN_LOOK).await;
            };
            // The browser came, or never will: the port is not needed.
            drop(listening);
            let session = match answer {
                Ok(Callback::Granted { code }) => {
                    let asked = now();
                    cx.background_spawn(async move {
                        feishu::log_in(client, &app, &code, &redirect_uri, asked, &pause).await
                    })
                    .await
                    .map_err(|error| explain(&error))
                }
                Ok(Callback::Denied) => Err("你在飞书的页面上没有同意，所以没有登录。".to_string()),
                Err(error) => Err(format!("{error:#}")),
            };
            _ = this.update_in(cx, |this, window, cx| {
                this.feishu.logging_in = None;
                match session {
                    Ok(session) => {
                        this.keep_feishu_session(Some(&session), window, cx);
                        this.feishu.login_trouble = about_scopes(&session, wiki);
                        window.push_notification(Notification::success("已登录飞书。"), cx);
                    }
                    Err(trouble) => this.feishu.login_trouble = Some(trouble),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Whether leave to read knowledge bases is asked for at login.
    pub fn reads_feishu_wikis(&self) -> bool {
        self.feishu.config.wiki
    }

    /// Says whether leave to read knowledge bases is to be asked for when
    /// logging in. It takes logging in again to have it.
    pub fn set_feishu_wikis(&mut self, wiki: bool, cx: &mut Context<Self>) {
        if self.feishu.config.wiki == wiki {
            return;
        }
        self.feishu.config.wiki = wiki;
        Settings {
            feishu: self.feishu.config.clone(),
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// Stops waiting for the browser.
    pub fn cancel_feishu_login(&mut self, cx: &mut Context<Self>) {
        self.feishu.logging_in = None;
        cx.notify();
    }

    /// Forgets the tokens. What was pushed stays where it is.
    pub fn log_out_of_feishu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.feishu.logging_in = None;
        self.feishu.login_trouble = None;
        self.keep_feishu_session(None, window, cx);
    }
}

/// What to tell a user who is let in, but not for all that pushing needs
/// or not for long.
fn about_scopes(session: &Session, wiki: bool) -> Option<String> {
    let mut missing = session.missing_scopes();
    if wiki && !session.may_read_wikis() {
        missing.push(feishu::WIKI_SCOPE);
    }
    if !missing.is_empty() {
        return Some(format!(
            "已登录，但授权里少了 {}：在开发者后台的“权限管理”里开通并发布，再退出、重新登录。",
            missing.join("、")
        ));
    }
    // Feishu says the user allowed staying let in even where the app may
    // not renew its tokens, and then gives none to renew with.
    session.refresh_token.is_none().then(|| {
        "已登录，但飞书没有给续期用的令牌，大约两小时后要重新登录。在开发者后台的“安全设置”里打开“刷新 user_access_token”并发布，再退出、重新登录。"
            .to_string()
    })
}

/// Tokens to make calls with: `session` while it is good, or where it ran
/// out, the next ones, which are kept before anything else is done, since
/// the one they were had with is used up.
pub(super) async fn fresh_session(
    this: &WeakEntity<Workspace>,
    session: Session,
    app: feishu::App,
    client: Arc<dyn gpui_kit::http_client::HttpClient>,
    pause: feishu::Pause,
    cx: &mut AsyncWindowContext,
) -> anyhow::Result<Session> {
    let asked = now();
    if session.is_fresh(asked) {
        return Ok(session);
    }
    let refresh_token = session.refresh_token.clone().unwrap_or_default();
    let renewed = cx
        .background_spawn(async move {
            feishu::renew(client, &app, &refresh_token, asked, &pause).await
        })
        .await;
    _ = this.update_in(cx, |this, window, cx| match &renewed {
        Ok(session) => this.keep_feishu_session(Some(session), window, cx),
        Err(error) if feishu::is_login_over(error) => {
            this.keep_feishu_session(None, window, cx);
        }
        // Feishu was not reached: the token may be good yet.
        Err(_) => {}
    });
    renewed
}

/// How [`crate::feishu`] waits: on this app's clock.
pub(super) fn pause(cx: &App) -> feishu::Pause {
    let executor = cx.background_executor().clone();
    Arc::new(move |duration| executor.timer(duration).boxed())
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_login_that_will_not_last_is_said_to_be_one() {
        let session = Session {
            access_token: "u-1".into(),
            access_until: 7200,
            refresh_token: Some("r-1".into()),
            refresh_until: Some(604_800),
            scope: feishu::SCOPES.join(" "),
        };
        assert_eq!(about_scopes(&session, false), None);
        // Asked to read knowledge bases too, and not let: said.
        assert!(
            about_scopes(&session, true)
                .unwrap()
                .contains(feishu::WIKI_SCOPE)
        );
        let with_wiki = Session {
            scope: feishu::scopes(true).join(" "),
            ..session.clone()
        };
        assert_eq!(about_scopes(&with_wiki, true), None);
        let once = Session {
            refresh_token: None,
            refresh_until: None,
            ..session.clone()
        };
        assert!(about_scopes(&once, false).unwrap().contains("两小时"));
        let narrow = Session {
            scope: "docs:document:import offline_access".into(),
            ..session
        };
        assert!(
            about_scopes(&narrow, false)
                .unwrap()
                .contains("docs:document.media:upload")
        );
    }

    #[test]
    fn a_document_is_called_by_its_files_name_without_the_ending() {
        assert_eq!(title_of("周报.md"), "周报");
        assert_eq!(title_of("v1.2 notes.markdown"), "v1.2 notes");
        assert_eq!(title_of("未命名.md"), "未命名");
    }
}
