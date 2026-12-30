//! Renders the workspace offscreen and writes a PNG.
//!
//! ```sh
//! cargo run --features snapshot --example snapshot -- \
//!     docs/examples/语法速览.md out.png --mode live --dark --size 1280x860 --scroll 3
//! ```
//!
//! Uses the real text system and the Metal headless renderer, so the image
//! is what a window would show. `--mode` is `live`, `editor`, `split` or
//! `preview`; `--scroll` is in viewport heights; `--zoom` is in steps of the
//! zoom command; `--edit TEXT` opens the block holding the text as source in
//! the live view; `--tab FILE` opens another document in a tab of its own, to
//! show the tab strip; `--search TEXT` searches the document's folder for the
//! text and shows the results in the sidebar; `--ai-service ID` chooses a
//! service in the settings of the assistant; `--no-folder` shows the list of
//! files with no folder open, and `--fold-open-documents` folds the open
//! documents away under their heading; `--new-file` asks for the name of a
//! new file in the folder; `--block-color HEX` sets the
//! background of the block being edited, and `--choose-block-color` opens the
//! picker for it; `--block-image FILE` uses a picture as the wallpaper of
//! the page, and `--picture-strength N` sets how strongly it shows (0 to 1);
//! `--type TEXT` types into the block `--edit` opened; `--settings` opens
//! the settings panel; `--assistant` opens the assistant's panel, `--select
//! TEXT` selects text for it to be asked about, and `--ask explain`,
//! `summarize`, `translate` or a question asks a service that the tool
//! plays itself, which `--ask-fails` has refuse; `--pick-picture` selects the first picture of the
//! document in the live view, and `--picture-width N` also shows it that wide;
//! `--check-ai` tries the model
//! from the settings as the button there does (with `--ask`, which sets a
//! service up); `--active` makes the window
//! the active one, as a window in front is, which is when moving pictures
//! move; `--startup-frames DIR` plays the startup animation and writes
//! each frame of it into the folder as `0000.bmp` and on, `--fps` of them a
//! second, until a moment after it has cleared (the frames of a video
//! made of it); `--press TEXT` (as often as wanted) presses the mouse at
//! the head of that text, one after another, and `--frames DIR` writes
//! every frame the window draws meanwhile into the folder, those that
//! differ from the frame before them: what shows for one frame between a
//! press and the picture at rest, which no other picture of this tool has;
//! `--restart-of DIR` with `--frames` starts as the app does when it comes
//! back to what was open, by a copy of the settings and of the list of
//! documents kept in DIR (the folder of the app's own, which is left
//! alone), and writes the frames from the very first; `--drag-file` (with
//! `--sidebar open --no-folder`) holds the mouse on the row of the document
//! in the list of files and drags it across the window, for the picture of
//! what the pointer carries.

use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use fasttext::{
    ai,
    live::TableMenu,
    settings::{self, BlockStyle, BodyFont, LineSpacing, Settings},
    workspace::{SidebarTab, ViewMode, Workspace},
};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::http_client::{AsyncBody, FakeHttpClient, Response};
use gpui_kit::{test::TestWindowExt as _, *};

/// What the service the tool plays answers: the kinds of Markdown an answer
/// is likely to hold.
const SAMPLE_ANSWER: &str = "这一段讲的是 **Markdown 的基本写法**，要点有三个：

1. 标题用 `#` 开头，井号越多，级别越低。
2. 强调有两种：*斜体*和**粗体**。
3. 代码写在反引号里，多行的用围栏包起来：

```rust
fn main() {
    println!(\"你好\");
}
```

> **围栏代码块**：用三个反引号包起来的多行代码。
";

