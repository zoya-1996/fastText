//! What the app remembers between launches.

use std::{cell::RefCell, collections::BTreeMap, path::PathBuf};

use serde::{Deserialize, Serialize};

use crate::{ai, feishu};

thread_local! {
    // Settings are read and written on the main thread only. Per thread, so
    // that tests running side by side each keep their own.
    static SETTINGS_FILE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Keeps settings in `path` from now on instead of the user's own file.
/// Tests and the snapshot tool call this first, on the thread their window
/// lives on, so they neither read nor overwrite real preferences.
pub fn use_file(path: PathBuf) {
    SETTINGS_FILE.with(|file| *file.borrow_mut() = Some(path));
}

/// How the active document is shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewMode {
    /// Rendered, with the block under the caret open as source.
    #[default]
    Live,
    /// The Markdown source alone.
    Editor,
    /// The source beside its preview.
    Split,
    /// The preview alone, read-only.
    Preview,
}

/// What the sidebar shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SidebarTab {
    #[default]
    Files,
    /// The documents that are open, wherever they are from.
    OpenDocuments,
    Outline,
    Search,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    /// Follow the system's light or dark setting.
    #[default]
    System,
    Light,
    Dark,
}

/// How the block being edited is set off from the rest of the page, where
/// the user has not given it a color of their own: what the panel behind it
/// looks like, or that there is none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockStyle {
    /// A soft rainbow along the panel.
    #[default]
    Rainbow,
    /// A sky with stars: at night in the dark theme, at dusk in the light.
    Starry,
    /// A plain surface a shade off the page.
    Plain,
    /// No panel and no mark: the caret alone says where the writing is.
    Off,
}

/// How wide the page of a document may grow.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PageWidth {
    Narrow,
    /// About 45 Chinese characters to a line at the default size.
    #[default]
    Medium,
    Wide,
    /// As wide as its pane.
    Full,
}

/// The family the text of a document is set in: what is read and written,
/// not the window around it, and not code, which keeps its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BodyFont {
    /// The family of the window.
    #[default]
    Default,
    /// A family with serifs, as books are set in: Songti or what the
    /// system has in its place.
    Serif,
    /// The family named in [`Settings::body_font_family`].
    Custom,
}

/// How far apart the lines of a document are set, and its paragraphs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineSpacing {
    Compact,
    #[default]
    Regular,
    Loose,
}

/// The folder beside a document its pictures are kept in, unless the user
/// names another.
pub const DEFAULT_IMAGE_FOLDER_NAME: &str = "assets";

/// What is done with a picture put into a document.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImagePlacement {
    /// Nothing: the document points at the picture where it is.
    Keep,
    /// A copy is kept in a folder beside the document.
    #[default]
    BesideDocument,
    /// A copy is kept in one folder, whatever the document.
    Folder,
    /// It is handed to a command that puts it online.
    Upload,
}

/// What the files of a folder are listed by in the sidebar. Its folders
/// come before its files whichever it is, and are listed by name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileSort {
    #[default]
    Name,
    /// When each was last written to.
    Modified,
    /// When each was made; where the system does not say, when it was last
    /// written to.
    Created,
}

/// How the lines of a file end when a document is written to it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineEndings {
    /// As they did when the file was read.
    #[default]
    Keep,
    /// With a line feed alone, whatever the file had.
    Lf,
}

