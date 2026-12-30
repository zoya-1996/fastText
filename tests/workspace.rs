//! UI integration tests: the real workspace in a headless window, driven by
//! key presses and commands.

mod common;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use common::*;
use fasttext::{
    actions::*,
    settings::{Appearance, Settings},
    workspace::{SidebarTab, ViewMode},
};
use gpui_kit::{
    AppContext as _, TestAppContext,
    component::{ActiveTheme as _, input::Position},
    px,
    test::TestWindowExt as _,
};

#[gpui_kit::test]
fn typing_updates_the_preview_outline_and_dirty_state(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    assert!(!is_dirty(&workspace, cx));

    type_text("# 标题\n\n正文 with words", window, cx);

    assert_eq!(text(&workspace, cx), "# 标题\n\n正文 with words");
    cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        assert!(document.is_dirty());
        assert_eq!(document.outline().len(), 1);
        assert_eq!(document.outline()[0].title, "标题");
        assert_eq!(document.stats().words, 2 + 2 + 2);
        assert_eq!(document.blocks().len(), 2);
        // The preview shows the text without its markup.
        let rendered = document.preview().read(cx).rendered_text();
        assert!(rendered.as_str().contains("标题"));
        assert!(!rendered.as_str().contains('#'));
    });
}

#[gpui_kit::test]
fn enter_continues_a_list_and_ends_it_on_an_empty_item(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);

    type_text("- one\ntwo", window, cx);
    assert_eq!(text(&workspace, cx), "- one\n- two");

    type_text("\n\nafter", window, cx);
    assert_eq!(text(&workspace, cx), "- one\n- two\n\nafter");
}

#[gpui_kit::test]
fn format_commands_edit_the_selection_and_undo_in_one_step(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    type_text("make this bold", window, cx);

    select(5..9, &workspace, cx);
    dispatch(Bold, window, cx);
    assert_eq!(text(&workspace, cx), "make **this** bold");

    // The words stay selected, so the same command takes the markers off.
    dispatch(Bold, window, cx);
    assert_eq!(text(&workspace, cx), "make this bold");

    dispatch(Heading2, window, cx);
    assert_eq!(text(&workspace, cx), "## make this bold");

    dispatch(gpui_kit::component::input::Undo, window, cx);
    assert_eq!(text(&workspace, cx), "make this bold");
}

#[gpui_kit::test]
fn save_writes_the_file_and_clears_the_dirty_state(cx: &mut TestAppContext) {
    let scratch = Scratch::new("save");
    let path = scratch.file("note.md", "# Note\n");
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);
    assert_eq!(text(&workspace, cx), "# Note\n");

    // Opening the file took the place of the untouched untitled document.
    assert_eq!(cx.update(|cx| workspace.read(cx).document_count()), 1);

    cx.update(|cx| {
        let editor = workspace
            .read(cx)
            .active_document()
            .read(cx)
            .editor()
            .clone();
        editor.update(cx, |editor, cx| editor.set_selected_range(7..7, cx));
    });
    type_text("新的一行", window, cx);
    assert!(is_dirty(&workspace, cx));

    dispatch(Save, window, cx);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Note\n新的一行");
    assert!(!is_dirty(&workspace, cx));
}

#[gpui_kit::test]
fn opening_a_file_twice_shows_the_same_tab(cx: &mut TestAppContext) {
    let scratch = Scratch::new("tabs");
    let first = scratch.file("a.md", "a");
    let second = scratch.file("b.md", "b");
    let (window, workspace) = open_workspace(cx);

    open(&first, &workspace, window, cx);
    open(&second, &workspace, window, cx);
    open(&first, &workspace, window, cx);

    assert_eq!(cx.update(|cx| workspace.read(cx).document_count()), 2);
    assert_eq!(text(&workspace, cx), "a");

    dispatch(NextDocument, window, cx);
    assert_eq!(text(&workspace, cx), "b");
}

#[gpui_kit::test]
fn tabs_sit_over_the_document_and_switch_it(cx: &mut TestAppContext) {
    let scratch = Scratch::new("tab-strip");
    let first = scratch.file("a.md", "a");
    let second = scratch.file("b.md", "b");
    let (window, workspace) = open_workspace(cx);
    let bounds = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.find(id).bounds())
            .unwrap()
    };

    // One document needs no tabs: the page starts right under the title bar,
    // level with the sidebar.
    open(&first, &workspace, window, cx);
    let has_tabs = cx
        .update_window(window, |_, window, _| window.try_find("tab-bar").is_some())
        .unwrap();
    assert!(!has_tabs);
    assert_eq!(bounds("editor-pane", cx).top(), bounds("sidebar", cx).top());

    open(&second, &workspace, window, cx);
    assert_eq!(text(&workspace, cx), "b");

    // The strip is the document's: it starts where the sidebar ends, level
    // with the sidebar's top, and the page follows right under it. Nothing
    // is drawn between them, so the tab showing joins the page.
    let (strip, sidebar, page) = (
        bounds("tab-bar", cx),
        bounds("sidebar", cx),
        bounds("editor-pane", cx),
    );
    assert!(strip.left() >= sidebar.right());
    assert_eq!(strip.left(), page.left());
    assert_eq!(strip.top(), sidebar.top());
    assert_eq!(strip.bottom(), page.top());

    let second_tab = cx.update(|cx| {
        let workspace = workspace.read(cx);
        assert_eq!(workspace.document_count(), 2);
        workspace.active_document().entity_id()
    });
    dispatch(PreviousDocument, window, cx);
    assert_eq!(text(&workspace, cx), "a");
    cx.update_window(window, |_, window, cx| {
        window.click(("tab", second_tab), cx)
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(text(&workspace, cx), "b");
}

#[gpui_kit::test]
fn the_view_switch_in_the_title_bar_changes_the_view(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let mode = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).view_mode());
    // The switch has the two views that are written in.
    for (button, shows) in [
        ("mode-editor", ViewMode::Editor),
        ("mode-live", ViewMode::Live),
    ] {
        click(button, window, cx);
        assert_eq!(mode(cx), shows);
    }
    assert!(!has("mode-split", window, cx) && !has("mode-preview", window, cx));

    // The other two come by their commands. While one of them shows it has
    // a button on the switch too, which says that it is the view showing;
    // the switch is back to its two when the view is one of those again.
    dispatch(ShowSplit, window, cx);
    assert_eq!(mode(cx), ViewMode::Split);
    assert!(has("mode-split", window, cx) && !has("mode-preview", window, cx));
    dispatch(ShowPreview, window, cx);
    assert_eq!(mode(cx), ViewMode::Preview);
    assert!(has("mode-preview", window, cx) && !has("mode-split", window, cx));
    click("mode-live", window, cx);
    assert_eq!(mode(cx), ViewMode::Live);
    assert!(!has("mode-split", window, cx) && !has("mode-preview", window, cx));
}

#[gpui_kit::test]
fn the_way_to_the_settings_is_at_the_foot_of_the_sidebar(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let open = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).settings_are_open());
    let bounds = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.find(id).bounds())
            .unwrap()
    };

    // In the strip of the sidebar's tabs, under all of them, by the
    // bottom of the window and not in the title bar.
    let (button, strip, last_tab, title_bar) = (
        bounds("settings-button", cx),
        bounds("sidebar-rail", cx),
        bounds("sidebar-search", cx),
        bounds("toggle-sidebar", cx),
    );
    assert!(button.left() >= strip.left() && button.right() <= strip.right());
    assert!(button.top() > last_tab.bottom() + gpui_kit::px(40.));
    assert!(strip.bottom() - button.bottom() < gpui_kit::px(16.));
    assert!(button.top() > title_bar.bottom());
    click("settings-button", window, cx);
    assert!(open(cx));
    dispatch(ToggleSettings, window, cx);
    assert!(!open(cx));

    // With the sidebar put away there is no strip: the way to the settings
    // is in the title bar then, and closes them as it opened them.
    dispatch(ToggleSidebar, window, cx);
    assert!(!has("sidebar-rail", window, cx));
    let button = bounds("settings-button", cx);
    assert!(button.bottom() <= bounds("mode-live", cx).bottom() + gpui_kit::px(1.));
    click("settings-button", window, cx);
    assert!(open(cx));
    click("settings-button", window, cx);
    assert!(!open(cx));

    // And back at the foot of the strip when the sidebar is.
    dispatch(ToggleSidebar, window, cx);
    assert!(bounds("settings-button", cx).top() > bounds("sidebar-search", cx).bottom());
}

#[gpui_kit::test]
fn a_file_asked_for_twice_at_once_opens_once(cx: &mut TestAppContext) {
    let scratch = Scratch::new("open-twice");
    let path = scratch.file("note.md", "text");
    let (window, workspace) = open_workspace(cx);

    // Both are asked for before either has been read.
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_paths(vec![path.clone(), path.clone()], window, cx);
        });
    })
    .unwrap();
    settle(window, cx);

    assert_eq!(cx.update(|cx| workspace.read(cx).document_count()), 1);
    assert_eq!(text(&workspace, cx), "text");
}

/// Opens `folder` in the sidebar and types `query` into its search.
fn search_folder(
    folder: &std::path::Path,
    query: &str,
    workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
    window: gpui_kit::AnyWindowHandle,
    cx: &mut TestAppContext,
) -> fasttext::workspace::SearchResults {
    open(folder, workspace, window, cx);
    dispatch(SearchFolder, window, cx);
    assert_eq!(
        cx.update(|cx| workspace.read(cx).sidebar_tab()),
        Some(SidebarTab::Search)
    );
    // The command leaves the caret in the search field.
    type_text(query, window, cx);
    cx.update(|cx| workspace.read(cx).search_results().clone())
}

fn open_match(
    file: usize,
    line: usize,
    workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
    window: gpui_kit::AnyWindowHandle,
    cx: &mut TestAppContext,
) {
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_search_match(file, line, window, cx);
        });
    })
    .unwrap();
    settle(window, cx);
}

#[gpui_kit::test]
fn searching_the_folder_lists_matching_lines_and_opens_them(cx: &mut TestAppContext) {
    let scratch = Scratch::new("search");
    scratch.file("a.md", "# 标题\n\n这里有一个关键词。\n");
    scratch.file("sub/b.md", "别的内容\n\n- 关键词在列表里\n- 关键词又来了\n");
    scratch.file("c.md", "没有");
    scratch.file("notes.txt", "关键词，但不是 Markdown");
    let (window, workspace) = open_workspace(cx);

    let results = search_folder(scratch.dir(), "关键词", &workspace, window, cx);

    assert_eq!(results.query, "关键词");
    assert!(!results.truncated);
    // In the order the sidebar lists the files: folders first.
    let found: Vec<_> = results
        .files
        .iter()
        .map(|file| (file.name.as_str(), file.lines.len()))
        .collect();
    assert_eq!(found, [("sub/b.md", 2), ("a.md", 1)]);
    assert_eq!(results.match_count(), 3);
    assert_eq!(results.files[0].lines[1].line, 3);

    // A result opens its file and selects what was found.
    open_match(0, 1, &workspace, window, cx);
    let source = text(&workspace, cx);
    assert_eq!(source, "别的内容\n\n- 关键词在列表里\n- 关键词又来了\n");
    let selected = cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        document.editor().read(cx).selected_range()
    });
    assert_eq!(&source[selected.clone()], "关键词");
    assert_eq!(selected.start, source.rfind("关键词").unwrap());

    // So does one in a file that is open already, without a second tab.
    open_match(1, 0, &workspace, window, cx);
    assert!(text(&workspace, cx).starts_with("# 标题"));
    open_match(0, 0, &workspace, window, cx);
    assert_eq!(cx.update(|cx| workspace.read(cx).document_count()), 2);
    let selected = cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        document.editor().read(cx).selected_range()
    });
    assert_eq!(selected.start, source.find("关键词").unwrap());

    // Clearing the field clears the results.
    dispatch(SearchFolder, window, cx);
    cx.update_window(window, |_, window, cx| window.press("backspace", cx))
        .unwrap();
    settle(window, cx);
    let results = cx.update(|cx| workspace.read(cx).search_results().clone());
    assert!(results.files.is_empty());
}

#[gpui_kit::test]
fn the_search_pane_says_what_it_would_search_and_that_it_found_nothing(cx: &mut TestAppContext) {
    let scratch = Scratch::new("search-states");
    scratch.file("a.md", "这里有一个关键词。\n");
    let (window, workspace) = open_workspace(cx);
    let retype = |query: &str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press("cmd-a", cx))
            .unwrap();
        match query {
            "" => cx
                .update_window(window, |_, window, cx| window.press("backspace", cx))
                .unwrap(),
            query => type_text(query, window, cx),
        }
        settle(window, cx);
        cx.update(|cx| workspace.read(cx).search_results().clone())
    };

    // Words no note holds: the pane says in its middle that they were
    // looked for, and offers nothing to press.
    let results = search_folder(scratch.dir(), "哪里都没有", &workspace, window, cx);
    assert!(results.files.is_empty());
    assert!(has("search-nothing", window, cx));
    assert!(!has("search-summary", window, cx));

    // Words that are there: how many, over the lines.
    let results = retype("关键词", cx);
    assert_eq!(results.match_count(), 1);
    assert!(has("search-summary", window, cx));
    assert!(!has("search-nothing", window, cx));
    assert!(!has("search-key", window, cx));

    // The field emptied: what would be searched, and the key that brings
    // the caret here from anywhere. The folder is open, so there is no
    // asking for one.
    let results = retype("", cx);
    assert!(results.files.is_empty());
    assert!(has("search-summary", window, cx));
    assert!(has("search-key", window, cx));
    assert!(!has("search-nothing", window, cx));
    assert!(!has("open-folder", window, cx));
}

#[gpui_kit::test]
fn the_search_reads_open_documents_as_they_are(cx: &mut TestAppContext) {
    let scratch = Scratch::new("search-unsaved");
    let note = scratch.file("note.md", "saved text\n");
    let (window, workspace) = open_workspace(cx);
    open(&note, &workspace, window, cx);
    type_text("NotSavedYet ", window, cx);
    assert!(is_dirty(&workspace, cx));

    // The folder is named through the temp dir, which is a symlink; open
    // documents are known by where they really are.
    let folder = std::env::temp_dir().join(scratch.dir().file_name().unwrap());
    let results = search_folder(&folder, "notsavedyet", &workspace, window, cx);

    assert_eq!(results.match_count(), 1);
    assert_eq!(results.files[0].name, "note.md");
    assert_eq!(results.files[0].lines[0].range, 0.."NotSavedYet".len());
}

#[gpui_kit::test]
fn a_search_result_opens_its_block_in_the_live_view(cx: &mut TestAppContext) {
    let scratch = Scratch::new("search-live");
    scratch.file(
        "note.md",
        "# Title\n\nfirst paragraph\n\nthe needle is here\n",
    );
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);

    let results = search_folder(scratch.dir(), "needle", &workspace, window, cx);
    assert_eq!(results.match_count(), 1);
    open_match(0, 0, &workspace, window, cx);

    let source = text(&workspace, cx);
    let caret = cx.update(|cx| {
        let live = workspace.read(cx).active_live().read(cx);
        assert!(live.is_editing());
        live.caret_offset(cx)
    });
    assert_eq!(caret, source.find("needle"));
}

#[gpui_kit::test]
fn shift_command_f_searches_the_folder_from_the_editor(cx: &mut TestAppContext) {
    let scratch = Scratch::new("search-shortcut");
    let note = scratch.file("note.md", "alpha beta\n");
    let (window, workspace) = open_workspace(cx);
    open(scratch.dir(), &workspace, window, cx);
    open(&note, &workspace, window, cx);

    // The caret is in the source editor, whose own binding for these keys
    // is "find and replace".
    cx.update_window(window, |_, window, cx| window.press("cmd-shift-f", cx))
        .unwrap();
    settle(window, cx);
    assert_eq!(
        cx.update(|cx| workspace.read(cx).sidebar_tab()),
        Some(SidebarTab::Search)
    );
    type_text("beta", window, cx);

    // What was typed went to the search, not into the document.
    assert_eq!(text(&workspace, cx), "alpha beta\n");
    let results = cx.update(|cx| workspace.read(cx).search_results().clone());
    assert_eq!(results.query, "beta");
    assert_eq!(results.match_count(), 1);
}

#[gpui_kit::test]
fn the_background_of_the_block_being_edited_can_be_chosen(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    let shown = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let workspace = workspace.read(cx);
            (
                workspace.editing_background(cx),
                workspace.active_live().read(cx).region_background(),
            )
        })
    };
    // Left to the theme until one is chosen.
    assert_eq!(shown(cx), (None, None));
    assert_eq!(Settings::load().editing_background, None);

    let green = gpui_kit::Hsla::from(gpui_kit::rgba(0x22c55e40));
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_editing_background(Some(green), window, cx);
        });
    })
    .unwrap();
    settle(window, cx);

    // The live view draws with it, and it is remembered with its opacity.
    assert_eq!(shown(cx), (Some(green), Some(green)));
    assert_eq!(
        Settings::load().editing_background.as_deref(),
        Some("#22C55E40")
    );

    // The command goes back to the theme's own.
    dispatch(ResetEditingBackground, window, cx);
    assert_eq!(shown(cx), (None, None));
    assert_eq!(Settings::load().editing_background, None);
}

#[gpui_kit::test]
fn a_chosen_background_is_restored_when_the_app_opens(cx: &mut TestAppContext) {
    // The first window writes the choice; the second one reads it.
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    let blue = gpui_kit::Hsla::from(gpui_kit::rgba(0x3b82f62e));
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_editing_background(Some(blue), window, cx);
        });
    })
    .unwrap();
    settle(window, cx);
    let remembered = Settings::load().editing_background;
    assert_eq!(remembered.as_deref(), Some("#3B82F62E"));

    let restored = cx
        .update_window(window, |_, window, cx| {
            let again = cx.new(|cx| fasttext::workspace::Workspace::new(window, cx));
            again.read(cx).editing_background(cx)
        })
        .unwrap();
    // To within the rounding of two hex digits per channel.
    let restored = restored.expect("the choice is read back");
    assert!((restored.h - blue.h).abs() < 0.01 && (restored.a - blue.a).abs() < 0.01);
}

#[gpui_kit::test]
fn a_picture_can_be_the_wallpaper_of_the_document(cx: &mut TestAppContext) {
    let scratch = Scratch::new("background-picture");
    let source = scratch.file("picture.PNG", "");
    image::RgbaImage::from_pixel(64, 48, image::Rgba([200, 80, 60, 255]))
        .save_with_format(&source, image::ImageFormat::Png)
        .unwrap();
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    let choose = |source: &std::path::Path, cx: &mut TestAppContext| {
        let source = source.to_path_buf();
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.use_editing_image(source, window, cx);
            });
        })
        .unwrap();
        settle(window, cx);
    };
    // The picture that was chosen, and whether the live view draws the
    // block being edited as a card over a wallpaper.
    let shown = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let workspace = workspace.read(cx);
            (
                workspace.editing_image().map(|image| image.to_path_buf()),
                workspace.active_live().read(cx).is_over_wallpaper(),
            )
        })
    };
    let has_backdrop = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            window.try_find("page-backdrop").is_some()
        })
        .unwrap()
    };
    assert_eq!(shown(cx), (None, false));
    assert!(!has_backdrop(cx));

    choose(&source, cx);

    // The app keeps a copy of its own beside its settings.
    let stored = Settings::load()
        .editing_background_image
        .expect("the picture is remembered");
    assert_ne!(stored, source);
    assert_eq!(stored.parent(), Settings::directory().as_deref());
    assert_eq!(
        std::fs::read(&stored).unwrap(),
        std::fs::read(&source).unwrap()
    );
    // With it comes its softened version, which fills the page around it.
    let soft = fasttext::backdrop::soft_path(&stored);
    assert!(soft.is_file());
    assert_eq!(shown(cx), (Some(stored.clone()), true));

    // It is the wallpaper of the window, whichever view the document is
    // shown in, and lies under the sidebar as well as under the page.
    for show in [
        Box::new(ShowLive) as Box<dyn gpui_kit::Action>,
        Box::new(ShowPreview),
        Box::new(ShowEditor),
        Box::new(ShowSplit),
    ] {
        cx.update_window(window, |_, window, cx| window.dispatch_action(show, cx))
            .unwrap();
        settle(window, cx);
        assert!(has_backdrop(cx));
    }
    let (wallpaper, sidebar) = cx
        .update_window(window, |_, window, _| {
            (
                window.find("page-backdrop").bounds(),
                window.find("sidebar").bounds(),
            )
        })
        .unwrap();
    assert!(wallpaper.left() <= sidebar.left() && wallpaper.right() > sidebar.right());
    dispatch(ShowLive, window, cx);

    // Something that is not a picture is refused, and changes nothing.
    let note = scratch.file("note.md", "text");
    choose(&note, cx);
    let fake = scratch.file("fake.png", "named like a picture");
    choose(&fake, cx);
    assert_eq!(
        Settings::load().editing_background_image,
        Some(stored.clone())
    );

    // A workspace opened later shows it too. It is made last but for the
    // reset: a second workspace in the window takes the focus with it, and
    // commands are dispatched along the focus, which is then given back.
    let restored = cx
        .update_window(window, |_, window, cx| {
            cx.new(|cx| fasttext::workspace::Workspace::new(window, cx))
        })
        .unwrap();
    settle(window, cx);
    assert_eq!(
        cx.update(|cx| restored
            .read(cx)
            .editing_image()
            .map(|image| image.to_path_buf())),
        Some(stored.clone())
    );
    cx.update_window(window, |_, window, cx| {
        use gpui_kit::Focusable as _;
        workspace.read(cx).focus_handle(cx).focus(window, cx);
    })
    .unwrap();
    settle(window, cx);

    // Going back to the default forgets the picture and deletes the app's
    // copies, not the file they were made from.
    dispatch(ResetEditingBackground, window, cx);
    assert_eq!(shown(cx), (None, false));
    assert!(!has_backdrop(cx));
    assert_eq!(Settings::load().editing_background_image, None);
    assert!(!stored.exists() && !soft.exists());
    assert!(source.exists());
}

#[gpui_kit::test]
fn how_strongly_the_wallpaper_shows_is_set_and_remembered(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    let strength =
        |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).wallpaper_strength(cx));
    let set = |strength: f32, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.set_wallpaper_strength(strength, window, cx);
            });
        })
        .unwrap();
        settle(window, cx);
    };
    let default = Settings::default().background_image_strength;
    assert!((strength(cx) - default).abs() < 0.005);

    set(0.6, cx);
    assert!((strength(cx) - 0.6).abs() < 0.005);
    assert!((Settings::load().background_image_strength - 0.6).abs() < 0.005);

    // Never so faint that the wallpaper seems to be missing, and never more
    // than the picture as it is.
    set(0., cx);
    assert!(strength(cx) > 0.);
    set(3., cx);
    assert!((strength(cx) - 1.).abs() < 0.005);
}

#[gpui_kit::test]
fn the_style_of_the_block_being_edited_is_chosen_in_the_settings(cx: &mut TestAppContext) {
    use fasttext::settings::BlockStyle;

    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    let click = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.click(id, cx))
            .unwrap();
        settle(window, cx);
    };
    // The style in the settings, and what the live view draws with: its
    // style, and a color of the user's own if there is one.
    let shown = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let workspace = workspace.read(cx);
            let live = workspace.active_live().read(cx);
            (
                workspace.block_style(),
                live.region_style(),
                live.region_background().is_some(),
            )
        })
    };
    // A rainbow, unless the user says otherwise.
    assert_eq!(shown(cx), (BlockStyle::Rainbow, BlockStyle::Rainbow, false));

    // The styles are with the rest of what the window looks like.
    click("settings-button", cx);
    click("settings-appearance", cx);
    click("block-style-plain", cx);
    assert_eq!(shown(cx), (BlockStyle::Plain, BlockStyle::Plain, false));
    assert_eq!(Settings::load().editing_style, BlockStyle::Plain);

    // A color of the user's own stands in for either style...
    let green = gpui_kit::Hsla::from(gpui_kit::rgba(0x22c55e40));
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_editing_background(Some(green), window, cx);
        });
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(shown(cx), (BlockStyle::Plain, BlockStyle::Plain, true));

    // ...and gives way when a style is asked for again.
    click("block-style-rainbow", cx);
    assert_eq!(shown(cx), (BlockStyle::Rainbow, BlockStyle::Rainbow, false));
    assert_eq!(Settings::load().editing_style, BlockStyle::Rainbow);
    assert_eq!(Settings::load().editing_background, None);

    click("block-style-starry", cx);
    assert_eq!(shown(cx), (BlockStyle::Starry, BlockStyle::Starry, false));
    assert_eq!(Settings::load().editing_style, BlockStyle::Starry);

    // Switched off, nothing is drawn behind the block: the caret alone says
    // where the writing is.
    let has_panel = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let workspace = workspace.read(cx);
            workspace.active_live().read(cx).region_has_panel()
        })
    };
    assert!(has_panel(cx));
    click("block-style-off", cx);
    assert_eq!(shown(cx), (BlockStyle::Off, BlockStyle::Off, false));
    assert_eq!(Settings::load().editing_style, BlockStyle::Off);
    assert!(!has_panel(cx));

    // A color chosen after that is asked to be seen, and is; switching off
    // again takes it away with the rest.
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_editing_background(Some(green), window, cx);
        });
    })
    .unwrap();
    settle(window, cx);
    assert!(has_panel(cx));
    click("block-style-off", cx);
    assert!(!has_panel(cx));
    assert_eq!(Settings::load().editing_background, None);
}

