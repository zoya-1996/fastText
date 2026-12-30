//! The assistant: a panel beside the document in which a model is asked
//! about it.
//!
//! It is an entrance, not what the app is for. It stays out of sight until
//! it is asked for and costs nothing until then. It only reads: what the
//! model answers is shown in the panel, and never written into the document.
//!
//! What a request is about is what is selected, or the whole document when
//! nothing is. The panel says which, and how much of it, before anything is
//! sent.

mod panel;
mod selection;
mod setup;

use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash as _, Hasher as _},
    ops::Range,
    time::Duration,
};

use futures::{StreamExt as _, channel::mpsc};
use gpui_kit::base::TextView;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _,
    bubble::{Bubble, BubbleContent, BubbleVariant},
    button::{Button, ButtonVariants as _},
    clipboard::Clipboard,
    h_flex,
    input::{EditorState, InputEvent, InputState, Textarea, TextareaState},
    message::{Message, MessageAlignment, MessageContent},
    message_scroller::{MessageScroller, MessageScrollerState},
    notification::Notification,
    select::{SearchableVec, SelectEvent, SelectGroup, SelectItem, SelectState},
    spinner::Spinner,
    text::TextViewState,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{assets::IconName, prelude::FluentBuilder as _, *};

use super::{
    ViewMode, Workspace,
    settings_panel::SettingsPage,
    sidebar::{pane_head, pane_title},
};
use crate::{
    ai::{self, Delta, End, Excerpt, Role, Task as Ask},
    keys::KeyStore,
    preview,
    settings::Settings,
};

/// How long a service is waited for to begin answering.
const PATIENCE: Duration = Duration::from_secs(60);

/// How long it may say nothing in the middle of an answer. Longer than to
/// begin: a model may think for a good while between two things it says.
const SILENCE: Duration = Duration::from_secs(120);

/// How many lines the field for a question shows: with nothing in it, and
/// at the most.
const COMPOSER_LINES: Range<usize> = 2..12;

/// How wide the panel opens, and how far it can be dragged.
pub(super) const PANEL_WIDTH: Pixels = px(360.);
pub(super) const PANEL_WIDTH_RANGE: std::ops::Range<Pixels> = px(300.)..px(640.);

/// A selection: the editor it is in, and what of its text is selected.
type Selection = (EntityId, Range<usize>);

/// How far an answer has come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Asked for; nothing has come back yet.
    Waiting,
    /// The model is reasoning before it answers.
    Thinking,
    /// Its text is arriving.
    Arriving,
    Complete,
    /// Cut off at the length the service allows.
    Truncated,
    /// The model declined to answer.
    Refused,
    /// The user stopped it.
    Stopped,
    /// It could not be had; with why.
    Failed(String),
}

impl Answer {
    /// Whether more of it may still come.
    pub fn is_under_way(&self) -> bool {
        matches!(self, Answer::Waiting | Answer::Thinking | Answer::Arriving)
    }
}

/// One turn of the conversation, as it can be asked about from outside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssistantTurn {
    /// What the user asked, as it was sent to the model.
    Asked(String),
    /// What the model answered so far, and how far that is.
    Answered(String, Answer),
}

/// How a turn is shown.
enum Said {
    /// By the user: what they asked for, and what of the document went
    /// with it.
    Asked {
        request: SharedString,
        about: Option<SharedString>,
    },
    /// By the model. Its text is Markdown, rendered as the preview does.
    Answered {
        view: Entity<TextViewState>,
        answer: Answer,
    },
}

struct Turn {
    said: Said,
    /// The turn as the model is sent it.
    content: String,
    /// What of the document went with it, as a hash, if any did.
    carried: Option<u64>,
}

/// Which models the service has, as far as it was asked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ModelList {
    #[default]
    NotAsked,
    Asking,
    Listed(Vec<String>),
    Failed(String),
}

/// How far setting a service up has come, by what the fields of the
/// settings hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiSetup {
    /// No service was chosen, and no address typed.
    NoService,
    NoAddress,
    /// The service wants a key, and has none.
    NoKey,
    NoModel,
    /// All of it is filled in. Whether the service takes it is not known.
    Filled,
    /// The model is being tried, see [`Workspace::check_ai`].
    Checking,
    /// Tried, the model began to answer.
    Connected,
    /// Tried, it did not.
    Failed,
}