struct Options {
    source: PathBuf,
    output: PathBuf,
    /// Further documents, each in a tab of its own behind the source's.
    tabs: Vec<PathBuf>,
    /// What to search the source's folder for.
    search: Option<String>,
    /// Shows the list of files with no folder open: the open documents
    /// alone, and the way to a folder.
    no_folder: bool,
    /// Ask for the name of a new file in the folder.
    new_file: bool,
    /// The background of the block being edited, as `#RRGGBB[AA]`.
    block_color: Option<String>,
    /// How the block being edited is set off: `rainbow`, `starry`, `plain`
    /// or `off`.
    block_style: BlockStyle,
    line_spacing: LineSpacing,
    body_font: Option<String>,
    /// A picture to use as the wallpaper of the page.
    block_image: Option<PathBuf>,
    /// How strongly it shows, from 0 to 1.
    picture_strength: Option<f32>,
    /// Open the picker for that background.
    choose_block_color: bool,
    /// What to type into the block that `edit` opened.
    typed: Option<String>,
    /// What to look for in the source, from the bar for that; with a `=`,
    /// what follows it is what to put in place of a match.
    find: Option<String>,
    find_steps: usize,
    /// Opens the document as one of a folder given with `--tab`, picked in
    /// the sidebar, and not by itself.
    of_folder: bool,
    fold: Vec<usize>,
    /// Open the menu of the row or of the column of the table cell that
    /// `edit` opened.
    table_menu: Option<TableMenu>,
    /// Open the settings panel.
    settings: bool,
    /// Open the settings on one of their pages: `appearance`,
    /// `wallpaper`, `startup` or `assistant`.
    settings_page: Option<&'static str>,
    /// Open the assistant's panel.
    assistant: bool,
    /// Text of the document to select, for the assistant to be asked about.
    select: Option<String>,
    /// What to ask the assistant: `explain`, `summarize`, `translate`, or a
    /// question.
    ask: Option<String>,
    /// Have the service refuse what it is asked.
    ask_fails: bool,
    /// Try the model from the settings, as the button there does.
    check_ai: bool,
    /// Shows the question of whose way stays where both sides changed,
    /// with all of each place shown when `"all"`.
    whose_stays: Option<String>,
    /// Shows the field a link of Feishu's is opened from.
    feishu_link: bool,
    /// The service chosen in the settings of the assistant, by its ID.
    ai_service: Option<String>,
    /// Select the first picture of the document in the live view, and with
    /// a width show it that wide.
    pick_picture: Option<Option<u32>>,
    /// Rest the pointer on the first link drawn in the live view whose
    /// address has this in it (any link, with nothing in it).
    hover_link: Option<String>,
    context_menu: Option<String>,
    submenu: Option<String>,
    /// Settings with an app of the user's for Feishu in them (made up).
    feishu_app: bool,
    /// The document as one pushed to Feishu, which can be brought back.
    feishu_pushed: bool,
    /// The menu of Feishu's button in the title bar open.
    feishu_menu: bool,
    /// All of the document selected in the live view.
    select_all: bool,
    /// Make the window the active one.
    active: bool,
    /// The picture is of the first frame drawn, before the file asked for
    /// has been read: what the window shows as it comes up.
    first_frame: bool,
    /// With `first_frame`: the file has been read by then.
    read_first: bool,
    /// Texts to press the mouse on, one after another.
    presses: Vec<String>,
    /// Where every frame drawn while they are pressed is written.
    frames: Option<PathBuf>,
    /// The folder whose settings and documents the tool starts with, as
    /// the app starting again.
    restart_of: Option<PathBuf>,
    /// Whether the row of the document in the list of files is held and
    /// dragged across the window.
    drag_file: bool,
    /// Play the startup animation and take the picture this many
    /// milliseconds into it.
    startup: Option<u64>,
    /// A picture to play instead of the sky, and how long the animation
    /// plays, in seconds.
    startup_image: Option<PathBuf>,
    startup_seconds: Option<f32>,
    /// Play the startup animation and write every frame of it into this
    /// folder, so many a second.
    startup_frames: Option<PathBuf>,
    fps: u32,
    mode: ViewMode,
    dark: bool,
    size: (f32, f32),
    sidebar: Option<SidebarTab>,
    scroll: f32,
    /// In the live view, the text whose block is opened as source.
    edit: Option<String>,
    /// How many steps to zoom in.
    zoom: usize,
    /// Switch between the light and the dark theme once the window is up,
    /// as the title bar's switch does.
    toggle_theme: bool,
}