#[gpui_kit::test]
fn the_settings_are_a_page_that_has_the_keyboard_while_it_is_open(cx: &mut TestAppContext) {
    let scratch = Scratch::new("settings-page");
    let path = scratch.file("note.md", "text");
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);
    let click = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.click(id, cx))
            .unwrap();
        settle(window, cx);
    };
    let open = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).settings_are_open());
    let has = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.try_find(id).is_some())
            .unwrap()
    };

    // They take everything between the title bar and the status bar, the
    // sidebar's place included, and leave the bars themselves alone.
    click("settings-button", cx);
    assert!(open(cx));
    let (page, title_bar_button, status_bar_button, size) = cx
        .update_window(window, |_, window, _| {
            (
                window.find("settings-panel").bounds(),
                window.find("toggle-sidebar").bounds(),
                window.find("zoom").bounds(),
                window.viewport_size(),
            )
        })
        .unwrap();
    assert_eq!(page.left(), gpui_kit::px(0.));
    assert_eq!(page.size.width, size.width);
    assert!(page.top() >= title_bar_button.bottom());
    assert!(page.bottom() <= status_bar_button.top());
    assert!(page.size.height > size.height * 0.8);

    // The kinds of setting are down its side, and each shows its own. It
    // opens on the first of them.
    assert!(has("startup-folder-last", cx) && has("auto-save", cx));
    assert!(!has("appearance-dark", cx) && !has("page-width-wide", cx));
    // All that the window looks like is on one page: the theme, how text
    // is set, the block being edited, the wallpaper and the startup
    // animation.
    click("settings-appearance", cx);
    assert!(has("appearance-dark", cx) && has("block-style-plain", cx));
    assert!(has("body-font-size-larger", cx) && has("source-font-size-smaller", cx));
    assert!(has("page-width-wide", cx) && has("line-numbers", cx));
    assert!(has("choose-editing-image", cx));
    assert!(has("startup-animation", cx) && has("preview-startup-animation", cx));
    assert!(!has("startup-folder-last", cx) && !has("selection-toolbar-switch", cx));
    // How writing behaves is on another, pictures included. What a press on
    // text does is not asked there any more.
    click("settings-editor", cx);
    assert!(has("selection-toolbar-switch", cx) && !has("edit-on-click", cx));
    assert!(has("image-keep", cx) && has("remote-images", cx));
    assert!(!has("appearance-dark", cx) && !has("page-width-wide", cx));
    // There is no page of pictures alone any more.
    assert!(!has("settings-images", cx));
    click("settings-general", cx);
    assert!(has("startup-folder-last", cx) && !has("page-width-wide", cx));

    // What is typed meanwhile does not reach the document under it.
    type_text("lost", window, cx);
    assert_eq!(text(&workspace, cx), "text");
    assert!(!is_dirty(&workspace, cx));

    // Escape closes it, and the keyboard is the document's again.
    cx.update_window(window, |_, window, cx| window.press("escape", cx))
        .unwrap();
    settle(window, cx);
    assert!(!open(cx));
    type_text("more ", window, cx);
    assert_eq!(text(&workspace, cx), "more text");

    // The document is still under the page, only not drawn, and out of
    // reach: a press where it lies is a press on the page, which neither
    // closes the settings nor gives the document the keyboard.
    click("settings-button", cx);
    assert!(open(cx));
    let (document, drawn) = cx
        .update_window(window, |_, window, _| {
            let pane = window.find("editor-pane");
            (pane.bounds(), pane.visible())
        })
        .unwrap();
    assert!(!drawn);
    assert!(page.contains(&document.center()));
    for pressed in [true, false] {
        cx.update_window(window, |_, window, cx| {
            let event = if pressed {
                gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent {
                    button: gpui_kit::MouseButton::Left,
                    position: document.center(),
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                })
            } else {
                gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent {
                    button: gpui_kit::MouseButton::Left,
                    position: document.center(),
                    modifiers: Default::default(),
                    click_count: 1,
                })
            };
            window.dispatch_event(event, cx);
        })
        .unwrap();
    }
    settle(window, cx);
    assert!(open(cx));
    type_text("lost", window, cx);
    assert_eq!(text(&workspace, cx), "more text");

    // The way back at the top of its side closes it...
    click("close-settings", cx);
    assert!(!open(cx));
    // ...and so does asking the title bar for a view of the document, which
    // is the view shown then.
    click("settings-button", cx);
    assert!(open(cx));
    click("mode-editor", cx);
    assert!(!open(cx));
    assert_eq!(
        cx.update(|cx| workspace.read(cx).view_mode()),
        ViewMode::Editor
    );
    // The caret is where it was left.
    type_text("and ", window, cx);
    assert_eq!(text(&workspace, cx), "more and text");
}

#[gpui_kit::test]
fn the_appearance_page_sets_how_text_is_set(cx: &mut TestAppContext) {
    use fasttext::settings::PageWidth;

    let (window, workspace) = open_workspace(cx);
    let click = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.click(id, cx))
            .unwrap();
        settle(window, cx);
    };
    let sizes = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).font_sizes());
    click("settings-button", cx);
    click("settings-appearance", cx);

    // The two sizes are set apart, a step at a time, and remembered.
    assert_eq!(sizes(cx), (14., 16.));
    click("body-font-size-larger", cx);
    click("body-font-size-larger", cx);
    assert_eq!(sizes(cx), (14., 18.));
    click("source-font-size-smaller", cx);
    assert_eq!(sizes(cx), (13., 18.));
    let settings = Settings::load();
    assert_eq!(
        (settings.editor_font_size, settings.preview_font_size),
        (13., 18.)
    );
    // They stop at what can still be read.
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| workspace.set_font_sizes(2., 200., cx));
        window.refresh();
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(sizes(cx), (11., 28.));
    click("source-font-size-smaller", cx);
    click("body-font-size-larger", cx);
    assert_eq!(sizes(cx), (11., 28.));

    // The page grows as wide as it is let, which shows as its margins.
    let width = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).page_width());
    assert_eq!(width(cx), PageWidth::Medium);
    reveal_in_settings("page-width-full", window, cx);
    click("page-width-full", cx);
    assert_eq!(width(cx), PageWidth::Full);
    assert_eq!(Settings::load().page_width, PageWidth::Full);
    let pane = gpui_kit::px(1400.);
    let margin = |width| fasttext::preview::page_margin(pane, width);
    assert!(margin(PageWidth::Full) < margin(PageWidth::Wide));
    assert!(margin(PageWidth::Wide) < margin(PageWidth::Medium));
    assert!(margin(PageWidth::Medium) < margin(PageWidth::Narrow));
    click("page-width-narrow", cx);
    assert_eq!(Settings::load().page_width, PageWidth::Narrow);

    // The source has its lines numbered or not, here as from the menu.
    assert!(!cx.update(|cx| workspace.read(cx).line_numbers()));
    reveal_in_settings("line-numbers", window, cx);
    click("line-numbers", cx);
    assert!(cx.update(|cx| workspace.read(cx).line_numbers()));
    assert!(Settings::load().line_numbers);
}

#[gpui_kit::test]
fn the_appearance_page_sets_the_family_and_the_spacing_of_text(cx: &mut TestAppContext) {
    use fasttext::settings::{BodyFont, LineSpacing};

    let (window, workspace) = open_workspace(cx);
    common::click("settings-button", window, cx);
    common::click("settings-appearance", window, cx);
    // What is on the page is brought into sight first: the page is longer
    // than the window is high.
    let click = |id: &'static str, cx: &mut TestAppContext| {
        reveal_in_settings(id, window, cx);
        common::click(id, window, cx);
    };

    // Lines and paragraphs are set closer or further apart, and it is
    // remembered.
    let spacing = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).line_spacing());
    assert_eq!(spacing(cx), LineSpacing::Regular);
    click("line-spacing-loose", cx);
    assert_eq!(spacing(cx), LineSpacing::Loose);
    assert_eq!(Settings::load().line_spacing, LineSpacing::Loose);
    click("line-spacing-compact", cx);
    assert_eq!(Settings::load().line_spacing, LineSpacing::Compact);
    let (line, gap) = (
        fasttext::preview::line_height,
        fasttext::preview::paragraph_gap,
    );
    assert!(line(LineSpacing::Compact) < line(LineSpacing::Regular));
    assert!(line(LineSpacing::Regular) < line(LineSpacing::Loose));
    assert!(gap(LineSpacing::Compact) < gap(LineSpacing::Regular));
    assert!(gap(LineSpacing::Regular) < gap(LineSpacing::Loose));
    // As the app comes, text is set as it always was.
    assert_eq!(
        line(LineSpacing::Regular),
        fasttext::preview::BODY_LINE_HEIGHT
    );
    assert_eq!(gap(LineSpacing::Regular), 1.);

    // As the app comes, the text of a document is set in the family of the
    // window, and nothing is asked of the system's list of families.
    let family = |cx: &mut TestAppContext| cx.update(|cx| fasttext::preview::body_font_family(cx));
    let windows_own = family(cx);
    assert_eq!(
        cx.update(|cx| workspace.read(cx).body_font()),
        BodyFont::Default
    );
    assert!(!has("body-font-family", window, cx));

    // A family with serifs, where the system has one of those looked for;
    // where it has none the text stays as it was, and the page says so.
    click("body-font-serif", cx);
    assert_eq!(Settings::load().body_font, BodyFont::Serif);
    let found = cx.update(|cx| workspace.read(cx).body_font_is_found());
    assert_eq!(family(cx) != windows_own, found);

    // One chosen by name: the list to choose from comes up beside it.
    click("body-font-custom", cx);
    assert!(has("body-font-family", window, cx));
    let installed = cx.update(|cx| cx.text_system().all_font_names());
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_body_font_family("没有这种字体", window, cx);
        });
    })
    .unwrap();
    settle(window, cx);
    assert!(!cx.update(|cx| workspace.read(cx).body_font_is_found()));
    assert_eq!(family(cx), windows_own);
    if let Some(name) = installed.iter().find(|name| !name.starts_with('.')) {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.set_body_font_family(name, window, cx);
            });
        })
        .unwrap();
        settle(window, cx);
        assert!(cx.update(|cx| workspace.read(cx).body_font_is_found()));
        assert_eq!(family(cx).as_ref(), name.as_str());
        let settings = Settings::load();
        assert_eq!(settings.body_font, BodyFont::Custom);
        assert_eq!(&settings.body_font_family, name);
    }

    // Back to the window's own: the name chosen is kept for next time.
    click("body-font-default", cx);
    assert_eq!(family(cx), windows_own);
    assert!(!has("body-font-family", window, cx));
    assert_eq!(Settings::load().body_font, BodyFont::Default);
}

#[gpui_kit::test]
fn documents_that_have_a_file_save_themselves_where_that_is_asked_for(cx: &mut TestAppContext) {
    let scratch = Scratch::new("auto-save");
    let path = scratch.file("note.md", "text");
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);
    let click = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.click(id, cx))
            .unwrap();
        settle(window, cx);
    };
    let rest = |milliseconds: u64, cx: &mut TestAppContext| {
        cx.executor()
            .advance_clock(Duration::from_millis(milliseconds));
        cx.run_until_parked();
    };
    let on_disk = || std::fs::read_to_string(&path).unwrap();

    // Unless asked to, nothing is written before the user saves.
    type_text("more ", window, cx);
    rest(5000, cx);
    assert!(is_dirty(&workspace, cx));
    assert_eq!(on_disk(), "text");

    // Switched on in the settings, what is unsaved by then is saved too.
    click("settings-button", cx);
    assert!(!cx.update(|cx| workspace.read(cx).auto_saves()));
    click("auto-save", cx);
    assert!(cx.update(|cx| workspace.read(cx).auto_saves()));
    assert!(Settings::load().auto_save);
    dispatch(ToggleSettings, window, cx);
    rest(2500, cx);
    assert_eq!(on_disk(), "more text");
    assert!(!is_dirty(&workspace, cx));

    // A file is not written at every key: only once the writing rests.
    cx.update_window(window, |_, window, cx| window.input("and ", cx))
        .unwrap();
    rest(1000, cx);
    assert_eq!(on_disk(), "more text");
    cx.update_window(window, |_, window, cx| window.input("then ", cx))
        .unwrap();
    rest(1500, cx);
    assert_eq!(on_disk(), "more text");
    rest(1000, cx);
    assert_eq!(on_disk(), "more and then text");
    assert!(!is_dirty(&workspace, cx));

    // A document that was never saved has nowhere to go: it is left alone,
    // and nobody is asked where to put it.
    dispatch(NewDocument, window, cx);
    type_text("draft", window, cx);
    rest(5000, cx);
    assert!(is_dirty(&workspace, cx));
    assert!(!cx.has_pending_prompt());
    assert!(!cx.did_prompt_for_new_path());

    // Switched off, it stops.
    click("settings-button", cx);
    click("auto-save", cx);
    assert!(!Settings::load().auto_save);
}

#[gpui_kit::test]
fn the_folder_last_used_is_shown_again_unless_that_is_switched_off(cx: &mut TestAppContext) {
    let scratch = Scratch::new("restore-folder");
    scratch.file("a.md", "# A\n");
    let folder = scratch.dir().to_path_buf();

    // It is, as the app comes.
    let (window, workspace) = open_workspace_with(
        {
            let folder = folder.clone();
            move |settings, _| settings.folder = Some(folder)
        },
        cx,
    );
    let shown = |workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
                 cx: &mut TestAppContext| {
        cx.update(|cx| {
            workspace
                .read(cx)
                .folder()
                .map(|folder| folder.to_path_buf())
        })
    };
    assert!(shown(&workspace, cx).is_some());

    // The switch is in the settings, and remembered.
    cx.update_window(window, |_, window, cx| window.click("settings-button", cx))
        .unwrap();
    settle(window, cx);
    cx.update_window(window, |_, window, cx| {
        window.click("startup-folder-none", cx)
    })
    .unwrap();
    settle(window, cx);
    assert!(!cx.update(|cx| workspace.read(cx).restores_folder()));
    let settings = Settings::load();
    assert!(!settings.restore_folder);
    // The folder is still remembered, in case the switch goes back on.
    assert!(settings.folder.is_some());

    // A window opened on those settings starts without a folder.
    let (_, workspace) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |window, cx| {
            cx.new(|cx| fasttext::workspace::Workspace::new(window, cx))
        })
        .expect("the window opens")
    });
    assert_eq!(shown(&workspace, cx), None);
}

#[gpui_kit::test]
fn pictures_put_into_a_document_go_where_the_settings_say(cx: &mut TestAppContext) {
    use fasttext::{settings::ImagePlacement, workspace::Picture};

    let scratch = Scratch::new("pictures");
    let note = scratch.file("notes/note.md", "");
    let photo = scratch.file("elsewhere/photo 1.png", "a picture");
    let folder = |name: &str| fasttext::paths::canonical(scratch.dir()).unwrap().join(name);
    let photo = fasttext::paths::canonical(&photo).unwrap();
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    open(&note, &workspace, window, cx);
    let update = |cx: &mut TestAppContext,
                  change: &mut dyn FnMut(
        &mut fasttext::workspace::Workspace,
        &mut gpui_kit::Window,
        &mut gpui_kit::Context<fasttext::workspace::Workspace>,
    )| {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| change(workspace, window, cx));
        })
        .unwrap();
        settle(window, cx);
    };
    let insert = |cx: &mut TestAppContext| {
        let photo = photo.clone();
        update(cx, &mut |workspace, window, cx| {
            workspace.insert_pictures(vec![Picture::File(photo.clone())], window, cx);
        });
    };
    let clear = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press("cmd-a", cx))
            .unwrap();
        cx.update_window(window, |_, window, cx| window.press("backspace", cx))
            .unwrap();
        settle(window, cx);
    };

    // As the app comes, a copy goes into a folder beside the document, and
    // the document calls it by the way there, which a move of both keeps.
    assert_eq!(
        cx.update(|cx| workspace.read(cx).image_placement()),
        ImagePlacement::BesideDocument
    );
    insert(cx);
    assert_eq!(text(&workspace, cx), "![photo 1](assets/photo%201.png)");
    let copy = folder("notes").join("assets").join("photo 1.png");
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "a picture");
    // The same picture again is the same copy, not a second one.
    clear(cx);
    insert(cx);
    assert_eq!(text(&workspace, cx), "![photo 1](assets/photo%201.png)");
    assert_eq!(
        std::fs::read_dir(copy.parent().unwrap()).unwrap().count(),
        1
    );

    // The folder can be given another name.
    clear(cx);
    update(cx, &mut |workspace, window, cx| {
        workspace.set_image_folder_name("图片", window, cx);
    });
    assert_eq!(Settings::load().image_folder_name, "图片");
    insert(cx);
    assert_eq!(text(&workspace, cx), "![photo 1](图片/photo%201.png)");
    assert!(folder("notes").join("图片").join("photo 1.png").is_file());

    // Left where it is, the document names the place it has.
    clear(cx);
    update(cx, &mut |workspace, _, cx| {
        workspace.set_image_placement(ImagePlacement::Keep, cx);
    });
    assert_eq!(Settings::load().image_placement, ImagePlacement::Keep);
    insert(cx);
    let whole = photo.to_string_lossy().replace(' ', "%20");
    assert_eq!(text(&workspace, cx), format!("![photo 1]({whole})"));

    // One folder for all documents takes a copy wherever the document is.
    clear(cx);
    let all = folder("all");
    update(cx, &mut |workspace, _, cx| {
        workspace.set_image_folder(Some(all.clone()), cx);
        workspace.set_image_placement(ImagePlacement::Folder, cx);
    });
    assert_eq!(
        Settings::load().image_folder.as_deref(),
        Some(all.as_path())
    );
    insert(cx);
    let kept = all.join("photo 1.png");
    assert!(kept.is_file());
    assert_eq!(
        text(&workspace, cx),
        format!("![photo 1]({})", kept.to_string_lossy().replace(' ', "%20"))
    );

    // Handed to a command, the document gets the address it says...
    clear(cx);
    update(cx, &mut |workspace, window, cx| {
        workspace.set_image_placement(ImagePlacement::Upload, cx);
        workspace.set_image_upload_command(
            "echo Upload Success: https://img.example.com/up.png #",
            window,
            cx,
        );
    });
    assert!(
        Settings::load()
            .image_upload_command
            .starts_with("echo Upload")
    );
    insert(cx);
    assert_eq!(
        text(&workspace, cx),
        "![photo 1](https://img.example.com/up.png)"
    );
    // ...and where the command fails, the picture is still put in, from
    // where it is.
    clear(cx);
    update(cx, &mut |workspace, window, cx| {
        workspace.set_image_upload_command("false", window, cx);
    });
    insert(cx);
    assert_eq!(text(&workspace, cx), format!("![photo 1]({whole})"));

    // Several go in one after another, a paragraph each; what is dropped
    // on the window and is a picture goes the same way.
    clear(cx);
    let second =
        fasttext::paths::canonical(&scratch.file("elsewhere/b.png", "another")).unwrap();
    update(cx, &mut |workspace, window, cx| {
        workspace.set_image_placement(ImagePlacement::BesideDocument, cx);
        workspace.set_image_folder_name("assets", window, cx);
        workspace.take_dropped(vec![photo.clone(), second.clone()], window, cx);
    });
    assert_eq!(
        text(&workspace, cx),
        "![photo 1](assets/photo%201.png)\n\n![b](assets/b.png)"
    );
    assert_eq!(cx.update(|cx| workspace.read(cx).document_count()), 1);

    // A document that has no file yet has nothing to be beside: the picture
    // stays where it is.
    dispatch(NewDocument, window, cx);
    insert(cx);
    assert_eq!(text(&workspace, cx), format!("![photo 1]({whole})"));
}

#[gpui_kit::test]
fn a_picture_on_the_clipboard_is_pasted_as_a_picture(cx: &mut TestAppContext) {
    let scratch = Scratch::new("paste-picture");
    let note = scratch.file("note.md", "");
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    open(&note, &workspace, window, cx);
    let paste = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press("cmd-v", cx))
            .unwrap();
        settle(window, cx);
    };

    // Text is pasted as text, as ever.
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("words ".into()));
    paste(cx);
    assert_eq!(text(&workspace, cx), "words ");

    // A picture is kept as a file beside the document, and linked to.
    let bytes = b"not really a png".to_vec();
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(&gpui_kit::Image {
        format: gpui_kit::ImageFormat::Png,
        bytes: bytes.clone(),
        id: 1,
    }));
    paste(cx);
    let written = text(&workspace, cx);
    let assets = fasttext::paths::canonical(scratch.dir()).unwrap().join("assets");
    let kept: Vec<_> = std::fs::read_dir(&assets)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    let name = kept[0].file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("pasted-") && name.ends_with(".png"),
        "{name}"
    );
    assert_eq!(std::fs::read(&kept[0]).unwrap(), bytes);
    let title = name.trim_end_matches(".png");
    assert_eq!(written, format!("words ![{title}](assets/{name})"));

    // A file copied in the file manager comes with its name as text, for
    // editors that can paste nothing else. It is the file that is pasted:
    // a picture as a picture, kept as the settings say...
    let copied = |paths: Vec<PathBuf>| {
        let names = paths
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("\n");
        gpui_kit::ClipboardItem {
            entries: vec![
                gpui_kit::ClipboardEntry::ExternalPaths(gpui_kit::ExternalPaths(paths.into())),
                gpui_kit::ClipboardEntry::String(gpui_kit::ClipboardString::new(names)),
            ],
        }
    };
    cx.update_window(window, |_, window, cx| window.press("cmd-a", cx))
        .unwrap();
    cx.update_window(window, |_, window, cx| window.press("backspace", cx))
        .unwrap();
    settle(window, cx);
    let photo =
        fasttext::paths::canonical(&scratch.file("elsewhere/shot.png", "a screenshot")).unwrap();
    cx.write_to_clipboard(copied(vec![photo]));
    paste(cx);
    assert_eq!(text(&workspace, cx), "![shot](assets/shot.png)");
    assert_eq!(
        std::fs::read_to_string(assets.join("shot.png")).unwrap(),
        "a screenshot"
    );
    // ...and any other file as a link to it, not as its bare name.
    cx.update_window(window, |_, window, cx| window.press("cmd-a", cx))
        .unwrap();
    cx.update_window(window, |_, window, cx| window.press("backspace", cx))
        .unwrap();
    settle(window, cx);
    let report =
        fasttext::paths::canonical(&scratch.file("report 2026.pdf", "a report")).unwrap();
    cx.write_to_clipboard(copied(vec![report.clone()]));
    paste(cx);
    assert_eq!(text(&workspace, cx), "[report 2026.pdf](report%202026.pdf)");

    // The caret is left right after the link, and the link is known to
    // lead to that file: what the right click offers to open or show.
    let linked =
        |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).linked_file_at_caret(cx));
    assert_eq!(linked(cx), Some(report));
    // A link to somewhere on the network leads to no file, and neither
    // does plain text.
    type_text(" and [site](https://example.com)", window, cx);
    assert_eq!(linked(cx), None);
    type_text(" words", window, cx);
    assert_eq!(linked(cx), None);
}

#[gpui_kit::test]
fn the_editing_page_says_what_is_done_with_pictures(cx: &mut TestAppContext) {
    use fasttext::settings::ImagePlacement;

    let (window, workspace) = open_workspace(cx);
    let click = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.click(id, cx))
            .unwrap();
        settle(window, cx);
    };
    let has = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.try_find(id).is_some())
            .unwrap()
    };
    let placement = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).image_placement());
    click("settings-button", cx);
    click("settings-editor", cx);

    // What the choice in effect needs is under it; what the others need is
    // out of the way.
    assert_eq!(placement(cx), ImagePlacement::BesideDocument);
    assert!(has("image-folder-name", cx) && !has("image-upload-command", cx));
    click("image-upload", cx);
    assert_eq!(placement(cx), ImagePlacement::Upload);
    assert_eq!(Settings::load().image_placement, ImagePlacement::Upload);
    assert!(has("image-upload-command", cx) && !has("image-folder-name", cx));
    // The command is typed, and kept when the settings are left.
    click("image-upload-command", cx);
    type_text("picgo upload", window, cx);
    click("image-folder-choice", cx);
    assert_eq!(Settings::load().image_upload_command, "picgo upload");
    assert_eq!(placement(cx), ImagePlacement::Folder);
    assert!(has("image-folder", cx) && has("choose-image-folder", cx));
    // The one folder is the usual one until another is chosen.
    assert!(!has("reset-image-folder", cx));
    assert_eq!(
        cx.update(|cx| workspace.read(cx).image_folder()),
        fasttext::pictures::default_folder()
    );
    click("image-keep", cx);
    assert_eq!(placement(cx), ImagePlacement::Keep);
    assert!(!has("image-folder", cx) && !has("image-folder-name", cx));

    // Pictures on the network are shown unless that is switched off.
    assert!(cx.update(|cx| workspace.read(cx).shows_remote_images()));
    click("remote-images", cx);
    assert!(!cx.update(|cx| workspace.read(cx).shows_remote_images()));
    assert!(!Settings::load().remote_images);
}

