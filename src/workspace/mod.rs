//! The window's root view: the open documents, the panes that show the
//! active one, and the commands that act on them.

mod assistant;
mod chrome;
mod commands;
mod disk;
mod documents;
mod feishu;
mod feishu_open;
mod feishu_pull;
mod feishu_push;
mod find;
mod pictures;
mod rename;
mod render;
mod saving;
mod scroll_sync;
mod search;
mod session;
mod settings_panel;
mod shelf;
mod shortcuts;
mod sidebar;
mod splash;
mod tabs;
mod view;

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use anyhow::Result;
use gpui_kit::base::{ResizeHandleRenderer, ResizeHandleState};
use gpui_kit::component::{
    ActiveTheme as _, Colorize as _, WindowExt as _,
    color_picker::{ColorPickerEvent, ColorPickerState},
    input::{Editor, EditorState, Escape, Position, Replace, RopeExt as _, Search},
    notification::Notification,
    resizable::{h_resizable, resizable_panel},
    select::{SearchableVec, SelectEvent, SelectState},
    slider::{SliderEvent, SliderState},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};

use crate::{
    actions::*,
    ai, backdrop,
    document::{Document, DocumentEvent, free_untitled_number, read_markdown_file, untitled_name},
    live::{Caret, LiveEditor, LiveEvent},
    markdown::{self, LinePrefix, TextEdit},
    preview::{self, PreviewOptions},
    settings::{BlockStyle, BodyFont, LineEndings, LineSpacing, PageWidth, Settings},
    terminate, video,
};
use assistant::Assistant;
use scroll_sync::ScrollSync;
use settings_panel::SettingsPage;
use sidebar::{NewEntry, Sidebar};
use splash::{STARTUP_SECONDS, Splash};

pub use assistant::{
    AiCheck, AiSetup, Answer, AssistantTurn, ModelList, ServiceChoices, ServiceId, ServicePicker,
    offered_services,
};
pub use feishu::{FeishuPush, FeishuSetup};
pub use pictures::Picture;
pub use sidebar::Order as FileOrder;
// Where these are defined is the settings, which remember them; the window
// is where they are used.
pub use crate::settings::{SidebarTab, ViewMode};

/// The system's families of type, to choose one from.
pub type FontPicker = SelectState<SearchableVec<SharedString>>;
pub use search::{FileMatches, SearchResults};

/// How long the source editor is given to appear before it is sent the find
/// command asked for in the live view.
const FIND_DELAY: std::time::Duration = std::time::Duration::from_millis(50);

/// What looks at every frame of a window, see `Workspace::watch_frames`.
type FrameWatch = Rc<dyn Fn(&mut Window, &mut App)>;

/// How wide the sidebar is until it is dragged.
const SIDEBAR_WIDTH: Pixels = px(240.);
const DEFAULT_EDITOR_FONT_SIZE: f32 = 14.;
const DEFAULT_PREVIEW_FONT_SIZE: f32 = 16.;
/// How strongly a wallpaper may show: never so faintly that it seems to be
/// missing, and up to as it is.
const WALLPAPER_STRENGTH: std::ops::RangeInclusive<f32> = 0.05..=1.0;
/// How much of the strength the page lets a wallpaper show with reaches the
/// sidebar and the tab strip.
const CHROME_SHARE: f32 = 0.7;
pub(crate) const FONT_SIZE_RANGE: std::ops::RangeInclusive<f32> = 11.0..=28.0;
/// The colors text can be highlighted in, each with what it is called and
/// how it is written into the document. They are let through to the text's
/// own color, which is then readable over them in either theme.
pub(crate) const HIGHLIGHTS: [(&str, &str, u32, &str); 7] = [
    ("黄", "#facc1566", 0xfacc15, "selection-highlight-yellow"),
    ("绿", "#4ade8066", 0x4ade80, "selection-highlight-green"),
    ("蓝", "#60a5fa66", 0x60a5fa, "selection-highlight-blue"),
    ("紫", "#c084fc66", 0xc084fc, "selection-highlight-purple"),
    ("橙", "#fb923c66", 0xfb923c, "selection-highlight-orange"),
    ("红", "#f8717166", 0xf87171, "selection-highlight-red"),
    ("灰", "#9ca3af66", 0x9ca3af, "selection-highlight-gray"),
];