fn parse_options() -> Options {
    let mut args = std::env::args().skip(1);
    let mut positional = Vec::new();
    let mut options = Options {
        source: PathBuf::new(),
        output: PathBuf::new(),
        tabs: Vec::new(),
        search: None,
        no_folder: false,
        new_file: false,
        block_color: None,
        block_style: BlockStyle::default(),
        line_spacing: LineSpacing::default(),
        body_font: None,
        block_image: None,
        picture_strength: None,
        choose_block_color: false,
        table_menu: None,
        typed: None,
        find: None,
        find_steps: 0,
        of_folder: false,
        fold: Vec::new(),
        settings: false,
        settings_page: None,
        assistant: false,
        select: None,
        ask: None,
        ask_fails: false,
        check_ai: false,
        whose_stays: None,
        feishu_link: false,
        ai_service: None,
        pick_picture: None,
        hover_link: None,
        context_menu: None,
        submenu: None,
        feishu_app: false,
        feishu_pushed: false,
        feishu_menu: false,
        select_all: false,
        active: false,
        first_frame: false,
        read_first: false,
        presses: Vec::new(),
        frames: None,
        restart_of: None,
        drag_file: false,
        startup: None,
        startup_image: None,
        startup_seconds: None,
        startup_frames: None,
        fps: 30,
        mode: ViewMode::Live,
        dark: false,
        size: (1280., 860.),
        sidebar: Some(SidebarTab::Outline),
        scroll: 0.,
        edit: None,
        zoom: 0,
        toggle_theme: false,
    };
    while let Some(arg) = args.next() {
        let mut value = || args.next().expect("the flag needs a value");
        match arg.as_str() {
            "--mode" => {
                options.mode = match value().as_str() {
                    "editor" => ViewMode::Editor,
                    "split" => ViewMode::Split,
                    "preview" => ViewMode::Preview,
                    _ => ViewMode::Live,
                }
            }
            "--dark" => options.dark = true,
            "--size" => {
                let size = value();
                let (width, height) = size.split_once('x').expect("--size takes WIDTHxHEIGHT");
                options.size = (width.parse().unwrap(), height.parse().unwrap());
            }
            "--sidebar" => {
                options.sidebar = match value().as_str() {
                    "files" => Some(SidebarTab::Files),
                    "open" => Some(SidebarTab::OpenDocuments),
                    "outline" => Some(SidebarTab::Outline),
                    _ => None,
                }
            }
            "--scroll" => options.scroll = value().parse().unwrap(),
            "--edit" => options.edit = Some(value()),
            "--tab" => options.tabs.push(value().into()),
            "--search" => options.search = Some(value()),
            "--no-folder" => options.no_folder = true,
            "--new-file" => options.new_file = true,
            "--block-color" => options.block_color = Some(value()),
            "--block-style" => {
                options.block_style = match value().as_str() {
                    "rainbow" => BlockStyle::Rainbow,
                    "starry" => BlockStyle::Starry,
                    "plain" => BlockStyle::Plain,
                    "off" => BlockStyle::Off,
                    other => panic!("unknown block style {other}"),
                }
            }
            "--line-spacing" => {
                options.line_spacing = match value().as_str() {
                    "compact" => LineSpacing::Compact,
                    "regular" => LineSpacing::Regular,
                    "loose" => LineSpacing::Loose,
                    other => panic!("unknown line spacing {other}"),
                }
            }
            // `serif`, or the name of a family.
            "--body-font" => options.body_font = Some(value()),
            "--block-image" => options.block_image = Some(value().into()),
            "--picture-strength" => options.picture_strength = value().parse().ok(),
            "--choose-block-color" => options.choose_block_color = true,
            "--type" => options.typed = Some(value()),
            "--find" => options.find = Some(value()),
            // Steps on from the first place found, so many times.
            "--find-step" => options.find_steps = value().parse().unwrap(),
            "--of-folder" => options.of_folder = true,
            // Folds a heading of the outline, by its place among the
            // headings; given more than once, each in turn.
            "--fold" => options.fold.push(value().parse().unwrap()),
            "--table-menu" => {
                options.table_menu = Some(match value().as_str() {
                    "row" => TableMenu::Row,
                    "column" => TableMenu::Column,
                    other => panic!("unknown table menu {other}"),
                })
            }
            "--settings" => options.settings = true,
            "--settings-page" => {
                options.settings = true;
                options.settings_page = Some(match value().as_str() {
                    "general" => "settings-general",
                    "appearance" => "settings-appearance",
                    "editor" => "settings-editor",
                    "shortcuts" => "settings-shortcuts",
                    "assistant" => "settings-assistant",
                    "feishu" => "settings-feishu",
                    other => panic!("unknown settings page {other}"),
                })
            }
            "--assistant" => options.assistant = true,
            "--select" => options.select = Some(value()),
            "--ask" => options.ask = Some(value()),
            "--ask-fails" => options.ask_fails = true,
            "--check-ai" => options.check_ai = true,
            "--whose-stays" => options.whose_stays = Some(value()),
            "--feishu-link" => options.feishu_link = true,
            "--ai-service" => options.ai_service = Some(value()),
            "--pick-picture" => options.pick_picture = Some(None),
            "--hover-link" => options.hover_link = Some(String::new()),
            // The menu under the pointer as GPUI draws it (the one the
            // app has on Windows), brought up by the right button on this
            // text; and the menu within it that the pointer is then put on.
            "--context-menu" => options.context_menu = Some(value()),
            "--submenu" => options.submenu = Some(value()),
            "--hover-link-to" => options.hover_link = Some(value()),
            "--feishu-app" => options.feishu_app = true,
            "--feishu-pushed" => {
                options.feishu_app = true;
                options.feishu_pushed = true;
            }
            "--select-all" => options.select_all = true,
            "--feishu-menu" => {
                options.feishu_app = true;
                options.feishu_menu = true;
            }
            "--picture-width" => options.pick_picture = Some(value().parse().ok()),
            "--active" => options.active = true,
            "--press" => options.presses.push(value()),
            "--frames" => options.frames = Some(value().into()),
            "--restart-of" => options.restart_of = Some(value().into()),
            "--drag-file" => options.drag_file = true,
            "--first-frame" => options.first_frame = true,
            "--first-frame-after-read" => {
                options.first_frame = true;
                options.read_first = true;
            }
            "--startup" => options.startup = value().parse().ok(),
            "--startup-image" => options.startup_image = Some(value().into()),
            "--startup-seconds" => options.startup_seconds = value().parse().ok(),
            "--startup-frames" => options.startup_frames = Some(value().into()),
            "--fps" => options.fps = value().parse().expect("--fps takes a number"),
            "--zoom" => options.zoom = value().parse().unwrap(),
            "--toggle-theme" => options.toggle_theme = true,
            _ => positional.push(arg),
        }
    }
    let mut positional = positional.into_iter();
    options.source = positional
        .next()
        .expect("usage: snapshot <file.md> <out.png>")
        .into();
    options.output = positional
        .next()
        .expect("usage: snapshot <file.md> <out.png>")
        .into();
    options
}