#[gpui_kit::test]
fn a_command_is_given_another_key_by_pressing_it(cx: &mut TestAppContext) {
    let scratch = Scratch::new("shortcuts");
    let path = scratch.file("note.md", "text");
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    open(&path, &workspace, window, cx);
    let press = |key: &str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press(key, cx))
            .unwrap();
        settle(window, cx);
    };
    let click = |id: &'static str, cx: &mut TestAppContext| {
        reveal_in_settings(id, window, cx);
        cx.update_window(window, |_, window, cx| window.click(id, cx))
            .unwrap();
        settle(window, cx);
    };
    let recording =
        |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).recording_key_for());
    let trouble = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            workspace
                .read(cx)
                .key_trouble()
                .map(|(id, why)| (id, why.to_string()))
        })
    };
    let key_of = |id: &str, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let workspace = workspace.read(cx);
            workspace
                .command_key(fasttext::actions::command(id).unwrap())
                .to_string()
        })
    };
    let open_shortcuts = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.click("settings-button", cx))
            .unwrap();
        settle(window, cx);
        cx.update_window(window, |_, window, cx| {
            window.click("settings-shortcuts", cx)
        })
        .unwrap();
        settle(window, cx);
    };
    let close_settings = |cx: &mut TestAppContext| dispatch(ToggleSettings, window, cx);

    // As the app comes, bold is on ⌘B.
    press("cmd-a", cx);
    press("cmd-b", cx);
    assert_eq!(text(&workspace, cx), "**text**");
    press("cmd-a", cx);
    press("cmd-b", cx);
    assert_eq!(text(&workspace, cx), "text");

    // Its key in the list is pressed, and the next keys go to it instead
    // of doing what they are bound to.
    open_shortcuts(cx);
    assert_eq!(key_of("bold", cx), "cmd-b");
    click("key-bold", cx);
    assert_eq!(recording(cx), Some("bold"));
    // One another command has is not taken from it, nor does it act...
    press("cmd-n", cx);
    assert_eq!(cx.update(|cx| workspace.read(cx).document_count()), 1);
    let (id, why) = trouble(cx).unwrap();
    assert_eq!(id, "bold");
    assert!(why.contains("新建"), "{why}");
    assert_eq!(recording(cx), Some("bold"));
    // ...a letter by itself is no shortcut, and the editor keeps its own.
    press("b", cx);
    assert!(trouble(cx).unwrap().1.contains("一起按"));
    press("cmd-c", cx);
    assert!(trouble(cx).unwrap().1.contains("编辑器"));
    assert_eq!(key_of("bold", cx), "cmd-b");
    // Escape gives the waiting up, and the settings stay open.
    press("escape", cx);
    assert_eq!(recording(cx), None);
    assert_eq!(trouble(cx), None);
    assert!(cx.update(|cx| workspace.read(cx).settings_are_open()));

    // A key that is free becomes the command's, and is remembered.
    click("key-bold", cx);
    press("cmd-shift-b", cx);
    assert_eq!(recording(cx), None);
    assert_eq!(key_of("bold", cx), "cmd-shift-b");
    assert_eq!(
        Settings::load().keys.get("bold").map(String::as_str),
        Some("cmd-shift-b")
    );
    close_settings(cx);
    press("cmd-a", cx);
    press("cmd-b", cx);
    assert_eq!(text(&workspace, cx), "text");
    press("cmd-shift-b", cx);
    assert_eq!(text(&workspace, cx), "**text**");

    // The key it left is free for another command.
    open_shortcuts(cx);
    click("key-italic", cx);
    press("cmd-b", cx);
    assert_eq!(key_of("italic", cx), "cmd-b");
    // Bold cannot have it back while italics hold it.
    click("reset-key-bold", cx);
    assert!(trouble(cx).unwrap().1.contains("斜体"));
    assert_eq!(key_of("bold", cx), "cmd-shift-b");
    // Backspace leaves a command without a key.
    click("key-italic", cx);
    press("backspace", cx);
    assert_eq!(key_of("italic", cx), "");
    assert_eq!(
        Settings::load().keys.get("italic").map(String::as_str),
        Some("")
    );
    click("reset-key-bold", cx);
    assert_eq!(key_of("bold", cx), "cmd-b");
    assert!(!Settings::load().keys.contains_key("bold"));
    close_settings(cx);
    press("cmd-a", cx);
    press("cmd-i", cx);
    assert_eq!(text(&workspace, cx), "**text**");
    press("cmd-b", cx);
    assert_eq!(text(&workspace, cx), "text");

    // All of them go back at once.
    open_shortcuts(cx);
    click("reset-all-keys", cx);
    assert!(Settings::load().keys.is_empty());
    assert_eq!(key_of("italic", cx), "cmd-i");
    close_settings(cx);
    press("cmd-a", cx);
    press("cmd-i", cx);
    assert_eq!(text(&workspace, cx), "*text*");
}

#[gpui_kit::test]
fn the_keys_the_user_gave_commands_are_there_when_the_app_starts(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_with(
        |settings, _| {
            settings.view_mode = ViewMode::Editor;
            settings.keys.insert("bold".into(), "cmd-shift-b".into());
            settings.keys.insert("italic".into(), String::new());
        },
        cx,
    );
    let press = |key: &str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press(key, cx))
            .unwrap();
        settle(window, cx);
    };
    type_text("text", window, cx);
    press("cmd-a", cx);
    // The keys they come with are theirs no longer.
    press("cmd-b", cx);
    press("cmd-i", cx);
    assert_eq!(text(&workspace, cx), "text");
    press("cmd-shift-b", cx);
    assert_eq!(text(&workspace, cx), "**text**");
}

#[gpui_kit::test]
fn a_document_is_the_folders_or_by_itself_by_how_it_was_opened(cx: &mut TestAppContext) {
    let scratch = Scratch::new("close-folder");
    let note = scratch.file("a.md", "# A\n");
    scratch.file("b.md", "# B\n");
    let (window, workspace) = open_workspace(cx);
    let click = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.click(id, cx))
            .unwrap();
        settle(window, cx);
    };
    let has = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.try_find(id).is_some())
            .unwrap()
    };
    let folder = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            workspace
                .read(cx)
                .folder()
                .map(|folder| folder.to_path_buf())
        })
    };
    // a.md is the first in the folder.
    let has_unsaved = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            window.try_find(("unsaved-in-folder", 0usize)).is_some()
        })
        .unwrap()
    };

    let listed = |name: &str, cx: &mut TestAppContext| {
        let id = document_id(name, &workspace, cx);
        cx.update_window(window, |_, window, _| {
            window.try_find(("open-document", id)).is_some()
        })
        .unwrap()
    };

    // With no folder its tab is the way to one, and nothing else.
    click("sidebar-files", cx);
    assert!(has("open-folder", cx) && !has("open-documents", cx));
    assert!(!has("close-folder", cx));

    // As a click on a file in the folder opens it.
    let pick = |path: &Path, cx: &mut TestAppContext| {
        let path = path.to_path_buf();
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.open_file_of_folder(path, window, cx)
            });
        })
        .unwrap();
        settle(window, cx);
    };
    let count = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).documents().len());

    open(scratch.dir(), &workspace, window, cx);
    pick(&note, cx);
    assert!(folder(cx).is_some());
    assert!(has("close-folder", cx) && has("folder", cx) && !has("open-folder", cx));
    // What is open of the folder is marked in it, and if unsaved says so.
    assert!(!has_unsaved(cx));
    type_text("x", window, cx);
    assert!(has_unsaved(cx));
    dispatch(Save, window, cx);
    assert!(!has_unsaved(cx));

    // The tab of files lists what was opened by itself, not what was
    // picked in the folder: that is the folder's.
    let elsewhere = Scratch::new("close-folder-elsewhere");
    let other = elsewhere.file("c.md", "# C\n");
    open(&other, &workspace, window, cx);
    assert!(has("open-documents", cx) && !has("folder", cx));
    assert!(listed("c.md", cx) && !listed("a.md", cx));

    // It goes by how a file was opened, not by where it is. A file of the
    // folder opened by itself is a file by itself: it has its row on the
    // tab of files.
    let b = scratch.dir().join("b.md");
    open(&b, &workspace, window, cx);
    assert!(has("open-documents", cx) && listed("b.md", cx));
    // One open already is shown, not opened again, and stays what it was:
    // picked in the folder first, a.md is the folder's when it is asked
    // for by itself, and b.md a file by itself when it is picked.
    open(&note, &workspace, window, cx);
    assert_eq!(open_names(&workspace, cx).1, "a.md");
    assert!(has("folder", cx) && !has("open-documents", cx));
    pick(&b, cx);
    assert_eq!(open_names(&workspace, cx).1, "b.md");
    assert!(has("open-documents", cx) && listed("b.md", cx));
    assert_eq!(count(cx), 3);

    // The sidebar follows the document shown: a tab of a file opened by
    // itself brings up the tab of files, one of the folder's the folder.
    for (name, files_tab) in [("c.md", true), ("a.md", false), ("b.md", true)] {
        let id = document_id(name, &workspace, cx);
        cx.update_window(window, |_, window, cx| window.click(("tab", id), cx))
            .unwrap();
        settle(window, cx);
        assert_eq!(open_names(&workspace, cx).1, name);
        assert_eq!(has("open-documents", cx), files_tab, "{name}");
        assert_eq!(has("folder", cx), !files_tab, "{name}");
    }

    // A new name leaves it what it was.
    let a = document_id("a.md", &workspace, cx);
    dispatch(
        RenameDocument {
            about: Some(a.as_u64()),
            in_list: false,
        },
        window,
        cx,
    );
    type_text("renamed", window, cx);
    cx.update_window(window, |_, window, cx| window.press("enter", cx))
        .unwrap();
    settle(window, cx);
    assert!(scratch.dir().join("renamed.md").is_file() && !note.exists());
    click("sidebar-open-documents", cx);
    assert!(!listed("renamed.md", cx));

    // The folder goes from the sidebar and from what is remembered, and
    // what was picked in it is closed with it. The files opened by
    // themselves stay, the one that is in the folder too, and nothing on
    // disk is touched.
    dispatch(CloseFolder, window, cx);
    assert_eq!(folder(cx), None);
    assert_eq!(Settings::load().folder, None);
    let (names, _) = open_names(&workspace, cx);
    assert_eq!(names, ["c.md", "b.md"]);
    assert!(has("open-documents", cx) && listed("c.md", cx) && listed("b.md", cx));
    click("sidebar-files", cx);
    assert!(has("open-folder", cx) && !has("folder", cx) && !has("close-folder", cx));
    assert!(b.is_file());
    assert_eq!(
        std::fs::read_to_string(scratch.dir().join("renamed.md")).unwrap(),
        "x# A\n"
    );

    // Another folder is opened beside one, whose documents stay: a folder
    // goes when it is closed, and takes its own documents and no others.
    let second = Scratch::new("close-folder-second");
    let d = second.file("d.md", "# D\n");
    open(scratch.dir(), &workspace, window, cx);
    pick(&scratch.dir().join("renamed.md"), cx);
    assert_eq!(count(cx), 3);
    open(second.dir(), &workspace, window, cx);
    assert_eq!(open_names(&workspace, cx).0, ["c.md", "b.md", "renamed.md"]);
    let folders = |cx: &mut TestAppContext| -> Vec<String> {
        cx.update(|cx| {
            workspace
                .read(cx)
                .folders()
                .iter()
                .map(|folder| folder.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        })
    };
    let (one, two) = (
        scratch
            .dir()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        second
            .dir()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
    );
    assert_eq!(folders(cx), [one.clone(), two.clone()]);
    // The one opened last lists its files; the other is a row above it.
    assert_eq!(folder(cx).as_deref(), Some(second.dir()));
    assert!(
        cx.update_window(window, |_, window, _| {
            window.try_find(("other-folder", 0usize)).is_some()
        })
        .unwrap()
    );
    pick(&d, cx);
    assert_eq!(count(cx), 4);

    // Showing a document of the other folder has that folder list its
    // files, so that the document is found in the list.
    open(&scratch.dir().join("renamed.md"), &workspace, window, cx);
    assert_eq!(folder(cx).as_deref(), Some(scratch.dir()));
    // A press on the row of a folder does the same.
    cx.update_window(window, |_, window, cx| {
        window.click(("other-folder", 1usize), cx)
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(folder(cx).as_deref(), Some(second.dir()));

    // Closed, the second takes its document with it, and the first lists
    // its files in its place, its own document still open.
    dispatch(CloseFolder, window, cx);
    assert_eq!(open_names(&workspace, cx).0, ["c.md", "b.md", "renamed.md"]);
    assert_eq!(folders(cx), [one]);
    assert_eq!(folder(cx).as_deref(), Some(scratch.dir()));
    dispatch(CloseFolder, window, cx);
    assert_eq!(open_names(&workspace, cx).0, ["c.md", "b.md"]);

    // Asked again with none, nothing happens.
    dispatch(CloseFolder, window, cx);
    assert_eq!(folder(cx), None);
    assert!(folders(cx).is_empty());
}

#[gpui_kit::test]
fn files_and_folders_are_made_in_the_folder_after_asking_their_names(cx: &mut TestAppContext) {
    let scratch = Scratch::new("new-entries");
    let note = scratch.file("a.md", "# A\n");
    let root = scratch.dir().to_path_buf();
    std::fs::create_dir_all(root.join("sub")).unwrap();
    scratch.file("sub/b.md", "# B\n");
    let (window, workspace) = open_workspace(cx);
    let press = |key: &str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press(key, cx))
            .unwrap();
        settle(window, cx);
    };
    let showing = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            workspace
                .read(cx)
                .active_document()
                .read(cx)
                .path()
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
        })
    };
    open(&root, &workspace, window, cx);
    open(&note, &workspace, window, cx);
    assert!(!has("naming", window, cx));

    // The key asks for a name where the document showing is; the name
    // offered is chosen, so typing replaces it, and Return makes the file
    // and opens it.
    press("cmd-alt-n", cx);
    assert!(has("naming", window, cx));
    type_text("日记", window, cx);
    press("enter", cx);
    assert!(!has("naming", window, cx));
    assert!(root.join("日记.md").is_file());
    assert_eq!(showing(cx).as_deref(), Some("日记.md"));
    assert_eq!(text(&workspace, cx), "");

    // A right click on a folder makes it there.
    dispatch(
        NewFile {
            within: Some(root.join("sub")),
        },
        window,
        cx,
    );
    type_text("c", window, cx);
    press("enter", cx);
    assert!(root.join("sub/c.md").is_file());
    assert_eq!(showing(cx).as_deref(), Some("c.md"));

    // From a document in a folder, a new folder goes beside it; nothing
    // opens, and the empty folder is listed.
    dispatch(NewFolder::HERE, window, cx);
    type_text("草稿", window, cx);
    press("enter", cx);
    assert!(root.join("sub/草稿").is_dir());
    assert_eq!(showing(cx).as_deref(), Some("c.md"));

    // A name that is taken is said so, and the field stays to change it.
    dispatch(
        NewFile {
            within: Some(root.clone()),
        },
        window,
        cx,
    );
    type_text("a", window, cx);
    press("enter", cx);
    assert!(has("naming", window, cx));
    assert_eq!(std::fs::read_to_string(&note).unwrap(), "# A\n");
    // Escape puts it away and makes nothing.
    type_text("bc", window, cx);
    press("escape", cx);
    assert!(!has("naming", window, cx));
    assert!(!root.join("abc.md").exists());

    // The buttons at the head of the folder ask too.
    click("new-folder", window, cx);
    assert!(has("naming", window, cx));
    press("escape", cx);

    // With no folder, a new file is a new document, and a new folder
    // nothing.
    dispatch(CloseFolder, window, cx);
    // What the folder leaves behind is written in, so that a new document
    // is one more and not the same untouched one.
    type_text("kept", window, cx);
    let documents = cx.update(|cx| workspace.read(cx).documents().len());
    dispatch(NewFolder::HERE, window, cx);
    assert!(!has("naming", window, cx));
    dispatch(NewFile::HERE, window, cx);
    assert!(!has("naming", window, cx));
    assert_eq!(
        cx.update(|cx| workspace.read(cx).documents().len()),
        documents + 1
    );
    assert_eq!(showing(cx), None);
}

#[gpui_kit::test]
fn an_empty_folder_offers_a_first_note_and_no_folder_the_way_to_one(cx: &mut TestAppContext) {
    let scratch = Scratch::new("empty-folder");
    let (window, workspace) = open_workspace(cx);
    click("sidebar-files", window, cx);

    // With no folder, the way to one stands a way down the tab, not at
    // the top of it.
    let (hint, button) = cx
        .update_window(window, |_, window, _| {
            (
                window.find("folder-hint").bounds(),
                window.find("open-folder").bounds(),
            )
        })
        .unwrap();
    assert!(
        button.top() - hint.top() > hint.size.height / 4.,
        "{hint:?} {button:?}"
    );

    open(scratch.dir(), &workspace, window, cx);
    assert!(has("empty-folder", window, cx));
    click("new-file-in-empty-folder", window, cx);
    assert!(has("naming", window, cx) && !has("empty-folder", window, cx));
    type_text("first", window, cx);
    cx.update_window(window, |_, window, cx| window.press("enter", cx))
        .unwrap();
    settle(window, cx);
    assert!(scratch.dir().join("first.md").is_file());
    assert!(!has("empty-folder", window, cx));
}

#[gpui_kit::test]
fn a_file_keeps_the_line_endings_it_came_with(cx: &mut TestAppContext) {
    use fasttext::{document::LineEnding, settings::LineEndings};

    let scratch = Scratch::new("line-endings");
    let path = scratch.file("windows.md", "one\r\ntwo\r\n");
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    open(&path, &workspace, window, cx);
    let press = |key: &str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press(key, cx))
            .unwrap();
        settle(window, cx);
    };
    let ending = |cx: &mut TestAppContext| {
        cx.update(|cx| workspace.read(cx).active_document().read(cx).line_ending())
    };
    let on_disk = || std::fs::read_to_string(&path).unwrap();

    // The editors hold every line as ending in a line feed alone, and
    // opening the file changed nothing.
    assert_eq!(text(&workspace, cx), "one\ntwo\n");
    assert!(!is_dirty(&workspace, cx));
    assert_eq!(ending(cx), LineEnding::CrLf);

    // What is typed is written with the endings the file has: not one
    // line of it ends another way.
    type_text("zero\n", window, cx);
    press("cmd-s", cx);
    assert_eq!(on_disk(), "zero\r\none\r\ntwo\r\n");
    assert!(!is_dirty(&workspace, cx));

    // Asked to, files are written with line feeds whatever they had.
    cx.update_window(window, |_, _, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_line_endings(LineEndings::Lf, cx);
        });
    })
    .unwrap();
    assert_eq!(Settings::load().line_endings, LineEndings::Lf);
    type_text("x", window, cx);
    press("cmd-s", cx);
    assert_eq!(on_disk(), "zero\nxone\ntwo\n");
    assert_eq!(ending(cx), LineEnding::Lf);
}

#[gpui_kit::test]
fn a_file_written_by_something_else_is_taken_or_asked_about(cx: &mut TestAppContext) {
    let scratch = Scratch::new("disk");
    let path = scratch.file("note.md", "one");
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    open(&path, &workspace, window, cx);
    let look = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| workspace.check_disk(window, cx));
        })
        .unwrap();
        settle(window, cx);
    };
    let save = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press("cmd-s", cx))
            .unwrap();
        settle(window, cx);
    };
    let answer = |answer: &str, cx: &mut TestAppContext| {
        assert!(cx.has_pending_prompt(), "nothing was asked");
        cx.simulate_prompt_answer(answer);
        settle(window, cx);
    };
    let on_disk = || std::fs::read_to_string(&path).unwrap();
    let elsewhere = |written: &str| std::fs::write(&path, written).unwrap();

    // Nothing unsaved here: the document takes what the file now holds.
    elsewhere("two, from elsewhere");
    look(cx);
    assert_eq!(text(&workspace, cx), "two, from elsewhere");
    assert!(!is_dirty(&workspace, cx));
    assert!(!cx.has_pending_prompt());
    // A file written again with what it held has not changed.
    elsewhere("two, from elsewhere");
    look(cx);
    assert!(!is_dirty(&workspace, cx) && !cx.has_pending_prompt());

    // With changes here that are not saved, the user is asked, and until
    // they answer nothing is touched.
    type_text("mine ", window, cx);
    let mine = text(&workspace, cx);
    assert!(mine.contains("mine "), "{mine}");
    elsewhere("three, written elsewhere");
    look(cx);
    assert_eq!(text(&workspace, cx), mine);
    // Looked at again before the answer, it is not asked twice.
    look(cx);
    answer("保留我的修改", cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(text(&workspace, cx), mine);
    assert!(is_dirty(&workspace, cx));
    assert_eq!(on_disk(), "three, written elsewhere");
    // Having said so, a save writes them without asking again.
    save(cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(on_disk(), mine);
    assert!(!is_dirty(&workspace, cx));

    // A save that would write over what something else wrote asks first.
    type_text("more ", window, cx);
    let more = text(&workspace, cx);
    elsewhere("four, written elsewhere!");
    save(cx);
    answer("取消", cx);
    assert_eq!(on_disk(), "four, written elsewhere!");
    assert_eq!(text(&workspace, cx), more);
    assert!(is_dirty(&workspace, cx));
    // Loading what the file holds takes its text, and nothing is unsaved.
    save(cx);
    answer("载入磁盘上的版本", cx);
    assert_eq!(text(&workspace, cx), "four, written elsewhere!");
    assert!(!is_dirty(&workspace, cx));
    assert_eq!(on_disk(), "four, written elsewhere!");
    // Writing over it is the user's to say as well.
    type_text("last ", window, cx);
    let last = text(&workspace, cx);
    elsewhere("five, elsewhere");
    save(cx);
    answer("覆盖", cx);
    assert_eq!(on_disk(), last);
    assert!(!is_dirty(&workspace, cx));

    // Told not to take files by itself, it asks about those as well.
    cx.update_window(window, |_, _, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_reload_changed_files(false, cx);
        });
    })
    .unwrap();
    assert!(!Settings::load().reload_changed_files);
    elsewhere("six, written elsewhere!!");
    look(cx);
    assert_eq!(text(&workspace, cx), last);
    answer("载入磁盘上的版本", cx);
    assert_eq!(text(&workspace, cx), "six, written elsewhere!!");
    assert!(!is_dirty(&workspace, cx));
}

/// The open documents as a restart would have to bring them back: the name
/// of each one's file, its text and whether it has unsaved changes, and
/// which of them is showing.
fn open_documents(
    workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
    cx: &mut TestAppContext,
) -> (Vec<(Option<String>, String, bool)>, usize) {
    cx.update(|cx| {
        let workspace = workspace.read(cx);
        let showing = workspace.active_document();
        let mut active = 0;
        let documents = workspace
            .open_documents()
            .enumerate()
            .map(|(ix, document)| {
                if document == showing {
                    active = ix;
                }
                let document = document.read(cx);
                (
                    document
                        .path()
                        .and_then(|path| path.file_name())
                        .map(|name| name.to_string_lossy().into_owned()),
                    document.text(cx).to_string(),
                    document.is_dirty(),
                )
            })
            .collect();
        (documents, active)
    })
}

/// A window opened on the settings as they are, as the app starting again.
fn start_again(
    cx: &mut TestAppContext,
) -> (
    gpui_kit::AnyWindowHandle,
    gpui_kit::Entity<fasttext::workspace::Workspace>,
) {
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |window, cx| {
            cx.new(|cx| fasttext::workspace::Workspace::new(window, cx))
        })
        .expect("the window opens")
    });
    settle(window, cx);
    (window, workspace)
}

#[gpui_kit::test]
fn what_was_open_comes_back_with_what_was_not_saved(cx: &mut TestAppContext) {
    let scratch = Scratch::new("session");
    let a = scratch.file("a.md", "alpha");
    let b = scratch.file("b.md", "beta");
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    open(&a, &workspace, window, cx);
    open(&b, &workspace, window, cx);
    type_text("draft ", window, cx);
    dispatch(NewDocument, window, cx);
    type_text("no file yet", window, cx);
    let before = open_documents(&workspace, cx);
    assert_eq!(
        before,
        (
            vec![
                (Some("a.md".into()), "alpha".into(), false),
                (Some("b.md".into()), "draft beta".into(), true),
                (None, "no file yet".into(), true),
            ],
            2
        )
    );
    // It is written down a moment after it changes, not at every key, and
    // nothing of it is saved to the documents' own files.
    cx.executor().advance_clock(Duration::from_millis(1500));
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "beta");

    // Started again, without the first having been closed in order, as
    // after a crash: everything is back, unsaved where it was unsaved.
    let (_, again) = start_again(cx);
    assert_eq!(open_documents(&again, cx), before);

    // A file that is gone by then comes back as the draft there was of it.
    std::fs::remove_file(&b).unwrap();
    let (_, without) = start_again(cx);
    assert_eq!(
        open_documents(&without, cx),
        (
            vec![
                (Some("a.md".into()), "alpha".into(), false),
                (None, "draft beta".into(), true),
                (None, "no file yet".into(), true),
            ],
            2
        )
    );
    std::fs::write(&b, "beta").unwrap();

    // Switched off, nothing is kept and nothing comes back.
    cx.update_window(window, |_, _, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_restore_documents(false, cx);
        });
    })
    .unwrap();
    assert!(!Settings::load().restore_documents);
    let kept = Settings::directory().unwrap().join("session.json");
    assert!(!kept.exists());
    let (_, fresh) = start_again(cx);
    assert_eq!(
        open_documents(&fresh, cx),
        (vec![(None, String::new(), false)], 0)
    );
}