/// Whether the model was tried as it is set up, and how that went.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AiCheck {
    #[default]
    NotRun,
    Running,
    /// The model began to answer.
    Passed,
    /// It did not; with what there is to tell the user about it.
    Failed(String),
}

/// A service as the picker of the settings names it: one the app knows by
/// its `id`, or one of the user's own by the protocol it speaks.
pub type ServiceId = (&'static str, ai::Protocol);

/// One of the services the picker offers.
#[derive(Clone)]
pub struct ServiceChoice {
    id: ServiceId,
    name: SharedString,
    /// Where it runs, said beside its name.
    place: &'static str,
}

/// The services the picker offers, by where they run.
pub type ServiceChoices = SearchableVec<SelectGroup<ServiceChoice>>;
pub type ServicePicker = SelectState<ServiceChoices>;

/// The services of the user's own: any that speaks one of the protocols.
const OWN_SERVICES: [(&str, ai::Protocol); 2] = [
    ("OpenAI 兼容", ai::Protocol::OpenAi),
    ("Anthropic 兼容", ai::Protocol::Anthropic),
];

/// What the picker offers, in the order it is shown: the services in
/// China, those abroad, those on this machine, and the user's own.
pub fn service_choices() -> ServiceChoices {
    let mut groups = SearchableVec::new(vec![]);
    for (place, services) in offered_services() {
        groups.push(
            SelectGroup::new(place).items(
                services
                    .into_iter()
                    .map(|(id, name)| ServiceChoice {
                        id,
                        name: name.into(),
                        place,
                    })
                    .collect::<Vec<_>>(),
            ),
        );
    }
    groups
}

/// The services the picker offers, under where each lot runs: every one
/// the app knows, and the two kinds of the user's own.
pub fn offered_services() -> Vec<(&'static str, Vec<(ServiceId, &'static str)>)> {
    let mut offered: Vec<_> = [
        ("国内", ai::Region::China),
        ("国外", ai::Region::Abroad),
        ("本机", ai::Region::Local),
    ]
    .into_iter()
    .map(|(place, region)| {
        let services = ai::PROVIDERS
            .iter()
            .filter(|provider| provider.region == region)
            .map(|provider| {
                (
                    (provider.id, provider.protocol),
                    // The group they are in says where they run.
                    provider.name.trim_end_matches("（本机）"),
                )
            })
            .collect();
        (place, services)
    })
    .collect();
    offered.push((
        "自定义",
        OWN_SERVICES
            .map(|(name, protocol)| ((ai::CUSTOM_PROVIDER, protocol), name))
            .to_vec(),
    ));
    offered
}

/// The service `config` asks, as the picker names it; `None` while none
/// was chosen.
pub fn service_of(config: &ai::Config) -> Option<ServiceId> {
    if config.provider == ai::CUSTOM_PROVIDER {
        return Some((ai::CUSTOM_PROVIDER, config.protocol));
    }
    ai::provider(&config.provider).map(|provider| (provider.id, provider.protocol))
}

impl ServiceChoice {
    /// The service with a mark to know it by and where it runs: its
    /// initial on a tile of a color of its own, its name, and the place in
    /// a quiet tag. The colors are made here and not taken from the theme,
    /// which is out of reach where the picker draws what is chosen: the
    /// tile is told by its hue in light and dark alike, and the tag is a
    /// wash of gray over either.
    fn mark(&self) -> Div {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.id.0.hash(&mut hasher);
        self.name.hash(&mut hasher);
        let hue = (hasher.finish() % 360) as f32 / 360.;
        let initial: String = self
            .name
            .chars()
            .next()
            .map(|initial| initial.to_uppercase().collect())
            .unwrap_or_default();
        h_flex()
            .gap_2()
            .min_w_0()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .size(px(20.))
                    .justify_center()
                    .rounded(px(6.))
                    .bg(hsla(hue, 0.55, 0.5, 1.))
                    .text_color(hsla(0., 0., 1., 1.))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(initial),
            )
            .child(div().truncate().child(self.name.clone()))
            .child(
                div()
                    .flex_shrink_0()
                    .px_1p5()
                    .rounded(px(4.))
                    .bg(hsla(0., 0., 0.5, 0.16))
                    .text_xs()
                    .child(self.place),
            )
    }
}

