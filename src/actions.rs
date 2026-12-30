//! Commands of the app and their keyboard shortcuts.

use gpui_kit::component::input::{
    Copy, Cut, EditorState, Paste, Redo, Replace, Search, SelectAll, Undo,
};
use std::{collections::BTreeMap, rc::Rc};

use gpui_kit::assets::IconName;
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{
    Action, App, Entity, KeyBinding, KeyBindingContextPredicate, Keystroke, NoAction, Window,
    actions,
};

actions!(
    fasttext,
    [
        // File
        NewDocument,
        OpenFile,
        OpenFolder,
        CloseFolder,
        Save,
        SaveAs,
        CloseDocument,
        RevealInFinder,
        OpenLinkedFile,
        RevealLinkedFile,
        Quit,
        About,
        // View
        ShowLive,
        ShowEditor,
        ShowSplit,
        ShowPreview,
        ToggleEditorPreview,
        ToggleSource,
        ToggleSidebar,
        ShowListOfFiles,
        ShowFiles,
        ShowOutline,
        SearchFolder,
        ToggleLineNumbers,
        ToggleSettings,
        ChooseEditingBackground,
        ChooseEditingImage,
        ResetEditingBackground,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        FollowSystemAppearance,
        UseLightAppearance,
        UseDarkAppearance,
        ToggleAppearance,
        NextDocument,
        PreviousDocument,
        // Format
        Bold,
        Italic,
        Strikethrough,
        ToggleUnderline,
        Highlight,
        HighlightGreen,
        HighlightBlue,
        HighlightPurple,
        HighlightOrange,
        HighlightRed,
        HighlightGray,
        ClearHighlight,
        InlineCode,
        InsertLink,
        InsertImage,
        InsertImageFile,
        Heading1,
        Heading2,
        Heading3,
        Heading4,
        Heading5,
        Heading6,
        Quote,
        BulletList,
        OrderedList,
        TaskList,
        CodeBlock,
        Table,
        HorizontalRule,
        // Table being edited in the live view
        InsertRowAbove,
        InsertRowBelow,
        InsertColumnLeft,
        InsertColumnRight,
        DeleteRow,
        DeleteColumn,
        DeleteTable,
        AlignColumnLeft,
        AlignColumnCenter,
        AlignColumnRight,
        // The assistant
        ToggleAssistant,
        AskAssistant,
        ExplainWithAssistant,
        SummarizeWithAssistant,
        TranslateWithAssistant,
        OpenAssistantSettings,
        // Feishu
        PushToFeishu,
        PullFromFeishu,
        OpenFromFeishuLink,
        OpenFeishuSettings,
        // Editing
        SelectParagraph,
        // Help
        OpenSyntaxGuide,
    ]
);

/// Which of the open documents a command closes, counted from the one it is
/// about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closing {
    /// The one the command is about.
    This,
    /// Every one but it.
    Others,
    /// The ones whose tabs are to the right of its tab.
    ToTheRight,
    /// The ones with nothing in them that is not saved.
    Saved,
    /// Every one.
    All,
}

impl Closing {
    /// What the menu of a tab calls it.
    pub fn name(self) -> &'static str {
        match self {
            Closing::This => "关闭",
            Closing::Others => "关闭其他",
            Closing::ToTheRight => "关闭右侧",
            Closing::Saved => "关闭已保存",
            Closing::All => "全部关闭",
        }
    }
}

/// Closes several of the open documents at once; see [`Closing`]. Those
/// with changes that are not saved are asked about one by one, and the
/// first the user means to keep stops the rest from closing too.
///
/// `about` is the document the command counts from: the one whose tab the
/// menu was opened on, by the ID of its entity, or with `None` the one
/// showing.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = fasttext, no_json)]
pub struct CloseDocuments {
    pub which: Closing,
    pub about: Option<u64>,
}

impl CloseDocuments {
    /// The command as the menu bar and a key give it: about the document
    /// showing.
    pub const fn of(which: Closing) -> Self {
        Self { which, about: None }
    }
}

