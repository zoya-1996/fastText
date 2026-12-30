//! What the UI integration tests share: a headless window showing the real
//! workspace, and ways to drive it.

// Each test binary uses its own part of this.
#![allow(dead_code)]

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use fasttext::{
    settings::{self, Settings},
    workspace::{ViewMode, Workspace},
};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, TestAppContext, WindowBounds, WindowOptions,
    px, size, test::TestWindowExt as _,
};

/// A scratch directory removed when the test ends.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("fasttext-ui-{name}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Symlinks in the temp dir would make paths differ from the ones the
        // workspace resolves.
        Self(fasttext::paths::canonical(&dir).unwrap())
    }

    pub fn dir(&self) -> &Path {
        &self.0
    }

    /// Writes a file, in a directory of its own if `name` has one.
    pub fn file(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, contents).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Opens a window showing an empty document in the source editor beside its
/// preview.
pub fn open_workspace(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Workspace>) {
    open_workspace_in(ViewMode::Split, cx)
}

pub fn open_workspace_in(
    mode: ViewMode,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<Workspace>) {
    open_workspace_with(|settings, _| settings.view_mode = mode, cx)
}

/// Opens a window on the settings `prepare` leaves. It is also given the
/// directory the settings are kept in, to put there what the app keeps
/// beside them.
pub fn open_workspace_with(
    prepare: impl FnOnce(&mut Settings, &Path),
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<Workspace>) {
    // Never the user's own preferences. One directory per test, named after
    // it, so tests running side by side do not see each other's. It is
    // emptied first: nothing an earlier run kept there is found again.
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("main").replace("::", "-");
    let directory = std::env::temp_dir().join(format!("fasttext-ui-test-{name}"));
    _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    settings::use_file(directory.join("settings.json"));
    // Nor the user's trash: what a test throws away goes here.
    fasttext::pictures::use_trash_folder(directory.join("trash"));
    let mut settings = Settings::default();
    prepare(&mut settings, &directory);
    settings.save();
    cx.update(fasttext::init);
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(1200.), px(800.)),
                ))),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Workspace::new(window, cx)),
        )
        .expect("the window opens")
    });
    settle(window, cx);
    (window, workspace)
}

/// Clicks the element called `id`.
pub fn click(id: &'static str, window: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| window.click(id, cx))
        .unwrap();
    settle(window, cx);
}

/// Scrolls the page of the settings until the element called `id` is in
/// the middle of it: a page may be longer than the window is high, and what
/// is out of sight cannot be pressed.
pub fn reveal_in_settings(id: &'static str, window: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| {
        let page = window.find("settings-rows").bounds();
        let target = window.find(id).bounds();
        let delta = page.center().y - target.center().y;
        window.dispatch_event(
            gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                position: page.center(),
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), delta)),
                ..Default::default()
            }),
            cx,
        );
    })
    .unwrap();
    settle(window, cx);
}

/// Whether an element called `id` is in the window.
pub fn has(id: &'static str, window: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
    cx.update_window(window, |_, window, _| window.try_find(id).is_some())
        .unwrap()
}

/// Lets debounced refreshes and file tasks finish, then renders.
pub fn settle(window: AnyWindowHandle, cx: &mut TestAppContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
    cx.run_until_parked();
}

pub fn type_text(text: &str, window: AnyWindowHandle, cx: &mut TestAppContext) {
    for (ix, line) in text.split('\n').enumerate() {
        // One update per key, as with real key events: what a key press
        // sets off has run before the next key arrives.
        if ix > 0 {
            cx.update_window(window, |_, window, cx| window.press("enter", cx))
                .unwrap();
        }
        if !line.is_empty() {
            cx.update_window(window, |_, window, cx| window.input(line, cx))
                .unwrap();
        }
    }
    settle(window, cx);
}

pub fn dispatch(action: impl gpui_kit::Action, window: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| {
        window.dispatch_action(Box::new(action), cx);
    })
    .unwrap();
    settle(window, cx);
}

pub fn open(
    path: &Path,
    workspace: &Entity<Workspace>,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
) {
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_paths(vec![path.to_path_buf()], window, cx);
        });
    })
    .unwrap();
    settle(window, cx);
}

pub fn text(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> String {
    cx.update(|cx| {
        workspace
            .read(cx)
            .active_document()
            .read(cx)
            .text(cx)
            .to_string()
    })
}

pub fn is_dirty(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> bool {
    cx.update(|cx| workspace.read(cx).active_document().read(cx).is_dirty())
}

pub fn select(
    range: std::ops::Range<usize>,
    workspace: &Entity<Workspace>,
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        let editor = workspace
            .read(cx)
            .active_document()
            .read(cx)
            .editor()
            .clone();
        editor.update(cx, |editor, cx| editor.set_selected_range(range, cx));
    });
}
