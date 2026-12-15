//! The service the panel asks: which one, the key to it, the model, and
//! whether it answers. The fields are drawn on the page of settings
//! (`settings_panel/ai_page.rs`); what they do is here.

use super::*;

impl Workspace {
    /// The service that is asked, as it is set up.
    pub fn ai_config(&self) -> &ai::Config {
        &self.assistant.config
    }

    /// Whether there is a service to ask, with the key it wants.
    pub fn ai_is_set_up(&mut self) -> bool {
        let config = &self.assistant.config;
        config.is_complete() && (!config.needs_key() || self.assistant.key().is_some())
    }

    /// Asks `config` from now on and remembers it. The fields of the
    /// settings follow, the key among them if one is kept for that service.
    pub fn set_ai_config(
        &mut self,
        config: ai::Config,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let assistant = &mut self.assistant;
        assistant.config = config.clone();
        assistant.models = ModelList::NotAsked;
        assistant.listing = None;
        assistant.forget_check();
        let key = assistant.key().unwrap_or_default();
        assistant
            .address
            .update(cx, |field, cx| field.set_value(config.base_url, window, cx));
        assistant
            .model
            .update(cx, |field, cx| field.set_value(config.model, window, cx));
        assistant
            .key
            .update(cx, |field, cx| field.set_value(key, window, cx));
        assistant.key_shown = true;
        // The picker says what is asked, however that came to be chosen.
        let chosen = service_of(&assistant.config);
        assistant.service.update(cx, |picker, cx| {
            if picker.selected_value() != chosen.as_ref()
                && let Some(chosen) = &chosen
            {
                picker.set_selected_value(chosen, window, cx);
            }
        });
        self.remember_ai_config(cx);
    }

