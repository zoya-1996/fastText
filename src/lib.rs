//! fastText: a native macOS Markdown editor built on GPUI.

pub mod actions;
pub mod ai;
pub mod backdrop;
pub mod document;
pub mod double_press;
pub mod feishu;
pub mod keys;
pub mod live;
pub mod markdown;
mod menus;
pub mod paths;
pub mod pictures;
pub mod preview;
pub mod settings;
pub mod sky;
pub mod terminate;
pub mod theme;
pub mod ui;
pub mod video;
pub mod workspace;

use std::path::PathBuf;

use futures::StreamExt as _;
use gpui_kit::component::TitleBar;
use gpui_kit::*;

use actions::{
    About, FollowSystemAppearance, Quit, ToggleAppearance, UseDarkAppearance, UseLightAppearance,
};
use settings::Appearance;
use workspace::Workspace;

/// A tour of every syntax the preview renders, as kept in the repository.
pub const SYNTAX_GUIDE: &str = include_str!("../docs/examples/语法速览.md");

/// The picture the guide shows, which it refers to by a path in the repository.
const GUIDE_IMAGE_PATH: &str = "../../tests/fixtures/assets/typography-example.svg";
const GUIDE_IMAGE: &str = include_str!("../tests/fixtures/assets/typography-example.svg");

/// The guide as the Help menu opens it: an unsaved document has no folder
/// to find the picture in, so the picture is embedded in the link.
pub fn syntax_guide() -> String {
    let embedded = format!(
        "data:image/svg+xml;utf8,{}",
        preview::percent_encode(GUIDE_IMAGE)
    );
    SYNTAX_GUIDE.replace(GUIDE_IMAGE_PATH, &embedded)
}

/// The window that files opened from Finder or the Dock go to.
struct MainWindow {
    window: AnyWindowHandle,
    workspace: WeakEntity<Workspace>,
}

impl Global for MainWindow {}

/// Starts the app and opens `paths` in its window. Does not return.
pub fn run(paths: Vec<PathBuf>) {
    let app = gpui_kit::application().with_assets(gpui_kit::assets::AllAssets);

    // Finder hands over documents through this callback, which has no access
    // to the app; a channel carries them to a task that does.
    let (opened, mut open_requests) = futures::channel::mpsc::unbounded::<Vec<String>>();
    app.on_open_urls(move |urls| {
        _ = opened.unbounded_send(urls);
    });
    app.on_reopen(|cx| {
        if cx.windows().is_empty() {
            open_paths(Vec::new(), cx);
        }
    });

    // The system asking the app to quit, at logout or from the Dock, is
    // answered here while there is something unsaved. Like the documents
    // above, the request comes by a callback with no access to the app.
    let (held_back, mut quit_requests) = futures::channel::mpsc::unbounded::<()>();
    terminate::when_held_back(move || {
        _ = held_back.unbounded_send(());
    });
    if !terminate::install() {
        eprintln!("fastText: 系统要求退出时不会先询问未保存的更改");
    }

    app.run(move |cx| {
        init(cx);
        // Only the running app talks to the network: for images a document
        // links to, and for the service the user set the assistant up with.
        match reqwest_client::ReqwestClient::user_agent("fastText") {
            Ok(client) => cx.set_http_client(std::sync::Arc::new(client)),
            Err(error) => eprintln!("fastText: 远程图片和 AI 不可用：{error:#}"),
        }
        cx.activate(true);
        open_paths(paths, cx);

        cx.spawn(async move |cx| {
            while let Some(urls) = open_requests.next().await {
                let paths = urls.iter().filter_map(|url| path_from_url(url)).collect();
                cx.update(|cx| open_paths(paths, cx));
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            while quit_requests.next().await.is_some() {
                cx.update(ask_before_quitting);
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
    });
}

/// Registers everything the app needs before a window opens.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    gpui_kit::component::set_locale("zh-CN");
    theme::init(cx);
    actions::bind_keys(cx);
    menus::init(cx);
    // On Windows the menus under the pointer are drawn by GPUI, as the
    // rest of the window is, and are not the system's: those run a loop
    // of their own there, which the window's painting starves (see
    // `draw_menus` in `vendor/`). On macOS they are the system's.
    if cfg!(target_os = "windows") {
        gpui_kit::component::native_menu::draw_menus(true);
    }

    // These reach the app when no window handles them first.
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &About, cx| show_about(cx));
    cx.on_action(|_: &FollowSystemAppearance, cx| theme::set_appearance(Appearance::System, cx));
    cx.on_action(|_: &UseLightAppearance, cx| theme::set_appearance(Appearance::Light, cx));
    cx.on_action(|_: &UseDarkAppearance, cx| theme::set_appearance(Appearance::Dark, cx));
    cx.on_action(|_: &ToggleAppearance, cx| theme::toggle(cx));
}

/// Opens `paths` in the main window, creating it when there is none.
pub fn open_paths(paths: Vec<PathBuf>, cx: &mut App) {
    if let Some(main) = cx.try_global::<MainWindow>()
        && let Some(workspace) = main.workspace.upgrade()
    {
        let window = main.window;
        _ = window.update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| workspace.open_paths(paths, window, cx));
            window.activate_window();
        });
        return;
    }

    let bounds = Bounds::centered(None, size(px(1280.), px(840.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(640.), px(420.))),
        ..TitleBar::window_options()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        theme::follow_system(window, cx);
        let workspace = cx.new(|cx| Workspace::new(window, cx));
        workspace.update(cx, |workspace, cx| {
            // Started for a file: the window shows nothing until it is
            // read, as it does for what was open last time.
            if paths.iter().any(|path| path.is_file()) {
                workspace.wait_for_documents(window, cx);
            }
            workspace.open_paths(paths, window, cx);
            // The window opens once in the life of the app: closing it
            // quits. So this is the app starting.
            if workspace.startup_animation() {
                workspace.play_startup_animation(window, cx);
            }
        });
        workspace
    });
    match opened {
        Ok((window, workspace)) => cx.set_global(MainWindow {
            window,
            workspace: workspace.downgrade(),
        }),
        Err(error) => eprintln!("fastText: 无法打开窗口：{error:#}"),
    }
}