impl SelectItem for ServiceChoice {
    type Value = ServiceId;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(self.mark().into_any_element())
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.mark()
    }

    fn value(&self) -> &ServiceId {
        &self.id
    }

    /// Found by its name, and by where it runs.
    fn matches(&self, query: &str) -> bool {
        let query = query.to_lowercase();
        self.name.to_lowercase().contains(&query) || self.place.contains(&query)
    }
}

pub(super) struct Assistant {
    pub visible: bool,
    /// The service that is asked, as the settings have it.
    pub config: ai::Config,
    /// The keys, read from their file the first time one is needed.
    keys: Option<KeyStore>,
    turns: Vec<Turn>,
    scroller: Entity<MessageScrollerState>,
    /// Where a question is typed.
    pub composer: Entity<TextareaState>,
    /// Whether the text goes with a question typed there.
    pub attach: bool,
    /// Whether, of the source and the preview side by side, the preview is
    /// where something was selected last.
    preview_selected_last: bool,
    /// What was selected in the preview when it was last looked at, as the
    /// range of the source it is, to tell when that changes.
    preview_selection_seen: Option<Range<usize>>,
    /// The answer arriving, if one is.
    answering: Option<Task<()>>,
    /// The fields of the settings.
    /// The picker of the service, in the settings.
    pub service: Entity<ServicePicker>,
    pub address: Entity<InputState>,
    pub model: Entity<InputState>,
    pub key: Entity<InputState>,
    /// Whether the key's field holds what is kept for the service. Until
    /// the keys were read it is empty, and says nothing about them.
    key_shown: bool,
    pub models: ModelList,
    listing: Option<Task<()>>,
    /// How trying the model went, for the service, key and model as they
    /// are now: a change to any of them makes it untried again.
    pub check: AiCheck,
    checking: Option<Task<()>>,
    /// Whether what the assistant can do is offered beside a selection.
    pub on_selection: bool,
    /// The selection as it last was, to tell when it changes.
    selection_seen: Option<Selection>,
    /// The selection the offer is showing beside.
    selection_offered: Option<Selection>,
    /// Waits for the selection to rest before the offer shows.
    selection_pause: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Assistant {
    pub fn new(settings: &Settings, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let config = settings.ai.clone();
        let composer = cx.new(|cx| {
            // Two lines high to begin with, so that it reads as a field
            // to write in at length and not as one line to fill, and as
            // high as what is written in it from there on: the user took
            // the field of one line for a fixed one, and asked for one
            // that can be made larger. Past twelve lines it scrolls.
            TextareaState::new(window, cx)
                .auto_grow(COMPOSER_LINES.start, COMPOSER_LINES.end)
                .submit_on_enter(true)
                .placeholder("问点什么… ↩ 发送，⇧↩ 换行")
        });
        let address = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://…/v1")
                .default_value(config.base_url.clone())
        });
        let model = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("模型的名字")
                .default_value(config.model.clone())
        });
        let key = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("sk-…"));
        let service = cx.new(|cx| {
            let mut state = SelectState::new(service_choices(), None, window, cx).searchable(true);
            if let Some(chosen) = service_of(&config) {
                state.set_selected_value(&chosen, window, cx);
            }
            state
        });
        let _subscriptions = vec![
            cx.subscribe_in(&service, window, Workspace::on_ai_service_chosen),
            cx.subscribe_in(&composer, window, Workspace::on_composer_event),
            cx.subscribe_in(&address, window, Workspace::on_ai_field_event),
            cx.subscribe_in(&model, window, Workspace::on_ai_field_event),
            cx.subscribe_in(&key, window, Workspace::on_ai_field_event),
        ];
        Self {
            visible: false,
            config,
            keys: None,
            turns: Vec::new(),
            scroller: cx.new(|cx| MessageScrollerState::new(0, cx)),
            composer,
            attach: true,
            preview_selected_last: false,
            preview_selection_seen: None,
            answering: None,
            address,
            model,
            key,
            service,
            key_shown: false,
            models: ModelList::NotAsked,
            listing: None,
            check: AiCheck::NotRun,
            checking: None,
            on_selection: settings.assistant_on_selection,
            selection_seen: None,
            selection_offered: None,
            selection_pause: None,
            _subscriptions,
        }
    }

    /// What trying the model showed was shown of other settings than these.
    fn forget_check(&mut self) {
        self.check = AiCheck::NotRun;
        self.checking = None;
    }

    /// The keys, read from beside the settings the first time.
    fn keys(&mut self) -> Option<&mut KeyStore> {
        if self.keys.is_none() {
            // The settings are found on this thread; see `settings::use_file`.
            self.keys = Some(KeyStore::open(&Settings::directory()?));
        }
        self.keys.as_mut()
    }

    /// The key for the service chosen.
    fn key(&mut self) -> Option<String> {
        let base_url = self.config.base_url.clone();
        self.keys()?.get(&base_url).map(str::to_string)
    }

    /// Whether an answer is arriving.
    fn is_answering(&self) -> bool {
        self.answering.is_some()
    }

    /// Whether the turn at `ix` is part of what the model is sent: an answer
    /// that has text, or a question that has one, or is waiting for one.
    /// A question whose answer failed or was stopped before anything came
    /// is as good as not asked.
    fn is_sent(&self, ix: usize) -> bool {
        let Some(turn) = self.turns.get(ix) else {
            return false;
        };
        match &turn.said {
            Said::Answered { .. } => !turn.content.is_empty(),
            Said::Asked { .. } => match self.turns.get(ix + 1) {
                // Asked this moment: its answer has not been begun.
                None => true,
                Some(next) => {
                    !next.content.is_empty()
                        || matches!(&next.said, Said::Answered { answer, .. } if answer.is_under_way())
                }
            },
        }
    }

    /// Whether the model has this text already, from a turn of the
    /// conversation that is sent to it. A text does not go with every
    /// question; one that went with a question nobody answered goes again.
    fn has_sent(&self, excerpt: &Excerpt) -> bool {
        let hash = hash_of(excerpt);
        (0..self.turns.len()).any(|ix| self.turns[ix].carried == Some(hash) && self.is_sent(ix))
    }

    /// The conversation as the model is sent it: the app's instructions,
    /// then every question that was answered with its answer, then the
    /// question asked last.
    fn messages(&self) -> Vec<ai::Message> {
        let mut messages = vec![ai::Message::new(Role::System, ai::SYSTEM_PROMPT)];
        for (ix, turn) in self.turns.iter().enumerate() {
            if !self.is_sent(ix) {
                continue;
            }
            let role = match &turn.said {
                Said::Asked { .. } => Role::User,
                Said::Answered { .. } => Role::Assistant,
            };
            messages.push(ai::Message::new(role, turn.content.clone()));
        }
        messages
    }
}