/// Gives the file of an open document a new name, asked for where its name
/// is shown: on its tab, or with `in_list` on its row in the sidebar's list
/// of open documents. A document never saved is saved instead, which is how
/// it gets a name.
///
/// `about` is the document, by the ID of its entity, or with `None` the
/// one showing.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = fasttext, no_json)]
pub struct RenameDocument {
    pub about: Option<u64>,
    pub in_list: bool,
}

impl RenameDocument {
    /// The command as the menu bar and a key give it: the document showing.
    pub const ACTIVE: Self = Self {
        about: None,
        in_list: false,
    };
}

/// Makes a Markdown file in the folder of the sidebar, after asking its name
/// there, and opens it.
///
/// `within` is the folder to make it in: the one a right click was on, or
/// with `None`, as a key or the menu bar gives it, the folder of the
/// document showing, if that is in the sidebar's folder, or else the top of
/// it.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = fasttext, no_json)]
pub struct NewFile {
    pub within: Option<std::path::PathBuf>,
}

/// Makes a folder in the folder of the sidebar, after asking its name
/// there; `within` as for [`NewFile`].
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = fasttext, no_json)]
pub struct NewFolder {
    pub within: Option<std::path::PathBuf>,
}

impl NewFile {
    /// Where the document showing is, as a key and the menu bar ask.
    pub const HERE: Self = Self { within: None };
}

impl NewFolder {
    /// Where the document showing is, as a key and the menu bar ask.
    pub const HERE: Self = Self { within: None };
}

/// Shows a file or folder of the sidebar's folder in the system's file
/// manager.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = fasttext, no_json)]
pub struct RevealPath {
    pub path: std::path::PathBuf,
}

/// The key context of the workspace, which scopes its shortcuts.
pub const WORKSPACE_CONTEXT: &str = "Workspace";

/// The key context of the live view.
pub const LIVE_CONTEXT: &str = "LiveEditor";

/// The key context of the sidebar's list of open documents, while a row of
/// it was the last thing clicked.
pub const OPEN_LIST_CONTEXT: &str = "OpenDocumentList";

/// The key context of gpui-kit's text inputs and editors.
const INPUT_CONTEXT: &str = "Input";