/// The version settings are written with. A file from before a version
/// lacks what that version introduced; see [`Settings::migrated`].
const SETTINGS_VERSION: u32 = 5;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Zero in a file written before versions were kept.
    #[serde(default)]
    pub version: u32,
    pub appearance: Appearance,
    pub view_mode: ViewMode,
    pub sidebar_visible: bool,
    pub sidebar_tab: SidebarTab,
    /// The folder shown in the sidebar: the one of [`Self::folders`] whose
    /// files are listed.
    pub folder: Option<PathBuf>,
    /// The folders open in the sidebar, in the order they were opened. A
    /// file written before there could be several has none, and the one
    /// folder it names is all there is.
    pub folders: Vec<PathBuf>,
    pub editor_font_size: f32,
    pub preview_font_size: f32,
    pub line_numbers: bool,
    /// How wide the page of a document may grow.
    pub page_width: PageWidth,
    /// The family the text of a document is set in.
    pub body_font: BodyFont,
    /// The family chosen by name, for [`BodyFont::Custom`]. Kept while
    /// another is in use, so that going back to it does not ask again.
    pub body_font_family: String,
    /// How far apart lines and paragraphs are set.
    pub line_spacing: LineSpacing,
    /// Whether what can be done with a selection is offered in a bar over
    /// it: bold, an underline, a highlight and the rest. Off as the app
    /// comes: all of it is in the right-click menu.
    pub selection_toolbar: bool,
    /// Whether the folder shown when the app was last used is shown again
    /// when it starts.
    pub restore_folder: bool,
    /// A folder the app starts with whatever was shown last, if the user
    /// named one.
    pub startup_folder: Option<PathBuf>,
    /// What the files of the folder are listed by, and whether from the
    /// other end: the last name first, or the newest.
    pub file_sort: FileSort,
    pub file_sort_reversed: bool,
    /// Whether the documents open when the app was last used are opened
    /// again when it starts, with what was not saved in them.
    pub restore_documents: bool,
    /// Whether a document that has a file is written to it by itself, a
    /// little after it was last changed.
    pub auto_save: bool,
    /// How the lines of a file end when a document is written to it.
    pub line_endings: LineEndings,
    /// Whether a document without unsaved changes takes what its file holds
    /// when something else wrote the file. One with changes is always asked
    /// about.
    pub reload_changed_files: bool,
    /// Whether the preview fetches `http(s)` images.
    pub remote_images: bool,
    /// What is done with a picture put into a document.
    pub image_placement: ImagePlacement,
    /// The folder beside a document its pictures are copied to.
    pub image_folder_name: String,
    /// The one folder pictures are copied to for all documents; `None` for
    /// the usual one, see [`crate::pictures::default_folder`].
    pub image_folder: Option<PathBuf>,
    /// The command that puts a picture online, run with its path after it.
    pub image_upload_command: String,
    /// How the block being edited in the live view is set off.
    pub editing_style: BlockStyle,
    /// A color of the user's own for that block, as `#RRGGBB` or
    /// `#RRGGBBAA`, which then takes the place of the style.
    pub editing_background: Option<String>,
    /// The picture chosen as the background of documents: the copy kept
    /// beside this file, see [`crate::backdrop`].
    pub editing_background_image: Option<PathBuf>,
    /// How strongly that picture shows through the page's color, from 0
    /// (not at all) to 1 (as it is).
    pub background_image_strength: f32,
    /// Whether the startup animation plays when the app starts: only where
    /// the user turned it on (off by default since 2026-12-15, the user's
    /// call: the app opens straight onto the document).
    pub startup_animation: bool,
    /// How long it plays, in seconds.
    pub startup_animation_seconds: f32,
    /// A picture of the user's own to play instead of the sky: the copy
    /// kept beside this file, as the wallpaper's is.
    pub startup_animation_image: Option<PathBuf>,
    /// The keys the user gave commands, by what [`crate::actions::COMMANDS`]
    /// calls them; a command given none has an empty one. Commands not in
    /// here have the key they come with.
    pub keys: BTreeMap<String, String>,
    /// The service that is asked about a document, if the user set one up.
    /// Its key is not here; see [`crate::keys::KeyStore`].
    pub ai: ai::Config,
    /// Whether what the assistant can do with a selection is offered in a
    /// bar beside it, once there is a service to ask. Off as the app
    /// comes: it is in the right-click menu.
    pub assistant_on_selection: bool,
    /// The user's Feishu, if they connected it: the app they registered
    /// there and where pushed documents go. Its secret and the tokens are
    /// not here; see [`crate::keys::KeyStore`].
    pub feishu: feishu::Config,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            appearance: Appearance::System,
            view_mode: ViewMode::Live,
            sidebar_visible: true,
            sidebar_tab: SidebarTab::Outline,
            folder: None,
            folders: Vec::new(),
            editor_font_size: 14.,
            preview_font_size: 16.,
            line_numbers: false,
            page_width: PageWidth::default(),
            body_font: BodyFont::default(),
            body_font_family: String::new(),
            line_spacing: LineSpacing::default(),
            selection_toolbar: false,
            restore_folder: true,
            startup_folder: None,
            file_sort: FileSort::Name,
            file_sort_reversed: false,
            restore_documents: true,
            auto_save: false,
            line_endings: LineEndings::default(),
            reload_changed_files: true,
            remote_images: true,
            image_placement: ImagePlacement::default(),
            image_folder_name: DEFAULT_IMAGE_FOLDER_NAME.to_string(),
            image_folder: None,
            image_upload_command: String::new(),
            editing_style: BlockStyle::default(),
            editing_background: None,
            editing_background_image: None,
            background_image_strength: 0.3,
            startup_animation: false,
            startup_animation_seconds: 4.,
            startup_animation_image: None,
            keys: BTreeMap::new(),
            ai: ai::Config::default(),
            assistant_on_selection: false,
            feishu: feishu::Config::default(),
        }
    }
}