fn hash_of(excerpt: &Excerpt) -> u64 {
    let mut hasher = DefaultHasher::new();
    (excerpt.whole, &excerpt.text).hash(&mut hasher);
    hasher.finish()
}

impl Workspace {
    /// Whether the assistant's panel is showing.
    pub fn assistant_is_open(&self) -> bool {
        self.assistant.visible
    }

    /// Shows the assistant's panel with the caret in its field, or puts it
    /// away and gives the keyboard back to the document.
    pub fn toggle_assistant(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.assistant.visible {
            self.assistant.visible = false;
            self.focus_active_pane(window, cx);
            cx.notify();
        } else {
            self.show_assistant(true, window, cx);
        }
    }

    /// Shows the panel. With `focus` the caret goes to its field; without,
    /// it stays in the document, where what is being asked about is.
    fn show_assistant(&mut self, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.assistant.visible = true;
        if focus {
            self.assistant
                .composer
                .update(cx, |composer, cx| composer.focus(window, cx));
        }
        cx.notify();
    }

    /// What a request made now would be about: what is selected in the view
    /// showing, or the whole document when nothing is. `None` when the
    /// document is empty.
    pub fn assistant_excerpt(&self, cx: &App) -> Option<Excerpt> {
        let document = self.active_document().read(cx);
        let title = document.title().to_string();
        let editor_selection = |cx: &App| {
            let editor = document.editor().read(cx);
            (!editor.selected_range().is_empty()).then(|| editor.selected_text().to_string())
        };
        let preview_selection = |cx: &App| {
            Some(document.preview().read(cx).selected_text()).filter(|text| !text.is_empty())
        };
        let selected = match self.view_mode {
            // In the live view the selection is in the block that is open.
            ViewMode::Live => self
                .active_live()
                .read(cx)
                .region_editor()
                .map(|editor| editor.read(cx))
                .filter(|editor| !editor.selected_range().is_empty())
                .map(|editor| editor.selected_text().to_string()),
            ViewMode::Editor => editor_selection(cx),
            // Side by side, each may hold a selection: the later one counts.
            ViewMode::Split if self.assistant.preview_selected_last => {
                preview_selection(cx).or_else(|| editor_selection(cx))
            }
            ViewMode::Split => editor_selection(cx).or_else(|| preview_selection(cx)),
            ViewMode::Preview => preview_selection(cx),
        };
        if let Some(text) = selected.filter(|text| !text.trim().is_empty()) {
            return Some(Excerpt {
                text,
                whole: false,
                title,
            });
        }
        let text = document.text(cx).to_string();
        (!text.trim().is_empty()).then_some(Excerpt {
            text,
            whole: true,
            title,
        })
    }