/// A shortcut on the key each system has its shortcuts on: Command on a Mac,
/// Control everywhere else.
#[cfg(target_os = "macos")]
macro_rules! secondary {
    ($keys:literal) => {
        concat!("cmd-", $keys)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! secondary {
    ($keys:literal) => {
        concat!("ctrl-", $keys)
    };
}

/// A command whose key the user can change in the settings.
pub struct Command {
    /// What the settings remember it by.
    pub id: &'static str,
    /// What it is called where the commands are listed.
    pub name: &'static str,
    /// Which of the lists it is in.
    pub group: &'static str,
    /// The key it has as the app comes, on this system; empty for none.
    pub key: &'static str,
    context: Option<&'static str>,
    action: fn() -> Box<dyn Action>,
}

macro_rules! command {
    ($id:literal, $name:expr, $group:literal, $key:expr, $context:expr, $action:expr) => {
        Command {
            id: $id,
            name: $name,
            group: $group,
            key: $key,
            context: $context,
            action: || Box::new($action),
        }
    };
}

const WORKSPACE: Option<&str> = Some(WORKSPACE_CONTEXT);

/// The names of the lists the commands are in, in the order they are shown.
pub const COMMAND_GROUPS: [&str; 4] = ["文件", "视图", "格式", "AI"];

/// Every command whose key can be changed, in the order they are listed.
#[rustfmt::skip]
pub const COMMANDS: &[Command] = &[
    command!("new", "新建", "文件", secondary!("n"), None, NewDocument),
    command!("open", "打开…", "文件", secondary!("o"), None, OpenFile),
    command!("open-folder", "打开文件夹…", "文件", secondary!("shift-o"), None, OpenFolder),
    command!("close-folder", "关闭文件夹", "文件", "", WORKSPACE, CloseFolder),
    command!("new-file", "在文件夹里新建文件", "文件", secondary!("alt-n"), WORKSPACE, NewFile::HERE),
    command!("new-folder", "新建文件夹", "文件", secondary!("shift-n"), WORKSPACE, NewFolder::HERE),
    command!("save", "保存", "文件", secondary!("s"), WORKSPACE, Save),
    command!("save-as", "另存为…", "文件", secondary!("shift-s"), WORKSPACE, SaveAs),
    command!("rename", "重命名…", "文件", "f2", WORKSPACE, RenameDocument::ACTIVE),
    command!("reveal", REVEAL_LABEL, "文件", secondary!("alt-r"), WORKSPACE, RevealInFinder),
    command!("close", "关闭标签页", "文件", secondary!("w"), WORKSPACE, CloseDocument),
    command!("close-others", "关闭其他标签页", "文件", "", WORKSPACE, CloseDocuments::of(Closing::Others)),
    command!("close-saved", "关闭已保存的标签页", "文件", "", WORKSPACE, CloseDocuments::of(Closing::Saved)),
    command!("close-all", "关闭全部标签页", "文件", "", WORKSPACE, CloseDocuments::of(Closing::All)),
    command!("next-document", "下一个标签页", "文件", "ctrl-tab", WORKSPACE, NextDocument),
    command!("previous-document", "上一个标签页", "文件", "ctrl-shift-tab", WORKSPACE, PreviousDocument),
    command!("push-to-feishu", "推送到飞书", "文件", "", WORKSPACE, PushToFeishu),
    command!("pull-from-feishu", "从飞书拉回改动", "文件", "", WORKSPACE, PullFromFeishu),
    command!("open-from-feishu-link", "从飞书链接打开…", "文件", "", WORKSPACE, OpenFromFeishuLink),
    command!("settings", "设置", "文件", secondary!(","), WORKSPACE, ToggleSettings),
    command!("select-paragraph", "选中这一段", "编辑", secondary!("l"), WORKSPACE, SelectParagraph),
    command!("live", "即时渲染", "视图", secondary!("alt-1"), WORKSPACE, ShowLive),
    command!("editor", "源码", "视图", secondary!("alt-2"), WORKSPACE, ShowEditor),
    command!("split", "源码与预览", "视图", secondary!("alt-3"), WORKSPACE, ShowSplit),
    command!("preview", "仅预览", "视图", secondary!("alt-4"), WORKSPACE, ShowPreview),
    command!("toggle-preview", "在源码和预览之间切换", "视图", secondary!("e"), WORKSPACE, ToggleEditorPreview),
    command!("toggle-source", "在即时渲染和源码之间切换", "视图", secondary!("/"), WORKSPACE, ToggleSource),
    command!("sidebar", "显示或隐藏侧边栏", "视图", secondary!("\\"), WORKSPACE, ToggleSidebar),
    command!("list-of-files", "侧边栏：文件", "视图", secondary!("shift-r"), WORKSPACE, ShowListOfFiles),
    command!("files", "侧边栏：文件夹", "视图", secondary!("shift-e"), WORKSPACE, ShowFiles),
    command!("outline", "侧边栏：大纲", "视图", secondary!("shift-l"), WORKSPACE, ShowOutline),
    command!("line-numbers", "源码的行号", "视图", "", WORKSPACE, ToggleLineNumbers),
    command!("zoom-in", "放大", "视图", secondary!("="), WORKSPACE, ZoomIn),
    command!("zoom-out", "缩小", "视图", secondary!("-"), WORKSPACE, ZoomOut),
    command!("zoom-reset", "恢复默认字号", "视图", secondary!("0"), WORKSPACE, ZoomReset),
    command!("appearance", "切换浅色和深色", "视图", secondary!("shift-d"), None, ToggleAppearance),
    command!("bold", "粗体", "格式", secondary!("b"), WORKSPACE, Bold),
    command!("italic", "斜体", "格式", secondary!("i"), WORKSPACE, Italic),
    command!("strikethrough", "删除线", "格式", secondary!("shift-x"), WORKSPACE, Strikethrough),
    command!("underline", "下划线", "格式", secondary!("u"), WORKSPACE, ToggleUnderline),
    command!("highlight", "高亮", "格式", secondary!("shift-h"), WORKSPACE, Highlight),
    command!("clear-highlight", "去掉高亮", "格式", "", WORKSPACE, ClearHighlight),
    command!("inline-code", "行内代码", "格式", "ctrl-`", WORKSPACE, InlineCode),
    command!("link", "链接", "格式", secondary!("k"), WORKSPACE, InsertLink),
    command!("image", "图片", "格式", secondary!("shift-i"), WORKSPACE, InsertImage),
    command!("image-file", "从文件插入图片…", "格式", secondary!("alt-i"), WORKSPACE, InsertImageFile),
    command!("heading-1", "一级标题", "格式", secondary!("1"), WORKSPACE, Heading1),
    command!("heading-2", "二级标题", "格式", secondary!("2"), WORKSPACE, Heading2),
    command!("heading-3", "三级标题", "格式", secondary!("3"), WORKSPACE, Heading3),
    command!("heading-4", "四级标题", "格式", secondary!("4"), WORKSPACE, Heading4),
    command!("heading-5", "五级标题", "格式", secondary!("5"), WORKSPACE, Heading5),
    command!("heading-6", "六级标题", "格式", secondary!("6"), WORKSPACE, Heading6),
    command!("quote", "引用", "格式", secondary!("alt-q"), WORKSPACE, Quote),
    command!("bullet-list", "无序列表", "格式", secondary!("alt-u"), WORKSPACE, BulletList),
    command!("ordered-list", "有序列表", "格式", secondary!("alt-o"), WORKSPACE, OrderedList),
    command!("task-list", "任务列表", "格式", secondary!("alt-x"), WORKSPACE, TaskList),
    command!("code-block", "代码块", "格式", secondary!("alt-c"), WORKSPACE, CodeBlock),
    command!("table", "表格", "格式", secondary!("alt-t"), WORKSPACE, Table),
    command!("rule", "分隔线", "格式", secondary!("alt--"), WORKSPACE, HorizontalRule),
    command!("assistant", "显示或隐藏 AI 面板", "AI", secondary!("j"), WORKSPACE, ToggleAssistant),
    command!("ask", "提问…", "AI", "", WORKSPACE, AskAssistant),
    command!("explain", "解释", "AI", "", WORKSPACE, ExplainWithAssistant),
    command!("summarize", "总结", "AI", "", WORKSPACE, SummarizeWithAssistant),
    command!("translate", "翻译", "AI", "", WORKSPACE, TranslateWithAssistant),
];

/// Keys that stay what they are: the editor's own for the clipboard, undoing
/// and finding, and the ones bound below that have no place in the list. A
/// command given one of them would lose to the editor wherever the caret
/// is in one, or take a key the user knows from everywhere else.
#[rustfmt::skip]
const KEPT_KEYS: [&str; 14] = [
    secondary!("c"), secondary!("v"), secondary!("x"), secondary!("a"),
    secondary!("z"), secondary!("shift-z"), secondary!("f"), secondary!("q"),
    secondary!("shift-f"), secondary!("alt-f"), secondary!("+"),
    secondary!("shift-]"), secondary!("shift-["), secondary!("shift-v"),
];

/// The command the settings call `id`.
pub fn command(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.id == id)
}

/// The same key, whichever way it was written down.
fn same_key(one: &str, other: &str, cx: &App) -> bool {
    let os = cx.platform_info().os;
    match (
        Keystroke::parse_with_os(one, os),
        Keystroke::parse_with_os(other, os),
    ) {
        (Ok(one), Ok(other)) => one.modifiers == other.modifiers && one.key == other.key,
        _ => false,
    }
}

/// The key `command` has: the user's own where they gave it one, which may
/// be none at all, and otherwise the one it comes with.
pub fn key_of<'a>(command: &'a Command, own: &'a BTreeMap<String, String>) -> &'a str {
    own.get(command.id).map_or(command.key, String::as_str)
}

/// Why `key` cannot be the key of `command`, if it cannot: it is one the
/// editor keeps, or another command has it.
pub fn trouble_with(
    key: &str,
    command: &Command,
    own: &BTreeMap<String, String>,
    cx: &App,
) -> Option<String> {
    if KEPT_KEYS.iter().any(|kept| same_key(kept, key, cx)) {
        return Some("这个键是编辑器自己用的，换一个".into());
    }
    COMMANDS
        .iter()
        .filter(|other| other.id != command.id)
        .find(|other| {
            let theirs = key_of(other, own);
            !theirs.is_empty() && same_key(theirs, key, cx)
        })
        .map(|other| format!("已经是“{}”的快捷键", other.name.trim_end_matches('…')))
}

fn binding(
    key: &str,
    action: Box<dyn Action>,
    context: Option<&str>,
    cx: &App,
) -> Option<KeyBinding> {
    let context = context
        .and_then(|context| KeyBindingContextPredicate::parse(context).ok())
        .map(Rc::new);
    KeyBinding::load(key, action, context, false, None, cx).ok()
}

/// Moves `command` from the key `from` to the key `to`; either may be
/// empty, for no key.
///
/// Bindings are only ever added: the key left is bound to nothing, which
/// takes it from the command, and a binding added later counts over that
/// one should the key come back.
pub fn rebind(command: &Command, from: &str, to: &str, cx: &mut App) {
    let mut bindings = Vec::new();
    if !from.is_empty() {
        bindings.extend(binding(from, Box::new(NoAction), command.context, cx));
    }
    if !to.is_empty() {
        bindings.extend(binding(to, (command.action)(), command.context, cx));
    }
    cx.bind_keys(bindings);
}

pub fn bind_keys(cx: &mut App) {
    let defaults: Vec<_> = COMMANDS
        .iter()
        .filter(|command| !command.key.is_empty())
        .filter_map(|command| binding(command.key, (command.action)(), command.context, cx))
        .collect();
    cx.bind_keys(defaults);
    // What has no place in the list of commands: quitting, the editor's
    // own commands where there is no editor to have them, and second keys.
    cx.bind_keys([
        KeyBinding::new(secondary!("q"), Quit, None),
        // With no block open there is no editor to bind these.
        KeyBinding::new(secondary!("z"), Undo, Some(LIVE_CONTEXT)),
        // With no block open, as with all of the document selected, the
        // view itself has the keys an editor would.
        KeyBinding::new(secondary!("a"), SelectAll, Some(LIVE_CONTEXT)),
        KeyBinding::new(secondary!("c"), Copy, Some(LIVE_CONTEXT)),
        KeyBinding::new(secondary!("x"), Cut, Some(LIVE_CONTEXT)),
        KeyBinding::new(secondary!("shift-z"), Redo, Some(LIVE_CONTEXT)),
        KeyBinding::new(secondary!("f"), Search, Some(LIVE_CONTEXT)),
        KeyBinding::new(secondary!("alt-f"), Replace, Some(LIVE_CONTEXT)),
        // ⇧⌘F searches the folder, as it searches the project in other
        // editors. gpui-kit's inputs have it for "find and replace"; with
        // the caret in one, their binding would win, so it is replaced
        // there, and replacing moves to ⌥⌘F, where macOS's own apps have it.
        KeyBinding::new(secondary!("shift-f"), SearchFolder, WORKSPACE),
        KeyBinding::new(secondary!("shift-f"), SearchFolder, Some(INPUT_CONTEXT)),
        KeyBinding::new(secondary!("alt-f"), Replace, Some(INPUT_CONTEXT)),
        KeyBinding::new(secondary!("+"), ZoomIn, WORKSPACE),
        KeyBinding::new(secondary!("shift-]"), NextDocument, WORKSPACE),
        KeyBinding::new(secondary!("shift-["), PreviousDocument, WORKSPACE),
    ]);
    // In the list of open documents Return renames the one chosen, as it
    // does in the Finder. Elsewhere Return opens, and F2 renames.
    #[cfg(target_os = "macos")]
    cx.bind_keys([KeyBinding::new(
        "enter",
        RenameDocument {
            about: None,
            in_list: true,
        },
        Some(OPEN_LIST_CONTEXT),
    )]);
    // The keys the user gave commands, over the ones they come with.
    let own = crate::settings::Settings::load().keys;
    for (id, key) in &own {
        if let Some(command) = command(id) {
            rebind(command, command.key, key, cx);
        }
    }
}

/// The highlight colors as a menu names them, in the order of
/// `workspace::HIGHLIGHTS`, each behind a dot of its color. The system tints
/// the picture of a menu item to the color of its text, so a picture cannot
/// show a color; a character that is a colored dot can.
pub const HIGHLIGHT_NAMES: [&str; 7] = [
    "🟡  黄色",
    "🟢  绿色",
    "🔵  蓝色",
    "🟣  紫色",
    "🟠  橙色",
    "🔴  红色",
    // No dot is gray; the black one is the nearest, and the white one is
    // what taking a highlight away has.
    "⚫  灰色",
];

/// What a menu calls taking a highlight away, in line with the colors.
pub const CLEAR_HIGHLIGHT_NAME: &str = "⚪  去掉高亮";

/// What showing a file where the system keeps files is called.
#[cfg(target_os = "macos")]
const REVEAL_LABEL: &str = "在访达中显示";
#[cfg(not(target_os = "macos"))]
const REVEAL_LABEL: &str = "在文件夹中显示";

/// `name` with room after it, to make the menu it is in wider.
///
/// A system menu is as wide as its longest name, and with names of two
/// characters that is 89 points on macOS: a sliver to aim at. The kit's
/// menu takes no least width, but the system counts the space after a name
/// as part of it: 13 points for each wide space, measured with AppKit. So
/// the room is given to one name of each menu, the longest, and the menu
/// follows.
fn with_room(name: &str, spaces: usize) -> String {
    format!("{name}{}", "\u{2003}".repeat(spaces))
}

/// The menu a right click on a tab brings up, or on a document in the
/// sidebar's list of the open ones: the ways to close `offered`, each with
/// whether there is anything for it to close. `about` is the document the
/// menu was opened on; with `None` it is about the one showing.
pub fn closing_menu(
    about: Option<u64>,
    offered: &[(Closing, bool)],
    own: Option<DocumentItems>,
) -> NativeMenu {
    let mut menu = NativeMenu::new();
    // On a document's own tab or row: a new name for it, and its file in
    // the file manager.
    if let Some(DocumentItems { rename, reveal }) = own {
        menu = menu.menu("重命名…", rename);
        if let Some(reveal) = reveal {
            menu = menu.menu(REVEAL_LABEL, reveal);
        }
        menu = menu.separator();
    }
    for (ix, (which, enabled)) in offered.iter().copied().enumerate() {
        // The ones that go by the tab apart from the ones that go by what
        // is saved.
        if ix > 0 && which == Closing::Saved {
            menu = menu.separator();
        }
        let name = match which {
            // About 170 points, by the longest name; see `with_room`.
            Closing::Saved => with_room(which.name(), 6),
            _ => which.name().to_string(),
        };
        menu = menu.menu_with_disabled(name, !enabled, Box::new(CloseDocuments { which, about }));
    }
    menu
}

/// What the menu of one document offers besides closing: the commands
/// that rename it and, if it has a file, show the file. For the document
/// showing they are the ones its keys give, so the menu shows those keys.
pub struct DocumentItems {
    pub rename: Box<dyn Action>,
    pub reveal: Option<Box<dyn Action>>,
}

/// The menu a right click in the sidebar's folder brings up: a new file or
/// folder in `within`, and `shown`, the file or folder clicked, in the
/// system's file manager.
pub fn folder_menu(within: &std::path::Path, shown: &std::path::Path) -> NativeMenu {
    let within = Some(within.to_path_buf());
    NativeMenu::new()
        .menu(
            "新建文件",
            Box::new(NewFile {
                within: within.clone(),
            }),
        )
        .menu("新建文件夹", Box::new(NewFolder { within }))
        .separator()
        // About 170 points, by the longest name; see `with_room`.
        .menu(
            with_room(REVEAL_LABEL, 5),
            Box::new(RevealPath {
                path: shown.to_path_buf(),
            }),
        )
}

/// The menu a right click on an editor brings up: what the kit's own offers,
/// and under it what the assistant can be asked to do with the text.
///
/// The assistant's entries say what they would act on, the selection or,
/// with nothing selected, the whole document.
pub fn editor_context_menu(
    editor: &Entity<EditorState>,
) -> impl Fn(NativeMenu, &mut Window, &mut App) -> NativeMenu + 'static {
    let editor = editor.downgrade();
    move |menu, _, cx| {
        let has_selection = editor
            .upgrade()
            .is_some_and(|editor| !editor.read(cx).selected_range().is_empty());
        let about = if has_selection {
            "所选文字"
        } else {
            "全文"
        };
        // The file a link or a picture under the pointer leads to, if it
        // leads to one: the right click put the caret there.
        let leads_to_a_file = editor.upgrade().is_some_and(|editor| {
            let editor = editor.read(cx);
            crate::markdown::link_target_at(&editor.value(), editor.cursor())
                .is_some_and(|address| !crate::markdown::is_web_address(&address))
        });
        // What is done to the text is here and nowhere on the page: a
        // document is read more than it is written, and nothing floats
        // over it for the sake of the times it is not.
        // Each with the picture it has on a toolbar anywhere, to be found
        // by eye before it is read.
        let format = NativeMenu::new()
            .menu_with_icon("粗体", IconName::Bold, Box::new(Bold))
            .menu_with_icon("斜体", IconName::Italic, Box::new(Italic))
            .menu_with_icon("下划线", IconName::Underline, Box::new(ToggleUnderline))
            .menu_with_icon("删除线", IconName::Strikethrough, Box::new(Strikethrough))
            // About 160 points, as the menu of colors beside it.
            .menu_with_icon(
                with_room("行内代码", 4),
                IconName::Code,
                Box::new(InlineCode),
            )
            .separator()
            .menu_with_icon("链接", IconName::Link, Box::new(InsertLink));
        let [yellow, green, blue, purple, orange, red, gray] = HIGHLIGHT_NAMES;
        let highlight = NativeMenu::new()
            .menu(yellow, Box::new(Highlight))
            .menu(green, Box::new(HighlightGreen))
            .menu(blue, Box::new(HighlightBlue))
            .menu(purple, Box::new(HighlightPurple))
            .menu(orange, Box::new(HighlightOrange))
            .menu(red, Box::new(HighlightRed))
            .menu(gray, Box::new(HighlightGray))
            .separator()
            .menu(with_room(CLEAR_HIGHLIGHT_NAME, 4), Box::new(ClearHighlight));
        let assistant = NativeMenu::new()
            .menu_with_icon(
                // As wide as the two menus above it, whichever it says.
                with_room(&format!("解释{about}"), if has_selection { 2 } else { 4 }),
                IconName::Lightbulb,
                Box::new(ExplainWithAssistant),
            )
            .menu_with_icon(
                format!("总结{about}"),
                IconName::ListCollapse,
                Box::new(SummarizeWithAssistant),
            )
            .menu_with_icon(
                format!("翻译{about}"),
                IconName::Languages,
                Box::new(TranslateWithAssistant),
            )
            .separator()
            .menu_with_icon(
                "提问…",
                IconName::MessageCircleQuestionMark,
                Box::new(AskAssistant),
            );
        let menu = menu
            // 180 points.
            .menu_with_disabled(with_room("剪切", 7), !has_selection, Box::new(Cut))
            .menu_with_disabled("拷贝", !has_selection, Box::new(Copy))
            .menu("粘贴", Box::new(Paste))
            .menu("全选", Box::new(SelectAll))
            .menu("选中这一段", Box::new(SelectParagraph))
            .separator()
            .submenu("格式", format)
            .submenu("高亮", highlight)
            .separator();
        let menu = if leads_to_a_file {
            // Without pictures, as the rest of this level is: a submenu
            // cannot have one, and how a menu looks where only some items
            // do has not been seen on a real one.
            menu.menu("打开文件", Box::new(OpenLinkedFile))
                .menu(REVEAL_LABEL, Box::new(RevealLinkedFile))
                .separator()
        } else {
            menu
        };
        menu.submenu("AI", assistant)
    }
}