#[gpui_kit::test]
fn how_a_document_was_opened_outlasts_a_restart_and_ends_with_a_save_elsewhere(
    cx: &mut TestAppContext,
) {
    let scratch = Scratch::new("origin");
    let a = scratch.file("a.md", "alpha");
    let b = scratch.file("b.md", "beta");
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    open(scratch.dir(), &workspace, window, cx);
    // One picked in the folder, one of the same folder opened by itself.
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_file_of_folder(a.clone(), window, cx)
        });
    })
    .unwrap();
    settle(window, cx);
    open(&b, &workspace, window, cx);
    let of_folder = |workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
                     cx: &mut TestAppContext| {
        cx.update(|cx| {
            let workspace = workspace.read(cx);
            workspace
                .open_documents()
                .map(|document| {
                    let name = document
                        .read(cx)
                        .path()
                        .and_then(|path| path.file_name())
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    (name, workspace.is_of_folder(document))
                })
                .collect::<Vec<_>>()
        })
    };
    let as_opened = vec![("a.md".to_string(), true), ("b.md".to_string(), false)];
    assert_eq!(of_folder(&workspace, cx), as_opened);

    // The app started again: each is what it was, though both are files
    // of the folder that is shown again.
    cx.update_window(window, |_, _, cx| {
        workspace.update(cx, |workspace, cx| workspace.remember_session(cx));
    })
    .unwrap();
    let (again_window, again) = start_again(cx);
    assert!(cx.update(|cx| again.read(cx).folder().is_some()));
    assert_eq!(of_folder(&again, cx), as_opened);

    // Saved to somewhere outside the folder, the folder's document is the
    // folder's no longer: closing the folder leaves it open.
    let elsewhere = Scratch::new("origin-elsewhere");
    let moved = elsewhere.dir().join("moved.md");
    cx.update_window(again_window, |_, window, cx| {
        again.update(cx, |workspace, cx| {
            workspace.open_file_of_folder(a.clone(), window, cx)
        });
    })
    .unwrap();
    settle(again_window, cx);
    dispatch(SaveAs, again_window, cx);
    cx.simulate_new_path_selection(move |_| Some(moved));
    settle(again_window, cx);
    assert_eq!(
        of_folder(&again, cx),
        [("moved.md".to_string(), false), ("b.md".to_string(), false)]
    );
    dispatch(CloseFolder, again_window, cx);
    assert_eq!(cx.update(|cx| again.read(cx).documents().len()), 2);
}

#[gpui_kit::test]
fn what_the_user_chose_not_to_save_does_not_come_back(cx: &mut TestAppContext) {
    let scratch = Scratch::new("session-quit");
    let a = scratch.file("a.md", "alpha");
    let b = scratch.file("b.md", "beta");
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    open(&a, &workspace, window, cx);
    type_text("kept ", window, cx);
    open(&b, &workspace, window, cx);
    type_text("dropped ", window, cx);
    dispatch(NewDocument, window, cx);
    type_text("a draft let go", window, cx);

    // Quitting asks about each unsaved document, as it always did.
    dispatch(Quit, window, cx);
    for answer in ["保存", "不保存", "不保存"] {
        assert!(cx.has_pending_prompt(), "nothing was asked before {answer}");
        cx.simulate_prompt_answer(answer);
        settle(window, cx);
    }
    assert!(!cx.has_pending_prompt());
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "kept alpha");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "beta");

    // What comes back is the files, as they are on disk: the changes the
    // user let go are gone, and so is the draft.
    let kept = Settings::directory().unwrap().join("session.json");
    let session: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(kept).unwrap()).unwrap();
    let documents = session["documents"].as_array().unwrap();
    let names: Vec<_> = documents
        .iter()
        .map(|document| {
            std::path::Path::new(document["path"].as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(names, ["a.md", "b.md"]);
    assert!(documents.iter().all(|document| document["draft"].is_null()));
}

#[gpui_kit::test]
fn what_can_be_done_to_a_selection_is_offered_over_it(cx: &mut TestAppContext) {
    // As the app comes nothing floats over a selection: what can be done
    // to it is in the right-click menu. A window on those settings first.
    let (plain, at_rest) = open_workspace_in(ViewMode::Editor, cx);
    type_text("some words here", plain, cx);
    select(5..10, &at_rest, cx);
    settle(plain, cx);
    assert!(
        !cx.update_window(plain, |_, window, _| window
            .try_find("selection-toolbar")
            .is_some())
            .unwrap()
    );
    assert!(!Settings::default().selection_toolbar);
    assert!(!Settings::default().assistant_on_selection);

    // Switched on, for those who would have it: the bar and the way to
    // the assistant on it.
    let (window, workspace) = open_workspace_with(
        |settings, _| {
            settings.view_mode = ViewMode::Editor;
            settings.selection_toolbar = true;
            settings.assistant_on_selection = true;
        },
        cx,
    );
    type_text("some words here", window, cx);
    let click = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.click(id, cx))
            .unwrap();
        settle(window, cx);
    };
    let has = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.try_find(id).is_some())
            .unwrap()
    };

    // With nothing selected there is nothing to offer.
    assert!(!has("selection-toolbar", cx));
    select(5..10, &workspace, cx);
    settle(window, cx);
    assert!(has("selection-toolbar", cx));
    assert!(has("selection-formats", cx) && has("selection-highlights", cx));
    // With no service to ask, the assistant's part is the way to one.
    assert!(!has("assistant-selection-bar", cx) && has("selection-ai", cx));

    // Each does to the selection what its command does, and leaves the
    // words selected for the next.
    click("selection-bold", cx);
    assert_eq!(text(&workspace, cx), "some **words** here");
    click("selection-underline", cx);
    assert_eq!(text(&workspace, cx), "some **<u>words</u>** here");
    click("selection-highlight-yellow", cx);
    assert_eq!(
        text(&workspace, cx),
        "some **<u><mark style=\"background-color: #facc1566\">words</mark></u>** here"
    );
    // Another color takes the place of the one there is.
    click("selection-highlight-green", cx);
    let recolored = text(&workspace, cx);
    assert_eq!(recolored.matches("<mark").count(), 1, "{recolored}");
    assert!(recolored.contains("#4ade8066"), "{recolored}");
    click("selection-highlight-none", cx);
    assert_eq!(text(&workspace, cx), "some **<u>words</u>** here");
    click("selection-underline", cx);
    click("selection-bold", cx);
    assert_eq!(text(&workspace, cx), "some words here");
    // The keyboard never left the editor: what is typed replaces the words.
    type_text("things", window, cx);
    assert_eq!(text(&workspace, cx), "some things here");

    // The same from the keyboard and the menu.
    select(5..11, &workspace, cx);
    cx.update_window(window, |_, window, cx| window.press("cmd-u", cx))
        .unwrap();
    settle(window, cx);
    assert_eq!(text(&workspace, cx), "some <u>things</u> here");
    dispatch(Highlight, window, cx);
    assert!(
        text(&workspace, cx).contains("<mark style=\"background-color: #facc1566\">things</mark>")
    );
    // The other colors are commands of the right-click menu as well.
    for (command, color) in [
        (
            Box::new(HighlightGreen) as Box<dyn gpui_kit::Action>,
            "#4ade8066",
        ),
        (Box::new(HighlightBlue), "#60a5fa66"),
        (Box::new(HighlightPurple), "#c084fc66"),
        (Box::new(HighlightOrange), "#fb923c66"),
        (Box::new(HighlightRed), "#f8717166"),
        (Box::new(HighlightGray), "#9ca3af66"),
    ] {
        cx.update_window(window, |_, window, cx| window.dispatch_action(command, cx))
            .unwrap();
        settle(window, cx);
        let colored = text(&workspace, cx);
        assert_eq!(colored.matches("<mark").count(), 1, "{colored}");
        assert!(colored.contains(color), "{colored}");
    }
    dispatch(ClearHighlight, window, cx);
    dispatch(ToggleUnderline, window, cx);
    assert_eq!(text(&workspace, cx), "some things here");

    // Switched off, nothing is offered.
    cx.update_window(window, |_, _, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_selection_toolbar(false, cx);
        });
    })
    .unwrap();
    assert!(!Settings::load().selection_toolbar);
    select(0..4, &workspace, cx);
    settle(window, cx);
    assert!(!has("selection-toolbar", cx));
}

/// Plays the startup animation over the window, as the app does when it
/// starts.
fn play_startup_animation(
    workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
    window: gpui_kit::AnyWindowHandle,
    cx: &mut TestAppContext,
) {
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.play_startup_animation(window, cx)
        });
        window.render_frame(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_startup_animation_covers_the_window_until_a_key_ends_it(cx: &mut TestAppContext) {
    let scratch = Scratch::new("startup-key");
    let path = scratch.file("note.md", "text");
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);
    let playing =
        |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).startup_animation_is_playing());
    // A window opened by a test is not the app starting.
    assert!(!playing(cx));

    play_startup_animation(&workspace, window, cx);
    assert!(playing(cx));
    // It lies over the whole window, the bars included.
    let (animation, title_bar_button, size) = cx
        .update_window(window, |_, window, _| {
            (
                window.find("startup-animation").bounds(),
                window.find("settings-button").bounds(),
                window.viewport_size(),
            )
        })
        .unwrap();
    assert_eq!(animation.size, size);
    assert!(animation.contains(&title_bar_button.center()));

    // A key ends it, and is not typed into the document under it.
    cx.update_window(window, |_, window, cx| window.press("enter", cx))
        .unwrap();
    assert!(!playing(cx));
    assert_eq!(text(&workspace, cx), "text");
    assert!(!is_dirty(&workspace, cx));

    // The keyboard is the document's again.
    type_text("more ", window, cx);
    assert_eq!(text(&workspace, cx), "more text");
}

#[gpui_kit::test]
fn the_startup_animation_ends_by_itself_or_with_a_press(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let playing =
        |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).startup_animation_is_playing());

    // Left alone it plays out, for as long as it is set to: four seconds
    // unless the user says otherwise.
    let after = |milliseconds: u64, cx: &mut TestAppContext| {
        cx.executor()
            .advance_clock(Duration::from_millis(milliseconds));
        cx.run_until_parked();
    };
    assert_eq!(cx.update(|cx| workspace.read(cx).startup_seconds(cx)), 4.);
    play_startup_animation(&workspace, window, cx);
    after(3500, cx);
    assert!(playing(cx));
    after(1000, cx);
    assert!(!playing(cx));

    // Set shorter or longer, it plays that long, and the setting is
    // remembered. It is kept between two and ten seconds.
    let set = |seconds: f32, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.set_startup_seconds(seconds, window, cx)
            });
        })
        .unwrap();
        cx.update(|cx| workspace.read(cx).startup_seconds(cx))
    };
    assert_eq!(set(2., cx), 2.);
    assert_eq!(Settings::load().startup_animation_seconds, 2.);
    play_startup_animation(&workspace, window, cx);
    after(1500, cx);
    assert!(playing(cx));
    after(1000, cx);
    assert!(!playing(cx));
    assert_eq!(set(0.2, cx), 2.);
    assert_eq!(set(60., cx), 10.);
    assert_eq!(set(4., cx), 4.);

    // A press ends it at once, and is not a press on what is under it.
    play_startup_animation(&workspace, window, cx);
    assert!(playing(cx));
    cx.update_window(window, |_, window, cx| window.click("settings-button", cx))
        .unwrap();
    assert!(!playing(cx));
    assert!(!cx.update(|cx| workspace.read(cx).settings_are_open()));

    // It does not start over while it plays.
    play_startup_animation(&workspace, window, cx);
    after(2500, cx);
    play_startup_animation(&workspace, window, cx);
    after(2000, cx);
    assert!(!playing(cx));
}

#[gpui_kit::test]
fn a_file_opened_under_the_startup_animation_does_not_get_its_keys(cx: &mut TestAppContext) {
    let scratch = Scratch::new("startup-open");
    let path = scratch.file("note.md", "text");
    let (window, workspace) = open_workspace(cx);
    play_startup_animation(&workspace, window, cx);

    // The file opens meanwhile, as one double-clicked in the Finder does,
    // and its editor asks for the keyboard.
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_paths(vec![path.clone()], window, cx)
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    assert_eq!(text(&workspace, cx), "text");
    assert!(cx.update(|cx| workspace.read(cx).startup_animation_is_playing()));

    // The key that ends the animation still is not typed into it...
    cx.update_window(window, |_, window, cx| window.press("enter", cx))
        .unwrap();
    assert!(!cx.update(|cx| workspace.read(cx).startup_animation_is_playing()));
    assert_eq!(text(&workspace, cx), "text");
    // ...and what is typed after that goes to the file that was opened.
    type_text("more ", window, cx);
    assert_eq!(text(&workspace, cx), "more text");
}

#[gpui_kit::test]
fn the_startup_animation_can_be_switched_off_and_respects_reduced_motion(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let click = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.click(id, cx))
            .unwrap();
        settle(window, cx);
    };
    let plays = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).startup_animation());

    // It does not play unless the user turns it on; the switch is in the
    // settings panel.
    assert!(!plays(cx));
    assert!(!Settings::default().startup_animation);
    click("settings-button", cx);
    click("settings-appearance", cx);
    // It is far down a long page.
    reveal_in_settings("startup-animation", window, cx);
    click("startup-animation", cx);
    assert!(plays(cx));
    assert!(Settings::load().startup_animation);
    click("startup-animation", cx);
    assert!(!plays(cx));
    assert!(!Settings::load().startup_animation);

    // The page can play it at once, to see what was set, whether or not
    // it plays at startup. The settings are put away for it.
    reveal_in_settings("preview-startup-animation", window, cx);
    cx.update_window(window, |_, window, cx| {
        window.click("preview-startup-animation", cx)
    })
    .unwrap();
    let state = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let workspace = workspace.read(cx);
            (
                workspace.startup_animation_is_playing(),
                workspace.settings_are_open(),
            )
        })
    };
    assert_eq!(state(cx), (true, false));
    cx.update_window(window, |_, window, cx| window.press("escape", cx))
        .unwrap();
    assert_eq!(state(cx), (false, false));

    // With the system asking for less motion there is nothing to play,
    // not even to look at.
    cx.update(|cx| cx.set_reduce_motion(true));
    play_startup_animation(&workspace, window, cx);
    assert!(!state(cx).0);
    click("settings-button", cx);
    click("settings-appearance", cx);
    reveal_in_settings("preview-startup-animation", window, cx);
    click("preview-startup-animation", cx);
    assert_eq!(state(cx), (false, true));
}

#[gpui_kit::test]
fn a_picture_of_the_users_own_plays_instead_of_the_sky(cx: &mut TestAppContext) {
    let scratch = Scratch::new("startup-picture");
    let picture = |name: &str, shade: u8| {
        let path = scratch.dir().join(name);
        image::RgbaImage::from_pixel(64, 40, image::Rgba([shade, 80, 160, 255]))
            .save(&path)
            .unwrap();
        path
    };
    let (first, second) = (picture("first.png", 30), picture("second.png", 200));
    let (window, workspace) = open_workspace(cx);
    let chosen = |cx: &mut TestAppContext| {
        cx.update(|cx| workspace.read(cx).startup_image().map(PathBuf::from))
    };
    let choose = |source: &Path, cx: &mut TestAppContext| {
        let source = source.to_path_buf();
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.use_startup_image(source, window, cx)
            });
        })
        .unwrap();
        settle(window, cx);
    };
    // Which of the two the animation shows, once it has been played and
    // ended again.
    let shown = |cx: &mut TestAppContext| {
        play_startup_animation(&workspace, window, cx);
        let shown = cx
            .update_window(window, |_, window, _| {
                (
                    window.try_find("startup-sky").is_some(),
                    window.try_find("startup-picture").is_some(),
                )
            })
            .unwrap();
        cx.update_window(window, |_, window, cx| window.press("escape", cx))
            .unwrap();
        shown
    };

    // The sky, until a picture is chosen.
    assert_eq!(chosen(cx), None);
    assert_eq!(shown(cx), (true, false));

    // The app keeps a copy of the picture beside its settings, so the file
    // it was chosen from can go.
    choose(&first, cx);
    let kept = chosen(cx).expect("the picture is kept");
    assert_ne!(kept, first);
    assert_eq!(kept.parent(), Settings::directory().as_deref());
    assert_eq!(Settings::load().startup_animation_image, Some(kept.clone()));
    std::fs::remove_file(&first).unwrap();
    assert_eq!(shown(cx), (false, true));

    // Another picture takes its place, and the copy of the first is not
    // left behind.
    choose(&second, cx);
    let replaced = chosen(cx).expect("the picture is kept");
    assert_ne!(replaced, kept);
    assert!(replaced.is_file() && !kept.exists());

    // A file that is no picture is refused, and changes nothing.
    let note = scratch.file("note.md", "text");
    choose(&note, cx);
    assert_eq!(chosen(cx), Some(replaced.clone()));

    // A copy that has gone missing leaves the sky to play rather than
    // nothing at all.
    let aside = replaced.with_extension("aside");
    std::fs::rename(&replaced, &aside).unwrap();
    assert_eq!(shown(cx), (true, false));
    std::fs::rename(&aside, &replaced).unwrap();

    // Going back to the sky deletes the copy.
    cx.update(|cx| workspace.update(cx, |workspace, cx| workspace.set_startup_image(None, cx)));
    settle(window, cx);
    assert_eq!(chosen(cx), None);
    assert_eq!(Settings::load().startup_animation_image, None);
    assert!(!replaced.exists());
    assert_eq!(shown(cx), (true, false));
}

#[gpui_kit::test]
fn the_tabs_of_the_sidebar_are_pictures_one_under_the_other(cx: &mut TestAppContext) {
    let scratch = Scratch::new("sidebar-rail");
    scratch.file("a.md", "# A\n");
    let (window, workspace) = open_workspace(cx);
    open(scratch.dir(), &workspace, window, cx);
    let bounds = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.find(id).bounds())
            .unwrap()
    };
    let click = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.click(id, cx))
            .unwrap();
        settle(window, cx);
    };
    let tab = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).sidebar_tab());

    // In a column at the sidebar's left edge, each as wide as it is high:
    // a picture, with no word beside it.
    let tabs = [
        "sidebar-open-documents",
        "sidebar-files",
        "sidebar-outline",
        "sidebar-search",
    ]
    .map(|id| bounds(id, cx));
    let (sidebar, content) = (bounds("sidebar", cx), bounds("sidebar-content", cx));
    for pair in tabs.windows(2) {
        assert_eq!(pair[0].left(), pair[1].left());
        assert!(pair[0].bottom() <= pair[1].top(), "{pair:?}");
    }
    for tab in &tabs {
        assert_eq!(tab.size.width, tab.size.height);
        assert!(tab.left() >= sidebar.left() && tab.right() <= content.left());
    }
    // What they show has the rest of the sidebar, from its top.
    assert_eq!(content.top(), sidebar.top());
    assert_eq!(content.right(), sidebar.right());
    assert!(content.size.width > sidebar.size.width * 0.7);
    // The tabs stand apart from each other.
    for pair in tabs.windows(2) {
        assert!(
            pair[1].top() - pair[0].bottom() >= gpui_kit::px(6.),
            "{pair:?}"
        );
    }

    // Each shows its own, and is remembered.
    for (id, expected) in [
        ("sidebar-search", SidebarTab::Search),
        ("sidebar-outline", SidebarTab::Outline),
        ("sidebar-open-documents", SidebarTab::OpenDocuments),
        ("sidebar-files", SidebarTab::Files),
    ] {
        click(id, cx);
        assert_eq!(tab(cx), Some(expected));
        assert_eq!(Settings::load().sidebar_tab, expected);
    }
}

#[gpui_kit::test]
fn the_open_documents_offer_a_new_one_and_one_from_a_file(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    // Written in, so that a new one is not the same untouched one again.
    type_text("kept", window, cx);
    click("sidebar-open-documents", window, cx);
    let count = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).documents().len());
    let before = count(cx);
    click("new-document", window, cx);
    assert_eq!(count(cx), before + 1);
    // And the way to open one that exists, under the list.
    let (list, button) = cx
        .update_window(window, |_, window, _| {
            (
                window.find("open-document-rows").bounds(),
                window.find("open-file").bounds(),
            )
        })
        .unwrap();
    assert!(list.bottom() <= button.top(), "{list:?} {button:?}");
}

#[gpui_kit::test]
fn new_documents_are_numbered_until_saved(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let titles = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            workspace
                .read(cx)
                .documents()
                .iter()
                .map(|document| document.read(cx).title().to_string())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(titles(cx), ["未命名1.md"]);
    type_text("one", window, cx);
    click("sidebar-open-documents", window, cx);
    click("new-document", window, cx);
    type_text("two", window, cx);
    click("new-document", window, cx);
    assert_eq!(titles(cx), ["未命名1.md", "未命名2.md", "未命名3.md"]);
    // Saving offers the name it goes by, when it has no heading to go by.
    let suggested = cx.update(|cx| {
        workspace.read(cx).documents()[1]
            .read(cx)
            .suggested_file_name()
    });
    assert_eq!(suggested, "未命名2.md");
}

#[gpui_kit::test]
fn a_document_is_renamed_where_its_name_is_shown(cx: &mut TestAppContext) {
    use fasttext::actions::RenameDocument;
    use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};

    let scratch = Scratch::new("rename");
    let a = scratch.file("a.md", "# A\n");
    let b = scratch.file("b.md", "# B\n");
    scratch.file("taken.md", "# Taken\n");
    let (window, workspace) = open_workspace(cx);
    open(&a, &workspace, window, cx);
    open(&b, &workspace, window, cx);
    let press = |key: &str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press(key, cx))
            .unwrap();
        settle(window, cx);
    };
    let rename = |about: Option<gpui_kit::EntityId>, in_list: bool, cx: &mut TestAppContext| {
        dispatch(
            RenameDocument {
                about: about.map(|id| id.as_u64()),
                in_list,
            },
            window,
            cx,
        );
    };

    // On the tab of the document showing: the name without its extension
    // is chosen, so what is typed takes its place and the extension stays.
    rename(None, false, cx);
    assert!(has("rename-field", window, cx));
    type_text("周报", window, cx);
    press("enter", cx);
    assert!(!has("rename-field", window, cx));
    assert!(!b.exists());
    assert_eq!(
        std::fs::read_to_string(scratch.dir().join("周报.md")).unwrap(),
        "# B\n"
    );
    assert_eq!(open_names(&workspace, cx).1, "周报.md");

    // A double click on a tab asks too; Escape leaves the name alone.
    let tab = document_id("a.md", &workspace, cx);
    let position = cx
        .update_window(window, |_, window, _| {
            window.find(("tab", tab)).bounds().center()
        })
        .unwrap();
    for click_count in [1, 2] {
        for event in [
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count,
                first_mouse: false,
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count,
            }),
        ] {
            cx.update_window(window, |_, window, cx| {
                window.dispatch_event(event, cx);
            })
            .unwrap();
            settle(window, cx);
        }
    }
    assert!(has("rename-field", window, cx));
    press("escape", cx);
    assert!(!has("rename-field", window, cx));
    assert!(a.is_file());

    // From the menu of its row in the list, the field is on that row, and
    // the list is brought into sight. A name already taken is refused, and
    // the other file is not written over.
    click("sidebar-outline", window, cx);
    rename(Some(tab), true, cx);
    assert_eq!(
        cx.update(|cx| workspace.read(cx).sidebar_tab()),
        Some(SidebarTab::OpenDocuments)
    );
    assert!(has("rename-field", window, cx));
    cx.update_window(window, |_, window, cx| window.press("cmd-a", cx))
        .unwrap();
    type_text("taken", window, cx);
    press("enter", cx);
    assert!(a.is_file());
    assert_eq!(
        std::fs::read_to_string(scratch.dir().join("taken.md")).unwrap(),
        "# Taken\n"
    );
    assert_eq!(open_names(&workspace, cx).1, "a.md");

    // A name that would leave the folder is refused too.
    rename(Some(tab), true, cx);
    cx.update_window(window, |_, window, cx| window.press("cmd-a", cx))
        .unwrap();
    type_text("../a", window, cx);
    press("enter", cx);
    assert!(a.is_file());

    // A click on a row shows its document and leaves the keys with the
    // list: there Return renames it, as in the Finder, and Escape goes
    // over to the document.
    cx.update_window(window, |_, window, cx| {
        window.click(("open-document", tab), cx)
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(open_names(&workspace, cx).1, "a.md");
    #[cfg(target_os = "macos")]
    {
        press("enter", cx);
        assert!(has("rename-field", window, cx));
        press("escape", cx);
        assert!(!has("rename-field", window, cx));
    }
    press("escape", cx);
    type_text("typed ", window, cx);
    assert!(
        text(&workspace, cx).starts_with("typed "),
        "{}",
        text(&workspace, cx)
    );

    // F2 renames from anywhere, the document included.
    press("f2", cx);
    assert!(has("rename-field", window, cx));
    press("escape", cx);
    assert!(!has("rename-field", window, cx));
    assert!(a.is_file());
}

#[gpui_kit::test]
fn the_file_of_the_document_is_shown_in_the_file_manager_by_a_key(_: &mut TestAppContext) {
    let command = fasttext::actions::command("reveal").unwrap();
    #[cfg(target_os = "macos")]
    assert_eq!(command.key, "cmd-alt-r");
    #[cfg(not(target_os = "macos"))]
    assert_eq!(command.key, "ctrl-alt-r");
    assert_eq!(fasttext::actions::command("rename").unwrap().key, "f2");
}

#[gpui_kit::test]
fn closing_a_dirty_document_asks_first(cx: &mut TestAppContext) {
    let scratch = Scratch::new("close");
    let path = scratch.file("draft.md", "saved");
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);
    type_text("unsaved ", window, cx);

    dispatch(CloseDocument, window, cx);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("取消");
    settle(window, cx);
    assert_eq!(text(&workspace, cx), "unsaved saved");

    dispatch(CloseDocument, window, cx);
    cx.simulate_prompt_answer("不保存");
    settle(window, cx);
    // The window keeps an empty document open, and the file is untouched.
    assert_eq!(text(&workspace, cx), "");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "saved");

    open(&path, &workspace, window, cx);
    type_text("kept ", window, cx);
    dispatch(CloseDocument, window, cx);
    cx.simulate_prompt_answer("保存");
    settle(window, cx);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "kept saved");
}