fn main() {
    let options = parse_options();

    // The snapshot must not read or change the user's own settings, nor
    // what the app keeps beside them: a directory of its own.
    let settings_directory =
        std::env::temp_dir().join(format!("fasttext-snapshot-{}", std::process::id()));
    settings::use_file(settings_directory.join("settings.json"));
    fasttext::pictures::use_trash_folder(settings_directory.join("trash"));
    // A picture for the wallpaper or the startup animation is used as the
    // app uses one: a copy kept beside the settings, with the pictures made
    // of it there too, and nothing written beside the file given.
    let keep = |picture: &Option<PathBuf>| {
        picture.as_ref().map(|picture| {
            fasttext::backdrop::store(picture, &settings_directory)
                .expect("the picture can be used")
        })
    };
    let (startup_image, block_image) = (keep(&options.startup_image), keep(&options.block_image));
    Settings {
        view_mode: options.mode,
        sidebar_visible: options.sidebar.is_some(),
        sidebar_tab: options.sidebar.unwrap_or_default(),
        editing_style: options.block_style,
        line_spacing: options.line_spacing,
        body_font: match options.body_font.as_deref() {
            None => BodyFont::Default,
            Some("serif") => BodyFont::Serif,
            Some(_) => BodyFont::Custom,
        },
        body_font_family: options
            .body_font
            .clone()
            .filter(|font| font != "serif")
            .unwrap_or_default(),
        startup_animation_image: startup_image,
        startup_animation_seconds: options
            .startup_seconds
            .unwrap_or(Settings::default().startup_animation_seconds),
        editing_background: options.block_color.clone(),
        editing_background_image: block_image,
        background_image_strength: options
            .picture_strength
            .unwrap_or(Settings::default().background_image_strength),
        // The file list and the search need a folder; opening one also
        // shows the sidebar.
        folder: (!options.no_folder
            && (matches!(
                options.sidebar,
                Some(SidebarTab::Files | SidebarTab::OpenDocuments)
            ) || options.search.is_some()))
        .then(|| fasttext::paths::canonical(&options.source).ok())
        .flatten()
        .and_then(|path| path.parent().map(|dir| dir.to_path_buf())),
        feishu: fasttext::feishu::Config {
            app_id: if options.feishu_app {
                "cli_example".into()
            } else {
                String::new()
            },
            folder: String::new(),
            wiki: false,
        },
        ..Settings::default()
    }
    .save();

    if let Some(kept) = &options.restart_of {
        // Over what was just written: the settings the app was left with,
        // and what was open in it.
        for name in ["settings.json", "session.json"] {
            std::fs::copy(kept.join(name), settings_directory.join(name))
                .unwrap_or_else(|error| panic!("--restart-of holds {name}: {error}"));
        }
    }

    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(gpui_kit::assets::AllAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(fasttext::init);
    if options.restart_of.is_some() {
        let folder = options
            .frames
            .clone()
            .expect("--restart-of goes with --frames");
        write_frames_of_a_start(&mut cx, &folder, &options);
        _ = std::fs::remove_dir_all(settings_directory);
        return;
    }
    let mode = if options.dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    cx.update(|cx| Theme::change(mode, None, cx));

    let (width, height) = options.size;
    let source = options.source.clone();
    let tabs = options.tabs.clone();
    let of_folder = options.of_folder;
    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Default::default(),
                        size: size(px(width), px(height)),
                    })),
                    focus: false,
                    show: false,
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    let workspace = cx.new(|cx| Workspace::new(window, cx));
                    workspace.update(cx, |workspace, cx| {
                        // As the app does when it is started for a file.
                        workspace.wait_for_documents(window, cx);
                        workspace.open_paths(tabs, window, cx);
                        if of_folder {
                            workspace.open_file_of_folder(source, window, cx);
                        } else {
                            workspace.open_paths(vec![source], window, cx);
                        }
                    });
                    workspace
                },
            )
        })
        .expect("the window opens");

    if options.active {
        cx.update_window(window, |_, window, _| window.activate_window())
            .expect("the window updates");
    }

    if options.first_frame {
        if options.read_first {
            // The file is read before anything is drawn, as a file read in
            // no time is when the app starts.
            cx.run_until_parked();
        }
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .expect("the window renders");
        let image = cx
            .capture_screenshot(window)
            .expect("offscreen rendering is available");
        image.save(&options.output).expect("the image is written");
        _ = std::fs::remove_dir_all(settings_directory);
        println!("{} (the first frame)", options.output.display());
        return;
    }

    // Reading the file, parsing, highlighting and image decoding all finish
    // over a few frames.
    let settle = |cx: &mut HeadlessAppContext| {
        for _ in 0..6 {
            cx.run_until_parked();
            cx.advance_clock(Duration::from_millis(200));
            cx.update_window(window, |_, window, cx| window.render_frame(cx))
                .expect("the window renders");
        }
    };
    settle(&mut cx);

    if !options.tabs.is_empty() {
        // The files are read in the background and may arrive in any order;
        // opening the source again brings its tab to the front.
        let source = options.source.clone();
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| workspace.open_file(source, window, cx));
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    if let Some(query) = &options.search {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.search_folder_for(query, window, cx);
            });
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    for _ in 0..options.zoom {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_action(Box::new(fasttext::actions::ZoomIn), cx);
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    if !options.fold.is_empty() {
        cx.update(|cx| {
            workspace.update(cx, |workspace, cx| {
                for heading in &options.fold {
                    workspace.toggle_outline_fold(*heading, cx);
                }
            })
        });
        settle(&mut cx);
    }

    if options.scroll > 0. {
        let distance = px(height * options.scroll);
        cx.update(|cx| workspace.update(cx, |workspace, cx| workspace.scroll_by(distance, cx)));
        settle(&mut cx);
    }

    if let Some(needle) = &options.edit {
        cx.update_window(window, |_, window, cx| {
            let workspace = workspace.read(cx);
            let offset = workspace
                .active_document()
                .read(cx)
                .text(cx)
                .find(needle.as_str())
                .expect("--edit names text of the document");
            workspace.active_live().clone().update(cx, |live, cx| {
                live.edit_at(offset, fasttext::live::Caret::Document(offset), window, cx);
            });
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    if let (Some(menu), Some(needle)) = (options.table_menu, &options.edit) {
        // The handles stand 4px off the table and are 18px across.
        let reach = px(13.);
        let handle = cx
            .update_window(window, |_, _, cx| {
                let workspace = workspace.read(cx);
                let offset = workspace
                    .active_document()
                    .read(cx)
                    .text(cx)
                    .find(needle.as_str())
                    .expect("--edit names text of the document");
                let live = workspace.active_live().read(cx);
                let row = live.row_of(offset);
                let cell = live
                    .table_cell()
                    .expect("--table-menu goes with --edit on a table cell");
                let bounds = |cell| live.cell_bounds(row, cell).expect("the table is drawn");
                match menu {
                    TableMenu::Row => {
                        let first = bounds((cell.0, 0));
                        point(first.left() - reach, first.center().y)
                    }
                    TableMenu::Column => {
                        let top = bounds((0, cell.1));
                        point(top.center().x, top.top() - reach)
                    }
                }
            })
            .expect("the window updates");
        for pressed in [true, false] {
            cx.update_window(window, |_, window, cx| {
                let event = if pressed {
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: handle,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    })
                } else {
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position: handle,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                    })
                };
                window.dispatch_event(event, cx);
            })
            .expect("the window updates");
        }
        settle(&mut cx);
    }

    if let Some(typed) = &options.typed {
        cx.update_window(window, |_, window, cx| window.input(typed, cx))
            .expect("the window updates");
        settle(&mut cx);
    }

    if let Some(find) = &options.find {
        let (query, replacement) = match find.split_once('=') {
            Some((query, replacement)) => (query, Some(replacement)),
            None => (find.as_str(), None),
        };
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.show_find(replacement.is_some(), window, cx);
                workspace.look_for(query, window, cx);
                if let Some(replacement) = replacement {
                    let field = workspace.find_replacement().clone();
                    field.update(cx, |field, cx| field.set_value(replacement, window, cx));
                }
            });
        })
        .expect("the window updates");
        settle(&mut cx);
        for _ in 0..options.find_steps {
            cx.update_window(window, |_, window, cx| {
                let field = workspace.read(cx).find_query().clone();
                field.update(cx, |field, cx| field.focus(window, cx));
            })
            .expect("the window updates");
            cx.update_window(window, |_, window, cx| window.press("enter", cx))
                .expect("the window updates");
            settle(&mut cx);
        }
    }

    if let Some(needle) = &options.context_menu {
        // The system's own menu is no part of the window, and of no picture.
        gpui_kit::component::native_menu::draw_menus(true);
        let found = cx
            .update_window(window, |_, window, _| {
                gpui_kit::base::test_support::texts(window)
                    .iter()
                    .find(|text| text.visible() && text.text().contains(needle.as_str()))
                    .map(|text| text.bounds())
            })
            .expect("the window updates");
        let bounds = found.unwrap_or_else(|| panic!("--context-menu names text in view: {needle}"));
        let position = point(bounds.left() + px(40.), bounds.top() + px(12.));
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Right,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Right,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                }),
                cx,
            );
        })
        .expect("the window updates");
        settle(&mut cx);
        if let Some(label) = &options.submenu {
            let entry = cx
                .update_window(window, |_, window, _| {
                    gpui_kit::base::test_support::snapshots(window)
                        .iter()
                        .find(|element| {
                            element.visible()
                                && element.role() == Some(gpui_kit::Role::MenuItem)
                                && element.label().is_some_and(|said| {
                                    said.trim_end_matches('\u{2003}') == label.as_str()
                                })
                        })
                        .map(|element| element.bounds().center())
                })
                .expect("the window updates")
                .unwrap_or_else(|| panic!("--submenu names an entry of the menu: {label}"));
            cx.update_window(window, |_, window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: entry,
                        pressed_button: None,
                        modifiers: Modifiers::default(),
                    }),
                    cx,
                );
            })
            .expect("the window updates");
            settle(&mut cx);
        }
    }

    if let Some(needle) = &options.select {
        cx.update(|cx| {
            let workspace = workspace.read(cx);
            // In the live view the selection is in the block that is open.
            let editor = match workspace.active_live().read(cx).region_editor() {
                Some(editor) if workspace.view_mode() == ViewMode::Live => editor.clone(),
                _ => workspace.active_document().read(cx).editor().clone(),
            };
            editor.update(cx, |editor, cx| {
                let start = editor
                    .value()
                    .find(needle.as_str())
                    .expect("--select names text of the document, or of the block --edit opened");
                editor.set_selected_range(start..start + needle.len(), cx);
            });
        });
        settle(&mut cx);
    }

    if let Some(ask) = &options.ask {
        // The service is played here: nothing leaves the machine.
        let fails = options.ask_fails;
        let service = FakeHttpClient::create(move |_| async move {
            let (status, body) = if fails {
                (
                    401,
                    r#"{"error":{"message":"Authentication Fails, Your api key is invalid"}}"#
                        .to_string(),
                )
            } else {
                // In pieces, as a service sends it.
                let pieces: Vec<&str> = SAMPLE_ANSWER.split_inclusive('\n').collect();
                let mut body: String = pieces
                    .iter()
                    .map(|piece| {
                        let chunk = serde_json::json!({"choices": [{"delta": {"content": piece}}]});
                        format!("data: {chunk}\n\n")
                    })
                    .collect();
                body.push_str("data: [DONE]\n\n");
                (200, body)
            };
            Ok(Response::builder()
                .status(status)
                .body(AsyncBody::from(body))
                .unwrap())
        });
        cx.update(|cx| cx.set_http_client(service));
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.choose_ai_provider("deepseek", ai::Protocol::OpenAi, window, cx);
                workspace.set_ai_key("sk-snapshot", window, cx);
                match ask.as_str() {
                    "explain" => workspace.ask_assistant(ai::Task::Explain, window, cx),
                    "summarize" => workspace.ask_assistant(ai::Task::Summarize, window, cx),
                    "translate" => workspace.ask_assistant(ai::Task::Translate, window, cx),
                    question => workspace.ask_question(question, window, cx),
                }
            });
        })
        .expect("the window updates");
        settle(&mut cx);
    } else if options.assistant {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_action(Box::new(fasttext::actions::ToggleAssistant), cx);
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    if options.feishu_pushed {
        cx.update(|cx| {
            workspace.update(cx, |workspace, cx| {
                let text = workspace.active_document().read(cx).text(cx).to_string();
                workspace.take_feishu_counterpart(
                    fasttext::feishu::Counterpart {
                        document: "doc1".into(),
                        text,
                        ..Default::default()
                    },
                    cx,
                );
            });
        });
        settle(&mut cx);
    }

    if options.select_all {
        cx.update_window(window, |_, window, cx| {
            let live = workspace.read(cx).active_live().clone();
            live.update(cx, |live, cx| live.select_all(window, cx));
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    if options.feishu_menu {
        cx.update_window(window, |_, window, cx| window.click("feishu-button", cx))
            .expect("the window updates");
        settle(&mut cx);
    }

    if options.new_file {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_action(Box::new(fasttext::actions::NewFile::HERE), cx);
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    if options.settings {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_action(Box::new(fasttext::actions::ToggleSettings), cx);
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    if let Some(wanted) = &options.hover_link {
        // Along the middle of each row in view, as a pointer would go, to
        // the first place a link is drawn.
        let live = cx.update(|cx| workspace.read(cx).active_live().clone());
        let rows = cx.update(|cx| live.read(cx).block_count());
        let laid_out: Vec<_> = (0..rows)
            .filter_map(|row| cx.update(|cx| live.read(cx).row_bounds(row)))
            .collect();
        let found = laid_out
            .into_iter()
            .flat_map(|bounds| {
                (0..200)
                    .map(move |step| point(bounds.left() + px(step as f32 * 6.), bounds.center().y))
            })
            .find(|position| {
                cx.update_window(window, |_, window, cx| {
                    window.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position: *position,
                            pressed_button: None,
                            modifiers: Modifiers::default(),
                        }),
                        cx,
                    );
                })
                .expect("the window updates");
                gpui_kit::base::text::editor_host::link_at_pointer(*position)
                    .is_some_and(|url| url.contains(wanted.as_str()))
            });
        let position = found.expect("--hover-link needs a link in view");
        // Into the link a little, as a hand would rest on it.
        let position = point(position.x + px(8.), position.y);
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }),
                cx,
            );
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    if let Some(width) = options.pick_picture {
        cx.update_window(window, |_, window, cx| {
            let live = workspace.read(cx).active_live().clone();
            let at = workspace
                .read(cx)
                .active_document()
                .read(cx)
                .text(cx)
                .find("![")
                .expect("--pick-picture needs a picture in the document");
            live.update(cx, |live, cx| {
                assert!(live.select_picture_at(at, window, cx));
                if width.is_some() {
                    live.set_picture_width(width, window, cx);
                }
            });
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    if let Some(service) = &options.ai_service {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.choose_ai_provider(service, ai::Protocol::OpenAi, window, cx);
                workspace.set_ai_key("sk-snapshot", window, cx);
            });
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    if options.check_ai {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| workspace.check_ai(window, cx));
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    if let Some(shown) = options.whose_stays.clone() {
        let conflict = |ours: &str, theirs: &str| fasttext::markdown::Conflict {
            base: String::new(),
            ours: ours.into(),
            theirs: theirs.into(),
        };
        let conflicted = [
            conflict(
                "- **代理商**：入海，巨量引擎代理服务商，主要帮助**海外品牌进入抖音电商**。业务以巨量千川全域推广的代投放和账户管理为主，同时管理巨量广告的代理商账户。服务的品牌多为在香港注册的海外品牌。\n",
                "- **代理商**：TAIDO LIMITED，巨量引擎代理服务商，主要帮助**海外品牌进入抖音电商**。业务以巨量千川全域推广的代投放和账户管理为主。\n",
            ),
            conflict("### 痛点后果\n", ""),
        ];
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.show_whose_stays("案例-量管家", &conflicted, window, cx);
            });
        })
        .expect("the window updates");
        settle(&mut cx);
        if shown == "all" {
            cx.update_window(window, |_, window, cx| {
                window.click("pull-conflicts-all", cx)
            })
            .expect("the window updates");
            settle(&mut cx);
        }
    }

    if options.feishu_link {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.ask_for_feishu_link(window, cx)
            });
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    if let Some(button) = options.settings_page {
        cx.update_window(window, |_, window, cx| window.click(button, cx))
            .expect("the window updates");
        settle(&mut cx);
    }

    if options.choose_block_color {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_action(Box::new(fasttext::actions::ChooseEditingBackground), cx);
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    if options.toggle_theme {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_action(Box::new(fasttext::actions::ToggleAppearance), cx);
        })
        .expect("the window updates");
        settle(&mut cx);
    }

    // What moves when a block opens has come to rest in the picture: the
    // animations run on this clock, and none of them lasts this long.
    cx.advance_clock(Duration::from_secs(4));
    settle(&mut cx);

    if options.drag_file {
        let bounds = cx
            .update_window(window, |_, window, cx| {
                let id = workspace.read(cx).active_document().entity_id();
                window
                    .try_find(("open-document", id))
                    .map(|row| row.bounds())
            })
            .expect("the window updates")
            .expect("--drag-file needs the list of files in view");
        let from = point(bounds.left() + px(40.), bounds.center().y);
        let events = [
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(from.x + px(14.), from.y + px(9.)),
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }),
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(from.x + px(230.), from.y + px(70.)),
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }),
        ];
        for event in events {
            cx.update_window(window, |_, window, cx| {
                window.dispatch_event(event, cx);
            })
            .expect("the window updates");
            cx.run_until_parked();
            cx.update_window(window, |_, window, cx| window.render_frame(cx))
                .expect("the window renders");
        }
    }

    if let Some(folder) = &options.frames {
        write_frames_of_presses(&mut cx, window, &workspace, folder, &options);
        _ = std::fs::remove_dir_all(settings_directory);
        return;
    }

    if let Some(moment) = options.startup {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.play_startup_animation(window, cx)
            });
        })
        .expect("the window updates");
        // The first frame starts the animation's clock.
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .expect("the window renders");
        cx.advance_clock(Duration::from_millis(moment));
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .expect("the window renders");
    }

    if let Some(folder) = &options.startup_frames {
        write_startup_frames(&mut cx, window, &workspace, folder, &options);
        _ = std::fs::remove_dir_all(settings_directory);
        return;
    }

    if options.active {
        // A moving picture goes on by the real clock, not the one the rest
        // of this runs on: give it the time of a few of its frames.
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(60));
            cx.run_until_parked();
            cx.update_window(window, |_, window, cx| window.render_frame(cx))
                .expect("the window renders");
        }
    }

    if let Some(at) = cx.update(|cx| workspace.read(cx).wallpaper_video_at()) {
        // Where in the video the picture in the snapshot is from.
        println!("wallpaper video at {at:?}");
    }

    let image = cx
        .capture_screenshot(window)
        .expect("offscreen rendering is available");
    image.save(&options.output).expect("the image is written");
    _ = std::fs::remove_dir_all(settings_directory);
    println!(
        "{} ({}x{})",
        options.output.display(),
        image.width(),
        image.height()
    );
}