    pub(super) fn on_ai_service_chosen(
        &mut self,
        _: &Entity<ServicePicker>,
        event: &SelectEvent<ServiceChoices>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some((id, protocol))) = event else {
            return;
        };
        // Chosen again as it stands, nothing the user typed is put back.
        if service_of(&self.assistant.config).as_ref() == Some(&(*id, *protocol)) {
            return;
        }
        self.choose_ai_provider(id, *protocol, window, cx);
    }

    /// The picker of the service in the settings, and what it offers.
    pub fn ai_service_picker(&self) -> &Entity<ServicePicker> {
        &self.assistant.service
    }

    /// Chooses one of the services the app knows, by its `id`, or with
    /// [`ai::CUSTOM_PROVIDER`] one of the user's own that speaks `protocol`.
    pub fn choose_ai_provider(
        &mut self,
        id: &str,
        protocol: ai::Protocol,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let config = match ai::provider(id) {
            Some(provider) => ai::Config::of(provider),
            // The user's own: what they typed stays, unless it was the
            // address of the service they are leaving.
            None => {
                let current = &self.assistant.config;
                let (base_url, model) = if current.provider == ai::CUSTOM_PROVIDER {
                    (current.base_url.clone(), current.model.clone())
                } else {
                    Default::default()
                };
                ai::Config {
                    provider: ai::CUSTOM_PROVIDER.to_string(),
                    protocol,
                    base_url,
                    model,
                }
            }
        };
        self.set_ai_config(config, window, cx);
    }

    /// Forgets the service altogether: which it was, its address and model,
    /// and every key kept for the models on this machine. The assistant is
    /// then not set up, and asks nothing of the network until it is again.
    pub fn clear_ai_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(keys) = self.assistant.keys()
            && let Err(error) = keys.clear()
        {
            window.push_notification(
                Notification::error(format!("密钥没有删掉：{error}")),
                cx,
            );
        }
        self.set_ai_config(ai::Config::default(), window, cx);
        // The picker says nothing is chosen; set alone, it keeps what was.
        self.assistant
            .service
            .update(cx, |picker, cx| picker.set_selected_index(None, window, cx));
        window.push_notification(Notification::success("已清除 AI 设置。"), cx);
        cx.notify();
    }

    /// Asks whether to clear the settings of the service, which takes its
    /// key with it, and does so if the user says to.
    pub(in crate::workspace) fn ask_to_clear_ai_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = window.prompt(
            PromptLevel::Warning,
            "清除 AI 设置？",
            Some("服务商、地址和模型都会清空，这台电脑上存的 AI 密钥也会删掉。之后 AI 不再联网，直到重新填好。"),
            &["清除", "取消"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await.ok() == Some(0) {
                this.update_in(cx, |this, window, cx| this.clear_ai_settings(window, cx))?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    /// Keeps `key` for the service chosen, or forgets it when empty.
    pub fn set_ai_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let key = key.to_string();
        self.assistant
            .key
            .update(cx, |field, cx| field.set_value(key, window, cx));
        self.assistant.key_shown = true;
        self.commit_ai_fields(window, cx);
    }

    /// Asks `model` of the service from now on.
    pub fn set_ai_model(&mut self, model: &str, window: &mut Window, cx: &mut Context<Self>) {
        let model = model.to_string();
        self.assistant
            .model
            .update(cx, |field, cx| field.set_value(model, window, cx));
        self.commit_ai_fields(window, cx);
    }

    fn remember_ai_config(&mut self, cx: &mut Context<Self>) {
        Settings {
            ai: self.assistant.config.clone(),
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// Takes over what the fields of the settings hold: the address and the
    /// model into the settings, the key into its own file.
    pub(in crate::workspace) fn commit_ai_fields(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let assistant = &mut self.assistant;
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_string();
        let (base_url, model, key) = (
            value(&assistant.address),
            value(&assistant.model),
            value(&assistant.key),
        );
        let another_service = base_url != assistant.config.base_url;
        let changed = another_service || model != assistant.config.model;
        let mut untried = changed;
        assistant.config.base_url = base_url.clone();
        assistant.config.model = model;
        if another_service {
            // The models listed were another service's, and so is the key
            // in its field: that one stays with the service it was typed
            // for, and the field shows what is kept for this one. Written
            // under the new address it would hand one service another's
            // key, or with an empty field take away the key it had.
            assistant.models = ModelList::NotAsked;
            assistant.listing = None;
            let kept = assistant.key().unwrap_or_default();
            assistant
                .key
                .update(cx, |field, cx| field.set_value(kept, window, cx));
            assistant.key_shown = true;
        } else if assistant.key_shown
            && !base_url.is_empty()
            && let Some(keys) = assistant.keys()
        {
            let another_key = keys.get(&base_url).unwrap_or_default() != key;
            if let Err(error) = keys.set(&base_url, &key) {
                window.push_notification(
                    Notification::error(format!("密钥没有保存下来：{error}")),
                    cx,
                );
            }
            // What the service listed, it listed for the key it was shown:
            // that it answered then says nothing of another key.
            if another_key {
                assistant.models = ModelList::NotAsked;
                assistant.listing = None;
                untried = true;
            }
        }
        if untried {
            assistant.forget_check();
        }
        if changed {
            self.remember_ai_config(cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn on_ai_field_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Typing writes no file; leaving a field does, and so does Return.
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
            self.commit_ai_fields(window, cx);
        }
    }

    /// Opens the settings at the service that is asked.
    pub fn show_ai_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_page = SettingsPage::Assistant;
        if !self.settings_open {
            self.toggle_settings(window, cx);
        }
        self.prepare_ai_fields(window, cx);
        cx.notify();
    }

    /// Puts the key kept for the service into its field, the first time the
    /// field is about to be seen: the keys are not read before they are
    /// needed.
    pub(in crate::workspace) fn prepare_ai_fields(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.assistant.key_shown {
            return;
        }
        let key = self.assistant.key().unwrap_or_default();
        self.assistant
            .key
            .update(cx, |field, cx| field.set_value(key, window, cx));
        self.assistant.key_shown = true;
    }

    /// How far setting the service up has come. It goes by the fields as
    /// they stand, which is what the user is looking at, typed or kept.
    pub fn ai_setup(&self, cx: &App) -> AiSetup {
        let assistant = &self.assistant;
        let filled = |field: &Entity<InputState>| !field.read(cx).value().trim().is_empty();
        if !filled(&assistant.address) {
            if assistant.config.provider.is_empty() {
                AiSetup::NoService
            } else {
                AiSetup::NoAddress
            }
        } else if assistant.config.needs_key() && !filled(&assistant.key) {
            AiSetup::NoKey
        } else if !filled(&assistant.model) {
            AiSetup::NoModel
        } else {
            match assistant.check {
                AiCheck::NotRun => AiSetup::Filled,
                AiCheck::Running => AiSetup::Checking,
                AiCheck::Passed => AiSetup::Connected,
                AiCheck::Failed(_) => AiSetup::Failed,
            }
        }
    }

    /// How trying the model went, if it was tried as it is set up now.
    pub fn ai_check(&self) -> &AiCheck {
        &self.assistant.check
    }

    /// Says a word to the model as it is set up, to see whether it
    /// answers: the address, the key and the model's name are tried all at
    /// once, by the same request a question makes. The answer is not waited
    /// out: that one begins is all that is asked, and the request is given
    /// up there.
    pub fn check_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_ai_fields(window, cx);
        let config = self.assistant.config.clone();
        let key = self.assistant.key();
        let greeting = [ai::Message::new(ai::Role::User, "你好")];
        let request = match ai::chat_request(&config, key.as_deref(), &greeting) {
            Ok(request) => request,
            Err(error) => {
                self.assistant.check = AiCheck::Failed(format!("{error:#}"));
                self.assistant.checking = None;
                cx.notify();
                return;
            }
        };
        let client = cx.http_client();
        let executor = cx.background_executor().clone();
        let patience = move |_| executor.timer(PATIENCE);
        let tried = cx.background_spawn(async move {
            let mut outcome = None;
            ai::answer(client, request, config.protocol, patience, |delta| {
                match delta {
                    // Another model took the answer over: it is yet to come.
                    Delta::Restart => return true,
                    Delta::End(End::Failed(why)) => outcome = Some(AiCheck::Failed(why)),
                    // It answers, or thinks about it, or has nothing to
                    // say to a greeting: the service took what it was sent.
                    Delta::Text(_) | Delta::Thinking | Delta::End(_) => {
                        outcome = Some(AiCheck::Passed);
                    }
                }
                false
            })
            .await;
            outcome.unwrap_or_else(|| AiCheck::Failed("服务没有回答".into()))
        });
        self.assistant.check = AiCheck::Running;
        self.assistant.checking = Some(cx.spawn(async move |this, cx| {
            let outcome = tried.await;
            _ = this.update(cx, |this, cx| {
                this.assistant.check = outcome;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Which models the service has, as far as it was asked.
    pub fn ai_models(&self) -> &ModelList {
        &self.assistant.models
    }

    /// Asks the service which models it has.
    pub fn list_ai_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_ai_fields(window, cx);
        let config = self.assistant.config.clone();
        let key = self.assistant.key();
        let request = match ai::models_request(&config, key.as_deref()) {
            Ok(request) => request,
            Err(error) => {
                self.assistant.models = ModelList::Failed(format!("{error:#}"));
                cx.notify();
                return;
            }
        };
        let client = cx.http_client();
        let patience = cx.background_executor().timer(PATIENCE);
        let listed = cx.background_spawn(async move {
            // One answer, not a stream of them: read as a failed chat is,
            // so that what went wrong is said in the same words.
            let mut body = String::new();
            let mut failure = None;
            let read = async {
                let mut response = client.send(request).await?;
                futures::AsyncReadExt::read_to_string(response.body_mut(), &mut body).await?;
                anyhow::Ok(response.status())
            };
            let status = match futures::future::select(Box::pin(read), patience).await {
                futures::future::Either::Left((status, _)) => status,
                futures::future::Either::Right(_) => Err(anyhow::anyhow!("服务一直没有回应")),
            };
            match status {
                Ok(status) if status.is_success() => {}
                Ok(status) => failure = Some(format!("HTTP {}", status.as_u16())),
                Err(error) => failure = Some(format!("{error:#}")),
            }
            match failure {
                Some(failure) => Err(failure),
                None => ai::parse_models(&body).map_err(|error| format!("{error:#}")),
            }
        });
        self.assistant.models = ModelList::Asking;
        self.assistant.listing = Some(cx.spawn(async move |this, cx| {
            let listed = listed.await;
            _ = this.update(cx, |this, cx| {
                this.assistant.models = match listed {
                    Ok(models) => ModelList::Listed(models),
                    Err(failure) => ModelList::Failed(failure),
                };
                cx.notify();
            });
        }));
        cx.notify();
    }
}