#[gpui_kit::test]
fn view_modes_show_and_hide_the_panes(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let panes = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            (
                window.try_find("editor-pane").is_some(),
                window.try_find("preview-pane").is_some(),
            )
        })
        .unwrap()
    };
    assert_eq!(panes(cx), (true, true));

    dispatch(ShowPreview, window, cx);
    assert_eq!(panes(cx), (false, true));
    assert_eq!(
        cx.update(|cx| workspace.read(cx).view_mode()),
        ViewMode::Preview
    );

    // ⌘E goes from the preview back to the live view, which is neither pane.
    dispatch(ToggleEditorPreview, window, cx);
    assert_eq!(panes(cx), (false, false));
    assert_eq!(
        cx.update(|cx| workspace.read(cx).view_mode()),
        ViewMode::Live
    );

    dispatch(ShowEditor, window, cx);
    assert_eq!(panes(cx), (true, false));

    dispatch(ShowSplit, window, cx);
    assert_eq!(panes(cx), (true, true));
}

#[gpui_kit::test]
fn toggling_a_task_in_the_preview_rewrites_its_marker(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    type_text("- [ ] ship", window, cx);

    cx.update_window(window, |_, window, cx| {
        let document = workspace.read(cx).active_document().clone();
        document.update(cx, |document, cx| {
            assert!(document.toggle_task(2..5, true, window, cx));
        });
    })
    .unwrap();
    settle(window, cx);

    assert_eq!(text(&workspace, cx), "- [x] ship");
    // The caret stays where the user left it, at the end of the line.
    cx.update(|cx| {
        let editor = workspace
            .read(cx)
            .active_document()
            .read(cx)
            .editor()
            .read(cx);
        assert_eq!(editor.cursor_position(), Position::new(0, 10));
    });
}

#[gpui_kit::test]
fn blank_lines_left_on_purpose_show_in_the_preview_and_keep_it_in_step(cx: &mut TestAppContext) {
    // Two blank lines beyond the one between blocks, one more further
    // down, and some in code, which are the code's own.
    const NOTE: &str = "a\n\n\n\n- [ ] ship\n\n\n```\nx\n\n\ny\n```\n";
    let scratch = Scratch::new("blank-lines");
    let path = scratch.file("note.md", NOTE);
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);

    // Each is a row of the preview, an empty paragraph, and a block of the
    // map that scroll sync goes by: a, two empty, the list, one empty, the
    // code.
    cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        let rows = document.preview().read(cx).list_state().item_count();
        assert_eq!(rows, 6);
        assert_eq!(document.blocks().len(), rows);
    });

    // The preview says where a checkbox is in what it shows, which has
    // more in it than the file; the file is changed where the box is.
    let shown = fasttext::markdown::show_blank_lines(NOTE);
    let marker = shown.text.find("[ ]").unwrap();
    assert!(marker > NOTE.find("[ ]").unwrap());
    cx.update_window(window, |_, window, cx| {
        let document = workspace.read(cx).active_document().clone();
        document.update(cx, |document, cx| {
            assert!(document.toggle_task(marker..marker + 3, true, window, cx));
        });
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(text(&workspace, cx), NOTE.replace("[ ]", "[x]"));
}

#[gpui_kit::test]
fn the_block_map_has_one_entry_per_preview_row(cx: &mut TestAppContext) {
    // Scroll sync pairs source lines with preview rows through the block
    // map, and stands down when the two disagree. The syntax guide uses
    // every construct the preview renders, plugins included.
    let scratch = Scratch::new("blocks");
    let path = scratch.file("guide.md", fasttext::SYNTAX_GUIDE);
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);

    cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        let rows = document.preview().read(cx).list_state().item_count();
        assert!(rows > 40, "the guide renders as many blocks, got {rows}");
        assert_eq!(document.blocks().len(), rows);
    });
}

#[gpui_kit::test]
fn a_heading_of_the_outline_folds_what_is_under_it(cx: &mut TestAppContext) {
    let scratch = Scratch::new("outline-fold");
    let note = "# 甲\n\n甲的正文\n\n## 乙\n\n乙的正文\n\n### 丙\n\n丙的正文\n\n## 丁\n\n# 戊\n";
    let path = scratch.file("note.md", note);
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    open(&path, &workspace, window, cx);
    click("sidebar-outline", window, cx);
    let titles = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).outline_titles(cx));
    let marked = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).outline_marked(cx));
    let fold = |ix: usize, cx: &mut TestAppContext| {
        cx.update(|cx| workspace.update(cx, |workspace, cx| workspace.toggle_outline_fold(ix, cx)));
        settle(window, cx);
    };
    let caret_in = |needle: &str, cx: &mut TestAppContext| {
        // In the document as it is now, which is written in below.
        let at = text(&workspace, cx)
            .find(needle)
            .expect("the text is there");
        cx.update_window(window, |_, window, cx| {
            let editor = workspace
                .read(cx)
                .active_document()
                .read(cx)
                .editor()
                .clone();
            editor.update(cx, |editor, cx| {
                editor.set_selected_range(at..at, cx);
                editor.focus(window, cx);
            });
        })
        .unwrap();
        settle(window, cx);
    };
    assert_eq!(titles(cx), ["甲", "乙", "丙", "丁", "戊"]);

    // Folded, a heading hides the ones under it, down to the next of its
    // level; the rest of the outline is as it was.
    fold(1, cx);
    assert_eq!(titles(cx), ["甲", "乙", "丁", "戊"]);
    // The caret under a heading that is folded away marks the folded one
    // it is under, so that the outline still says where the caret is.
    caret_in("丙的正文", cx);
    assert_eq!(marked(cx).as_deref(), Some("乙"));
    caret_in("甲的正文", cx);
    assert_eq!(marked(cx).as_deref(), Some("甲"));

    // The one above it folds all of it away.
    fold(0, cx);
    assert_eq!(titles(cx), ["甲", "戊"]);
    caret_in("丙的正文", cx);
    assert_eq!(marked(cx).as_deref(), Some("甲"));
    // Unfolded, what was folded under it is folded still.
    fold(0, cx);
    assert_eq!(titles(cx), ["甲", "乙", "丁", "戊"]);

    // A heading with nothing under it has nothing to fold.
    fold(3, cx);
    fold(4, cx);
    assert_eq!(titles(cx), ["甲", "乙", "丁", "戊"]);

    // Written above, the folded heading is the heading it was: it is known
    // by what it says, not by where it stands.
    caret_in("# 甲", cx);
    type_text("# 新的一节\n\n", window, cx);
    assert_eq!(titles(cx), ["新的一节", "甲", "乙", "丁", "戊"]);

    // And unfolded again, everything shows.
    fold(2, cx);
    assert_eq!(titles(cx), ["新的一节", "甲", "乙", "丙", "丁", "戊"]);
    caret_in("丙的正文", cx);
    assert_eq!(marked(cx).as_deref(), Some("丙"));
}

#[gpui_kit::test]
fn jumping_to_a_heading_moves_the_caret_and_the_preview(cx: &mut TestAppContext) {
    let scratch = Scratch::new("jump");
    let path = scratch.file("guide.md", fasttext::SYNTAX_GUIDE);
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);

    let heading = cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        document
            .outline()
            .iter()
            .find(|heading| heading.title == "表格")
            .cloned()
            .expect("the guide has a section on tables")
    });
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.jump_to_line(heading.offset, heading.line, window, cx);
        });
    })
    .unwrap();
    settle(window, cx);

    cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        assert_eq!(
            document.editor().read(cx).cursor_position().line as usize,
            heading.line
        );
        // The preview row at the top is the heading's block.
        let top = document
            .preview()
            .read(cx)
            .list_state()
            .logical_scroll_top();
        let (block, _) = document.blocks().block_at_line(heading.line).unwrap();
        assert_eq!(top.item_ix, block);
    });
}

#[gpui_kit::test]
fn the_theme_switch_changes_the_theme_and_remembers_it(cx: &mut TestAppContext) {
    let (window, _workspace) = open_workspace(cx);
    let click = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.click(id, cx))
            .unwrap();
        settle(window, cx);
    };
    let is_dark = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().is_dark());

    // The themes are in the settings panel, behind the one button for it
    // in the title bar.
    assert!(!cx.update(|cx| _workspace.read(cx).settings_are_open()));
    click("settings-button", cx);
    assert!(cx.update(|cx| _workspace.read(cx).settings_are_open()));
    click("settings-appearance", cx);

    click("appearance-dark", cx);
    assert!(is_dark(cx));
    assert_eq!(Settings::load().appearance, Appearance::Dark);

    click("appearance-light", cx);
    assert!(!is_dark(cx));
    assert_eq!(Settings::load().appearance, Appearance::Light);

    // The shortcut goes to whichever theme is not showing.
    cx.update_window(window, |_, window, cx| window.press("cmd-shift-d", cx))
        .unwrap();
    settle(window, cx);
    assert!(is_dark(cx));
    assert_eq!(Settings::load().appearance, Appearance::Dark);

    dispatch(FollowSystemAppearance, window, cx);
    assert_eq!(Settings::load().appearance, Appearance::System);

    // The panel has all three choices, and closes by its own button or by
    // the shortcut. The button that opened it is under the panel: see
    // `the_way_to_the_settings_is_at_the_foot_of_the_sidebar`.
    click("appearance-light", cx);
    click("appearance-system", cx);
    assert_eq!(Settings::load().appearance, Appearance::System);
    click("close-settings", cx);
    assert!(!cx.update(|cx| _workspace.read(cx).settings_are_open()));
    dispatch(ToggleSettings, window, cx);
    assert!(cx.update(|cx| _workspace.read(cx).settings_are_open()));
    dispatch(ToggleSettings, window, cx);
    assert!(!cx.update(|cx| _workspace.read(cx).settings_are_open()));
}

#[gpui_kit::test]
fn save_as_asks_before_replacing_the_file_a_bare_name_becomes(cx: &mut TestAppContext) {
    let scratch = Scratch::new("save-as-extension");
    let existing = scratch.file("report.md", "existing");
    let (window, workspace) = open_workspace(cx);
    type_text("new", window, cx);

    // The panel is given a name without an extension. It has asked about
    // "report", which is not there; what is written is "report.md", which
    // is.
    let bare = scratch.dir().join("report");
    let save_as = |cx: &mut TestAppContext| {
        dispatch(SaveAs, window, cx);
        assert!(cx.did_prompt_for_new_path());
        let bare = bare.clone();
        cx.simulate_new_path_selection(move |_| Some(bare));
        settle(window, cx);
    };

    save_as(cx);
    let (question, _) = cx
        .pending_prompt()
        .expect("the app asks before replacing a file");
    assert!(question.contains("report.md"), "{question}");
    cx.simulate_prompt_answer("取消");
    settle(window, cx);
    assert_eq!(std::fs::read_to_string(&existing).unwrap(), "existing");
    assert!(is_dirty(&workspace, cx));
    assert_eq!(
        cx.update(|cx| workspace
            .read(cx)
            .active_document()
            .read(cx)
            .path()
            .map(PathBuf::from)),
        None
    );

    save_as(cx);
    cx.simulate_prompt_answer("替换");
    settle(window, cx);
    assert_eq!(std::fs::read_to_string(&existing).unwrap(), "new");
    assert!(!is_dirty(&workspace, cx));

    // A name that is free is written without a second question, and one
    // the panel itself asked about is not asked about again.
    let fresh = scratch.dir().join("fresh");
    dispatch(SaveAs, window, cx);
    cx.simulate_new_path_selection(move |_| Some(fresh));
    settle(window, cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(
        std::fs::read_to_string(scratch.dir().join("fresh.md")).unwrap(),
        "new"
    );
    let named = existing.clone();
    dispatch(SaveAs, window, cx);
    cx.simulate_new_path_selection(move |_| Some(named));
    settle(window, cx);
    assert!(!cx.has_pending_prompt());
}

#[gpui_kit::test]
fn save_as_onto_a_file_open_in_another_tab_leaves_one_tab_for_it(cx: &mut TestAppContext) {
    let scratch = Scratch::new("save-as-open");
    let a = scratch.file("a.md", "from a");
    let b = scratch.file("b.md", "from b");
    let (window, workspace) = open_workspace(cx);
    open(&a, &workspace, window, cx);
    open(&b, &workspace, window, cx);
    let count = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).document_count());
    assert_eq!(count(cx), 2);

    // While the other tab has changes of its own, they are not thrown away.
    type_text("edited ", window, cx);
    dispatch(PreviousDocument, window, cx);
    assert_eq!(text(&workspace, cx), "from a");
    let save_onto_b = |cx: &mut TestAppContext| {
        let target = b.clone();
        dispatch(SaveAs, window, cx);
        cx.simulate_new_path_selection(move |_| Some(target));
        settle(window, cx);
    };
    save_onto_b(cx);
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "from b");
    assert_eq!(count(cx), 2);
    assert_eq!(
        cx.update(|cx| workspace
            .read(cx)
            .active_document()
            .read(cx)
            .path()
            .map(PathBuf::from)),
        Some(a.clone())
    );

    // Once it has none, its tab gives way: the file is one document.
    dispatch(NextDocument, window, cx);
    assert_eq!(text(&workspace, cx), "edited from b");
    dispatch(Save, window, cx);
    dispatch(PreviousDocument, window, cx);
    save_onto_b(cx);
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "from a");
    assert_eq!(count(cx), 1);
    assert_eq!(text(&workspace, cx), "from a");
    assert_eq!(
        cx.update(|cx| workspace
            .read(cx)
            .active_document()
            .read(cx)
            .path()
            .map(PathBuf::from)),
        Some(b.clone())
    );
    // Saving again writes what the one tab holds.
    type_text("again ", window, cx);
    dispatch(Save, window, cx);
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "again from a");

    // Opening the file again shows that tab, not a second one.
    open(&b, &workspace, window, cx);
    assert_eq!(count(cx), 1);
}

#[gpui_kit::test]
fn what_is_typed_while_a_closing_document_is_saved_is_not_lost(cx: &mut TestAppContext) {
    let scratch = Scratch::new("close-typing");
    let path = scratch.file("draft.md", "saved");
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);
    type_text("first ", window, cx);

    dispatch(CloseDocument, window, cx);
    cx.simulate_prompt_answer("保存");
    // Up to where the file has been written, which is before the app has
    // heard that it was: this is when the user types on.
    while std::fs::read_to_string(&path).unwrap() != "first saved" {
        assert!(cx.executor().tick(), "the file is never written");
    }
    cx.update_window(window, |_, window, cx| window.input("more ", cx))
        .unwrap();
    settle(window, cx);

    // The document is still there with what was typed, and the question is
    // asked again, since the file does not hold it.
    assert_eq!(text(&workspace, cx), "first more saved");
    assert!(is_dirty(&workspace, cx));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "first saved");
    assert!(cx.has_pending_prompt());

    cx.simulate_prompt_answer("保存");
    settle(window, cx);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "first more saved");
    assert_eq!(text(&workspace, cx), "");
    assert!(!cx.has_pending_prompt());
}

#[gpui_kit::test(iterations = 20)]
fn saves_asked_for_one_after_another_leave_the_last_text_in_the_file(cx: &mut TestAppContext) {
    let scratch = Scratch::new("save-order");
    let path = scratch.file("note.md", "");
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);

    // Three saves, each of more text, none waited for.
    for word in ["one ", "two ", "three "] {
        cx.update_window(window, |_, window, cx| {
            window.input(word, cx);
            window.dispatch_action(Box::new(Save), cx);
        })
        .unwrap();
    }
    settle(window, cx);

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one two three ");
    assert!(!is_dirty(&workspace, cx));
    let left: Vec<_> = std::fs::read_dir(scratch.dir())
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(left.len(), 1, "temporary files were left behind");
}

#[gpui_kit::test]
fn shortcuts_do_not_reach_the_document_through_the_settings(cx: &mut TestAppContext) {
    let scratch = Scratch::new("settings-shortcuts");
    let path = scratch.file("note.md", "text");
    let other = scratch.file("other.md", "other");
    let (window, workspace) = open_workspace(cx);
    open(&other, &workspace, window, cx);
    open(&path, &workspace, window, cx);
    select(0..4, &workspace, cx);
    let press = |key: &str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press(key, cx))
            .unwrap();
        settle(window, cx);
    };
    let state = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let workspace = workspace.read(cx);
            (
                workspace.active_document().read(cx).text(cx).to_string(),
                workspace.document_count(),
                workspace.view_mode(),
                workspace.sidebar_tab(),
            )
        })
    };
    let before = state(cx);

    press("cmd-,", cx);
    assert!(cx.update(|cx| workspace.read(cx).settings_are_open()));
    // Bold, a heading, a table, closing the tab, the next tab, a new
    // document, another view, the sidebar, the search of the folder.
    for key in [
        "cmd-b",
        "cmd-1",
        "cmd-alt-t",
        "cmd-w",
        "ctrl-tab",
        "cmd-n",
        "cmd-alt-4",
        "cmd-\\",
        "cmd-shift-f",
    ] {
        press(key, cx);
        assert_eq!(state(cx), before, "{key} went through the settings");
        assert!(!cx.has_pending_prompt(), "{key} went through the settings");
    }
    assert!(!is_dirty(&workspace, cx));
    assert!(cx.update(|cx| workspace.read(cx).settings_are_open()));

    // The settings' own key closes them, and then the others work again.
    press("cmd-,", cx);
    assert!(!cx.update(|cx| workspace.read(cx).settings_are_open()));
    press("cmd-b", cx);
    assert_eq!(text(&workspace, cx), "**text**");
}

#[gpui_kit::test]
fn format_commands_leave_the_document_alone_while_another_field_is_typed_in(
    cx: &mut TestAppContext,
) {
    let scratch = Scratch::new("format-elsewhere");
    let path = scratch.file("note.md", "text");
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);
    open(scratch.dir(), &workspace, window, cx);
    select(0..4, &workspace, cx);
    let press = |key: &str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press(key, cx))
            .unwrap();
        settle(window, cx);
    };

    // The caret is in the field of the folder search: what is typed is
    // searched for, and the keys of the format commands are not the
    // document's.
    press("cmd-shift-f", cx);
    type_text("te", window, cx);
    assert_eq!(
        cx.update(|cx| workspace.read(cx).search_results().query.clone()),
        "te"
    );
    for key in ["cmd-b", "cmd-1", "cmd-alt-t", "cmd-k"] {
        press(key, cx);
        assert_eq!(text(&workspace, cx), "text", "{key} changed the document");
    }

    // And in the field of the assistant's panel, once there is one.
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.choose_ai_provider("ollama", fasttext::ai::Protocol::OpenAi, window, cx);
            workspace.set_ai_model("local", window, cx);
        });
    })
    .unwrap();
    press("cmd-j", cx);
    type_text("问", window, cx);
    for key in ["cmd-b", "cmd-1", "cmd-alt-t"] {
        press(key, cx);
        assert_eq!(text(&workspace, cx), "text", "{key} changed the document");
    }
    assert!(!is_dirty(&workspace, cx));

    // Back in the document they are its own again.
    press("cmd-j", cx);
    press("cmd-b", cx);
    assert_eq!(text(&workspace, cx), "**text**");
}

#[gpui_kit::test]
fn what_was_found_is_found_again_in_the_folder_that_is_opened(cx: &mut TestAppContext) {
    let first = Scratch::new("search-first");
    first.file("in-first.md", "a needle here\n");
    let second = Scratch::new("search-second");
    second.file("in-second.md", "another needle\nand a needle more\n");
    let third = Scratch::new("search-third");
    third.file("nothing.md", "hay\n");
    let (window, workspace) = open_workspace(cx);
    let found = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let results = workspace.read(cx).search_results();
            (
                results.query.clone(),
                results
                    .files
                    .iter()
                    .map(|file| (file.name.clone(), file.lines.len()))
                    .collect::<Vec<_>>(),
            )
        })
    };

    open(first.dir(), &workspace, window, cx);
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.search_folder_for("needle", window, cx)
        });
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(
        found(cx),
        ("needle".into(), vec![("in-first.md".into(), 1)])
    );

    // Another folder beside it: the same words are looked for in both,
    // the folders in the order they were opened.
    open(second.dir(), &workspace, window, cx);
    assert_eq!(
        found(cx),
        (
            "needle".into(),
            vec![("in-first.md".into(), 1), ("in-second.md".into(), 2)]
        )
    );
    // Opening a result opens the file it is of.
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_search_match(1, 0, window, cx)
        });
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(text(&workspace, cx), "another needle\nand a needle more\n");

    // A third with nothing of the kind adds nothing, and the first closed
    // takes what was found in it away.
    open(third.dir(), &workspace, window, cx);
    assert_eq!(found(cx).1.len(), 2);
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.close_folder_at(first.dir(), window, cx)
        });
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(
        found(cx),
        ("needle".into(), vec![("in-second.md".into(), 2)])
    );
}

#[gpui_kit::test]
fn with_no_folder_the_open_documents_are_what_is_searched(cx: &mut TestAppContext) {
    let scratch = Scratch::new("search-open");
    let saved = scratch.file("saved.md", "# 标题\n\n这里有关键词\n");
    let (window, workspace) = open_workspace(cx);
    // One never saved, one from a file; no folder in the sidebar.
    type_text("草稿里也有关键词", window, cx);
    open(&saved, &workspace, window, cx);
    assert_eq!(cx.update(|cx| workspace.read(cx).folder().is_none()), true);

    // The search tab is its field, with no folder asked for first.
    dispatch(SearchFolder, window, cx);
    assert!(has("search-summary", window, cx));
    // There is less to search than there could be: the pane says so, and
    // has the way to a folder where the key to the search would stand.
    assert!(has("open-folder", window, cx));
    assert!(!has("search-key", window, cx));
    type_text("关键词", window, cx);
    let results = cx.update(|cx| workspace.read(cx).search_results().clone());
    let found: Vec<_> = results
        .files
        .iter()
        .map(|file| (file.name.as_str(), file.lines.len()))
        .collect();
    assert_eq!(found, [("未命名1.md", 1), ("saved.md", 1)]);

    // A line of the one never saved shows that document, at the words.
    assert_eq!(open_names(&workspace, cx).1, "saved.md");
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_search_match(0, 0, window, cx)
        });
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(text(&workspace, cx), "草稿里也有关键词");
    let selected = cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        document.editor().read(cx).selected_range()
    });
    assert_eq!(selected.start, "草稿里也有".len());
    assert_eq!(cx.update(|cx| workspace.read(cx).document_count()), 2);
}

#[gpui_kit::test]
fn the_system_may_not_quit_the_app_over_unsaved_changes(cx: &mut TestAppContext) {
    use fasttext::terminate::{self, Reply};
    use std::{cell::Cell, rc::Rc};

    let scratch = Scratch::new("terminate");
    let path = scratch.file("note.md", "saved");
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);
    let held_back = Rc::new(Cell::new(0));
    terminate::when_held_back({
        let held_back = held_back.clone();
        move || held_back.set(held_back.get() + 1)
    });

    // Nothing unsaved: logging out, or Quit in the Dock, just quits.
    assert_eq!(terminate::asked(), Reply::Now);
    assert_eq!(held_back.get(), 0);

    // Something unsaved: not yet, and the app is told to ask.
    type_text("unsaved ", window, cx);
    assert_eq!(terminate::asked(), Reply::Cancel);
    assert_eq!(held_back.get(), 1);

    // It asks as for its own Quit command. Asked to quit again meanwhile,
    // it does not put the question twice.
    dispatch(Quit, window, cx);
    assert!(cx.has_pending_prompt());
    assert_eq!(terminate::asked(), Reply::Cancel);
    dispatch(Quit, window, cx);
    cx.simulate_prompt_answer("取消");
    settle(window, cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(text(&workspace, cx), "unsaved saved");
    assert_eq!(terminate::asked(), Reply::Cancel);

    // Saved, there is nothing to hold it back.
    dispatch(Save, window, cx);
    assert_eq!(terminate::asked(), Reply::Now);

    // Changed again and given up when asked: the app is on its way out,
    // and the system is let through.
    type_text("more ", window, cx);
    assert_eq!(terminate::asked(), Reply::Cancel);
    dispatch(Quit, window, cx);
    cx.simulate_prompt_answer("不保存");
    settle(window, cx);
    assert_eq!(terminate::asked(), Reply::Now);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "unsaved saved");
}