/// How long nothing has to be changed before changed documents are saved by
/// themselves, where that is switched on.
const AUTO_SAVE_REST: std::time::Duration = std::time::Duration::from_secs(2);

/// A place in a document to show: a range of its text, and the line that
/// is on.
type Reveal = (Range<usize>, usize);

/// An open document and the subscriptions that keep the window in step with it.
struct OpenDocument {
    document: Entity<Document>,
    /// Whether it was opened in the sidebar's folder, by a click on its
    /// file there, and not by itself. It is said once, as the document is
    /// opened, and stays whatever becomes of the file's name or place: the
    /// folder's documents are shown in the folder and go when it goes; the
    /// others have the tab of files and stay.
    of_folder: bool,
    /// Where it stands in the sidebar's list of files, which is in the
    /// order the files came into it and not the order of the tabs: a file
    /// keeps its place there while its tab is closed and opened again.
    place: u64,
    live: Entity<LiveEditor>,
    _subscriptions: Vec<Subscription>,
}

/// What becomes of a document when it is closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Leave {
    /// Its tab goes. A file opened by itself stays in the sidebar's list
    /// of files, where it can be opened again.
    Tab,
    /// It goes from the list of files as well.
    List,
}

pub struct Workspace {
    focus_handle: FocusHandle,
    documents: Vec<OpenDocument>,
    active: usize,
    /// The files of the sidebar's list that have no tab; see [`shelf`].
    shelf: Vec<shelf::Shelved>,
    /// Find and replace in the source editor; see [`find`].
    find: find::Find,
    /// The last place given out in that list.
    next_place: u64,
    /// Files being read, each with where to go in it once it is open. A
    /// file asked for again meanwhile is not read, and opened, twice.
    opening: HashMap<PathBuf, Option<Reveal>>,
    view_mode: ViewMode,
    sidebar: Sidebar,
    /// The panel in which a model is asked about the document.
    assistant: Assistant,
    /// The user's Feishu, which documents can be pushed to.
    feishu: feishu::Feishu,
    editor_font_size: f32,
    preview_font_size: f32,
    line_numbers: bool,
    /// How wide the page of a document may grow.
    page_width: PageWidth,
    /// The family the text of documents is set in, and the one chosen by
    /// name, which is kept while another is in use.
    body_font: BodyFont,
    body_font_family: String,
    /// Whether the system has the family asked for. When it has not, the
    /// text is set in the window's own, and the settings say so.
    body_font_found: bool,
    /// The system's families to choose one from, once one is to be chosen
    /// by name: listing them takes a moment the app does not otherwise
    /// spend.
    body_font_picker: Option<Entity<FontPicker>>,
    _body_font_chosen: Option<Subscription>,
    /// How far apart lines and paragraphs are set.
    line_spacing: LineSpacing,
    /// Whether what can be done with a selection is offered beside it.
    selection_toolbar: bool,
    /// Whether the folder shown is shown again when the app next starts.
    restore_folder: bool,
    /// The folder the app starts with whatever was shown last, if any.
    startup_folder: Option<PathBuf>,
    /// Whether documents that have a file are written to it by themselves.
    auto_save: bool,
    /// Waits for the writing to rest before they are.
    auto_saving: Option<Task<()>>,
    /// Whether the documents open now are opened again when the app next
    /// starts; see [`session`].
    restore_documents: bool,
    /// Waits a moment before what is open is written down.
    remembering: Option<Task<()>>,
    /// Set once the window is closing and what it leaves was written down.
    session_sealed: bool,
    /// How the lines of a file end when a document is written to it.
    line_endings: LineEndings,
    /// Whether a document without unsaved changes takes what its file
    /// holds once something else wrote it, without asking.
    reload_changed_files: bool,
    /// The documents the user is being asked about, whose file something
    /// else wrote; see [`disk`].
    asking_about_disk: HashSet<EntityId>,
    /// The documents, and the files of the list without a tab (by their
    /// places), whose files are being looked for where they went.
    looking_where_gone: HashSet<EntityId>,
    shelved_looked_for: HashSet<u64>,
    /// Looks at the files of the open documents, now and again and when
    /// the window comes to the front.
    _disk_poll: Task<()>,
    _activation: Subscription,
    remote_images: bool,
    /// What is done with pictures put into a document.
    pictures: pictures::Pictures,
    /// The keys the user gave commands, and the one being given.
    shortcuts: shortcuts::Shortcuts,
    /// The picker for the background of the block being edited in the live
    /// view. Its value is the color chosen, or `None` for the theme's own.
    editing_background: Entity<ColorPickerState>,
    _editing_background: Subscription,
    /// How that block is set off where no color was chosen for it.
    block_style: BlockStyle,
    /// The picture chosen as the background: the copy the app keeps of it.
    editing_image: Option<Arc<Path>>,
    /// Its softened version, which the block being edited is a frosted
    /// glass of; see [`backdrop`].
    soft_image: Option<Arc<Path>>,
    /// What plays the picture, where it is a video.
    wallpaper_video: Option<video::Player>,
    /// Players of videos that are the wallpaper no longer, until the window
    /// is next drawn and they can let go of their last picture.
    retired_videos: Vec<video::Player>,
    /// How strongly the picture shows, set with the slider in the status
    /// bar.
    wallpaper_strength: Entity<SliderState>,
    _wallpaper_strength: Subscription,
    /// Where the caret was when the status bar last showed it.
    caret: Position,
    /// Width of the preview pane as last laid out, which sets the page margin.
    preview_width: Pixels,
    scroll_sync: ScrollSync,
    /// Whether the settings panel is showing.
    settings_open: bool,
    /// Which kind of setting they show.
    settings_page: SettingsPage,
    /// What has the keyboard while they are open.
    settings_focus: FocusHandle,
    /// Whether the startup animation plays when the app starts.
    startup_animation: bool,
    /// How long it plays, in seconds.
    startup_seconds: Entity<SliderState>,
    _startup_seconds: Subscription,
    /// The picture it plays instead of the sky, if the user chose one.
    startup_image: Option<Arc<Path>>,
    /// The startup animation, while it plays.
    splash: Option<Entity<Splash>>,
    _splash: Option<Subscription>,
    /// Set while the documents the app starts with are being read: what
    /// was open when it was last used, or the files it was started for.
    /// Until they are here the window shows nothing, see `session`.
    coming_back: bool,
    /// Set while the window, which is starting, shows nothing but its own
    /// ground: see `veil`.
    veiled: bool,
    /// Called as every frame of the window is painted, where a test asked
    /// to look at each: see `watch_frames`.
    frame_watch: Option<FrameWatch>,
    /// Set once the user agreed to lose or save their changes, so the window
    /// closes without asking again.
    closing: bool,
    /// Whether the user is being asked about their unsaved documents on the
    /// way to closing the window or quitting. Asked for again meanwhile, it
    /// is not asked twice.
    settling: bool,
    /// The document whose file is being given a new name, in place.
    renaming: Option<rename::Renaming>,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = Settings::load();
        let chosen = settings
            .editing_background
            .as_deref()
            .and_then(|hex| Hsla::parse_hex(hex).ok());
        let editing_background = cx.new(|cx| {
            let picker = ColorPickerState::new(window, cx);
            match chosen {
                Some(color) => picker.default_value(color),
                None => picker,
            }
        });
        let _editing_background = cx.subscribe_in(
            &editing_background,
            window,
            Self::on_editing_background_picked,
        );
        let strength = settings
            .background_image_strength
            .clamp(*WALLPAPER_STRENGTH.start(), *WALLPAPER_STRENGTH.end());
        let wallpaper_strength = cx.new(|_| {
            SliderState::new()
                .min(*WALLPAPER_STRENGTH.start())
                .max(*WALLPAPER_STRENGTH.end())
                .step(0.01)
                .default_value(strength)
        });
        let _wallpaper_strength =
            cx.subscribe(&wallpaper_strength, Self::on_wallpaper_strength_changed);
        let seconds = settings
            .startup_animation_seconds
            .clamp(*STARTUP_SECONDS.start(), *STARTUP_SECONDS.end());
        let startup_seconds = cx.new(|_| {
            SliderState::new()
                .min(*STARTUP_SECONDS.start())
                .max(*STARTUP_SECONDS.end())
                .step(0.5)
                .default_value(seconds)
        });
        let _startup_seconds = cx.subscribe(&startup_seconds, Self::on_startup_seconds_changed);
        let _activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.check_disk(window, cx);
                // Coming back from the file manager, files may have come
                // and gone there.
                this.sidebar.refresh(cx);
            }
        });
        let _disk_poll = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(disk::DISK_POLL).await;
                let looked = this.update_in(cx, |this, window, cx| {
                    if window.is_window_active() {
                        this.check_disk(window, cx);
                    }
                });
                if looked.is_err() {
                    break;
                }
            }
        });
        let mut this = Self {
            focus_handle: cx.focus_handle(),
            documents: Vec::new(),
            active: 0,
            shelf: Vec::new(),
            next_place: 0,
            find: find::Find::new(window, cx),
            opening: HashMap::new(),
            view_mode: settings.view_mode,
            sidebar: Sidebar::new(&settings, window, cx),
            assistant: Assistant::new(&settings, window, cx),
            feishu: feishu::Feishu::new(&settings, window, cx),
            editor_font_size: clamp_font_size(settings.editor_font_size),
            preview_font_size: clamp_font_size(settings.preview_font_size),
            line_numbers: settings.line_numbers,
            page_width: settings.page_width,
            body_font: settings.body_font,
            body_font_family: settings.body_font_family.clone(),
            body_font_found: true,
            body_font_picker: None,
            _body_font_chosen: None,
            line_spacing: settings.line_spacing,
            selection_toolbar: settings.selection_toolbar,
            restore_folder: settings.restore_folder,
            startup_folder: settings.startup_folder.clone(),
            auto_save: settings.auto_save,
            auto_saving: None,
            restore_documents: settings.restore_documents,
            remembering: None,
            session_sealed: false,
            line_endings: settings.line_endings,
            reload_changed_files: settings.reload_changed_files,
            asking_about_disk: HashSet::default(),
            looking_where_gone: HashSet::default(),
            shelved_looked_for: HashSet::default(),
            _disk_poll,
            _activation,
            remote_images: settings.remote_images,
            pictures: pictures::Pictures::new(&settings, window, cx),
            shortcuts: shortcuts::Shortcuts::new(&settings, cx),
            editing_background,
            _editing_background,
            block_style: settings.editing_style,
            editing_image: None,
            soft_image: None,
            wallpaper_video: None,
            retired_videos: Vec::new(),
            wallpaper_strength,
            _wallpaper_strength,
            caret: Position::default(),
            preview_width: px(0.),
            scroll_sync: ScrollSync::default(),
            settings_open: false,
            settings_page: SettingsPage::default(),
            settings_focus: cx.focus_handle(),
            startup_animation: settings.startup_animation,
            startup_seconds,
            _startup_seconds,
            // Checked here rather than off the main thread, as the
            // wallpaper is: the animation plays with the very first frame.
            startup_image: settings.startup_animation_image.map(Arc::from),
            splash: None,
            _splash: None,
            coming_back: false,
            veiled: false,
            frame_watch: None,
            closing: false,
            settling: false,
            renaming: None,
        };
        this.add_document(None, String::new(), window, cx);
        if let Some(stored) = settings.editing_background_image {
            this.restore_editing_image(stored, window, cx);
        }
        // The folder the user named to start with, or the one shown last.
        let comes_back = settings.startup_folder.is_none() && settings.restore_folder;
        let folder = match settings.startup_folder {
            Some(folder) => Some(folder),
            None if settings.restore_folder => settings.folder,
            None => None,
        };
        // With the others that were open, where what was shown last comes
        // back: each a row of the sidebar, the one shown last showing.
        if comes_back {
            for other in settings.folders.iter().filter(|other| other.is_dir()) {
                this.sidebar.keep_folder(other.clone());
            }
        }
        if let Some(folder) = folder.filter(|folder| folder.is_dir()) {
            this.open_folder(folder, window, cx);
            // Brought back as it was left, not as a folder opened now is.
            this.sidebar.tab = settings.sidebar_tab;
        }
        // How wide the pane of the page is going to be, which is known
        // only once it is laid out: the page is set in the middle of it,
        // and set by a width of nothing its first frame ran from edge to
        // edge and the second stood in its column.
        this.preview_width = Self::pane_width(window.viewport_size().width, this.sidebar.visible);
        this.restore_session(window, cx);
        if this.body_font != BodyFont::Default {
            this.apply_body_font(cx);
            if this.body_font == BodyFont::Custom {
                this.show_font_picker(window, cx);
            }
        }

        let workspace = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            workspace
                .update(cx, |this, cx| this.confirm_window_close(window, cx))
                .unwrap_or(true)
        });
        this
    }

    /// The settings this window would restore on the next launch.
    fn save_settings(&self) {
        Settings {
            view_mode: self.view_mode,
            sidebar_visible: self.sidebar.visible,
            sidebar_tab: self.sidebar.tab,
            folder: self.sidebar.folder.clone(),
            folders: self.folders(),
            editor_font_size: self.editor_font_size,
            preview_font_size: self.preview_font_size,
            line_numbers: self.line_numbers,
            ..Settings::load()
        }
        .save();
    }

    /// The document the panes show.
    pub fn active_document(&self) -> &Entity<Document> {
        &self.documents[self.active].document
    }

    /// How the block being edited in the live view is set off, where no
    /// color was chosen for it.
    pub fn block_style(&self) -> BlockStyle {
        self.block_style
    }

    /// Sets that style and remembers it. A color chosen earlier gives way:
    /// asking for a style is asking to see it.
    pub fn set_block_style(
        &mut self,
        style: BlockStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.block_style = style;
        Settings {
            editing_style: style,
            ..Settings::load()
        }
        .save();
        self.set_editing_background(None, window, cx);
    }

    /// The background chosen for the block being edited in the live view,
    /// or `None` while it is the theme's own.
    pub fn editing_background(&self, cx: &App) -> Option<Hsla> {
        self.editing_background.read(cx).value()
    }

    /// Sets that background, or goes back to the theme's with `None`, and
    /// remembers the choice.
    pub fn set_editing_background(
        &mut self,
        color: Option<Hsla>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Neither call tells the picker's subscribers.
        self.editing_background
            .update(cx, |picker, cx| match color {
                Some(color) => picker.set_value(color, window, cx),
                None => picker.clear_value(window, cx),
            });
        self.remember_editing_background(color, cx);
    }

    fn on_editing_background_picked(
        &mut self,
        _: &Entity<ColorPickerState>,
        event: &ColorPickerEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ColorPickerEvent::Change(color) = event;
        self.remember_editing_background(*color, cx);
    }

    fn remember_editing_background(&mut self, color: Option<Hsla>, cx: &mut Context<Self>) {
        Settings {
            editing_background: color.map(color_to_hex),
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// The picture drawn behind the block being edited, if one was chosen.
    pub fn editing_image(&self) -> Option<&Path> {
        self.editing_image.as_deref()
    }

    /// Draws the picture at `source` behind the block being edited. The app
    /// keeps a copy of it, made off the main thread.
    pub fn use_editing_image(
        &mut self,
        source: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The settings are found on this thread; see `settings::use_file`.
        let Some(directory) = Settings::directory() else {
            return;
        };
        let store = cx.background_spawn(async move { backdrop::store(&source, &directory) });
        cx.spawn_in(window, async move |this, cx| {
            let stored = store.await;
            _ = this.update_in(cx, |this, window, cx| match stored {
                Ok(image) => this.set_editing_image(Some(image), cx),
                Err(error) => report_error(&error, window, cx),
            });
        })
        .detach();
    }

    /// Shows the picture remembered from the last launch. Its softened
    /// version is made again if it is missing, off the main thread.
    fn restore_editing_image(
        &mut self,
        stored: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let check = cx.background_spawn(async move {
            if !stored.is_file() {
                return None;
            }
            let soft = backdrop::soft_path(&stored);
            (soft.is_file() || backdrop::soften(&stored).is_ok()).then_some(stored)
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(stored) = check.await {
                _ = this.update(cx, |this, cx| {
                    this.soft_image = Some(Arc::from(backdrop::soft_path(&stored)));
                    this.editing_image = Some(Arc::from(stored));
                    this.play_wallpaper();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Remembers the picture, or that there is none, and deletes the copy
    /// it replaces.
    fn set_editing_image(&mut self, image: Option<PathBuf>, cx: &mut Context<Self>) {
        Settings {
            editing_background_image: image.clone(),
            ..Settings::load()
        }
        .save();
        self.soft_image = image
            .as_deref()
            .map(|stored| Arc::from(backdrop::soft_path(stored)));
        let previous = std::mem::replace(&mut self.editing_image, image.map(Arc::from));
        self.play_wallpaper();
        if let Some(previous) =
            previous.filter(|previous| Some(previous) != self.editing_image.as_ref())
        {
            cx.background_spawn(async move { backdrop::remove(&previous) })
                .detach();
        }
        cx.notify();
    }

    /// Starts the wallpaper playing if it is a video, over and over, and
    /// puts away what played the one before.
    fn play_wallpaper(&mut self) {
        let player = self
            .editing_image
            .clone()
            .filter(|picture| video::is_video(picture))
            .map(|picture| video::Player::open(picture, true));
        self.retired_videos
            .extend(std::mem::replace(&mut self.wallpaper_video, player));
    }

    /// Whether the wallpaper is a video, and when in it the picture that is
    /// showing belongs, once one is.
    pub fn wallpaper_video_at(&self) -> Option<Option<std::time::Duration>> {
        self.wallpaper_video.as_ref().map(video::Player::showing_at)
    }

    fn choose_editing_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("用作背景".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(source) = paths.await??.and_then(|paths| paths.into_iter().next()) {
                this.update_in(cx, |this, window, cx| {
                    this.use_editing_image(source, window, cx);
                })?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    /// Goes back to the theme's own background for the block being edited:
    /// no color and no picture.
    fn reset_editing_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_editing_background(None, window, cx);
        self.set_editing_image(None, cx);
    }

    /// How strongly the wallpaper shows, from 0 to 1.
    pub fn wallpaper_strength(&self, cx: &App) -> f32 {
        self.wallpaper_strength.read(cx).value().start()
    }

    /// Sets how strongly the wallpaper shows and remembers it.
    pub fn set_wallpaper_strength(
        &mut self,
        strength: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let strength = strength.clamp(*WALLPAPER_STRENGTH.start(), *WALLPAPER_STRENGTH.end());
        self.wallpaper_strength
            .update(cx, |slider, cx| slider.set_value(strength, window, cx));
        self.remember_wallpaper_strength(strength, cx);
    }

    fn on_wallpaper_strength_changed(
        &mut self,
        _: Entity<SliderState>,
        event: &SliderEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            // The page follows the slider as it moves.
            SliderEvent::Change(_) => cx.notify(),
            // The file is written once, when the slider is let go.
            SliderEvent::Release(value) => self.remember_wallpaper_strength(value.start(), cx),
        }
    }

    fn remember_wallpaper_strength(&mut self, strength: f32, cx: &mut Context<Self>) {
        Settings {
            background_image_strength: strength,
            ..Settings::load()
        }
        .save();
        cx.notify();
    }

    /// The color of the page. Over a wallpaper it is thinned to let the
    /// picture show as strongly as the user set.
    pub(super) fn page_surface(&self, cx: &App) -> Hsla {
        let page = cx.theme().background;
        if self.editing_image.is_some() {
            page.opacity(1. - self.wallpaper_strength(cx))
        } else {
            page
        }
    }

    /// The color of the sidebar or the tab strip, given as `color`. Over a
    /// wallpaper it is thinned too, but less than the page: lists of names
    /// are read at a glance, and stay calmer than the page beside them.
    pub(super) fn chrome_surface(&self, color: Hsla, cx: &App) -> Hsla {
        if self.editing_image.is_some() {
            color.opacity(1. - self.wallpaper_strength(cx) * CHROME_SHARE)
        } else {
            color
        }
    }

    /// The chosen picture as the wallpaper of the window, under the sidebar,
    /// the tabs and the document alike. It fills the window: where the
    /// picture's shape differs from the window's, what reaches past the
    /// window is cut off, the same on both sides, rather than leaving bands
    /// beside the picture with nothing of it to show. It stays put while
    /// the text scrolls.
    ///
    /// What lies over it thins its own color to let it show; see
    /// [`Self::page_surface`] and [`Self::chrome_surface`].
    fn render_backdrop(
        &mut self,
        window: &mut Window,
        cx: &App,
    ) -> Option<impl IntoElement + use<>> {
        for mut retired in self.retired_videos.drain(..) {
            retired.release(window);
        }
        let picture = self.editing_image.clone()?;
        let layer = || div().absolute().top_0().left_0().size_full();
        // A video goes on while the window is the one in front, and stands
        // still behind another or where less motion is asked for, as a
        // moving picture does.
        let playing = self.wallpaper_video.as_mut().map(|player| {
            let moving = window.is_window_active() && !cx.reduce_motion();
            player.advance(moving, window);
            if moving && player.is_playing() {
                window.request_animation_frame();
            }
            player.picture()
        });
        let filling = |picture: Img| {
            picture
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(ObjectFit::Cover)
        };
        let shown = match playing {
            Some(Some(frame)) => filling(img(frame)).into_any_element(),
            // Its still, until the first picture has been decoded.
            Some(None) => filling(img(backdrop::still_path(&picture))).into_any_element(),
            // Named, which is what lets a moving picture move: GPUI keeps
            // which frame it is at under the element's name, and one
            // without a name stays at its first.
            None => filling(img(picture))
                .id("wallpaper-picture")
                .into_any_element(),
        };
        Some(
            layer()
                .id("page-backdrop")
                .test_support()
                .overflow_hidden()
                .child(shown),
        )
    }

    /// The tab the sidebar shows, or `None` while it is hidden.
    pub fn sidebar_tab(&self) -> Option<SidebarTab> {
        self.sidebar.visible.then_some(self.sidebar.tab)
    }

    /// The open documents, in the order of their tabs.
    pub fn open_documents(&self) -> impl Iterator<Item = &Entity<Document>> {
        self.documents.iter().map(|open| &open.document)
    }

    pub fn document_count(&self) -> usize {
        self.documents.len()
    }

    /// The open documents, in the order of their tabs.
    pub fn documents(&self) -> Vec<Entity<Document>> {
        self.documents
            .iter()
            .map(|open| open.document.clone())
            .collect()
    }

    /// The live view of the active document.
    pub fn active_live(&self) -> &Entity<LiveEditor> {
        &self.documents[self.active].live
    }

    pub fn view_mode(&self) -> ViewMode {
        self.view_mode
    }

    /// Has `look` called as each frame of the window is painted, once
    /// all of the window but what is drawn over it has been.
    ///
    /// For tests. What flashes does so for one frame, between the frame
    /// before a press and the one a test sees once everything has come to
    /// rest: the window is drawn whenever something changed, not only
    /// when a test asks for a frame, and what those frames held is not to
    /// be had afterwards. A test that looks at every frame can say that
    /// nothing was out of place in any of them.
    pub fn watch_frames(
        &mut self,
        look: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.frame_watch = Some(Rc::new(look));
        cx.notify();
    }

    /// How wide the pane of the page is in a window `window_width` wide,
    /// before either side of it has been dragged: all of it but the
    /// sidebar, where that shows. What the page is set by until its pane
    /// has been laid out and measured.
    pub fn pane_width(window_width: Pixels, sidebar_shows: bool) -> Pixels {
        let sidebar = if sidebar_shows { SIDEBAR_WIDTH } else { px(0.) };
        (window_width - sidebar).max(px(0.))
    }

    /// How wide the pane of the page is, as it was last measured.
    pub fn page_pane_width(&self) -> Pixels {
        self.preview_width
    }

    fn preview_options(&self) -> PreviewOptions {
        PreviewOptions {
            font_size: px(self.preview_font_size),
            margin: preview::page_margin(self.preview_width, self.page_width),
            remote_images: self.remote_images,
            spacing: self.line_spacing,
        }
    }

    fn position_of(&self, document: &Entity<Document>) -> Option<usize> {
        self.documents
            .iter()
            .position(|open| open.document.entity_id() == document.entity_id())
    }
}

/// The file a document is written to when the save panel gave `named`.
///
/// A name without an extension gets `.md`. The folder is taken as the
/// system resolves it, which is how open documents are known: a file reached
/// through a link would otherwise be a second document beside itself.
///
/// A file that is there already is named as the system names it. On a volume
/// that does not tell names apart by their case, `ReviewNote.md` and
/// `reviewnote.md` are one file, and have to be one document.
fn file_to_write(named: &Path) -> PathBuf {
    let mut path = named.to_path_buf();
    if path.extension().is_none() {
        path.set_extension("md");
    }
    if let Ok(existing) = path.canonicalize() {
        return existing;
    }
    match (path.parent(), path.file_name()) {
        (Some(folder), Some(name)) => match folder.canonicalize() {
            Ok(folder) => folder.join(name),
            Err(_) => path,
        },
        _ => path,
    }
}

/// Whether two paths lead to one file: written alike, or resolved by the
/// system to the same place, as names that differ by case or go through a
/// link may be.
fn same_file(one: &Path, other: &Path) -> bool {
    one == other
        || matches!(
            (one.canonicalize(), other.canonicalize()),
            (Ok(one), Ok(other)) if one == other
        )
}

/// Shows `path` selected in its folder in the system's file manager, which
/// comes to the front.
///
/// The kit asks the system for this from a thread of its own, and neither
/// system takes it so. On a Mac recent versions no longer let that bring
/// the Finder forward: the file is selected in a window behind this one, and
/// nothing seems to happen. On Windows the shell's call wants COM set up on
/// the thread that makes it, which the kit's thread has not. So each
/// system's own command is run instead: `open -R` on a Mac, `explorer
/// /select,` on Windows.
fn reveal_in_file_manager(path: &Path, cx: &App) {
    #[cfg(target_os = "macos")]
    {
        let path = path.to_path_buf();
        cx.background_spawn(async move {
            let shown = std::process::Command::new("/usr/bin/open")
                .args(["-R", "--"])
                .arg(&path)
                .status();
            if !shown.is_ok_and(|status| status.success()) {
                eprintln!("could not reveal {}", path.display());
            }
        })
        .detach();
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        let path = explorer_path(path);
        cx.background_spawn(async move {
            // Explorer takes the switch and the path as one argument, the
            // path in quotes, which the standard quoting would not give.
            // It answers 1 even when it did as asked, so only failing to
            // start it is a failure.
            if std::process::Command::new("explorer")
                .raw_arg(format!("/select,\"{path}\""))
                .spawn()
                .is_err()
            {
                eprintln!("could not reveal {path}");
            }
        })
        .detach();
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    cx.reveal_path(path);
}

/// `path` as Explorer reads it. Open documents are known by their canonical
/// paths, which on Windows are written `\\?\C:\...`, a form Explorer does not
/// take.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn explorer_path(path: &Path) -> String {
    let path = path.to_string_lossy();
    if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{share}")
    } else if let Some(local) = path.strip_prefix(r"\\?\") {
        local.to_string()
    } else {
        path.into_owned()
    }
}

const TABLE_SNIPPET: &str = "| 列 1 | 列 2 | 列 3 |\n| --- | --- | --- |\n|  |  |  |";

/// A color as `#RRGGBB`, or `#RRGGBBAA` when it is not opaque. Each channel
/// is rounded to the nearest step, so a color read from such a string is
/// written back as the same string.
fn color_to_hex(color: Hsla) -> String {
    let Rgba { r, g, b, a } = Rgba::from(color);
    let step = |channel: f32| (channel.clamp(0., 1.) * 255.).round() as u8;
    if a < 1. {
        format!(
            "#{:02X}{:02X}{:02X}{:02X}",
            step(r),
            step(g),
            step(b),
            step(a)
        )
    } else {
        format!("#{:02X}{:02X}{:02X}", step(r), step(g), step(b))
    }
}

fn clamp_font_size(size: f32) -> f32 {
    size.clamp(*FONT_SIZE_RANGE.start(), *FONT_SIZE_RANGE.end())
}

fn report_error(error: &anyhow::Error, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::error(error.to_string()), cx);
}

/// What is painted between the sidebar and the document: nothing while the
/// pointer is elsewhere, since their backgrounds already tell them apart, and
/// a line once the pointer is on the divider and can drag it.
fn sidebar_divider() -> ResizeHandleRenderer {
    Rc::new(|handle, _, cx| {
        let color = match handle.state() {
            ResizeHandleState::Idle => gpui_kit::transparent_black(),
            ResizeHandleState::Hovered => cx.theme().border,
            ResizeHandleState::Pressed | ResizeHandleState::Dragging => cx.theme().drag_border,
        };
        Some(
            div()
                // The handle gives the line its whole content box.
                .flex_none()
                .h_full()
                .w(px(1.))
                .bg(color)
                .into_any_element(),
        )
    })
}

#[cfg(test)]
mod tests {
    // `super::*` also carries GPUI's `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn explorer_is_given_paths_without_the_verbatim_prefix() {
        let explorer = |path: &str| explorer_path(Path::new(path));
        assert_eq!(explorer(r"\\?\C:\笔记\a b.md"), r"C:\笔记\a b.md");
        assert_eq!(
            explorer(r"\\?\UNC\server\share\a.md"),
            r"\\server\share\a.md"
        );
        assert_eq!(explorer(r"C:\a.md"), r"C:\a.md");
    }
}