/// Plays the startup animation and writes each frame of it into `folder`,
/// `options.fps` a second, from its first frame until 0.8 seconds after it
/// has cleared, so that a video made of them ends on the window.
fn write_startup_frames(
    cx: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    workspace: &Entity<Workspace>,
    folder: &std::path::Path,
    options: &Options,
) {
    std::fs::create_dir_all(folder).expect("the folder for the frames can be made");
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.play_startup_animation(window, cx)
        })
    })
    .expect("the window updates");
    let seconds = options
        .startup_seconds
        .unwrap_or(Settings::default().startup_animation_seconds);
    let count = ((seconds + 0.8) * options.fps as f32).ceil() as usize;
    let step = Duration::from_secs_f64(1. / f64::from(options.fps));
    for index in 0..count {
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .expect("the window renders");
        // Bitmaps, as writing a PNG takes long in a debug build.
        cx.capture_screenshot(window)
            .expect("offscreen rendering is available")
            .save(folder.join(format!("{index:04}.bmp")))
            .expect("the frame is written");
        cx.advance_clock(step);
        cx.run_until_parked();
    }
    println!("{count} frames in {}", folder.display());
}

/// The frames a window drew, those that differ from the one before them
/// kept as pictures.
struct Frames {
    folder: PathBuf,
    last: Option<image::RgbaImage>,
    drawn: usize,
    kept: usize,
    /// What was being done when the frames now drawn were.
    doing: String,
}