fn video_fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/video")
        .join(name)
}

#[gpui_kit::test]
fn a_video_is_a_wallpaper_that_plays_while_the_window_is_in_front(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let directory = Settings::directory().unwrap();
    let at = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).wallpaper_video_at());
    assert_eq!(at(cx), None);

    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.use_editing_image(video_fixture("colors.mp4"), window, cx);
        });
    })
    .unwrap();
    // The copy is made, and a picture of its start softened, off the main
    // thread, which is not the tests' clock to move.
    let chosen = |cx: &mut TestAppContext| {
        cx.update(|cx| workspace.read(cx).editing_image().map(PathBuf::from))
    };
    for _ in 0..200 {
        settle(window, cx);
        if chosen(cx).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let kept = chosen(cx).expect("the video was taken as the wallpaper");
    assert_eq!(kept.extension().unwrap(), "mp4");
    assert_eq!(kept.parent(), Some(directory.as_path()));
    assert!(kept.with_extension("still.png").is_file());
    assert!(kept.with_extension("soft.png").is_file());
    assert_eq!(
        Settings::load().editing_background_image,
        Some(kept.clone())
    );
    // It is a video to the window, which draws it behind everything.
    assert!(at(cx).is_some());
    assert!(has("page-backdrop", window, cx));

    // Behind another window it shows its first picture and waits.
    let draw_for = |millis: u64, cx: &mut TestAppContext| {
        for _ in 0..millis / 10 {
            std::thread::sleep(Duration::from_millis(10));
            cx.update_window(window, |_, window, cx| window.render_frame(cx))
                .unwrap();
        }
    };
    draw_for(400, cx);
    assert_eq!(at(cx), Some(Some(Duration::ZERO)));

    // In front it goes on: the pictures of the video come one after
    // another, and after its last the first again, later by its length.
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    let mut seen = Vec::new();
    for _ in 0..600 {
        draw_for(10, cx);
        let now = at(cx).flatten().unwrap();
        if seen.last() != Some(&now) {
            seen.push(now);
        }
        if now >= Duration::from_millis(900) {
            break;
        }
    }
    assert!(
        seen.last()
            .is_some_and(|last| *last >= Duration::from_millis(900)),
        "the video did not go on: {seen:?}"
    );
    assert!(seen.windows(2).all(|pair| pair[0] < pair[1]), "{seen:?}");
    // Every picture is a tenth of a second after the one before.
    assert!(seen.iter().all(|at| at.as_millis() % 100 == 0), "{seen:?}");

    // Taken away, nothing plays and nothing of it is kept.
    cx.update_window(window, |_, window, cx| {
        window.dispatch_action(Box::new(ResetEditingBackground), cx);
    })
    .unwrap();
    for _ in 0..200 {
        settle(window, cx);
        if !kept.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(at(cx), None);
    assert!(!has("page-backdrop", window, cx));
    assert!(!kept.exists() && !kept.with_extension("still.png").exists());
}

#[gpui_kit::test]
fn a_video_the_app_cannot_play_is_not_taken_and_says_why(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let directory = Settings::directory().unwrap();
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.use_editing_image(video_fixture("hevc.mp4"), window, cx);
            workspace.use_startup_image(video_fixture("hevc.mp4"), window, cx);
        });
    })
    .unwrap();
    for _ in 0..40 {
        settle(window, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.update(|cx| {
        let workspace = workspace.read(cx);
        assert_eq!(workspace.editing_image(), None);
        assert_eq!(workspace.startup_image(), None);
        assert_eq!(workspace.wallpaper_video_at(), None);
    });
    // Nothing of it was left among the settings.
    let left: Vec<_> = std::fs::read_dir(&directory)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != "settings.json")
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[gpui_kit::test]
fn a_video_plays_as_the_startup_animation(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.use_startup_image(video_fixture("colors.mov"), window, cx);
        });
    })
    .unwrap();
    let chosen = |cx: &mut TestAppContext| {
        cx.update(|cx| workspace.read(cx).startup_image().map(PathBuf::from))
    };
    for _ in 0..200 {
        settle(window, cx);
        if chosen(cx).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let kept = chosen(cx).expect("the video was taken for the startup animation");
    assert_eq!(kept.extension().unwrap(), "mov");
    assert_eq!(Settings::load().startup_animation_image, Some(kept));

    play_startup_animation(&workspace, window, cx);
    cx.update_window(window, |_, window, cx| {
        // The picture plays, not the sky.
        assert!(window.try_find("startup-picture").is_some());
        assert!(window.try_find("startup-sky").is_none());
        window.press("escape", cx);
    })
    .unwrap();
    settle(window, cx);
    assert!(!cx.update(|cx| workspace.read(cx).startup_animation_is_playing()));
}

#[gpui_kit::test]
fn quitting_asks_about_what_was_changed_while_another_document_was_being_saved(
    cx: &mut TestAppContext,
) {
    use fasttext::terminate::{self, Reply};

    let scratch = Scratch::new("quit-during-save");
    let a = scratch.file("a.md", "a");
    let b = scratch.file("b.md", "b");
    let (window, workspace) = open_workspace(cx);
    open(&b, &workspace, window, cx);
    open(&a, &workspace, window, cx);
    type_text("changed ", window, cx);
    let other = cx.update(|cx| {
        let workspace = workspace.read(cx);
        assert_eq!(workspace.document_count(), 2);
        workspace.documents()[0].clone()
    });
    assert_eq!(
        cx.update(|cx| other.read(cx).path().map(PathBuf::from)),
        Some(b.clone())
    );

    // A is saved on the way out. While its file is being written, B, which
    // had nothing unsaved when the app was asked to quit, is typed in.
    dispatch(Quit, window, cx);
    cx.simulate_prompt_answer("保存");
    while std::fs::read_to_string(&a).unwrap() != "changed a" {
        assert!(cx.executor().tick(), "the file is never written");
    }
    cx.update_window(window, |_, window, cx| {
        other.update(cx, |document, cx| {
            document.apply_edit(
                fasttext::markdown::TextEdit {
                    range: 0..0,
                    replacement: "late ".into(),
                    selection: 5..5,
                },
                window,
                cx,
            )
        });
    })
    .unwrap();
    settle(window, cx);

    // The app is not let go with that unsaved: it asks about B as well.
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "b");
    assert_eq!(terminate::asked(), Reply::Cancel);
    let (question, _) = cx
        .pending_prompt()
        .expect("the app asks about the other document");
    assert!(question.contains("b.md"), "{question}");
    cx.simulate_prompt_answer("保存");
    settle(window, cx);
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "late b");
    assert_eq!(terminate::asked(), Reply::Now);
}

#[gpui_kit::test]
fn a_save_asked_for_while_a_save_as_is_under_way_goes_to_the_new_file(cx: &mut TestAppContext) {
    let scratch = Scratch::new("save-during-save-as");
    let a = scratch.file("a.md", "first");
    let b = scratch.dir().join("b.md");
    let (window, workspace) = open_workspace(cx);
    open(&a, &workspace, window, cx);

    dispatch(SaveAs, window, cx);
    let target = b.clone();
    cx.simulate_new_path_selection(move |_| Some(target));
    // Up to where B has been written, before the app has heard of it.
    while !b.exists() {
        assert!(cx.executor().tick(), "the new file is never written");
    }
    cx.update_window(window, |_, window, cx| {
        window.input("more ", cx);
        window.dispatch_action(Box::new(Save), cx);
    })
    .unwrap();
    settle(window, cx);

    // What was typed since is in B, where the document now lives; A holds
    // what it held before any of this.
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "more first");
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "first");
    assert_eq!(
        cx.update(|cx| workspace
            .read(cx)
            .active_document()
            .read(cx)
            .path()
            .map(PathBuf::from)),
        Some(b)
    );
    assert!(!is_dirty(&workspace, cx));
}

#[gpui_kit::test]
fn a_file_is_one_document_however_its_name_is_cased(cx: &mut TestAppContext) {
    let scratch = Scratch::new("same-file-case");
    let note = scratch.file("ReviewNote.md", "note");
    if !scratch.dir().join("reviewnote.md").exists() {
        // A volume that tells names apart by their case: these are two files.
        return;
    }
    let other = scratch.file("other.md", "other");
    let (window, workspace) = open_workspace(cx);
    let count = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).document_count());

    // Opened under another casing, it is the tab it already has.
    open(&note, &workspace, window, cx);
    open(&scratch.dir().join("REVIEWNOTE.md"), &workspace, window, cx);
    assert_eq!(count(cx), 1);

    // Saving another document onto it under another casing is saving onto
    // it: with changes of its own there, that is refused.
    type_text("edited ", window, cx);
    open(&other, &workspace, window, cx);
    assert_eq!(count(cx), 2);
    let save_as = |name: &str, cx: &mut TestAppContext| {
        let target = scratch.dir().join(name);
        dispatch(SaveAs, window, cx);
        cx.simulate_new_path_selection(move |_| Some(target));
        settle(window, cx);
    };
    save_as("reviewnote.md", cx);
    assert_eq!(std::fs::read_to_string(&note).unwrap(), "note");
    assert_eq!(count(cx), 2);

    // Without, its tab gives way, and the file is known by the name it has.
    dispatch(PreviousDocument, window, cx);
    dispatch(Save, window, cx);
    dispatch(NextDocument, window, cx);
    assert_eq!(text(&workspace, cx), "other");
    save_as("reviewnote", cx);
    cx.simulate_prompt_answer("替换");
    settle(window, cx);
    assert_eq!(std::fs::read_to_string(&note).unwrap(), "other");
    assert_eq!(count(cx), 1);
    assert_eq!(
        cx.update(|cx| workspace
            .read(cx)
            .active_document()
            .read(cx)
            .path()
            .map(PathBuf::from)),
        Some(note)
    );
}

#[gpui_kit::test]
fn a_checkbox_clicked_before_the_preview_caught_up_changes_nothing_else(cx: &mut TestAppContext) {
    let scratch = Scratch::new("stale-checkbox");
    let path = scratch.file("draft.md", "- [ ] task\n");
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);
    // Where the checkbox is drawn, beside the source editor.
    let checkbox = gpui_kit::point(px(35.), px(24.));
    cx.update_window(window, |_, window, cx| {
        window.click_at("preview-pane", checkbox, cx)
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(text(&workspace, cx), "- [x] task\n");

    // Another task typed above it, and a click on the checkbox before the
    // preview has caught up. The preview still shows the first task there,
    // and the place it gives is where the new one's checkbox is now.
    select(0..0, &workspace, cx);
    cx.update_window(window, |_, window, cx| {
        let editor = workspace
            .read(cx)
            .active_document()
            .read(cx)
            .editor()
            .clone();
        editor.update(cx, |editor, cx| editor.focus(window, cx));
        window.input("- [x] new\n", cx);
    })
    .unwrap();
    cx.update_window(window, |_, window, cx| {
        window.click_at("preview-pane", checkbox, cx)
    })
    .unwrap();
    settle(window, cx);
    // Neither task changed: the click was on one that is not there now.
    assert_eq!(text(&workspace, cx), "- [x] new\n- [x] task\n");

    // Once the preview shows the text, the click is the new task's.
    cx.update_window(window, |_, window, cx| {
        window.click_at("preview-pane", checkbox, cx)
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(text(&workspace, cx), "- [ ] new\n- [x] task\n");
}

/// Draws Markdown with a footnote, through the preview's own extensions,
/// and notes every picture asked for.
struct FootnotePictures {
    asked: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl gpui_kit::Render for FootnotePictures {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        let asked = self.asked.clone();
        let images: fasttext::preview::Images = std::sync::Arc::new(move |uri| {
            asked.lock().unwrap().push(uri.to_string());
            (fasttext::preview::embedded_images())(uri)
        });
        gpui_kit::base::TextView::markdown(
            "footnote-pictures",
            "Text ![body](body.png) and a note[^n].\n\n[^n]: Note ![note](https://other.example/note.png)",
        )
        .markdown_extensions(fasttext::preview::markdown_extensions(images.clone()))
        .image_source(move |uri| images(uri))
    }
}

#[gpui_kit::test]
fn a_picture_in_a_footnote_comes_from_where_the_others_do(cx: &mut TestAppContext) {
    cx.update(fasttext::init);
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (_, window) = cx.add_window_view(|_, _| FootnotePictures {
        asked: asked.clone(),
    });
    for _ in 0..6 {
        window.run_until_parked();
        window.update(|window, cx| window.draw(cx).clear(cx));
    }
    // The note is a view of its own; it asks the same as the text around it,
    // so the setting for remote pictures, and what only shows what is
    // written out, hold in it too.
    let asked = asked.lock().unwrap();
    assert!(asked.iter().any(|uri| uri == "body.png"), "{asked:?}");
    assert!(
        asked
            .iter()
            .any(|uri| uri == "https://other.example/note.png"),
        "{asked:?}"
    );
}

/// The names of the files of the open documents, in the order of their
/// tabs, and the name of the one showing.
fn open_names(
    workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
    cx: &mut TestAppContext,
) -> (Vec<String>, String) {
    let (documents, showing) = open_documents(workspace, cx);
    let names: Vec<_> = documents
        .into_iter()
        .map(|(name, _, _)| name.unwrap_or_default())
        .collect();
    let showing = names[showing].clone();
    (names, showing)
}

/// The ID of the open document whose file is called `name`, as the menu of
/// its tab names it.
fn document_id(
    name: &str,
    workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
    cx: &mut TestAppContext,
) -> gpui_kit::EntityId {
    cx.update(|cx| {
        workspace
            .read(cx)
            .open_documents()
            .find(|document| {
                document
                    .read(cx)
                    .path()
                    .and_then(|path| path.file_name())
                    .is_some_and(|file| file.to_string_lossy() == name)
            })
            .expect("the document is open")
            .entity_id()
    })
}

/// Four saved notes open in a window, `d.md` showing.
fn four_notes(
    name: &str,
    cx: &mut TestAppContext,
) -> (
    Scratch,
    gpui_kit::AnyWindowHandle,
    gpui_kit::Entity<fasttext::workspace::Workspace>,
) {
    let scratch = Scratch::new(name);
    let (window, workspace) = open_workspace(cx);
    for note in ["a.md", "b.md", "c.md", "d.md"] {
        let path = scratch.file(note, note);
        open(&path, &workspace, window, cx);
    }
    (scratch, window, workspace)
}

#[gpui_kit::test]
fn the_menu_of_a_tab_closes_the_others_or_the_ones_to_its_right(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = four_notes("close-several", cx);
    assert_eq!(
        open_names(&workspace, cx),
        (
            vec!["a.md".into(), "b.md".into(), "c.md".into(), "d.md".into()],
            "d.md".into()
        )
    );

    // To the right of a tab that is not the one showing: the one showing
    // goes with them, and the tab the menu was on is shown in its place.
    let b = document_id("b.md", &workspace, cx).as_u64();
    dispatch(
        CloseDocuments {
            which: Closing::ToTheRight,
            about: Some(b),
        },
        window,
        cx,
    );
    assert!(!cx.has_pending_prompt());
    assert_eq!(
        open_names(&workspace, cx),
        (vec!["a.md".into(), "b.md".into()], "b.md".into())
    );

    // With nothing to its right there is nothing to close.
    dispatch(
        CloseDocuments {
            which: Closing::ToTheRight,
            about: Some(b),
        },
        window,
        cx,
    );
    assert_eq!(open_names(&workspace, cx).0.len(), 2);

    // One tab from its menu, while another is showing: what is showing
    // stays.
    let a = document_id("a.md", &workspace, cx).as_u64();
    for note in ["c.md", "d.md"] {
        open(&_scratch.dir().join(note), &workspace, window, cx);
    }
    dispatch(
        CloseDocuments {
            which: Closing::This,
            about: Some(a),
        },
        window,
        cx,
    );
    assert_eq!(
        open_names(&workspace, cx),
        (
            vec!["b.md".into(), "c.md".into(), "d.md".into()],
            "d.md".into()
        )
    );

    // The others, as the menu bar gives it: counted from the one showing.
    dispatch(CloseDocuments::of(Closing::Others), window, cx);
    assert_eq!(
        open_names(&workspace, cx),
        (vec!["d.md".into()], "d.md".into())
    );

    // A menu left open over a tab that was closed since closes nothing.
    dispatch(
        CloseDocuments {
            which: Closing::All,
            about: Some(a),
        },
        window,
        cx,
    );
    assert_eq!(open_names(&workspace, cx).0, vec!["d.md".to_string()]);
}

#[gpui_kit::test]
fn closing_the_saved_ones_keeps_what_is_not_saved_and_asks_nothing(cx: &mut TestAppContext) {
    let (scratch, window, workspace) = four_notes("close-saved", cx);
    open(&scratch.dir().join("b.md"), &workspace, window, cx);
    type_text("unsaved ", window, cx);
    open(&scratch.dir().join("d.md"), &workspace, window, cx);

    dispatch(CloseDocuments::of(Closing::Saved), window, cx);
    assert!(!cx.has_pending_prompt());
    let (documents, _) = open_documents(&workspace, cx);
    assert_eq!(
        documents,
        vec![(Some("b.md".to_string()), "unsaved b.md".to_string(), true)]
    );
    // Nothing was written on the way.
    assert_eq!(
        std::fs::read_to_string(scratch.dir().join("b.md")).unwrap(),
        "b.md"
    );

    // With none saved there is nothing more to close.
    dispatch(CloseDocuments::of(Closing::Saved), window, cx);
    assert_eq!(open_documents(&workspace, cx).0.len(), 1);
}

#[gpui_kit::test]
fn closing_all_asks_about_each_unsaved_one_and_stops_where_the_user_does(cx: &mut TestAppContext) {
    let (scratch, window, workspace) = four_notes("close-all", cx);
    for note in ["a.md", "c.md"] {
        open(&scratch.dir().join(note), &workspace, window, cx);
        type_text("unsaved ", window, cx);
    }
    open(&scratch.dir().join("d.md"), &workspace, window, cx);

    // The saved ones go at once; the first unsaved one is shown and asked
    // about. Kept, it stops the rest from closing too.
    dispatch(CloseDocuments::of(Closing::All), window, cx);
    assert!(cx.has_pending_prompt());
    assert_eq!(
        open_names(&workspace, cx),
        (vec!["a.md".into(), "c.md".into()], "a.md".into())
    );
    cx.simulate_prompt_answer("取消");
    settle(window, cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(open_names(&workspace, cx).0.len(), 2);

    // Asked again: one is saved on the way out, the other let go.
    dispatch(CloseDocuments::of(Closing::All), window, cx);
    cx.simulate_prompt_answer("保存");
    settle(window, cx);
    assert!(cx.has_pending_prompt());
    assert_eq!(open_names(&workspace, cx).1, "c.md");
    cx.simulate_prompt_answer("不保存");
    settle(window, cx);
    assert_eq!(
        std::fs::read_to_string(scratch.dir().join("a.md")).unwrap(),
        "unsaved a.md"
    );
    assert_eq!(
        std::fs::read_to_string(scratch.dir().join("c.md")).unwrap(),
        "c.md"
    );
    // The window keeps one empty document, and in that there is nothing
    // left to close.
    let (documents, _) = open_documents(&workspace, cx);
    assert_eq!(documents, vec![(None, String::new(), false)]);
    dispatch(CloseDocuments::of(Closing::All), window, cx);
    assert_eq!(open_documents(&workspace, cx).0.len(), 1);
}

#[gpui_kit::test]
fn the_menu_of_a_tab_offers_only_what_would_close_something(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace(cx);
    let offered = |name: Option<&str>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let workspace = workspace.read(cx);
            let about = workspace
                .open_documents()
                .find(|document| {
                    let document = document.read(cx);
                    let file = document.path().and_then(|path| path.file_name());
                    file.map(|file| file.to_string_lossy().into_owned())
                        .as_deref()
                        == name
                })
                .expect("the document is open")
                .clone();
            workspace
                .closing_offered(&about, cx)
                .into_iter()
                .filter(|(_, offered)| *offered)
                .map(|(which, _)| which)
                .collect::<Vec<_>>()
        })
    };

    // A window as it opens: one untouched document, and nothing to close.
    assert_eq!(offered(None, cx), vec![]);

    let scratch = Scratch::new("closing-offered");
    for note in ["a.md", "b.md"] {
        let path = scratch.file(note, note);
        open(&path, &workspace, window, cx);
    }
    assert_eq!(
        offered(Some("a.md"), cx),
        vec![
            Closing::This,
            Closing::Others,
            Closing::ToTheRight,
            Closing::Saved,
            Closing::All
        ]
    );
    // The last tab has none to its right.
    assert_eq!(
        offered(Some("b.md"), cx),
        vec![Closing::This, Closing::Others, Closing::Saved, Closing::All]
    );

    // With every document unsaved there are no saved ones to close.
    type_text("unsaved ", window, cx);
    open(&scratch.dir().join("a.md"), &workspace, window, cx);
    type_text("unsaved ", window, cx);
    assert_eq!(
        offered(Some("b.md"), cx),
        vec![Closing::This, Closing::Others, Closing::All]
    );

    // And the menu itself is made of the same: every way to close, with
    // the names the tab's menu shows.
    let names: Vec<_> = [
        Closing::This,
        Closing::Others,
        Closing::ToTheRight,
        Closing::Saved,
        Closing::All,
    ]
    .map(Closing::name)
    .to_vec();
    assert_eq!(
        names,
        ["关闭", "关闭其他", "关闭右侧", "关闭已保存", "全部关闭"]
    );
    // The commands are in the list whose keys can be changed.
    for id in ["close-others", "close-saved", "close-all"] {
        assert!(COMMANDS.iter().any(|command| command.id == id), "{id}");
    }
}

#[gpui_kit::test]
fn the_sidebar_lists_the_open_documents_where_each_can_be_closed(cx: &mut TestAppContext) {
    use gpui_kit::{
        Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput,
    };

    let scratch = Scratch::new("open-list");
    let (window, workspace) = open_workspace(cx);
    for note in ["a.md", "b.md", "c.md"] {
        let path = scratch.file(note, note);
        open(&path, &workspace, window, cx);
    }
    click("sidebar-open-documents", window, cx);
    let has_row = |name: &str, cx: &mut TestAppContext| {
        let id = document_id(name, &workspace, cx);
        cx.update_window(window, |_, window, _| {
            window.try_find(("open-document", id)).is_some()
        })
        .unwrap()
    };
    assert!(
        ["a.md", "b.md", "c.md"]
            .iter()
            .all(|name| has_row(name, cx))
    );

    // A row shows its document.
    let a = document_id("a.md", &workspace, cx);
    cx.update_window(window, |_, window, cx| {
        window.click(("open-document", a), cx)
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(open_names(&workspace, cx).1, "a.md");

    // The button to close one is brought out by the pointer over its row,
    // and closes that document without showing it first.
    let b = document_id("b.md", &workspace, cx);
    let button = cx
        .update_window(window, |_, window, _| {
            window.find(("close-open-document", b)).bounds()
        })
        .unwrap();
    let position = button.center();
    for event in [
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers: Modifiers::default(),
        }),
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
        }),
    ] {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(event, cx);
        })
        .unwrap();
        settle(window, cx);
    }
    assert_eq!(
        open_names(&workspace, cx),
        (vec!["a.md".into(), "c.md".into()], "a.md".into())
    );
}

#[gpui_kit::test]
fn closing_the_other_tabs_can_be_given_a_key(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = four_notes("close-others-key", cx);
    let press = |key: &str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press(key, cx))
            .unwrap();
        settle(window, cx);
    };

    // As the app comes it has none: a slip of the hand closes no tabs.
    let command = fasttext::actions::command("close-others").unwrap();
    assert_eq!(command.key, "");

    click("settings-button", window, cx);
    click("settings-shortcuts", window, cx);
    reveal_in_settings("key-close-others", window, cx);
    click("key-close-others", window, cx);
    press("cmd-alt-w", cx);
    assert_eq!(
        cx.update(|cx| workspace.read(cx).command_key(command).to_string()),
        // As the key is written once it is taken.
        "alt-cmd-w"
    );
    dispatch(ToggleSettings, window, cx);

    press("cmd-alt-w", cx);
    assert_eq!(
        open_names(&workspace, cx),
        (vec!["d.md".into()], "d.md".into())
    );
}