    /// The conversation so far.
    pub fn assistant_turns(&self) -> Vec<AssistantTurn> {
        self.assistant
            .turns
            .iter()
            .map(|turn| match &turn.said {
                Said::Asked { .. } => AssistantTurn::Asked(turn.content.clone()),
                Said::Answered { answer, .. } => {
                    AssistantTurn::Answered(turn.content.clone(), answer.clone())
                }
            })
            .collect()
    }

    /// Has the model do one of the things the app words by itself with what
    /// is selected, or with the whole document.
    pub fn ask_assistant(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        if ask == Ask::Ask {
            // A question of the user's own is typed into the panel.
            self.show_assistant(true, window, cx);
            return;
        }
        // The caret stays where the text is.
        self.show_assistant(false, window, cx);
        let Some(excerpt) = self.assistant_excerpt(cx) else {
            window.push_notification(
                Notification::info(format!("文档是空的，没有可以{}的内容。", ask.label())),
                cx,
            );
            return;
        };
        self.ask(ask, "", Some(excerpt), window, cx);
    }

    /// Asks the model `question`, with what is selected or the document if
    /// that is switched on and was not sent already.
    pub fn ask_question(&mut self, question: &str, window: &mut Window, cx: &mut Context<Self>) {
        if question.trim().is_empty() {
            return;
        }
        self.show_assistant(false, window, cx);
        let excerpt = self
            .assistant
            .attach
            .then(|| self.assistant_excerpt(cx))
            .flatten()
            .filter(|excerpt| !self.assistant.has_sent(excerpt));
        self.ask(Ask::Ask, question, excerpt, window, cx);
    }

    fn ask(
        &mut self,
        ask: Ask,
        question: &str,
        excerpt: Option<Excerpt>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // What was typed into the settings and not yet left counts.
        self.commit_ai_fields(window, cx);
        if !self.ai_is_set_up() || self.assistant.is_answering() {
            // The panel says what is missing, or shows what is under way.
            cx.notify();
            return;
        }
        let request: SharedString = match ask {
            Ask::Ask => question.trim().to_string().into(),
            ready_made => ready_made.label().into(),
        };
        self.assistant.turns.push(Turn {
            said: Said::Asked {
                request,
                about: excerpt.as_ref().map(|excerpt| excerpt.summary().into()),
            },
            content: ai::user_message(ask, question, excerpt.as_ref()),
            carried: excerpt.as_ref().map(hash_of),
        });
        self.assistant
            .scroller
            .update(cx, |scroller, cx| scroller.append(1, cx));
        self.answer(cx);
    }