impl Frames {
    fn take(&mut self, image: image::RgbaImage) {
        self.drawn += 1;
        if self.last.as_ref().map(|last| last.as_raw()) == Some(image.as_raw()) {
            return;
        }
        let name = format!("{:04}-frame{:04}-{}.png", self.kept, self.drawn, self.doing);
        image
            .save(self.folder.join(&name))
            .expect("the frame is written");
        println!("{name}");
        self.kept += 1;
        self.last = Some(image);
    }
}

/// Presses the mouse at the head of each text `--press` named, as a hand
/// does: down, a few frames, up, and the frames until all is at rest.
/// Every frame the window draws meanwhile is looked at, and written into
/// `folder` where it differs from the frame before.
fn write_frames_of_presses(
    cx: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    workspace: &Entity<Workspace>,
    folder: &std::path::Path,
    options: &Options,
) {
    std::fs::create_dir_all(folder).expect("the folder for the frames is made");
    let frames = Rc::new(RefCell::new(Frames {
        folder: folder.to_path_buf(),
        last: None,
        drawn: 0,
        kept: 0,
        doing: "at-rest".into(),
    }));
    cx.update_window(window, |_, _, cx| {
        let frames = frames.clone();
        workspace.update(cx, |workspace, cx| {
            workspace.watch_frames(
                move |window, _| {
                    // The frame before this one: this one is not whole yet.
                    if let Ok(image) = window.render_to_image() {
                        frames.borrow_mut().take(image);
                    }
                },
                cx,
            );
        });
    })
    .expect("the window updates");
    let frame = |cx: &mut HeadlessAppContext| {
        cx.advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .expect("the window renders");
    };
    for _ in 0..3 {
        frame(cx);
    }
    for (ix, needle) in options.presses.iter().enumerate() {
        // `TEXT@N` presses N points into the text, not at its head.
        let (needle, into) = match needle.rsplit_once('@') {
            Some((needle, into)) if into.parse::<f32>().is_ok() => {
                (needle.to_string(), into.parse::<f32>().unwrap())
            }
            _ => (needle.clone(), 3.),
        };
        let needle = &needle;
        let found = cx
            .update_window(window, |_, window, cx| {
                let drawn = gpui_kit::base::test_support::texts(window);
                if let Some(text) = drawn
                    .iter()
                    .find(|text| text.visible() && text.text().contains(needle.as_str()))
                {
                    return Some(text.bounds());
                }
                // In the block that is open.
                let live = workspace.read(cx).active_live().read(cx);
                let editor = live.region_editor()?.read(cx);
                let value = editor.value();
                let at = value.find(needle.as_str())?;
                let letter = value[at..].chars().next()?;
                editor.range_to_bounds(&(at..at + letter.len_utf8()))
            })
            .expect("the window updates");
        let bounds = found.unwrap_or_else(|| panic!("--press names text in view: {needle}"));
        let position = point(
            bounds.left() + px(into),
            bounds.top() + (bounds.size.height / 2.).min(px(13.)),
        );
        // The pointer comes to it first, as it does under a hand.
        let moves = |held: bool, to: Point<Pixels>, cx: &mut HeadlessAppContext| {
            cx.update_window(window, |_, window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: to,
                        pressed_button: held.then_some(MouseButton::Left),
                        modifiers: Modifiers::default(),
                    }),
                    cx,
                );
            })
            .expect("the window updates");
        };
        frames.borrow_mut().doing = format!("press{}-comes", ix + 1);
        for step in (0..4).rev() {
            moves(
                false,
                point(
                    position.x + px(step as f32 * 9.),
                    position.y - px(step as f32 * 14.),
                ),
                cx,
            );
            frame(cx);
        }
        for (pressed, frames_after) in [(true, 5), (false, 45)] {
            frames.borrow_mut().doing =
                format!("press{}-{}", ix + 1, if pressed { "down" } else { "up" });
            if !pressed {
                // A hand is not still while it holds the button.
                moves(true, point(position.x + px(1.), position.y + px(1.)), cx);
            }
            cx.update_window(window, |_, window, cx| {
                let event = if pressed {
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    })
                } else {
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                    })
                };
                window.dispatch_event(event, cx);
            })
            .expect("the window updates");
            for _ in 0..frames_after {
                frame(cx);
            }
        }
    }
    // The last frame is taken when the next is drawn.
    frames.borrow_mut().doing = "end".into();
    frame(cx);
    let frames = frames.borrow();
    println!(
        "{} frames drawn, {} of them unlike the one before, in {}",
        frames.drawn,
        frames.kept,
        folder.display()
    );
}