#[gpui_kit::test]
fn the_app_starts_with_the_folder_named_for_it_whatever_was_shown_last(cx: &mut TestAppContext) {
    use fasttext::settings::FileSort;

    let scratch = Scratch::new("startup-folder");
    let (named, last) = (scratch.dir().join("named"), scratch.dir().join("last"));
    for folder in [&named, &last] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("a.md"), "# A\n").unwrap();
    }
    let (window, workspace) = open_workspace(cx);
    let shown = |workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
                 cx: &mut TestAppContext| {
        cx.update(|cx| workspace.read(cx).folder().map(Path::to_path_buf))
    };
    click("settings-button", window, cx);
    assert!(has("startup-folder-last", window, cx) && !has("startup-folder-path", window, cx));

    // One is named, as the dialog would; it is said which, and remembered.
    cx.update_window(window, |_, _, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_startup_folder(named.clone(), cx)
        });
    })
    .unwrap();
    settle(window, cx);
    assert!(has("startup-folder-path", window, cx));
    assert_eq!(Settings::load().startup_folder.as_deref(), Some(&*named));

    // Another folder is the one shown when the app is left...
    dispatch(ToggleSettings, window, cx);
    open(&last, &workspace, window, cx);
    assert_eq!(shown(&workspace, cx).as_deref(), Some(&*last));
    // ...and the named one is the one it starts with.
    let (_, again) = start_again(cx);
    assert_eq!(shown(&again, cx).as_deref(), Some(&*named));

    // Asking for the last one, or for none, lets the named one go.
    click("settings-button", window, cx);
    click("startup-folder-last", window, cx);
    assert_eq!(Settings::load().startup_folder, None);
    assert!(Settings::load().restore_folder && !has("startup-folder-path", window, cx));
    click("startup-folder-none", window, cx);
    assert!(!Settings::load().restore_folder);

    // How the files of the folder are listed is chosen on the same page,
    // and the two ends are called by what is between them.
    let order = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).file_order());
    assert_eq!((order(cx).by, order(cx).reversed), (FileSort::Name, false));
    click("file-sort-modified", window, cx);
    click("file-sort-backward", window, cx);
    assert_eq!(
        (order(cx).by, order(cx).reversed),
        (FileSort::Modified, true)
    );
    let settings = Settings::load();
    assert_eq!(
        (settings.file_sort, settings.file_sort_reversed),
        (FileSort::Modified, true)
    );
    click("file-sort-name", window, cx);
    assert_eq!((order(cx).by, order(cx).reversed), (FileSort::Name, true));
}

/// A document long enough that neither pane shows all of it, and which
/// the preview takes a good deal more room for than the editor does:
/// twenty sections, each a heading, which the preview sets large, and a
/// paragraph of three lines of source. Forty blocks in all.
fn long_note() -> String {
    (1..=20)
        .map(|n| {
            format!(
                "## 第{n}节\n\n第{n}段开头。{line}\n{line}\n{line}第{n}段结尾。\n",
                line = "这一段写得长一些，在两边都要折成好几行，看得出各自滚到了哪里。"
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Puts the caret of the source editor after `what`.
fn caret_after(
    what: &str,
    workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
    window: gpui_kit::AnyWindowHandle,
    cx: &mut TestAppContext,
) {
    let text = text(workspace, cx);
    let at = text.find(what).expect("the text is in the document") + what.len();
    let before = &text[..at];
    let line = before.matches('\n').count() as u32;
    let column = before.rsplit('\n').next().unwrap().encode_utf16().count() as u32;
    cx.update_window(window, |_, window, cx| {
        let editor = workspace
            .read(cx)
            .active_document()
            .read(cx)
            .editor()
            .clone();
        editor.update(cx, |editor, cx| {
            editor.set_cursor_position(Position::new(line, column), window, cx);
        });
    })
    .unwrap();
    settle(window, cx);
}

/// Scrolls the source editor to `rows` rows down from the top of the text.
fn scroll_editor_to(
    rows: f64,
    workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
    window: gpui_kit::AnyWindowHandle,
    cx: &mut TestAppContext,
) {
    cx.update_window(window, |_, _, cx| {
        let editor = workspace
            .read(cx)
            .active_document()
            .read(cx)
            .editor()
            .clone();
        editor.update(cx, |editor, cx| {
            let row = f64::from(f32::from(editor.line_height().unwrap()));
            editor.set_scroll_y_f64(-(row * rows), cx);
        });
    })
    .unwrap();
    settle(window, cx);
}

/// The row at the top of the preview and how far into it the top is; where
/// the caret of the editor is drawn, top to bottom; and where the preview
/// draws the row the caret is in, with the preview's own bounds.
struct Panes {
    top: (usize, gpui_kit::Pixels),
    rows: usize,
    caret: (gpui_kit::Pixels, gpui_kit::Pixels),
    block: Option<(gpui_kit::Pixels, gpui_kit::Pixels)>,
    preview: (gpui_kit::Pixels, gpui_kit::Pixels),
}

fn panes(
    workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
    cx: &mut TestAppContext,
) -> Panes {
    cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        assert!(!document.preview_is_behind(), "the preview has caught up");
        let list = document.preview().read(cx).list_state().clone();
        // The map is of the rows the preview shows.
        assert_eq!(document.blocks().len(), list.item_count());
        let editor = document.editor().read(cx);
        let caret = editor
            .prepaint_caret_geometry()
            .expect("the caret is drawn")
            .cursor_bounds();
        let line = editor.cursor_position().line as usize;
        let block = document
            .blocks()
            .block_at_line(line)
            .and_then(|(block, _)| list.bounds_for_item(block));
        let top = list.logical_scroll_top();
        let preview = list.viewport_bounds();
        Panes {
            top: (top.item_ix, top.offset_in_item),
            rows: list.item_count(),
            caret: (caret.top(), caret.bottom()),
            block: block.map(|bounds| (bounds.top(), bounds.bottom())),
            preview: (preview.top(), preview.bottom()),
        }
    })
}

#[gpui_kit::test]
fn blank_lines_typed_in_the_split_view_leave_the_preview_where_it_is(cx: &mut TestAppContext) {
    // The preview has a row for each block, and more rows once blank lines
    // are left on purpose. It used to start its list over whenever their
    // number changed: at the top of the document, whatever was showing,
    // so that what had just been typed was nowhere to be seen.
    let scratch = Scratch::new("rows-keep-place");
    let path = scratch.file("note.md", &long_note());
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);

    // Scrolled a little, the preview shows the block at the top of the
    // editor, part of the way down it.
    let rows = cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        // The second line of the second paragraph: line 9 of the source.
        let rows = document.editor().read(cx).display_map();
        rows.buffer_line_to_display_row(9) as f64
    });
    scroll_editor_to(rows, &workspace, window, cx);
    let before = panes(&workspace, cx);
    assert_eq!(before.top.0, 3, "the preview has followed the editor");
    assert!(before.top.1 > px(0.), "to within the block at its top");

    // Blank lines after a paragraph that both panes show: two rows more,
    // for the two blank lines beyond the one between paragraphs, and the
    // preview has not moved.
    caret_after("第3段结尾。", &workspace, window, cx);
    assert_eq!(panes(&workspace, cx).top, before.top);
    type_text("\n\n", window, cx);
    let after = panes(&workspace, cx);
    assert_eq!(after.rows, before.rows + 2);
    assert_eq!(after.top, before.top);

    // Taken out again, the same.
    for _ in 0..2 {
        cx.update_window(window, |_, window, cx| window.press("backspace", cx))
            .unwrap();
    }
    settle(window, cx);
    let after = panes(&workspace, cx);
    assert_eq!(after.rows, before.rows);
    assert_eq!(after.top, before.top);

    // A paragraph typed there: a row more, and the preview where it was.
    type_text("\n\n新的一段。", window, cx);
    let after = panes(&workspace, cx);
    assert_eq!(after.rows, before.rows + 1);
    assert_eq!(after.top, before.top);
}

#[gpui_kit::test]
fn rows_that_come_above_what_the_preview_shows_do_not_move_it(cx: &mut TestAppContext) {
    // The preview alone, so that nothing follows a caret: it is scrolled
    // to the fourth paragraph, its eighth row, part of the way down it,
    // and blank lines come in far above. The paragraph at the top is the
    // same one, two rows further down the list, and as far into it as
    // before.
    let scratch = Scratch::new("rows-above");
    let note = long_note();
    let path = scratch.file("note.md", &note);
    let (window, workspace) = open_workspace_in(ViewMode::Preview, cx);
    open(&path, &workspace, window, cx);

    let list = cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        document.preview().read(cx).list_state().clone()
    });
    list.scroll_to(gpui_kit::ListOffset {
        item_ix: 7,
        offset_in_item: px(30.),
    });
    settle(window, cx);
    let top = list.logical_scroll_top();
    assert_eq!((top.item_ix, top.offset_in_item), (7, px(30.)));

    let at = note.find("第2段结尾。").unwrap() + "第2段结尾。".len();
    let edit = |range: std::ops::Range<usize>, replacement: &str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            let document = workspace.read(cx).active_document().clone();
            document.update(cx, |document, cx| {
                document.apply_edit(
                    fasttext::markdown::TextEdit {
                        range,
                        replacement: replacement.to_string(),
                        selection: 0..0,
                    },
                    window,
                    cx,
                );
            });
        })
        .unwrap();
        settle(window, cx);
    };
    edit(at..at, "\n\n", cx);
    assert_eq!(list.item_count(), 42);
    let top = list.logical_scroll_top();
    assert_eq!((top.item_ix, top.offset_in_item), (9, px(30.)));

    // And taken out again, it is the eighth row again.
    edit(at..at + 2, "", cx);
    assert_eq!(list.item_count(), 40);
    let top = list.logical_scroll_top();
    assert_eq!((top.item_ix, top.offset_in_item), (7, px(30.)));

    // The paragraph at the top itself broken in two: the top stays with
    // the first of the two, as far down as it was.
    let at = note.find("第4段开头。").unwrap() + "第4段开头。".len();
    edit(at..at, "\n\n", cx);
    assert_eq!(list.item_count(), 41);
    let top = list.logical_scroll_top();
    assert_eq!((top.item_ix, top.offset_in_item), (7, px(30.)));
}

#[gpui_kit::test]
fn the_preview_shows_beside_the_caret_what_it_would_not_show(cx: &mut TestAppContext) {
    // The preview sets the text larger and the headings larger still:
    // what the editor has room for, it has not. The last paragraph the
    // editor shows all of is below all the preview shows.
    let scratch = Scratch::new("follow-caret");
    let note = long_note();
    let path = scratch.file("note.md", &note);
    let (window, workspace) = open_workspace(cx);
    open(&path, &workspace, window, cx);
    let start = panes(&workspace, cx);
    assert_eq!(start.top, (0, px(0.)));
    let paragraph = cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        let editor = document.editor().read(cx);
        let list = document.preview().read(cx).list_state().clone();
        // The rows the editor shows, less the one it may show part of.
        let shown = editor.visible_row_range().unwrap().end - 2;
        let paragraph = (1..=20)
            .rev()
            .find(|n| {
                let end = note.find(&format!("第{n}段结尾。")).unwrap();
                note[..end].matches('\n').count() < shown
            })
            .expect("the editor shows a paragraph");
        // Two blocks to a section: the heading, then the paragraph.
        let block = (paragraph - 1) * 2 + 1;
        let (block, preview) = (list.bounds_for_item(block), list.viewport_bounds());
        // Its end is: the row is not laid out at all, or runs out of the
        // preview at the bottom.
        assert!(
            block.is_none_or(|block| block.bottom() > preview.bottom()),
            "paragraph {paragraph} ends below what the preview shows: {block:?} in {preview:?}"
        );
        paragraph
    });

    // The caret put at its end: the preview shows all of that paragraph,
    // its end at the height the caret is at, or as near as leaves it
    // clear of the bottom edge, which is where the caret is.
    const EDGE: gpui_kit::Pixels = px(72.);
    caret_after(&format!("第{paragraph}段结尾。"), &workspace, window, cx);
    let shown = panes(&workspace, cx);
    let (top, bottom) = shown.block.expect("the paragraph is laid out");
    let caret = (shown.caret.0 + shown.caret.1) / 2.;
    assert!(
        shown.preview.0 <= top && bottom <= shown.preview.1,
        "the paragraph is at {top:?} to {bottom:?}, the preview {:?}",
        shown.preview
    );
    assert!(
        top <= caret && caret - EDGE <= bottom,
        "the paragraph is at {top:?} to {bottom:?}, the caret at {caret:?}"
    );
    assert!(shown.top.0 > 0, "the preview was scrolled to show it");

    // Blank lines typed under it: the rows for them come where the caret
    // is, and are in view with room to spare.
    type_text("\n\n\n", window, cx);
    let typed = panes(&workspace, cx);
    assert_eq!(typed.rows, start.rows + 3);
    let (top, bottom) = typed.block.expect("the blank line is laid out");
    let caret = (typed.caret.0 + typed.caret.1) / 2.;
    assert!(
        top <= caret && caret - EDGE <= bottom,
        "the blank line is at {top:?} to {bottom:?}, the caret at {caret:?}"
    );
    assert!(typed.preview.0 <= top && bottom <= typed.preview.1 - px(20.));

    // A caret put where the preview shows already moves nothing.
    let before = panes(&workspace, cx);
    caret_after(&format!("第{paragraph}段开头。"), &workspace, window, cx);
    let after = panes(&workspace, cx);
    let (top, bottom) = after.block.expect("the paragraph is laid out");
    assert!(after.preview.0 <= top && top < after.preview.1 && bottom > after.preview.0);
    assert_eq!(after.top, before.top);

    // And none of this is taken for scrolling: the caret blinking, which
    // has the editor say it changed, leaves the preview beside the caret.
    cx.executor().advance_clock(Duration::from_secs(2));
    settle(window, cx);
    assert_eq!(panes(&workspace, cx).top, before.top);

    // Scrolling the editor is: the preview goes to the block at its top.
    scroll_editor_to(40., &workspace, window, cx);
    let scrolled = panes(&workspace, cx);
    assert!(scrolled.top.0 > before.top.0);
    cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        let line = document
            .editor()
            .read(cx)
            .visible_row_range()
            .unwrap()
            .start;
        let (block, _) = document.blocks().block_at_line(line).unwrap();
        assert_eq!(scrolled.top.0, block);
    });
}

#[gpui_kit::test]
fn a_file_whose_tab_is_closed_stays_in_the_list_of_files(cx: &mut TestAppContext) {
    use gpui_kit::{
        Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput,
    };

    // The list of files is what the user works with: closing a tab used to
    // take the file out of it, and now puts the file away, where it was.
    let scratch = Scratch::new("shelf");
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    let mut paths = Vec::new();
    for note in ["a.md", "b.md", "c.md"] {
        let path = scratch.file(note, note);
        open(&path, &workspace, window, cx);
        paths.push(path);
    }
    click("sidebar-open-documents", window, cx);
    let listed = |cx: &mut TestAppContext| -> Vec<(String, bool)> {
        cx.update(|cx| {
            workspace
                .read(cx)
                .listed_files(cx)
                .into_iter()
                .map(|(name, open)| (name.to_string(), open))
                .collect()
        })
    };
    let place = |name: &str, cx: &mut TestAppContext| {
        cx.update(|cx| workspace.read(cx).shelved_place(name))
            .expect("the file is in the list, with no tab") as usize
    };
    let press = |position, cx: &mut TestAppContext| {
        for event in [
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
        ] {
            cx.update_window(window, |_, window, cx| {
                window.dispatch_event(event, cx);
            })
            .unwrap();
            settle(window, cx);
        }
    };
    let all = |open: [bool; 3]| -> Vec<(String, bool)> {
        ["a.md", "b.md", "c.md"]
            .into_iter()
            .map(String::from)
            .zip(open)
            .collect()
    };
    assert_eq!(listed(cx), all([true, true, true]));

    // The tab of the second is closed: two tabs, three files, and the
    // second where it was in the list.
    open(&paths[1], &workspace, window, cx);
    dispatch(CloseDocument, window, cx);
    assert_eq!(open_names(&workspace, cx).0, ["a.md", "c.md"]);
    assert_eq!(listed(cx), all([true, false, true]));

    // A press on it opens it again, there.
    let b = place("b.md", cx);
    cx.update_window(window, |_, window, cx| {
        window.click(("shelved-document", b), cx)
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(open_names(&workspace, cx).1, "b.md");
    assert_eq!(listed(cx), all([true, true, true]));

    // Closed with the others, by the command that closes every tab: the
    // files are all there still. (The window always shows a document, and
    // an empty one that nothing was written in is not a file of the list.)
    dispatch(CloseDocuments::of(Closing::All), window, cx);
    let mut put_away = all([false, false, false]);
    put_away.push(("未命名1.md".to_string(), true));
    assert_eq!(listed(cx), put_away);
    // Opened by name, as from the file panel, it comes back to its place.
    open(&paths[2], &workspace, window, cx);
    assert_eq!(listed(cx), all([false, false, true]));

    // The button on a row takes the file out of the list.
    let a = place("a.md", cx);
    let button = cx
        .update_window(window, |_, window, _| {
            window.find(("remove-shelved-document", a)).bounds()
        })
        .unwrap();
    press(button.center(), cx);
    assert_eq!(
        listed(cx),
        [("b.md".to_string(), false), ("c.md".to_string(), true)]
    );
    assert!(paths[0].exists());

    // A file that is gone when it is asked for leaves the list.
    std::fs::remove_file(&paths[1]).unwrap();
    let b = place("b.md", cx);
    cx.update_window(window, |_, window, cx| {
        window.click(("shelved-document", b), cx)
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(listed(cx), [("c.md".to_string(), true)]);
}

#[gpui_kit::test]
fn a_document_never_saved_is_put_away_with_its_text(cx: &mut TestAppContext) {
    let scratch = Scratch::new("shelf-draft");
    let kept = scratch.file("kept.md", "kept");
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    open(&kept, &workspace, window, cx);
    let listed = |cx: &mut TestAppContext| -> Vec<(String, bool)> {
        cx.update(|cx| {
            workspace
                .read(cx)
                .listed_files(cx)
                .into_iter()
                .map(|(name, open)| (name.to_string(), open))
                .collect()
        })
    };
    dispatch(NewDocument, window, cx);
    type_text("a draft", window, cx);
    assert_eq!(
        listed(cx),
        [
            ("kept.md".to_string(), true),
            ("未命名1.md".to_string(), true)
        ]
    );

    // Its tab closed, nothing is asked: it is in the list, and its text
    // with it.
    dispatch(CloseDocument, window, cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(
        listed(cx),
        [
            ("kept.md".to_string(), true),
            ("未命名1.md".to_string(), false)
        ]
    );
    // The next one never saved is not called what that one is.
    dispatch(NewDocument, window, cx);
    type_text("another", window, cx);
    assert_eq!(listed(cx)[2], ("未命名2.md".to_string(), true));

    // It is written down with the rest, and is in the list when the app
    // comes back, not opened.
    cx.executor().advance_clock(Duration::from_millis(1500));
    cx.run_until_parked();
    let (again_window, again) = start_again(cx);
    let listed_again = cx.update(|cx| {
        again
            .read(cx)
            .listed_files(cx)
            .into_iter()
            .map(|(name, open)| (name.to_string(), open))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        listed_again,
        [
            ("kept.md".to_string(), true),
            ("未命名1.md".to_string(), false),
            ("未命名2.md".to_string(), true),
        ]
    );
    assert_eq!(cx.update(|cx| again.read(cx).document_count()), 2);

    // Opened there, it is the draft it was: its name, its text, not saved.
    let place = cx
        .update(|cx| again.read(cx).shelved_place("未命名1.md"))
        .unwrap();
    cx.update_window(again_window, |_, window, cx| {
        again.update(cx, |workspace, cx| {
            workspace.open_shelved(place, window, cx)
        });
    })
    .unwrap();
    settle(again_window, cx);
    cx.update(|cx| {
        let document = again.read(cx).active_document().read(cx);
        assert_eq!(document.title().as_ref(), "未命名1.md");
        assert_eq!(document.text(cx).as_ref(), "a draft");
        assert!(document.is_dirty());
    });

    // Put away again and taken out of the list: that is the end of its
    // text, and is asked about first.
    dispatch(CloseDocument, again_window, cx);
    let place = cx
        .update(|cx| again.read(cx).shelved_place("未命名1.md"))
        .unwrap();
    let remove = |cx: &mut TestAppContext| {
        cx.update_window(again_window, |_, window, cx| {
            again.update(cx, |workspace, cx| {
                workspace.remove_shelved(place, window, cx)
            });
        })
        .unwrap();
        settle(again_window, cx);
    };
    remove(cx);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("取消");
    settle(again_window, cx);
    assert!(cx.update(|cx| again.read(cx).shelved_place("未命名1.md").is_some()));
    remove(cx);
    cx.simulate_prompt_answer("移除");
    settle(again_window, cx);
    assert!(cx.update(|cx| again.read(cx).shelved_place("未命名1.md").is_none()));
}

#[gpui_kit::test]
fn each_tab_of_the_sidebar_is_shown_by_a_key(cx: &mut TestAppContext) {
    use fasttext::actions::COMMANDS;

    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    let tab = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).sidebar_tab());
    let press = |keys: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press(keys, cx))
            .unwrap();
        settle(window, cx);
    };

    // The files and the folder are a key apart, and the keys next to each
    // other: one to the other and back without looking.
    press("cmd-shift-r", cx);
    assert_eq!(tab(cx), Some(SidebarTab::OpenDocuments));
    press("cmd-shift-e", cx);
    assert_eq!(tab(cx), Some(SidebarTab::Files));
    press("cmd-shift-r", cx);
    assert_eq!(tab(cx), Some(SidebarTab::OpenDocuments));
    press("cmd-shift-l", cx);
    assert_eq!(tab(cx), Some(SidebarTab::Outline));
    // The key of the tab that is showing puts the sidebar away.
    press("cmd-shift-l", cx);
    assert_eq!(tab(cx), None);
    press("cmd-shift-r", cx);
    assert_eq!(tab(cx), Some(SidebarTab::OpenDocuments));

    // They are commands like the others: listed by what they show, and
    // given other keys in the settings.
    for (id, name) in [
        ("list-of-files", "侧边栏：文件"),
        ("files", "侧边栏：文件夹"),
        ("outline", "侧边栏：大纲"),
    ] {
        let command = COMMANDS
            .iter()
            .find(|command| command.id == id)
            .unwrap_or_else(|| panic!("no command {id}"));
        assert_eq!(command.name, name);
        assert!(!command.key.is_empty(), "{id} has no key");
    }
}

#[gpui_kit::test]
fn the_source_is_searched_from_a_small_bar_that_escape_puts_away(cx: &mut TestAppContext) {
    use gpui_kit::component::input::Search;

    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    type_text("one two one\nthree one", window, cx);
    let status = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).find_status(cx));
    let is_open = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).find_is_open());
    let bounds = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.find(id).bounds())
            .unwrap()
    };
    let press = |keys: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| window.press(keys, cx))
            .unwrap();
        settle(window, cx);
    };
    assert!(!is_open(cx));

    // The command for it brings a bar over the top right corner of the
    // pane: it does not lie across the pane, and the text stays where it
    // was.
    dispatch(Search, window, cx);
    assert!(is_open(cx));
    let (bar, pane) = (bounds("find-bar", cx), bounds("editor-pane", cx));
    assert!(bar.size.width < pane.size.width / 2., "{bar:?} in {pane:?}");
    assert!(bar.left() > pane.center().x && bar.right() <= pane.right());
    assert!(bar.top() >= pane.top() && bar.bottom() < pane.top() + px(60.));

    // What is typed is looked for as it is typed; Return goes on to the
    // next, and with Shift back.
    type_text("one", window, cx);
    assert_eq!(status(cx), "1/3");
    press("enter", cx);
    assert_eq!(status(cx), "2/3");
    press("enter", cx);
    assert_eq!(status(cx), "3/3");
    press("shift-enter", cx);
    assert_eq!(status(cx), "2/3");
    // The text is as it was: the keys went to the bar.
    assert_eq!(text(&workspace, cx), "one two one\nthree one");

    // Escape puts it away, and the caret is in the text, on the match
    // that was marked.
    press("escape", cx);
    assert!(!is_open(cx));
    type_text("1", window, cx);
    assert_eq!(text(&workspace, cx), "one two 1\nthree one");

    // And from the text as well: asked for again, the caret taken back to
    // the text, Escape there puts the bar away too.
    dispatch(Search, window, cx);
    assert!(is_open(cx));
    cx.update_window(window, |_, window, cx| {
        let editor = workspace
            .read(cx)
            .active_document()
            .read(cx)
            .editor()
            .clone();
        editor.update(cx, |editor, cx| editor.focus(window, cx));
    })
    .unwrap();
    settle(window, cx);
    press("escape", cx);
    assert!(!is_open(cx));

    // What is put in place of a match is typed in a second field: one
    // match, and then all that are left.
    let type_into = |field: fn(
        &fasttext::workspace::Workspace,
    )
        -> &gpui_kit::Entity<gpui_kit::component::input::InputState>,
                     value: &'static str,
                     cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            let field = field(workspace.read(cx)).clone();
            field.update(cx, |field, cx| {
                field.set_value(value, window, cx);
                field.focus(window, cx);
            });
        })
        .unwrap();
        settle(window, cx);
    };
    dispatch(gpui_kit::component::input::Replace, window, cx);
    assert_eq!(status(cx), "1/2");

    // Text that is not Latin is found like any other.
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.look_for("没有的字", window, cx)
        });
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(status(cx), "0/0");
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| workspace.look_for("one", window, cx));
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(status(cx), "1/2");
    type_into(|workspace| workspace.find_replacement(), "uno", cx);
    press("enter", cx);
    assert_eq!(text(&workspace, cx), "uno two 1\nthree one");
    click("find-replace-all", window, cx);
    assert_eq!(text(&workspace, cx), "uno two 1\nthree uno");
    assert_eq!(status(cx), "0/0");
}