    /// Asks the model for an answer to the conversation as it stands, and
    /// shows it as it arrives.
    fn answer(&mut self, cx: &mut Context<Self>) {
        let view = cx.new(|cx| TextViewState::markdown("", cx).selectable(true));
        self.assistant.turns.push(Turn {
            said: Said::Answered {
                view,
                answer: Answer::Waiting,
            },
            content: String::new(),
            carried: None,
        });
        self.assistant.scroller.update(cx, |scroller, cx| {
            scroller.append(1, cx);
            scroller.scroll_to_end(cx);
        });

        let config = self.assistant.config.clone();
        let key = self.assistant.key();
        let messages = self.assistant.messages();
        let request = match ai::chat_request(&config, key.as_deref(), &messages) {
            Ok(request) => request,
            Err(error) => {
                self.take_deltas(vec![Delta::End(End::Failed(format!("{error:#}")))], cx);
                return;
            }
        };
        let client = cx.http_client();
        let executor = cx.background_executor().clone();
        let patience = move |wait| {
            executor.timer(match wait {
                ai::Wait::ToBegin => PATIENCE,
                ai::Wait::ForMore => SILENCE,
            })
        };
        let (delivered, mut deltas) = mpsc::unbounded();
        // The network is read off the main thread, and what it says handed
        // over in as many pieces as have come by the time they are shown.
        let reading = cx.background_spawn(ai::answer(
            client,
            request,
            config.protocol,
            patience,
            move |delta| delivered.unbounded_send(delta).is_ok(),
        ));
        self.assistant.answering = Some(cx.spawn(async move |this, cx| {
            // Dropped with this task, which ends the request.
            let _reading = reading;
            while let Some(delta) = deltas.next().await {
                let mut arrived = vec![delta];
                while let Ok(delta) = deltas.try_recv() {
                    arrived.push(delta);
                }
                if this
                    .update(cx, |this, cx| this.take_deltas(arrived, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
        cx.notify();
    }

    /// Brings the answer under way up to what has arrived of it.
    fn take_deltas(&mut self, deltas: Vec<Delta>, cx: &mut Context<Self>) {
        let assistant = &mut self.assistant;
        let Some(Turn {
            said: Said::Answered { view, answer },
            content,
            ..
        }) = assistant.turns.last_mut()
        else {
            return;
        };
        if !answer.is_under_way() {
            return;
        }
        for delta in deltas {
            match delta {
                Delta::Text(text) => {
                    content.push_str(&text);
                    view.update(cx, |view, cx| view.push_str(&text, cx));
                    *answer = Answer::Arriving;
                }
                Delta::Thinking => {
                    if *answer == Answer::Waiting {
                        *answer = Answer::Thinking;
                    }
                }
                Delta::Restart => {
                    content.clear();
                    view.update(cx, |view, cx| view.set_text("", cx));
                    *answer = Answer::Waiting;
                }
                Delta::End(end) => {
                    *answer = match end {
                        End::Complete => Answer::Complete,
                        End::Truncated => Answer::Truncated,
                        End::Refused => Answer::Refused,
                        End::Failed(why) => Answer::Failed(why),
                    };
                    // This may be running in the task; it ends by itself.
                    if let Some(answering) = assistant.answering.take() {
                        answering.detach();
                    }
                    break;
                }
            }
        }
        // The row has grown with its text.
        let last = assistant.turns.len() - 1;
        assistant.scroller.update(cx, |scroller, cx| {
            scroller.remeasure_items(last..last + 1, cx);
        });
        cx.notify();
    }

    /// Stops the answer arriving. What came of it stays.
    pub fn stop_answer(&mut self, cx: &mut Context<Self>) {
        if self.assistant.answering.take().is_none() {
            return;
        }
        if let Some(Turn {
            said: Said::Answered { answer, .. },
            ..
        }) = self.assistant.turns.last_mut()
        {
            *answer = Answer::Stopped;
        }
        cx.notify();
    }

    /// Asks again for the answer that was last asked for.
    pub fn retry_answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_ai_fields(window, cx);
        let assistant = &mut self.assistant;
        if assistant.is_answering()
            || !matches!(
                assistant.turns.last().map(|turn| &turn.said),
                Some(Said::Answered { .. })
            )
        {
            return;
        }
        assistant.turns.pop();
        let count = assistant.turns.len();
        assistant
            .scroller
            .update(cx, |scroller, cx| scroller.splice(count..count + 1, 0, cx));
        self.answer(cx);
    }

    /// Forgets the conversation.
    pub fn new_conversation(&mut self, cx: &mut Context<Self>) {
        let assistant = &mut self.assistant;
        assistant.answering = None;
        assistant.turns.clear();
        assistant
            .scroller
            .update(cx, |scroller, cx| scroller.reset(0, cx));
        cx.notify();
    }

    /// Sends what is typed in the panel's field.
    pub fn submit_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = self.assistant.composer.read(cx).value().to_string();
        if question.trim().is_empty() || self.assistant.is_answering() || !self.ai_is_set_up() {
            return;
        }
        self.assistant
            .composer
            .update(cx, |composer, cx| composer.set_value("", window, cx));
        self.ask_question(&question, window, cx);
    }

    fn on_composer_event(
        &mut self,
        _: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::PressEnter { shift: false, .. } => self.submit_question(window, cx),
            // The send button follows whether there is anything to send.
            InputEvent::Change => cx.notify(),
            _ => {}
        }
    }
}