/// Brings the window forward and has it ask about its unsaved documents, as
/// its own Quit command does. It quits the app once they are settled.
fn ask_before_quitting(cx: &mut App) {
    let Some(main) = cx.try_global::<MainWindow>() else {
        return;
    };
    let window = main.window;
    cx.activate(true);
    _ = window.update(cx, |_, window, cx| {
        window.activate_window();
        window.dispatch_action(Box::new(Quit), cx);
    });
}

fn show_about(cx: &mut App) {
    let Some(window) = cx.active_window() else {
        return;
    };
    _ = window.update(cx, |_, window, cx| {
        let detail = format!(
            "版本 {}\n原生 macOS Markdown 编辑器，使用 Rust 与 GPUI 构建。",
            env!("CARGO_PKG_VERSION")
        );
        // The answer does not matter; the alert has a single button.
        drop(window.prompt(PromptLevel::Info, "fastText", Some(&detail), &["好"], cx));
    });
}

/// Turns a `file://` URL from the system into a path.
fn path_from_url(url: &str) -> Option<PathBuf> {
    let path = url.strip_prefix("file://")?;
    // An authority, as in `file://localhost/Users/…`, comes before the path.
    let path = &path[path.find('/')?..];
    Some(PathBuf::from(preview::percent_decode(path)))
}

#[cfg(test)]
mod tests {
    // `super::*` also carries GPUI's `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn the_guide_opened_from_the_menu_embeds_its_picture() {
        assert!(SYNTAX_GUIDE.contains(GUIDE_IMAGE_PATH));
        let guide = syntax_guide();
        assert!(!guide.contains(GUIDE_IMAGE_PATH));
        assert!(guide.contains("](data:image/svg+xml;utf8,%3Csvg"));
    }

    #[test]
    fn file_urls_become_decoded_paths() {
        assert_eq!(
            path_from_url("file:///Users/me/My%20Notes/%E7%AC%94%E8%AE%B0.md"),
            Some(PathBuf::from("/Users/me/My Notes/笔记.md"))
        );
        assert_eq!(
            path_from_url("file://localhost/tmp/a.md"),
            Some(PathBuf::from("/tmp/a.md"))
        );
        assert_eq!(path_from_url("https://example.com/a.md"), None);
    }
}