#[gpui_kit::test]
fn the_folders_that_were_open_are_open_when_the_app_comes_back(cx: &mut TestAppContext) {
    let first = Scratch::new("folders-first");
    first.file("a.md", "# A\n");
    let second = Scratch::new("folders-second");
    second.file("b.md", "# B\n");
    let third = Scratch::new("folders-third");
    third.file("c.md", "# C\n");
    let (window, workspace) = open_workspace(cx);
    for folder in [&first, &second, &third] {
        open(folder.dir(), &workspace, window, cx);
    }
    // The second lists its files; the others are a row each, one above
    // it and one under it.
    open(second.dir(), &workspace, window, cx);
    let open_folders = |workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
                        cx: &mut TestAppContext| {
        cx.update(|cx| {
            let workspace = workspace.read(cx);
            (
                workspace.folders(),
                workspace.folder().map(|folder| folder.to_path_buf()),
            )
        })
    };
    let all: Vec<PathBuf> = [&first, &second, &third]
        .iter()
        .map(|folder| folder.dir().to_path_buf())
        .collect();
    assert_eq!(
        open_folders(&workspace, cx),
        (all.clone(), Some(second.dir().to_path_buf()))
    );
    let rows = cx
        .update_window(window, |_, window, _| {
            (
                window.find(("other-folder", 0usize)).bounds(),
                window.find("folder").bounds(),
                window.find(("other-folder", 2usize)).bounds(),
            )
        })
        .unwrap();
    assert!(rows.0.bottom() <= rows.1.top() && rows.1.bottom() <= rows.2.top());

    // They are all remembered, and which of them listed its files.
    let settings = Settings::load();
    assert_eq!(settings.folders, all);
    assert_eq!(settings.folder.as_deref(), Some(second.dir()));
    let (_, again) = start_again(cx);
    assert_eq!(
        open_folders(&again, cx),
        (all, Some(second.dir().to_path_buf()))
    );

    // One closed by the button on its row is not remembered any more.
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.close_folder_at(third.dir(), window, cx)
        });
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(Settings::load().folders.len(), 2);
    assert_eq!(
        open_folders(&workspace, cx).1.as_deref(),
        Some(second.dir())
    );
}

/// The highlight rules of a language are compiled once, and every editor
/// shares them: compiling them was most of the time the source of a
/// document took to show the first time, Markdown's and those of the
/// languages of its code blocks alike (`vendor/gpui-component`).
#[gpui_kit::test]
fn the_highlight_rules_of_a_language_are_compiled_once(cx: &mut TestAppContext) {
    use gpui_kit::component::highlighter::times_compiled;

    let scratch = Scratch::new("compiled-once");
    let first = scratch.file("first.md", fasttext::SYNTAX_GUIDE);
    let second = scratch.file(
        "second.md",
        &format!("{}\n\nmore\n", fasttext::SYNTAX_GUIDE),
    );
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    open(&first, &workspace, window, cx);
    open(&second, &workspace, window, cx);
    // Both shown, so that the highlighting of each is done.
    dispatch(PreviousDocument, window, cx);
    dispatch(NextDocument, window, cx);
    for language in ["markdown", "rust", "python"] {
        assert_eq!(times_compiled(language), 1, "{language}");
    }
}

/// The preview of a long document lays out the blocks in view, not every
/// block before the first is shown: that took 100 ms the first time a
/// 426 KB document was previewed, 400 ms beside the source
/// (`vendor/gpui-base`). The others count with an estimated height until
/// they are scrolled to, near what they turn out to be.
#[gpui_kit::test]
fn the_preview_of_a_long_document_lays_out_the_blocks_in_view(cx: &mut TestAppContext) {
    let long: String = (0..20)
        .map(|copy| format!("第 {copy} 份\n\n{}\n\n", fasttext::SYNTAX_GUIDE.trim_end()))
        .collect();
    let scratch = Scratch::new("long-preview");
    let path = scratch.file("long.md", &long);
    let (window, workspace) = open_workspace_in(ViewMode::Preview, cx);
    open(&path, &workspace, window, cx);
    let list = cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        document.preview().read(cx).list_state().clone()
    });
    let last = list.item_count() - 1;
    assert!(last > 1000, "{last} blocks");
    assert!(list.bounds_for_item(0).is_some());
    assert!(
        list.bounds_for_item(last).is_none(),
        "every block was laid out"
    );

    let estimated = list.max_offset_for_scrollbar().y;
    let pane = cx
        .update_window(window, |_, window, _| window.find("preview-pane").bounds())
        .unwrap();
    let mut top = None;
    while top != Some(list.logical_scroll_top().item_ix) {
        top = Some(list.logical_scroll_top().item_ix);
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(
                gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                    position: pane.center(),
                    delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-1500.))),
                    ..Default::default()
                }),
                cx,
            );
        })
        .unwrap();
        settle(window, cx);
    }
    assert!(list.bounds_for_item(last).is_some(), "scrolled to the end");
    let measured = list.max_offset_for_scrollbar().y;
    assert!(
        (estimated - measured).abs() < measured * 0.15,
        "estimated {estimated:?}, measured {measured:?}"
    );
}

/// A document's preview is parsed once when it is opened, with the
/// extensions it is drawn with (math, alerts, footnotes and the rest), and
/// not again when it is first shown: told of them only then, it parsed the
/// text a second time, and showed what it had parsed without them until
/// that was done (170 ms for a 426 KB document).
#[gpui_kit::test]
fn the_preview_is_parsed_once_with_what_it_is_drawn_with(cx: &mut TestAppContext) {
    let scratch = Scratch::new("parsed-once");
    let text = format!("{}\n\n$$\nx^2\n$$\n", fasttext::SYNTAX_GUIDE.repeat(3));
    let path = scratch.file("note.md", &text);
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    open(&path, &workspace, window, cx);
    let revision = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let document = workspace.read(cx).active_document().read(cx);
            document.preview().read(cx).revision()
        })
    };
    let parsed = revision(cx);
    dispatch(ShowPreview, window, cx);
    assert_eq!(revision(cx), parsed, "the preview parsed the text again");
    dispatch(ShowSplit, window, cx);
    assert_eq!(revision(cx), parsed);
}

#[gpui_kit::test]
fn a_key_selects_the_paragraph_the_caret_is_in(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    let scratch = Scratch::new("select-paragraph-source");
    let text_of_note = "# 标题\n\n第一行\n第二行\n\n另一段\n";
    let note = scratch.file("段落.md", text_of_note);
    open(&note, &workspace, window, cx);
    let at = text_of_note.find("第二行").unwrap() + 3;
    select(at..at, &workspace, cx);
    cx.update_window(window, |_, window, cx| window.press("cmd-l", cx))
        .unwrap();
    settle(window, cx);
    let selected = cx.update(|cx| {
        workspace
            .read(cx)
            .active_document()
            .read(cx)
            .editor()
            .read(cx)
            .selected_range()
    });
    let start = text_of_note.find("第一行").unwrap();
    assert_eq!(
        selected,
        start..text_of_note.find("第二行").unwrap() + "第二行".len()
    );
}

#[gpui_kit::test]
fn a_change_after_the_file_was_taken_from_disk_is_undone_as_it_was(cx: &mut TestAppContext) {
    // Taken from disk, the text was put in the editor without a change of
    // its own: what the next change replaced was then read from the text
    // as it had been before, at places within its characters, and the app
    // quit (2026-12-21, a pull from Feishu after the file was rewritten).
    let scratch = Scratch::new("disk-then-change");
    let path = scratch.file("note.md", "一二三四五六七八九十\n");
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    open(&path, &workspace, window, cx);
    std::fs::write(&path, "ab一二三\n").unwrap();
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| workspace.check_disk(window, cx));
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(text(&workspace, cx), "ab一二三\n");

    // A change made the way a pull makes one, at a place that is within a
    // character of the text before.
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            let document = workspace.active_document().clone();
            document.update(cx, |document, cx| {
                document.take_text("ab一二三22\n", window, cx);
            });
        });
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(text(&workspace, cx), "ab一二三22\n");
    dispatch(gpui_kit::component::input::Undo, window, cx);
    assert_eq!(text(&workspace, cx), "ab一二三\n");
}

#[gpui_kit::test]
fn a_file_deleted_or_renamed_elsewhere_is_followed_here(cx: &mut TestAppContext) {
    // Deleted in the file manager, a file stayed open here, and a save
    // wrote it back (2026-12-22).
    let scratch = Scratch::new("gone");
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    let [a, b, d, c] = ["a.md", "b.md", "d.md", "c.md"].map(|name| scratch.file(name, name));
    for path in [&a, &b, &d] {
        open(path, &workspace, window, cx);
    }
    // d is in the list of files without a tab.
    dispatch(CloseDocument, window, cx);
    open(&c, &workspace, window, cx);
    let listed = |cx: &mut TestAppContext| -> Vec<(String, bool)> {
        cx.update(|cx| {
            workspace
                .read(cx)
                .listed_files(cx)
                .into_iter()
                .map(|(name, open)| (name.to_string(), open))
                .collect()
        })
    };
    let named = |names: &[(&str, bool)]| -> Vec<(String, bool)> {
        names
            .iter()
            .map(|(name, open)| (name.to_string(), *open))
            .collect()
    };
    assert_eq!(
        listed(cx),
        named(&[
            ("a.md", true),
            ("b.md", true),
            ("d.md", false),
            ("c.md", true)
        ])
    );
    // Looked at as the window does now and again, and given the moment a
    // file deleted is given to come back.
    let look = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| workspace.check_disk(window, cx));
        })
        .unwrap();
        settle(window, cx);
        cx.executor().advance_clock(Duration::from_secs(2));
        settle(window, cx);
    };
    let notes = |cx: &mut TestAppContext| {
        use gpui_kit::component::WindowExt as _;
        cx.update_window(window, |_, window, cx| window.notifications(cx).len())
            .unwrap()
    };

    // Taken away for a moment and put back, as a file written anew is:
    // nothing happens.
    std::fs::remove_file(&b).unwrap();
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| workspace.check_disk(window, cx));
    })
    .unwrap();
    settle(window, cx);
    std::fs::write(&b, "b.md").unwrap();
    cx.executor().advance_clock(Duration::from_secs(2));
    settle(window, cx);
    assert_eq!(cx.update(|cx| workspace.read(cx).document_count()), 3);

    // Renamed in its folder, the document goes with it.
    if cfg!(unix) {
        std::fs::rename(&a, scratch.dir().join("a2.md")).unwrap();
        look(cx);
        assert_eq!(
            listed(cx),
            named(&[
                ("a2.md", true),
                ("b.md", true),
                ("d.md", false),
                ("c.md", true)
            ])
        );
        assert_eq!(notes(cx), 0);
    } else {
        std::fs::remove_file(&a).unwrap();
        look(cx);
    }

    // Deleted, with nothing unsaved: closed, and out of the list, and said.
    std::fs::remove_file(&b).unwrap();
    look(cx);
    assert!(!listed(cx).iter().any(|(name, _)| name == "b.md"));
    assert_eq!(notes(cx), 1);

    // A file of the list without a tab, deleted, leaves the list.
    std::fs::remove_file(&d).unwrap();
    look(cx);
    assert!(!listed(cx).iter().any(|(name, _)| name == "d.md"));

    // Deleted, with changes here: the document stays, marked, and the file
    // is not written back by itself; a save puts it back.
    type_text("mine ", window, cx);
    std::fs::remove_file(&c).unwrap();
    look(cx);
    assert!(listed(cx).contains(&("c.md".to_string(), true)));
    let is_gone = |cx: &mut TestAppContext| {
        cx.update(|cx| workspace.read(cx).active_document().read(cx).is_gone())
    };
    assert!(is_gone(cx));
    assert!(is_dirty(&workspace, cx));
    // Looked at again, it is not said again.
    let said = notes(cx);
    look(cx);
    assert_eq!(notes(cx), said);
    assert!(!c.exists());
    cx.update_window(window, |_, window, cx| window.press("cmd-s", cx))
        .unwrap();
    settle(window, cx);
    assert_eq!(std::fs::read_to_string(&c).unwrap(), "mine c.md");
    assert!(!is_gone(cx));
}

#[gpui_kit::test]
fn documents_whose_folder_is_gone_for_a_while_stay_open(cx: &mut TestAppContext) {
    // A drive taken out, a folder renamed or moved elsewhere: the files
    // in it are not deleted, and their documents stay, marked, until the
    // folder is back (2026-12-22).
    let scratch = Scratch::new("folder-away");
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    let [x, y] = ["drive/x.md", "drive/y.md"].map(|name| scratch.file(name, name));
    open(&y, &workspace, window, cx);
    // y is in the list of files without a tab.
    dispatch(CloseDocument, window, cx);
    open(&x, &workspace, window, cx);
    let listed = |cx: &mut TestAppContext| -> Vec<(String, bool)> {
        cx.update(|cx| {
            workspace
                .read(cx)
                .listed_files(cx)
                .into_iter()
                .map(|(name, open)| (name.to_string(), open))
                .collect()
        })
    };
    let before = listed(cx);
    assert_eq!(
        before,
        [("y.md".to_string(), false), ("x.md".to_string(), true)]
    );
    let look = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| workspace.check_disk(window, cx));
        })
        .unwrap();
        settle(window, cx);
        cx.executor().advance_clock(Duration::from_secs(2));
        settle(window, cx);
    };
    let is_gone = |cx: &mut TestAppContext| {
        cx.update(|cx| workspace.read(cx).active_document().read(cx).is_gone())
    };
    let notes = |cx: &mut TestAppContext| {
        use gpui_kit::component::WindowExt as _;
        cx.update_window(window, |_, window, cx| window.notifications(cx).len())
            .unwrap()
    };

    let drive = scratch.dir().join("drive");
    let away = scratch.dir().join("drive-away");
    std::fs::rename(&drive, &away).unwrap();
    look(cx);
    assert_eq!(listed(cx), before);
    assert!(is_gone(cx));
    assert_eq!(notes(cx), 0);

    // Back: as it was.
    std::fs::rename(&away, &drive).unwrap();
    look(cx);
    assert_eq!(listed(cx), before);
    assert!(!is_gone(cx));
}

/// Two presses on a letter select the word that letter is of, in the
/// source as in the live view. The editor by itself took the word after
/// the place between letters nearest to the press: the right half of the
/// last letter of a word selected what followed the word, and the last
/// letter of a line selected nothing.
#[gpui_kit::test]
fn two_presses_in_the_source_select_the_word_of_the_letter_pressed(cx: &mut TestAppContext) {
    use gpui_kit::{
        Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, Point, point,
    };
    let (window, workspace) = open_workspace_in(ViewMode::Editor, cx);
    type_text("## 二、背景 alpha beta", window, cx);
    let editor = cx.update(|cx| {
        workspace
            .read(cx)
            .active_document()
            .read(cx)
            .editor()
            .clone()
    });
    let source = "## 二、背景 alpha beta";
    // Where a letter of the source is drawn, the first it has of `text`.
    let drawn = |text: &str, cx: &mut TestAppContext| {
        let start = source.find(text).expect("the text is written");
        cx.update(|cx| {
            editor
                .read(cx)
                .range_to_bounds(&(start..start + text.len()))
        })
        .expect("the letter is laid out")
    };
    let press_twice = |position: Point<Pixels>, cx: &mut TestAppContext| {
        for click_count in [1, 2] {
            for down in [true, false] {
                cx.update_window(window, |_, window, cx| {
                    let event = match down {
                        true => PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position,
                            modifiers: Modifiers::default(),
                            click_count,
                            first_mouse: false,
                        }),
                        false => PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Left,
                            position,
                            modifiers: Modifiers::default(),
                            click_count,
                        }),
                    };
                    window.dispatch_event(event, cx);
                })
                .unwrap();
                cx.run_until_parked();
            }
        }
        cx.update(|cx| editor.read(cx).selected_text().to_string())
    };

    // The right half of a letter: that letter's word, not the one after.
    let first = drawn("二", cx);
    let right = point(first.right() - px(2.), first.center().y);
    assert_eq!(press_twice(right, cx), "二");
    let left = point(first.left() + px(2.), first.center().y);
    assert_eq!(press_twice(left, cx), "二");
    // The last letter of a word of several, on either half.
    let last = drawn("a ", cx);
    let last = gpui_kit::Bounds::new(
        last.origin,
        gpui_kit::size(last.size.width / 2., last.size.height),
    );
    assert_eq!(
        press_twice(point(last.right() - px(1.), last.center().y), cx),
        "alpha"
    );
    // The last letter of the line.
    let end = source.len();
    let last = cx
        .update(|cx| editor.read(cx).range_to_bounds(&(end - 1..end)))
        .expect("the letter is laid out");
    for x in [last.right() - px(2.), last.left() + px(2.)] {
        assert_eq!(press_twice(point(x, last.center().y), cx), "beta");
    }
    assert_eq!(text(&workspace, cx), source);
}

/// A window starts on an empty document, and what was open last time was
/// read only after its first frame: for the frames that took, the empty
/// document showed, its line open to be written in, and then the documents
/// that came back took its place. The page flashed at every start.
#[gpui_kit::test]
fn what_comes_back_is_not_preceded_by_an_empty_document(cx: &mut TestAppContext) {
    let scratch = Scratch::new("restart-cover");
    let file = scratch.file("note.md", "# 标题\n\n正文\n");
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    open(&file, &workspace, window, cx);
    cx.update_window(window, |_, _, cx| {
        workspace.update(cx, |workspace, cx| workspace.remember_session(cx));
    })
    .unwrap();
    cx.executor().advance_clock(Duration::from_millis(1500));
    cx.run_until_parked();

    // A window as the app starting, drawn once and no more.
    let start = |cx: &mut TestAppContext| {
        let (window, workspace) = cx.update(|cx| {
            gpui_kit::open_window(Default::default(), cx, |window, cx| {
                cx.new(|cx| fasttext::workspace::Workspace::new(window, cx))
            })
            .expect("the window opens")
        });
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        (window, workspace)
    };
    let waits = |workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
                 cx: &mut TestAppContext| {
        cx.update(|cx| workspace.read(cx).shows_nothing_yet())
    };
    let showing = |workspace: &gpui_kit::Entity<fasttext::workspace::Workspace>,
                   cx: &mut TestAppContext| {
        cx.update(|cx| {
            let document = workspace.read(cx).active_document().read(cx);
            document
                .path()
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
        })
    };

    // In its first frame the window has what was open; or, its file not
    // read by then, it shows nothing. Never the empty document it started
    // on. (How long the file may take is counted otherwise here than by a
    // clock, and either may be.)
    let (again_window, again) = start(cx);
    let back = showing(&again, cx).as_deref() == Some("note.md");
    assert!(
        back || (waits(&again, cx) && has("startup-cover", again_window, cx)),
        "the window shows {:?}, and waits: {}",
        showing(&again, cx),
        waits(&again, cx)
    );
    assert_eq!(back, !waits(&again, cx));
    // Back, with nothing over it.
    settle(again_window, cx);
    assert!(!waits(&again, cx));
    assert!(!has("startup-cover", again_window, cx));
    assert_eq!(showing(&again, cx).as_deref(), Some("note.md"));

    // A window that waits shows nothing, and not for long: a file that is
    // slow to come is no reason for a window that shows nothing.
    cx.update_window(again_window, |_, window, cx| {
        again.update(cx, |workspace, cx| workspace.wait_for_documents(window, cx));
    })
    .unwrap();
    cx.update_window(again_window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    assert!(has("startup-cover", again_window, cx));
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    cx.update_window(again_window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    assert!(!waits(&again, cx));
    assert!(!has("startup-cover", again_window, cx));

    // With nothing to bring back there is nothing to wait for: the empty
    // document is there to be written in from the first frame.
    cx.update_window(again_window, |_, _, cx| {
        again.update(cx, |workspace, cx| {
            workspace.set_restore_documents(false, cx);
        });
    })
    .unwrap();
    let (fresh_window, fresh) = start(cx);
    assert!(!waits(&fresh, cx));
    assert!(!has("startup-cover", fresh_window, cx));
}

/// The page is set in the middle of its pane, and how wide the pane is was
/// known only once it had been laid out: the first frame set the text by a
/// width of nothing, from edge to edge, and the second in its column. The
/// window says beforehand how wide the pane is going to be, and is right.
#[gpui_kit::test]
fn the_page_is_set_by_the_width_its_pane_will_have(cx: &mut TestAppContext) {
    use fasttext::workspace::Workspace;
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    let window_width = cx
        .update_window(window, |_, window, _| window.viewport_size().width)
        .unwrap();
    let measured = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).page_pane_width());
    // Beside the sidebar.
    assert!(cx.update(|cx| workspace.read(cx).sidebar_tab().is_some()));
    assert_eq!(measured(cx), Workspace::pane_width(window_width, true));
    assert!(measured(cx) < window_width);
    // And with the sidebar put away.
    dispatch(ToggleSidebar, window, cx);
    assert!(!cx.update(|cx| workspace.read(cx).sidebar_tab().is_some()));
    assert_eq!(measured(cx), Workspace::pane_width(window_width, false));
    assert_eq!(measured(cx), window_width);
}

/// A row of the list of files is dragged as its file: by a slip with its
/// name inside the window, and out of the window as the file itself, for
/// another application to take (the user asked to drag one into another
/// editor). A press that does not move is the row's own as before, and a
/// document that was never saved has no file to give.
#[gpui_kit::test]
fn a_row_of_the_files_is_dragged_as_its_file(cx: &mut TestAppContext) {
    use gpui_kit::{
        Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point,
        px,
    };

    let scratch = Scratch::new("drag-out");
    let (window, workspace) = open_workspace(cx);
    for note in ["甲.md", "乙.md"] {
        let path = scratch.file(note, note);
        open(&path, &workspace, window, cx);
    }
    dispatch(fasttext::actions::NewDocument, window, cx);
    click("sidebar-open-documents", window, cx);
    // The one never saved shows, and is told by no name here.
    assert_eq!(open_names(&workspace, cx).1, "");

    let row = |name: &str, cx: &mut TestAppContext| {
        let id = match name {
            "" => cx.update(|cx| {
                let workspace = workspace.read(cx);
                let mut documents = workspace.open_documents();
                let unsaved = documents.find(|document| document.read(cx).path().is_none());
                unsaved.expect("a document never saved").entity_id()
            }),
            name => document_id(name, &workspace, cx),
        };
        cx.update_window(window, |_, window, _| {
            window.find(("open-document", id)).bounds()
        })
        .unwrap()
    };
    let mouse = |event: PlatformInput, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(event, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
    };
    let down = |position, cx: &mut TestAppContext| {
        mouse(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        )
    };
    let held_to = |position, cx: &mut TestAppContext| {
        mouse(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }),
            cx,
        )
    };
    let up = |position, cx: &mut TestAppContext| {
        mouse(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
            cx,
        )
    };
    // The slips drawn by the pointer: the name, drawn elsewhere than in
    // its row.
    let slips = |name: &str, cx: &mut TestAppContext| {
        let in_row = row(name, cx);
        cx.update_window(window, |_, window, _| {
            gpui_kit::base::test_support::texts(window)
                .iter()
                .filter(|text| text.text() == name && !in_row.contains(&text.bounds().origin))
                .map(|text| text.bounds())
                .collect::<Vec<_>>()
        })
        .unwrap()
    };

    // Held and moved: the row's file is in hand, a slip with its name by
    // the pointer, and the document that was showing shows still.
    let from = row("甲.md", cx).center();
    let over_the_page = point(from.x + px(300.), from.y + px(120.));
    down(from, cx);
    assert!(!cx.update(|cx| cx.has_active_drag()));
    held_to(point(from.x + px(12.), from.y + px(8.)), cx);
    held_to(over_the_page, cx);
    assert!(cx.update(|cx| cx.has_active_drag()));
    let slip = slips("甲.md", cx);
    assert_eq!(slip.len(), 1, "{slip:?}");
    let reach = slip[0].origin - over_the_page;
    assert!(
        reach.x.abs() < px(80.) && reach.y.abs() < px(40.),
        "the slip is at {:?}, the pointer at {over_the_page:?}",
        slip[0]
    );
    // Out of the window, where the system takes it, and let go.
    let outside = point(px(-40.), from.y);
    held_to(outside, cx);
    up(outside, cx);
    settle(window, cx);
    assert!(!cx.update(|cx| cx.has_active_drag()));
    assert!(slips("甲.md", cx).is_empty());
    // Nothing was pressed: the document showing is the one that was, and
    // every file is where it was.
    assert_eq!(open_names(&workspace, cx).1, "");
    assert_eq!(open_names(&workspace, cx).0, ["甲.md", "乙.md", ""]);

    // A press that does not move is the row's own: it shows its document.
    let from = row("乙.md", cx).center();
    down(from, cx);
    up(from, cx);
    settle(window, cx);
    assert!(!cx.update(|cx| cx.has_active_drag()));
    assert_eq!(open_names(&workspace, cx).1, "乙.md");

    // A document that was never saved has no file to be dragged as.
    let from = row("", cx).center();
    down(from, cx);
    held_to(point(from.x + px(12.), from.y + px(8.)), cx);
    held_to(point(from.x + px(300.), from.y + px(120.)), cx);
    assert!(!cx.update(|cx| cx.has_active_drag()));
    up(point(from.x + px(300.), from.y + px(120.)), cx);
    settle(window, cx);
}