/// Starts a window as the app does, with nothing named to open, and
/// writes every frame it draws from the first, where it differs from the
/// frame before.
fn write_frames_of_a_start(
    cx: &mut HeadlessAppContext,
    folder: &std::path::Path,
    options: &Options,
) {
    std::fs::create_dir_all(folder).expect("the folder for the frames is made");
    let frames = Rc::new(RefCell::new(Frames {
        folder: folder.to_path_buf(),
        last: None,
        drawn: 0,
        kept: 0,
        doing: "start".into(),
    }));
    let (width, height) = options.size;
    let active = options.active;
    let (window, _workspace) = cx
        .update(|cx| {
            let frames = frames.clone();
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Default::default(),
                        size: size(px(width), px(height)),
                    })),
                    focus: false,
                    show: false,
                    ..Default::default()
                },
                cx,
                move |window, cx| {
                    if active {
                        window.activate_window();
                    }
                    fasttext::theme::follow_system(window, cx);
                    let workspace = cx.new(|cx| Workspace::new(window, cx));
                    workspace.update(cx, |workspace, cx| {
                        workspace.watch_frames(
                            move |window, _| {
                                // The frame before this one.
                                if let Ok(image) = window.render_to_image() {
                                    frames.borrow_mut().take(image);
                                }
                            },
                            cx,
                        );
                        workspace.open_paths(Vec::new(), window, cx);
                    });
                    workspace
                },
            )
        })
        .expect("the window opens");
    for _ in 0..100 {
        cx.advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .expect("the window renders");
    }
    let frames = frames.borrow();
    println!(
        "{} frames drawn, {} of them unlike the one before, in {}",
        frames.drawn,
        frames.kept,
        folder.display()
    );
}