impl Settings {
    /// Reads the settings file. A missing or unreadable file means defaults;
    /// the file is a few hundred bytes, so this is cheap enough to do inline.
    pub fn load() -> Self {
        Self::path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|json| serde_json::from_str::<Self>(&json).ok())
            .map(Self::migrated)
            .unwrap_or_default()
    }

    /// Brings settings written by an older version up to this one.
    fn migrated(mut self) -> Self {
        if self.version < 1 {
            // The live view came with version 1 and is where the app opens.
            // A view remembered from before was not chosen over it.
            self.view_mode = ViewMode::Live;
        }
        if self.version < 4 {
            // What is done to a selection moved into the right-click menu
            // with version 4: a document is mostly read, and a bar coming
            // up over every selection is in the way of that. The bars are
            // there to be switched on, and are off until someone does.
            self.selection_toolbar = false;
            self.assistant_on_selection = false;
        }
        if self.version < 5 {
            // The startup animation was on in every file before version 5,
            // for want of saying otherwise. Since then the app opens
            // straight onto the document; the animation is there to be
            // switched on, and is off until someone does.
            self.startup_animation = false;
        }
        self.version = SETTINGS_VERSION;
        self
    }

    /// Writes the settings file. Failing to remember a preference is not
    /// worth interrupting the user for, so errors are dropped.
    pub fn save(&self) {
        let Some(path) = Self::path() else {
            return;
        };
        if let Some(directory) = path.parent() {
            _ = std::fs::create_dir_all(directory);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            _ = std::fs::write(path, json);
        }
    }

    /// The directory the settings file is in, where the app keeps what
    /// belongs with its settings.
    pub fn directory() -> Option<PathBuf> {
        Self::path()?
            .parent()
            .map(|directory| directory.to_path_buf())
    }

    fn path() -> Option<PathBuf> {
        if let Some(path) = SETTINGS_FILE.with(|file| file.borrow().clone()) {
            return Some(path);
        }
        let home = std::env::home_dir()?;
        Some(home.join("Library/Application Support/fastText/settings.json"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_and_missing_fields_fall_back_to_defaults() {
        let settings: Settings =
            serde_json::from_str(r#"{"view_mode":"Preview","from_a_newer_version":1}"#).unwrap();
        assert_eq!(settings.view_mode, ViewMode::Preview);
        assert_eq!(settings.preview_font_size, 16.);
        assert_eq!(settings.appearance, Appearance::System);
        // No service is set up until the user sets one up.
        assert!(!settings.ai.is_complete());
    }

    #[test]
    fn nothing_floats_over_a_selection_unless_the_user_asks_for_it() {
        let settings = Settings::default();
        assert!(!settings.selection_toolbar && !settings.assistant_on_selection);
        // They were on in every file before version 4, for want of saying
        // otherwise; that was not a choice, and is not kept.
        let before: Settings = serde_json::from_str(
            r#"{"version":3,"selection_toolbar":true,"assistant_on_selection":true}"#,
        )
        .unwrap();
        let migrated = before.migrated();
        assert!(!migrated.selection_toolbar && !migrated.assistant_on_selection);
        // Switched on in this version, they stay on.
        let json = serde_json::to_string(&Settings {
            selection_toolbar: true,
            assistant_on_selection: true,
            ..migrated
        })
        .unwrap();
        let chosen = serde_json::from_str::<Settings>(&json).unwrap().migrated();
        assert!(chosen.selection_toolbar && chosen.assistant_on_selection);
    }

    #[test]
    fn the_startup_animation_plays_only_where_the_user_turned_it_on() {
        assert!(!Settings::default().startup_animation);
        // It was on in every file before version 5, for want of saying
        // otherwise; that was not a choice, and is not kept.
        let before: Settings =
            serde_json::from_str(r#"{"version":4,"startup_animation":true}"#).unwrap();
        let migrated = before.migrated();
        assert!(!migrated.startup_animation);
        // Switched on in this version, it stays on.
        let json = serde_json::to_string(&Settings {
            startup_animation: true,
            ..migrated
        })
        .unwrap();
        let chosen = serde_json::from_str::<Settings>(&json).unwrap().migrated();
        assert!(chosen.startup_animation);
    }

    #[test]
    fn a_file_that_asks_for_two_presses_to_open_text_is_still_read() {
        // That was a setting once. A file that has it loads as any other,
        // and a press puts the caret into text whatever it says.
        let old: Settings =
            serde_json::from_str(r#"{"version":3,"edit_on_double_click":true}"#).unwrap();
        let migrated = old.migrated();
        assert_eq!(migrated.version, SETTINGS_VERSION);
        assert!(
            !serde_json::to_string(&migrated)
                .unwrap()
                .contains("edit_on_double_click")
        );
    }

    #[test]
    fn settings_from_before_the_live_view_open_in_it_once() {
        let old: Settings = serde_json::from_str(r#"{"view_mode":"Split"}"#).unwrap();
        assert_eq!(old.version, 0);
        let migrated = old.migrated();
        assert_eq!(migrated.view_mode, ViewMode::Live);
        assert_eq!(migrated.version, SETTINGS_VERSION);

        // Once written by this version, the choice is the user's.
        let json = serde_json::to_string(&Settings {
            view_mode: ViewMode::Split,
            ..migrated
        })
        .unwrap();
        let chosen = serde_json::from_str::<Settings>(&json).unwrap().migrated();
        assert_eq!(chosen.view_mode, ViewMode::Split);
    }

    #[test]
    fn settings_survive_a_round_trip() {
        let settings = Settings {
            appearance: Appearance::Dark,
            folder: Some(PathBuf::from("/tmp/笔记")),
            line_numbers: true,
            ai: ai::Config {
                provider: "custom".into(),
                protocol: ai::Protocol::Anthropic,
                base_url: "https://relay.example.com".into(),
                model: "claude-opus-5-5".into(),
            },
            feishu: feishu::Config {
                app_id: "cli_a1b2".into(),
                folder: "https://example.feishu.cn/drive/folder/fldr1".into(),
                wiki: true,
            },
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);
    }
}
