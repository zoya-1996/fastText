//! UI integration tests of the live view: the document rendered block by
//! block, with one block at a time open as source.

mod common;

use common::*;
use fasttext::{
    actions::*,
    live::{Caret, CellCaret, LiveEditor},
    workspace::{SidebarTab, ViewMode, Workspace},
};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, TestAppContext,
    component::input::{Redo, Undo},
    point, px,
    test::TestWindowExt as _,
};

const NOTE: &str = "# Title\n\nfirst paragraph\n\nsecond\n";

fn open_note(
    name: &str,
    contents: &str,
    cx: &mut TestAppContext,
) -> (Scratch, AnyWindowHandle, Entity<Workspace>) {
    let scratch = Scratch::new(name);
    let path = scratch.file("note.md", contents);
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    open(&path, &workspace, window, cx);
    (scratch, window, workspace)
}

fn live(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> Entity<LiveEditor> {
    cx.update(|cx| workspace.read(cx).active_live().clone())
}

/// The source of the block that is open, if one is.
fn open_source(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> Option<String> {
    let live = live(workspace, cx);
    cx.update(|cx| live.read(cx).open_source(cx))
}

/// What the editor of the block that is open holds: its source, but for an
/// item of a list, whose marker is drawn and not written.
fn written(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> Option<String> {
    let live = live(workspace, cx);
    cx.update(|cx| {
        let editor = live.read(cx).region_editor()?;
        Some(editor.read(cx).value().to_string())
    })
}

fn block_count(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> usize {
    let live = live(workspace, cx);
    cx.update(|cx| live.read(cx).block_count())
}

/// Opens the block holding `needle` with the caret at `caret`.
fn edit(
    needle: &str,
    caret: Caret,
    workspace: &Entity<Workspace>,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
) {
    let offset = text(workspace, cx).find(needle).expect("the text is there");
    let live = live(workspace, cx);
    cx.update_window(window, |_, window, cx| {
        live.update(cx, |live, cx| live.edit_at(offset, caret, window, cx));
    })
    .unwrap();
    settle(window, cx);
}

/// Selects all the text of the block that is open, as a press three times
/// does: the key to select all selects all of the document.
fn select_open_text(
    workspace: &Entity<Workspace>,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
) {
    let live = live(workspace, cx);
    cx.update_window(window, |_, _, cx| {
        let editor = live
            .read(cx)
            .region_editor()
            .expect("a block is open")
            .clone();
        editor.update(cx, |editor, cx| {
            let end = editor.value().len();
            editor.set_selected_range(0..end, cx);
        });
    })
    .unwrap();
    settle(window, cx);
}

fn press(key: &str, window: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| window.press(key, cx))
        .unwrap();
    settle(window, cx);
}

/// Presses and releases the mouse `x` into a row, halfway down it.
fn click_row(
    row: usize,
    x: f32,
    workspace: &Entity<Workspace>,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
) {
    let live = live(workspace, cx);
    let bounds = cx
        .update(|cx| live.read(cx).row_bounds(row))
        .expect("the row is laid out");
    click_at(point(bounds.left() + px(x), bounds.center().y), window, cx);
}

/// Presses and releases the mouse at `position`.
fn click_at(position: Point<Pixels>, window: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
    })
    .unwrap();
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
            cx,
        );
    })
    .unwrap();
    settle(window, cx);
}

#[gpui_kit::test]
fn a_click_below_the_text_starts_a_paragraph_that_takes_typing(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("below-click", NOTE, cx);
    // The row after the last block is the empty space under the text.
    let live = live(&workspace, cx);
    let below = cx
        .update(|cx| live.read(cx).row_bounds(3))
        .expect("the space below the text is laid out");

    click_at(
        point(below.left() + px(200.), below.top() + px(30.)),
        window,
        cx,
    );
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));

    // The caret is in the new paragraph: typing needs no second click.
    type_text("third", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("third"));
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\nsecond\n\nthird\n"
    );
}

#[gpui_kit::test]
fn a_click_far_below_a_short_document_starts_a_paragraph_too(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("far-below", NOTE, cx);
    let live = live(&workspace, cx);
    // The document is shorter than the pane: under the row kept below the
    // text there is still room, which belongs to no row.
    let (below, pane) = cx.update(|cx| {
        let below = live
            .read(cx)
            .row_bounds(3)
            .expect("the last row is laid out");
        (below, live.read(cx).viewport_bounds())
    });
    assert!(pane.bottom() > below.bottom() + px(40.));

    click_at(
        point(below.left() + px(200.), pane.bottom() - px(20.)),
        window,
        cx,
    );
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    type_text("third", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\nsecond\n\nthird\n"
    );
}

#[gpui_kit::test]
fn an_open_block_keeps_the_caret_when_the_view_is_pressed_outside_its_rows(
    cx: &mut TestAppContext,
) {
    let (_scratch, window, workspace) = open_note("keeps-caret", NOTE, cx);
    edit("second", Caret::End, &workspace, window, cx);
    let live = live(&workspace, cx);
    let pane = cx.update(|cx| live.read(cx).viewport_bounds());

    // Above the first row there is a strip of the view that is no row.
    click_at(point(pane.center().x, pane.top() - px(6.)), window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("second"));
    type_text("!", window, cx);

    assert_eq!(open_source(&workspace, cx).as_deref(), Some("second!"));
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\nsecond!\n"
    );
}

#[gpui_kit::test]
fn a_file_opens_rendered_and_a_click_opens_a_block_as_source(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("click", NOTE, cx);
    assert_eq!(block_count(&workspace, cx), 3);
    assert_eq!(open_source(&workspace, cx), None);
    assert!(
        cx.update_window(window, |_, window, _| window
            .try_find("live-pane")
            .is_some())
            .unwrap()
    );

    click_row(1, 400., &workspace, window, cx);

    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("first paragraph")
    );
    assert_eq!(block_count(&workspace, cx), 2);
    // Opening a block changes nothing in the file.
    assert_eq!(text(&workspace, cx), NOTE);
    assert!(!is_dirty(&workspace, cx));

    // The caret went under the pointer, not to the start of the block.
    let caret = cx.update(|cx| {
        let live = workspace.read(cx).active_live().read(cx);
        live.region_editor().unwrap().read(cx).cursor()
    });
    assert!(caret > 0, "caret at {caret}");

    click_row(2, 400., &workspace, window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("second"));
    assert_eq!(block_count(&workspace, cx), 2);
}

#[gpui_kit::test]
fn typing_in_a_block_changes_the_document(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("typing", NOTE, cx);
    edit("first", Caret::End, &workspace, window, cx);

    type_text(" 继续写", window, cx);

    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph 继续写\n\nsecond\n"
    );
    assert!(is_dirty(&workspace, cx));
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("first paragraph 继续写")
    );
    // The rest of the document stays rendered around it.
    assert_eq!(block_count(&workspace, cx), 2);
}

#[gpui_kit::test]
fn enter_starts_a_paragraph_and_renders_the_one_above(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("enter", NOTE, cx);
    edit("first", Caret::End, &workspace, window, cx);

    type_text("\nnext", window, cx);

    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\nnext\n\nsecond\n"
    );
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("next"));
    assert_eq!(block_count(&workspace, cx), 3);

    // Shift-Enter only breaks the line.
    press("shift-enter", window, cx);
    type_text("same paragraph", window, cx);
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("next\nsame paragraph")
    );
}

#[gpui_kit::test]
fn enter_continues_a_list_and_leaves_it_on_an_empty_item(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("list", "- one\n", cx);
    edit("one", Caret::End, &workspace, window, cx);

    // The item above is done and is drawn again; the one begun under it
    // is what is open, and its marker is drawn too.
    type_text("\ntwo", window, cx);
    assert_eq!(text(&workspace, cx), "- one\n- two\n");
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("- two"));
    assert_eq!(written(&workspace, cx).as_deref(), Some("two"));

    // Enter on an empty item ends the list; what follows is a paragraph.
    type_text("\n", window, cx);
    type_text("\n", window, cx);
    type_text("after", window, cx);
    assert_eq!(text(&workspace, cx), "- one\n- two\n\nafter\n");
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("after"));
    // Each item of the list is a row.
    assert_eq!(block_count(&workspace, cx), 2);
}

#[gpui_kit::test]
fn a_list_opens_one_item_at_a_time(cx: &mut TestAppContext) {
    let list = "1. one\n2. two\n   - nested\n3. three\n";
    let (_scratch, window, workspace) = open_note("items", list, cx);
    assert_eq!(block_count(&workspace, cx), 3);

    edit("two", Caret::Start, &workspace, window, cx);
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("2. two\n   - nested")
    );
    assert_eq!(block_count(&workspace, cx), 2);

    // The marker is drawn, and is not what is written in.
    assert_eq!(written(&workspace, cx).as_deref(), Some("two\n   - nested"));

    // Backspace at the start of an item's text takes the marker, as it
    // did when the marker stood there to be deleted: the item is text.
    press("backspace", window, cx);
    assert_eq!(text(&workspace, cx), "1. one\ntwo\n   - nested\n3. three\n");
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("two\n   - nested")
    );
    dispatch(Undo, window, cx);
    assert_eq!(text(&workspace, cx), list);

    // An item emptied and left is gone, and the list stays one list.
    edit("two", Caret::Start, &workspace, window, cx);
    select_open_text(&workspace, window, cx);
    press("backspace", window, cx);
    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), "1. one\n3. three\n");
    assert_eq!(block_count(&workspace, cx), 2);
}

/// Where each line of the open block's text starts, as it is wrapped, and
/// how wide the first character is.
fn lines_of_open_text(
    workspace: &Entity<Workspace>,
    cx: &mut TestAppContext,
) -> (Vec<Pixels>, Pixels) {
    let live = live(workspace, cx);
    cx.update(|cx| {
        let editor = live.read(cx).region_editor().expect("a block is open");
        let editor = editor.read(cx);
        let text = editor.value().to_string();
        let mut lines: Vec<(Pixels, Pixels)> = Vec::new();
        let mut first = px(0.);
        for (at, character) in text.char_indices() {
            let Some(bounds) = editor.range_to_bounds(&(at..at + character.len_utf8())) else {
                continue;
            };
            if at == 0 {
                first = bounds.size.width;
            }
            match lines.last_mut() {
                Some((top, left)) if (*top - bounds.top()).abs() < px(1.) => {
                    *left = (*left).min(bounds.left());
                }
                _ => lines.push((bounds.top(), bounds.left())),
            }
        }
        (lines.into_iter().map(|(_, left)| left).collect(), first)
    })
}

/// The caret in the editor of the block that is open.
fn caret_in_editor(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> usize {
    let live = live(workspace, cx);
    cx.update(|cx| live.read(cx).region_editor().unwrap().read(cx).cursor())
}

#[gpui_kit::test]
fn an_item_of_a_list_is_written_in_where_its_text_stood(cx: &mut TestAppContext) {
    // An item long enough to wrap, between a paragraph and another item.
    let long = "长".repeat(140);
    let note = format!("开头的一段。\n\n- {long}\n- 二\n");
    let (_scratch, window, workspace) = open_note("item-place", &note, cx);
    let live = live(&workspace, cx);
    let row = |row: usize, cx: &mut TestAppContext| {
        cx.update(|cx| live.read(cx).row_bounds(row))
            .expect("the row is laid out")
    };
    let rendered = row(1, cx);

    edit("开头", Caret::Start, &workspace, window, cx);
    let (paragraph, _) = lines_of_open_text(&workspace, cx);

    edit("长", Caret::Start, &workspace, window, cx);
    let (lines, character) = lines_of_open_text(&workspace, cx);
    assert!(lines.len() >= 2, "the item wraps: {lines:?}");
    let size = px(cx.update(|cx| workspace.read(cx).font_sizes().1));
    // The marker is drawn, and the text is set where the renderer sets the
    // text of an item: beside the marker's column, which is one and four
    // tenths of the size of the type wide. As source the text stood after
    // a hyphen and a space, half as far in.
    let column = lines[0] - paragraph[0];
    assert!(
        (column - size * 1.4).abs() < px(0.75),
        "the text is {column:?} in from the edge of the page, of type {size:?}"
    );
    // Every line of it starts there: a line that wraps is not set back
    // under the marker, as a line of source is.
    for line in &lines {
        assert!(
            (*line - lines[0]).abs() < px(0.5),
            "each line starts where the first does: {lines:?}"
        );
    }
    // And it wraps where it did, so the item is as high as it was.
    assert_eq!(row(1, cx).size.height, rendered.size.height);

    // So a press on the rendered text puts the caret at the character
    // that was pressed: just past the third here.
    press("escape", window, cx);
    let third = point(
        lines[0] + character * 3. + px(2.),
        row(1, cx).top() + px(12.),
    );
    click_at(third, window, cx);
    assert_eq!(written(&workspace, cx).as_deref(), Some(long.as_str()));
    assert_eq!(caret_in_editor(&workspace, cx), "长长长".len());
}

#[gpui_kit::test]
fn an_item_set_in_by_a_space_is_written_in_where_its_text_stood(cx: &mut TestAppContext) {
    // As in a note pasted from elsewhere: a space before the marker. It is
    // an item of the page's own list all the same, and is drawn as one.
    let long = "长".repeat(140);
    let note = format!(" - {long}\n - 二\n\n结尾的一段。\n");
    let (_scratch, window, workspace) = open_note("item-set-in", &note, cx);
    let live = live(&workspace, cx);
    let row = |row: usize, cx: &mut TestAppContext| {
        cx.update(|cx| live.read(cx).row_bounds(row))
            .expect("the row is laid out")
    };
    let rendered = row(0, cx);

    edit("结尾", Caret::Start, &workspace, window, cx);
    let (paragraph, _) = lines_of_open_text(&workspace, cx);

    edit("长", Caret::Start, &workspace, window, cx);
    assert_eq!(open_source(&workspace, cx), Some(format!(" - {long}")));
    assert_eq!(written(&workspace, cx).as_deref(), Some(long.as_str()));
    let (lines, _) = lines_of_open_text(&workspace, cx);
    assert!(lines.len() >= 2, "the item wraps: {lines:?}");
    let size = px(cx.update(|cx| workspace.read(cx).font_sizes().1));
    let column = lines[0] - paragraph[0];
    assert!(
        (column - size * 1.4).abs() < px(0.75),
        "the text is {column:?} in from the edge of the page, of type {size:?}"
    );
    for line in &lines {
        assert!(
            (*line - lines[0]).abs() < px(0.5),
            "each line starts where the first does: {lines:?}"
        );
    }
    assert_eq!(row(0, cx).size.height, rendered.size.height);

    // What is typed is the item's text, and the space stays where it was.
    type_text("头", window, cx);
    assert_eq!(
        text(&workspace, cx),
        format!(" - 头{long}\n - 二\n\n结尾的一段。\n")
    );

    // Return begins the next item, set in as far, and that one is open
    // with its marker drawn as well.
    edit("二", Caret::End, &workspace, window, cx);
    assert_eq!(written(&workspace, cx).as_deref(), Some("二"));
    type_text("\n三", window, cx);
    assert_eq!(
        text(&workspace, cx),
        format!(" - 头{long}\n - 二\n - 三\n\n结尾的一段。\n")
    );
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(" - 三"));
    assert_eq!(written(&workspace, cx).as_deref(), Some("三"));

    // Backspace at the start of the text takes the marker, and the space
    // it was set in by with it.
    press("home", window, cx);
    press("backspace", window, cx);
    assert_eq!(
        text(&workspace, cx),
        format!(" - 头{long}\n - 二\n三\n\n结尾的一段。\n")
    );
}

#[gpui_kit::test]
fn an_item_under_another_is_not_taken_for_one_of_the_pages_own(cx: &mut TestAppContext) {
    // Two spaces in: here it is the first item's own, and part of its
    // block. It opens with it, as source under the marker that is drawn.
    let (_scratch, window, workspace) = open_note("item-nested", "- 一\n  - 二\n", cx);
    assert_eq!(block_count(&workspace, cx), 1);
    edit("二", Caret::End, &workspace, window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("- 一\n  - 二"));
    assert_eq!(written(&workspace, cx).as_deref(), Some("一\n  - 二"));

    // Return under it begins another of the first item's own: the block
    // stays as it is, and is not cut at a line that is no item of the page.
    type_text("\n三", window, cx);
    assert_eq!(text(&workspace, cx), "- 一\n  - 二\n  - 三\n");
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("- 一\n  - 二\n  - 三")
    );
}

/// Not a test: opens every item of the lists in a folder of real notes and
/// counts how many keep their marker drawn, and prints how the rest are
/// written (their markers, with none of their text). The folder is named
/// by `FASTTEXT_NOTES`:
///
/// ```sh
/// FASTTEXT_NOTES=~/notes cargo test --test live how_the_items_of_real_notes_open -- --ignored --nocapture
/// ```
#[gpui_kit::test]
#[ignore = "reads a folder of notes named by FASTTEXT_NOTES"]
fn how_the_items_of_real_notes_open(cx: &mut TestAppContext) {
    let Some(folder) = std::env::var_os("FASTTEXT_NOTES") else {
        println!("set FASTTEXT_NOTES to a folder of notes");
        return;
    };
    let mut notes: Vec<std::path::PathBuf> = std::fs::read_dir(&folder)
        .expect("the folder can be read")
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
        .collect();
    notes.sort();
    let (mut drawn, mut as_source) = (0, Vec::new());
    for (ix, path) in notes.iter().enumerate() {
        let Ok(contents) = std::fs::read_to_string(path) else {
            continue;
        };
        let (_scratch, window, workspace) = open_note(&format!("real-{ix}"), &contents, cx);
        let live = live(&workspace, cx);
        let mut at = 0;
        for line in contents.split_inclusive('\n') {
            let start = at;
            at += line.len();
            if fasttext::markdown::item_lead(line).is_none() {
                continue;
            }
            cx.update_window(window, |_, window, cx| {
                live.update(cx, |live, cx| live.edit_at(start, Caret::Start, window, cx));
            })
            .unwrap();
            settle(window, cx);
            let (Some(source), Some(held)) = (open_source(&workspace, cx), written(&workspace, cx))
            else {
                continue;
            };
            // Only the lines a block starts at: the others are an item's own.
            if !line.starts_with(source.lines().next().unwrap_or_default()) {
                continue;
            }
            if held.len() < source.len() {
                drawn += 1;
            } else {
                let marker: String = line.chars().take_while(|c| c.is_ascii()).take(8).collect();
                as_source.push(format!("note {ix}: {marker:?}"));
            }
        }
    }
    println!(
        "{} notes: {drawn} items keep their marker drawn",
        notes.len()
    );
    println!("{} open as their source:", as_source.len());
    for line in as_source {
        println!("  {line}");
    }
}

#[gpui_kit::test]
fn what_is_typed_in_an_item_goes_after_its_marker(cx: &mut TestAppContext) {
    let note = "- 一\n\n3. 三\n\n- [ ] 做\n";
    let (_scratch, window, workspace) = open_note("item-text", note, cx);

    // A bullet: the editor holds the text, the document the item.
    edit("一", Caret::End, &workspace, window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("- 一"));
    assert_eq!(written(&workspace, cx).as_deref(), Some("一"));
    type_text("二", window, cx);
    assert_eq!(text(&workspace, cx), "- 一二\n\n3. 三\n\n- [ ] 做\n");
    // The caret is where it is in the document, past the marker.
    assert_eq!(caret_offset(&workspace, cx), Some("- 一二".len()));

    // A number, with the caret at the start of the text.
    edit("三", Caret::Start, &workspace, window, cx);
    assert_eq!(written(&workspace, cx).as_deref(), Some("三"));
    type_text("第", window, cx);
    assert_eq!(text(&workspace, cx), "- 一二\n\n3. 第三\n\n- [ ] 做\n");

    // A task: its box is drawn too.
    edit("做", Caret::End, &workspace, window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("- [ ] 做"));
    assert_eq!(written(&workspace, cx).as_deref(), Some("做"));
    type_text("完", window, cx);
    assert_eq!(text(&workspace, cx), "- 一二\n\n3. 第三\n\n- [ ] 做完\n");

    // Every line of each starts where its first does.
    let (lines, _) = lines_of_open_text(&workspace, cx);
    assert_eq!(lines.len(), 1);
}

#[gpui_kit::test]
fn return_in_an_item_begins_the_next_with_what_was_after_the_caret(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("item-return", "1. 前后\n", cx);
    edit("前后", Caret::Offset("1. 前".len()), &workspace, window, cx);
    assert_eq!(caret_in_editor(&workspace, cx), "前".len());

    type_text("\n", window, cx);
    assert_eq!(text(&workspace, cx), "1. 前\n2. 后\n");
    // The item above is done; the new one is open, the caret at the start
    // of its text.
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("2. 后"));
    assert_eq!(written(&workspace, cx).as_deref(), Some("后"));
    assert_eq!(caret_in_editor(&workspace, cx), 0);
    assert_eq!(block_count(&workspace, cx), 1);

    // What is typed is the new item's, and undoing takes it back.
    type_text("然", window, cx);
    assert_eq!(text(&workspace, cx), "1. 前\n2. 然后\n");
}

#[gpui_kit::test]
fn backspace_takes_the_marker_of_an_item_and_then_joins_it_on(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("item-backspace", "- 一\n- 二\n", cx);
    edit("二", Caret::Start, &workspace, window, cx);
    assert_eq!(written(&workspace, cx).as_deref(), Some("二"));

    // The marker goes first: what was an item is a line of text.
    press("backspace", window, cx);
    assert_eq!(text(&workspace, cx), "- 一\n二\n");
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("二"));
    assert_eq!(caret_in_editor(&workspace, cx), 0);

    // And then the line is joined onto what is above it.
    press("backspace", window, cx);
    assert_eq!(text(&workspace, cx), "- 一二\n");
    assert_eq!(written(&workspace, cx).as_deref(), Some("一二"));
    assert_eq!(caret_in_editor(&workspace, cx), "一".len());

    // Not from inside the text: there it takes a character.
    press("backspace", window, cx);
    assert_eq!(text(&workspace, cx), "- 二\n");
}

#[gpui_kit::test]
fn an_item_opened_empty_stays_an_item_when_it_is_left(cx: &mut TestAppContext) {
    let note = "- 一\n- \n\n后面\n";
    let (_scratch, window, workspace) = open_note("item-empty", note, cx);
    edit("一", Caret::End, &workspace, window, cx);

    // Down into the item that has nothing in it yet.
    press("down", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("- "));
    assert_eq!(written(&workspace, cx).as_deref(), Some(""));
    // Given up as it was found, it is as it was: nobody emptied it.
    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), note);

    // What is typed in it is its text.
    edit("一", Caret::End, &workspace, window, cx);
    press("down", window, cx);
    type_text("二", window, cx);
    assert_eq!(text(&workspace, cx), "- 一\n- 二\n\n后面\n");
    assert_eq!(written(&workspace, cx).as_deref(), Some("二"));

    // Emptied again and given up, it is the empty item it was opened as.
    // Only an item that had text when it was opened goes with its text:
    // see `a_list_opens_one_item_at_a_time`.
    press("backspace", window, cx);
    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), note);
}

#[gpui_kit::test]
fn commands_reach_the_marker_of_an_item_through_the_document(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("item-format", "- 一二\n", cx);
    edit("一二", Caret::Start, &workspace, window, cx);
    let live = live(&workspace, cx);
    cx.update(|cx| {
        let editor = live.read(cx).region_editor().unwrap().clone();
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(0.."一".len(), cx)
        });
    });

    // What is selected is marked where it stands in the text.
    dispatch(Bold, window, cx);
    assert_eq!(text(&workspace, cx), "- **一**二\n");
    assert_eq!(written(&workspace, cx).as_deref(), Some("**一**二"));

    // A command that changes the marker changes it in the document, and
    // the block is open as what it has become.
    dispatch(OrderedList, window, cx);
    assert_eq!(text(&workspace, cx), "1. **一**二\n");
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("1. **一**二"));
    assert_eq!(written(&workspace, cx).as_deref(), Some("**一**二"));

    dispatch(OrderedList, window, cx);
    assert_eq!(text(&workspace, cx), "**一**二\n");
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("**一**二"));
}

#[gpui_kit::test]
fn tab_moves_a_selected_item_in_with_its_marker(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("item-tab", "- 一\n- 二\n", cx);
    edit("二", Caret::Start, &workspace, window, cx);

    // With nothing selected Tab is space in the text, as in any block.
    select_open_text(&workspace, window, cx);
    press("tab", window, cx);
    assert_eq!(text(&workspace, cx), "- 一\n  - 二\n");
    // An item under another is open as its source.
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("  - 二"));
    assert_eq!(written(&workspace, cx).as_deref(), Some("  - 二"));
}

#[gpui_kit::test]
fn a_slash_after_the_marker_of_an_item_opens_no_menu(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("item-slash", "- 一\n\n段落\n", cx);
    let live = live(&workspace, cx);
    let menu_is_open =
        |cx: &mut TestAppContext| cx.update(|cx| live.read(cx).slash_menu_is_open(cx));

    // The line starts with the marker, though the editor does not hold it.
    edit("一", Caret::Start, &workspace, window, cx);
    type_text("/", window, cx);
    assert_eq!(text(&workspace, cx), "- /一\n\n段落\n");
    assert!(!menu_is_open(cx));

    // At the start of a line of a paragraph it does.
    edit("段落", Caret::Start, &workspace, window, cx);
    type_text("/", window, cx);
    assert!(menu_is_open(cx));
}

/// Presses the mouse at `from`, moves it to `to` and lets go, as a drag.
fn drag(from: Point<Pixels>, to: Point<Pixels>, window: AnyWindowHandle, cx: &mut TestAppContext) {
    let events = [
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: from,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
        // The pointer gets there in steps, as a hand moves it.
        PlatformInput::MouseMove(gpui_kit::MouseMoveEvent {
            position: from + (to - from) * 0.25,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        }),
        PlatformInput::MouseMove(gpui_kit::MouseMoveEvent {
            position: from + (to - from) * 0.6,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        }),
        PlatformInput::MouseMove(gpui_kit::MouseMoveEvent {
            position: to,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        }),
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: to,
            modifiers: Modifiers::default(),
            click_count: 1,
        }),
    ];
    for event in events {
        cx.update_window(window, |_, window, cx| window.dispatch_event(event, cx))
            .unwrap();
        // Frames are drawn as a window draws them: when something changed.
        cx.run_until_parked();
    }
}

/// Presses the mouse twice in a row at `position`, as a double click.
fn double_click_at(position: Point<Pixels>, window: AnyWindowHandle, cx: &mut TestAppContext) {
    for click_count in [1, 2] {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Modifiers::default(),
                    click_count,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Modifiers::default(),
                    click_count,
                }),
                cx,
            );
        })
        .unwrap();
        settle(window, cx);
    }
}

#[gpui_kit::test]
fn a_picture_is_picked_up_by_a_press_and_opened_by_two(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) =
        open_note("picture", "above\n\n![图](photo.png)\n\nbelow\n", cx);
    let live = live(&workspace, cx);
    let picked = |cx: &mut TestAppContext| cx.update(|cx| live.read(cx).selected_picture());
    let row = |cx: &mut TestAppContext| {
        cx.update(|cx| live.read(cx).row_bounds(1))
            .expect("the picture's row is laid out")
    };

    // A press on text opens it as source, as ever.
    click_row(0, 60., &workspace, window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("above"));
    assert_eq!(picked(cx), None);

    // The file is not there: what stands for the picture still takes up
    // room, so that it can be seen, picked up and put right.
    assert!(row(cx).size.height > px(60.), "{:?}", row(cx));

    // A press on the picture picks it up: it stays a picture, and the
    // block that was open is closed.
    let on_picture = row(cx).origin + point(px(60.), px(4.));
    click_at(on_picture, window, cx);
    assert_eq!(open_source(&workspace, cx), None);
    assert_eq!(picked(cx), Some("above\n\n".len()));
    assert_eq!(text(&workspace, cx), "above\n\n![图](photo.png)\n\nbelow\n");
    assert!(!is_dirty(&workspace, cx));

    // Escape lets go of it; a press elsewhere does too.
    press("escape", window, cx);
    assert_eq!(picked(cx), None);
    click_at(row(cx).origin + point(px(60.), px(4.)), window, cx);
    assert!(picked(cx).is_some());
    click_row(2, 60., &workspace, window, cx);
    assert_eq!(picked(cx), None);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("below"));
    press("escape", window, cx);

    // Two presses open its source, like any block.
    double_click_at(row(cx).origin + point(px(60.), px(4.)), window, cx);
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("![图](photo.png)")
    );
    assert_eq!(picked(cx), None);
    press("escape", window, cx);

    // So does Return with it picked up, and Backspace takes it out of the
    // document, which can be undone.
    click_at(row(cx).origin + point(px(60.), px(4.)), window, cx);
    press("enter", window, cx);
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("![图](photo.png)")
    );
    press("escape", window, cx);
    click_at(row(cx).origin + point(px(60.), px(4.)), window, cx);
    press("backspace", window, cx);
    assert_eq!(text(&workspace, cx), "above\n\nbelow\n");
    assert_eq!(picked(cx), None);
    press("cmd-z", window, cx);
    assert_eq!(text(&workspace, cx), "above\n\n![图](photo.png)\n\nbelow\n");
}

#[gpui_kit::test]
fn a_picture_is_dragged_wider_and_narrower_by_its_corner(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) =
        open_note("picture-width", "above\n\n![图](photo.png)\n\nbelow\n", cx);
    let live = live(&workspace, cx);
    let at = "above\n\n".len();
    let width = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            live.read(cx)
                .selected_picture_block()
                .and_then(|picture| picture.width)
        })
    };
    let set = |width: Option<u32>, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            live.update(cx, |live, cx| {
                assert!(
                    live.selected_picture().is_some() || live.select_picture_at(at, window, cx)
                );
                live.set_picture_width(width, window, cx);
            });
        })
        .unwrap();
        settle(window, cx);
    };

    // A width is written into the document as the HTML that says it, and
    // the picture stays picked up.
    set(Some(200), cx);
    assert_eq!(
        text(&workspace, cx),
        "above\n\n<img src=\"photo.png\" alt=\"图\" width=\"200\" />\n\nbelow\n"
    );
    assert_eq!(width(cx), Some(200));
    assert_eq!(cx.update(|cx| live.read(cx).selected_picture()), Some(at));

    // The handle at its corner drags it wider, and narrower.
    let frame = cx
        .update(|cx| live.read(cx).picture_frame())
        .expect("the picked picture was drawn");
    assert_eq!(frame.size.width, px(200.));
    let corner = point(frame.right(), frame.bottom());
    drag(corner, corner + point(px(60.), px(10.)), window, cx);
    assert_eq!(width(cx), Some(260));
    // A hand does not land on the middle of the dot. Pressed anywhere on
    // it, and a little beside it, it is still the handle that is taken
    // hold of, and the picture's edge goes where the pointer does.
    for off in [
        point(px(-6.), px(-6.)),
        point(px(6.), px(6.)),
        point(px(-12.), px(10.)),
        point(px(13.), px(-13.)),
    ] {
        let frame = cx.update(|cx| live.read(cx).picture_frame()).unwrap();
        let held = point(frame.right(), frame.bottom()) + off;
        let to = point(frame.left() + px(260.), held.y);
        drag(held, to, window, cx);
        assert_eq!(width(cx), Some(260), "held {off:?} off the corner");
        // Back to another width for the next.
        let frame = cx.update(|cx| live.read(cx).picture_frame()).unwrap();
        let corner = point(frame.right(), frame.bottom());
        drag(corner, point(frame.left() + px(200.), corner.y), window, cx);
        assert_eq!(width(cx), Some(200));
    }
    let frame = cx.update(|cx| live.read(cx).picture_frame()).unwrap();
    let corner = point(frame.right(), frame.bottom());
    drag(corner, corner + point(px(60.), px(0.)), window, cx);
    assert_eq!(width(cx), Some(260));
    assert_eq!(
        text(&workspace, cx),
        "above\n\n<img src=\"photo.png\" alt=\"图\" width=\"260\" />\n\nbelow\n"
    );
    let frame = cx.update(|cx| live.read(cx).picture_frame()).unwrap();
    let corner = point(frame.right(), frame.bottom());
    drag(corner, corner - point(px(120.), px(0.)), window, cx);
    assert_eq!(width(cx), Some(140));
    // It does not go narrower than can still be taken hold of.
    let frame = cx.update(|cx| live.read(cx).picture_frame()).unwrap();
    let corner = point(frame.right(), frame.bottom());
    drag(corner, corner - point(px(2000.), px(0.)), window, cx);
    assert_eq!(width(cx), Some(48));

    // A press on the handle that does not move it changes nothing.
    let before = text(&workspace, cx);
    let frame = cx.update(|cx| live.read(cx).picture_frame()).unwrap();
    let corner = point(frame.right(), frame.bottom());
    drag(corner, corner, window, cx);
    assert_eq!(text(&workspace, cx), before);

    // As wide as it is again, it is the Markdown it was; each step can be
    // undone.
    set(None, cx);
    assert_eq!(text(&workspace, cx), "above\n\n![图](photo.png)\n\nbelow\n");
    press("cmd-z", window, cx);
    assert!(text(&workspace, cx).contains("width=\"48\""));
}

#[gpui_kit::test]
fn a_picture_wider_than_the_page_is_dragged_narrower(cx: &mut TestAppContext) {
    let scratch = Scratch::new("picture-wide");
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/assets/wide.png"
        ),
        scratch.dir().join("wide.png"),
    )
    .unwrap();
    let path = scratch.file("note.md", "above\n\n![宽图](wide.png)\n\nbelow\n");
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    open(&path, &workspace, window, cx);
    let live = live(&workspace, cx);
    let frame = |cx: &mut TestAppContext| {
        cx.update(|cx| live.read(cx).picture_frame())
            .expect("the picked picture was drawn")
    };

    // As wide as it is, it takes the width of the page and no more.
    let row = cx.update(|cx| live.read(cx).row_bounds(1)).unwrap();
    click_at(row.origin + point(px(200.), px(20.)), window, cx);
    assert!(cx.update(|cx| live.read(cx).selected_picture()).is_some());
    let whole = frame(cx);
    let page = cx.update(|cx| live.read(cx).viewport_bounds()).size.width;
    assert!(whole.size.width > px(400.), "{whole:?}");
    assert!(whole.size.width <= page, "{whole:?} in {page:?}");
    // It keeps its shape: four times as wide as it is high.
    assert!(
        (whole.size.width / whole.size.height - 4.).abs() < 0.05,
        "{whole:?}"
    );

    // Its corner, dragged inwards, makes it narrower, and its height follows.
    let corner = point(whole.right(), whole.bottom());
    drag(corner, corner - point(px(300.), px(40.)), window, cx);
    let narrower = frame(cx);
    assert!(
        (narrower.size.width - (whole.size.width - px(300.))).abs() < px(1.5),
        "{narrower:?} from {whole:?}"
    );
    assert!(
        (narrower.size.width / narrower.size.height - 4.).abs() < 0.05,
        "{narrower:?}"
    );
    let width = f32::from(narrower.size.width).round() as u32;
    assert_eq!(
        text(&workspace, cx),
        format!("above\n\n<img src=\"wide.png\" alt=\"宽图\" width=\"{width}\" />\n\nbelow\n")
    );
}

/// A note with the wide picture at `kept`, from the note's folder, and
/// written into the note as `written`.
fn open_note_with_a_picture(
    name: &str,
    kept: &str,
    written: &str,
    cx: &mut TestAppContext,
) -> (Scratch, AnyWindowHandle, Entity<Workspace>) {
    let scratch = Scratch::new(name);
    let picture = scratch.dir().join(kept);
    std::fs::create_dir_all(picture.parent().unwrap()).unwrap();
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/assets/wide.png"
        ),
        picture,
    )
    .unwrap();
    let path = scratch.file("note.md", &format!("above\n\n{written}\n\nbelow\n"));
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    open(&path, &workspace, window, cx);
    (scratch, window, workspace)
}

/// Picks up the picture in the second row, and answers where it is drawn.
fn pick_the_picture(
    live: &Entity<LiveEditor>,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
) -> Bounds<Pixels> {
    let row = cx.update(|cx| live.read(cx).row_bounds(1)).unwrap();
    click_at(row.origin + point(px(200.), px(20.)), window, cx);
    cx.update(|cx| live.read(cx).picture_frame())
        .expect("the picked picture was drawn")
}

/// Where the last of the things offered on a picked picture is: the one
/// that throws its file away. A little off its middle, as a hand is.
fn on_the_trash(frame: Bounds<Pixels>) -> Point<Pixels> {
    point(frame.right() - px(18.), frame.top() + px(17.))
}

#[gpui_kit::test]
fn an_address_with_spaces_in_it_is_still_a_picture(cx: &mut TestAppContext) {
    // As a path is typed or pasted by hand; to Markdown itself this is a
    // line of text.
    let (_scratch, window, workspace) = open_note_with_a_picture(
        "picture-spaces",
        "my pictures/wide (1).png",
        "![宽图](my pictures/wide (1).png)",
        cx,
    );
    let live = live(&workspace, cx);
    let frame = pick_the_picture(&live, window, cx);
    assert!(cx.update(|cx| live.read(cx).selected_picture()).is_some());
    // The file was found: it is shown in its own shape, as wide as the page.
    assert!(frame.size.width > px(400.), "{frame:?}");
    assert!(
        (frame.size.width / frame.size.height - 4.).abs() < 0.05,
        "{frame:?}"
    );
    // A width is written with the address as it is, and read back.
    cx.update_window(window, |_, window, cx| {
        live.update(cx, |live, cx| live.set_picture_width(Some(200), window, cx));
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(
        text(&workspace, cx),
        "above\n\n<img src=\"my pictures/wide (1).png\" alt=\"宽图\" width=\"200\" />\n\nbelow\n"
    );
    let narrow = cx.update(|cx| live.read(cx).picture_frame()).unwrap();
    assert!((narrow.size.width - px(200.)).abs() < px(1.), "{narrow:?}");
}

#[gpui_kit::test]
fn the_file_of_a_picture_goes_only_when_that_is_asked(cx: &mut TestAppContext) {
    let (scratch, window, workspace) = open_note_with_a_picture(
        "picture-trash",
        "assets/wide.png",
        "![宽图](assets/wide.png)",
        cx,
    );
    let live = live(&workspace, cx);
    let file = scratch.dir().join("assets/wide.png");
    let thrown = fasttext::settings::Settings::directory()
        .unwrap()
        .join("trash/wide.png");

    // Taken out of the document, the picture leaves its file where it is:
    // undoing brings back a picture that can be shown.
    pick_the_picture(&live, window, cx);
    press("backspace", window, cx);
    assert_eq!(text(&workspace, cx), "above\n\nbelow\n");
    assert!(file.exists());
    press("cmd-z", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "above\n\n![宽图](assets/wide.png)\n\nbelow\n"
    );

    // Asked for on the picture, the file is thrown away and the picture
    // goes with it. This one is a copy kept beside the document: nothing
    // is asked.
    let frame = pick_the_picture(&live, window, cx);
    click_at(on_the_trash(frame), window, cx);
    settle(window, cx);
    assert!(!cx.has_pending_prompt());
    assert!(!file.exists());
    assert!(thrown.exists(), "the file is in the trash");
    assert_eq!(text(&workspace, cx), "above\n\nbelow\n");
    assert_eq!(cx.update(|cx| live.read(cx).selected_picture()), None);
}

#[gpui_kit::test]
fn a_file_of_the_users_own_is_asked_about_before_it_goes(cx: &mut TestAppContext) {
    // Not in the folder copies are kept in: the document points to a file
    // that is the user's.
    let (scratch, window, workspace) =
        open_note_with_a_picture("picture-own", "wide.png", "![宽图](wide.png)", cx);
    let live = live(&workspace, cx);
    let file = scratch.dir().join("wide.png");
    let note = "above\n\n![宽图](wide.png)\n\nbelow\n";

    let frame = pick_the_picture(&live, window, cx);
    click_at(on_the_trash(frame), window, cx);
    settle(window, cx);
    assert!(cx.has_pending_prompt(), "nothing was asked");
    // Until there is an answer nothing is touched, nor when it is no.
    assert!(file.exists());
    cx.simulate_prompt_answer("取消");
    settle(window, cx);
    assert!(file.exists());
    assert_eq!(text(&workspace, cx), note);

    let frame = cx.update(|cx| live.read(cx).picture_frame()).unwrap();
    click_at(on_the_trash(frame), window, cx);
    settle(window, cx);
    cx.simulate_prompt_answer("移到废纸篓");
    settle(window, cx);
    assert!(!file.exists());
    assert_eq!(text(&workspace, cx), "above\n\nbelow\n");
}

#[gpui_kit::test]
fn a_file_still_shown_elsewhere_or_not_on_this_machine_stays(cx: &mut TestAppContext) {
    let scratch = Scratch::new("picture-twice");
    std::fs::create_dir_all(scratch.dir().join("assets")).unwrap();
    let file = scratch.dir().join("assets/wide.png");
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/assets/wide.png"
        ),
        &file,
    )
    .unwrap();
    let note = "above\n\n![一](assets/wide.png)\n\n![二](assets/wide.png)\n\n![网](https://example.com/a.png)\n";
    let path = scratch.file("note.md", note);
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    open(&path, &workspace, window, cx);
    let live = live(&workspace, cx);

    // The document shows the file twice: it is still needed.
    let frame = pick_the_picture(&live, window, cx);
    click_at(on_the_trash(frame), window, cx);
    settle(window, cx);
    assert!(!cx.has_pending_prompt());
    assert!(file.exists());
    assert_eq!(text(&workspace, cx), note);

    // A picture on the network has no file here.
    let at = note.find("![网]").unwrap();
    cx.update_window(window, |_, window, cx| {
        assert!(live.update(cx, |live, cx| live.select_picture_at(at, window, cx)));
        workspace.update(cx, |workspace, cx| {
            workspace.trash_selected_picture(window, cx)
        });
    })
    .unwrap();
    settle(window, cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(text(&workspace, cx), note);
}

#[gpui_kit::test]
fn a_press_puts_the_caret_there_and_two_select_the_word(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note(
        "caret",
        "The quick brown fox jumps over the lazy dog.\n\nAnother paragraph here.\n",
        cx,
    );
    let live = live(&workspace, cx);
    let selected = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let editor = live.read(cx).region_editor()?;
            let editor = editor.read(cx);
            Some((editor.selected_text().to_string(), editor.cursor()))
        })
    };
    let at = |row: usize, x: f32, cx: &mut TestAppContext| {
        let bounds = cx
            .update(|cx| live.read(cx).row_bounds(row))
            .expect("the row is laid out");
        point(bounds.left() + px(x), bounds.top() + px(12.))
    };
    let margin = cx.update(|cx| {
        f32::from(fasttext::preview::page_margin(
            live.read(cx).viewport_bounds().size.width,
            fasttext::settings::PageWidth::default(),
        ))
    });

    // One press: the text can be written in, with the caret where the
    // press was, somewhere inside the line and not at either end of it.
    click_at(at(0, margin + 80., cx), window, cx);
    let (text_selected, caret) = selected(cx).expect("the paragraph is open");
    assert_eq!(text_selected, "");
    assert!(
        caret > 0 && caret < "The quick brown fox jumps over the lazy dog.".len(),
        "{caret}"
    );
    type_text("X", window, cx);
    assert!(text(&workspace, cx).contains('X'));
    press("cmd-z", window, cx);
    press("escape", window, cx);

    // Two presses: the word there is selected, as in any text.
    double_click_at(at(0, margin + 80., cx), window, cx);
    let (word, _) = selected(cx).expect("the paragraph is open");
    assert!(
        ["The", "quick", "brown", "fox", "jumps"].contains(&word.as_str()),
        "{word:?} is no word of the line"
    );
    // What is typed takes its place.
    type_text("slow", window, cx);
    let changed = text(&workspace, cx);
    assert!(
        changed.contains("slow") && !changed.contains(&format!(" {word} ")),
        "{changed}"
    );
}

#[gpui_kit::test]
fn the_right_button_on_rendered_text_puts_the_caret_there_for_its_menu(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note(
        "right-click",
        "The quick brown fox.\n\n![图](photo.png)\n\n- [ ] task\n",
        cx,
    );
    let live = live(&workspace, cx);
    let right_click = |position: Point<Pixels>, cx: &mut TestAppContext| {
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
        .unwrap();
        settle(window, cx);
    };
    let in_row = |row: usize, x: f32, cx: &mut TestAppContext| {
        let bounds = cx
            .update(|cx| live.read(cx).row_bounds(row))
            .expect("the row is laid out");
        point(bounds.left() + px(x), bounds.top() + px(12.))
    };
    let margin = cx.update(|cx| {
        f32::from(fasttext::preview::page_margin(
            live.read(cx).viewport_bounds().size.width,
            fasttext::settings::PageWidth::default(),
        ))
    });

    // The menu is the editor's, and an editor there has to be: the block
    // opens with the caret where the button was pressed, inside the line.
    right_click(in_row(0, margin + 60., cx), cx);
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("The quick brown fox.")
    );
    let caret = cx
        .update(|cx| {
            live.read(cx)
                .region_editor()
                .map(|editor| editor.read(cx).cursor())
        })
        .unwrap();
    assert!(caret > 0 && caret < "The quick brown fox.".len(), "{caret}");
    // Nothing was changed by it.
    assert!(!is_dirty(&workspace, cx));
    press("escape", window, cx);

    // On a picture it picks the picture up, as the other button does; on
    // the box of a task it ticks nothing.
    right_click(in_row(1, margin + 40., cx), cx);
    assert!(cx.update(|cx| live.read(cx).selected_picture()).is_some());
    assert_eq!(open_source(&workspace, cx), None);
    right_click(in_row(2, margin + 6., cx), cx);
    assert!(text(&workspace, cx).contains("- [ ] task"));
}

#[gpui_kit::test]
fn a_click_on_a_checkbox_toggles_the_task(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("tasks", "- [ ] write\n- [x] read\n", cx);
    let live = live(&workspace, cx);
    let margin = cx.update(|cx| {
        f32::from(fasttext::preview::page_margin(
            live.read(cx).viewport_bounds().size.width,
            fasttext::settings::PageWidth::default(),
        ))
    });

    click_row(0, margin + 6., &workspace, window, cx);
    assert_eq!(text(&workspace, cx), "- [x] write\n- [x] read\n");
    assert_eq!(open_source(&workspace, cx), None);

    click_row(1, margin + 6., &workspace, window, cx);
    assert_eq!(text(&workspace, cx), "- [x] write\n- [ ] read\n");

    // The step is undone as one.
    dispatch(Undo, window, cx);
    assert_eq!(text(&workspace, cx), "- [x] write\n- [x] read\n");
    press("escape", window, cx);

    // Anywhere else on the item opens it.
    click_row(0, margin + 120., &workspace, window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("- [x] write"));
}

#[gpui_kit::test]
fn arrow_keys_move_from_block_to_block(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("arrows", NOTE, cx);
    edit("first", Caret::End, &workspace, window, cx);

    press("down", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("second"));

    press("up", window, cx);
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("first paragraph")
    );
    press("up", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("# Title"));
    // There is nothing above the first block.
    press("up", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("# Title"));

    press("escape", window, cx);
    assert_eq!(open_source(&workspace, cx), None);
    assert_eq!(block_count(&workspace, cx), 3);
    assert_eq!(text(&workspace, cx), NOTE);
    assert!(!is_dirty(&workspace, cx));
}

#[gpui_kit::test]
fn enter_on_an_empty_line_leaves_a_blank_line_that_shows(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("blank-lines", NOTE, cx);
    let live = live(&workspace, cx);
    // Where the open line ends: the room for blank lines is above its
    // text, inside its row.
    let open_top = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let live = live.read(cx);
            let row = live.region_row().expect("a block is open");
            live.row_bounds(row).expect("laid out").bottom()
        })
    };
    edit("first", Caret::End, &workspace, window, cx);
    press("enter", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    let first = open_top(cx);

    // On the empty line Return leaves it blank and goes down a line, which
    // shows: the open line moves down by one.
    press("enter", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    let second = open_top(cx);
    assert!(second > first + px(10.), "{first:?} {second:?}");
    type_text("after a blank line", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\n\nafter a blank line\n\nsecond\n"
    );

    // Backspace at its start takes the blank line away again, and only
    // then joins the paragraph above.
    edit("after", Caret::Start, &workspace, window, cx);
    press("backspace", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\nafter a blank line\n\nsecond\n"
    );
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("after a blank line")
    );
    press("backspace", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraphafter a blank line\n\nsecond\n"
    );
}

#[gpui_kit::test]
fn blank_lines_stay_when_the_caret_leaves_and_take_the_caret_when_pressed(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("blank-stay", NOTE, cx);
    let live = live(&workspace, cx);
    // A press in the room above the row `row`, a little way down it.
    let press_room = |row: usize, down: f32, cx: &mut TestAppContext| {
        let bounds = cx
            .update(|cx| live.read(cx).row_bounds(row))
            .expect("the row is laid out");
        click_at(
            point(bounds.left() + px(80.), bounds.top() + px(down)),
            window,
            cx,
        );
    };

    // Return twice at the end of a paragraph, and the caret taken away by
    // a press elsewhere: the two empty lines are there still.
    edit("first", Caret::End, &workspace, window, cx);
    press("enter", window, cx);
    press("enter", window, cx);
    click_row(0, 20., &workspace, window, cx);
    const SPACED: &str = "# Title\n\nfirst paragraph\n\n\n\nsecond\n";
    assert_eq!(text(&workspace, cx), SPACED);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("# Title"));

    // A press in that room puts the caret on a blank line of it, not into
    // the paragraph below. Taken away again, nothing has changed.
    press_room(2, 6., cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    click_row(0, 20., &workspace, window, cx);
    assert_eq!(text(&workspace, cx), SPACED);

    // What is written there is a paragraph of its own, in the place of
    // that line, with the other blank line still under it.
    press_room(2, 6., cx);
    type_text("mid", window, cx);
    click_row(0, 20., &workspace, window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\nmid\n\n\nsecond\n"
    );

    // Escape gives an empty paragraph up, and Backspace takes it away.
    edit("mid", Caret::End, &workspace, window, cx);
    press("enter", window, cx);
    press("escape", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\nmid\n\n\nsecond\n"
    );
}

/// Where the space kept under the text is laid out: the last row.
fn space_under_the_text(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> Bounds<Pixels> {
    let live = live(workspace, cx);
    cx.update(|cx| {
        let live = live.read(cx);
        let last = live.block_count() + usize::from(live.is_editing());
        live.row_bounds(last)
    })
    .expect("the space under the text is laid out")
}

/// The room a blank line is given.
fn blank_line_height(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> Pixels {
    let live = live(workspace, cx);
    cx.update(|cx| live.read(cx).blank_line_height())
}

fn caret_offset(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> Option<usize> {
    let live = live(workspace, cx);
    cx.update(|cx| live.read(cx).caret_offset(cx))
}

#[gpui_kit::test]
fn a_paragraph_offered_under_the_text_and_left_empty_changes_nothing(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("offered", NOTE, cx);
    let under = space_under_the_text(&workspace, cx);

    click_at(
        point(under.left() + px(200.), under.top() + px(30.)),
        window,
        cx,
    );
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    click_row(0, 20., &workspace, window, cx);

    assert_eq!(text(&workspace, cx), NOTE);
    assert!(!is_dirty(&workspace, cx));
}

#[gpui_kit::test]
fn blank_lines_that_end_the_document_stay_and_take_the_caret(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("blank-end", NOTE, cx);
    let room = blank_line_height(&workspace, cx);
    let unspaced = space_under_the_text(&workspace, cx).size.height;
    // A press in the space under the text, so far down it.
    let press_under = |down: Pixels, cx: &mut TestAppContext| {
        // With no block open, so that the rows are where they will be.
        press("escape", window, cx);
        let under = space_under_the_text(&workspace, cx);
        click_at(
            point(under.left() + px(80.), under.top() + down),
            window,
            cx,
        );
    };

    // Return three times at the end of the last paragraph, and the caret
    // taken away by a press elsewhere: the three lines are in the file.
    edit("second", Caret::End, &workspace, window, cx);
    press("enter", window, cx);
    press("enter", window, cx);
    press("enter", window, cx);
    click_row(0, 20., &workspace, window, cx);
    const SPACED: &str = "# Title\n\nfirst paragraph\n\nsecond\n\n\n\n";
    assert_eq!(text(&workspace, cx), SPACED);

    // Each has its room under the last block.
    press("escape", window, cx);
    // Heights are rounded to whole pixels as they are laid out.
    let grown =
        |cx: &mut TestAppContext| space_under_the_text(&workspace, cx).size.height - unspaced;
    assert!((grown(cx) - room * 3.).abs() < px(1.), "{:?}", grown(cx));

    // A press on the second of them puts the caret on that line. Taken
    // away again, nothing has changed.
    press_under(room * 1.5, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    assert_eq!(caret_offset(&workspace, cx), Some(SPACED.len() - 1));
    click_row(0, 20., &workspace, window, cx);
    assert_eq!(text(&workspace, cx), SPACED);

    // What is written there is a paragraph on that line: one blank line
    // is over it still, and one under it.
    press_under(room * 1.5, cx);
    type_text("third", window, cx);
    click_row(0, 20., &workspace, window, cx);
    const THIRD: &str = "# Title\n\nfirst paragraph\n\nsecond\n\n\nthird\n\n";
    assert_eq!(text(&workspace, cx), THIRD);
    press("escape", window, cx);
    assert!((grown(cx) - room).abs() < px(1.), "{:?}", grown(cx));

    // A press under the blank line starts a paragraph below it. Left
    // empty, it leaves no trace; written in, it is where it was started.
    press_under(room + px(30.), cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    assert_eq!(caret_offset(&workspace, cx), Some(THIRD.len() + 1));
    click_row(0, 20., &workspace, window, cx);
    assert_eq!(text(&workspace, cx), THIRD);
    press_under(room + px(30.), cx);
    type_text("fourth", window, cx);
    click_row(0, 20., &workspace, window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\nsecond\n\n\nthird\n\n\nfourth\n"
    );

    // Escape gives up the line the caret is on, and only that one.
    edit("fourth", Caret::End, &workspace, window, cx);
    press("enter", window, cx);
    press("enter", window, cx);
    press("escape", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\nsecond\n\n\nthird\n\n\nfourth\n\n"
    );
    // Backspace takes the lines away one at a time, back to the text.
    press_under(room * 0.5, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    press("backspace", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\nsecond\n\n\nthird\n\n\nfourth\n"
    );
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("fourth"));
}

#[gpui_kit::test]
fn blank_lines_above_the_first_block_take_the_caret(cx: &mut TestAppContext) {
    const TOP: &str = "\n\n# Title\n\ntext\n";
    let (_scratch, window, workspace) = open_note("blank-top", TOP, cx);
    let live = live(&workspace, cx);
    let room = blank_line_height(&workspace, cx);
    // A press above the title, so far down the room that is there.
    let press_above = |down: Pixels, cx: &mut TestAppContext| {
        press("escape", window, cx);
        let title = cx
            .update(|cx| live.read(cx).row_bounds(0))
            .expect("the title is laid out");
        click_at(
            point(title.left() + px(80.), title.top() + down),
            window,
            cx,
        );
    };

    // The first line and the second, each where it is in the file. Taken
    // away again, the caret leaves nothing behind.
    for (line, down) in [(0, room * 0.5), (1, room * 1.5)] {
        press_above(down, cx);
        assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
        assert_eq!(caret_offset(&workspace, cx), Some(line));
        edit("text", Caret::End, &workspace, window, cx);
        assert_eq!(text(&workspace, cx), TOP);
        assert!(!is_dirty(&workspace, cx));
    }

    // What is written on the second is a paragraph there, under the first.
    press_above(room * 1.5, cx);
    type_text("intro", window, cx);
    edit("text", Caret::End, &workspace, window, cx);
    assert_eq!(text(&workspace, cx), "\nintro\n\n# Title\n\ntext\n");

    // Escape gives the first up.
    press_above(room * 0.5, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), "intro\n\n# Title\n\ntext\n");
}

#[gpui_kit::test]
fn blank_lines_are_what_a_document_of_nothing_else_holds(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));

    // Return twice in a new document, and a press under the lines: they
    // stay, and the caret is on the line after them.
    press("enter", window, cx);
    press("enter", window, cx);
    assert_eq!(text(&workspace, cx), "\n\n");
    let under = space_under_the_text(&workspace, cx);
    click_at(
        point(under.left() + px(80.), under.bottom() - px(20.)),
        window,
        cx,
    );
    assert_eq!(text(&workspace, cx), "\n\n");
    assert_eq!(caret_offset(&workspace, cx), Some(2));

    // A press on the first of them, and what is written is on that line.
    let room = blank_line_height(&workspace, cx);
    press("escape", window, cx);
    let under = space_under_the_text(&workspace, cx);
    click_at(
        point(under.left() + px(80.), under.top() + room * 0.5),
        window,
        cx,
    );
    assert_eq!(caret_offset(&workspace, cx), Some(0));
    type_text("first", window, cx);
    assert_eq!(text(&workspace, cx), "first\n\n\n");
}

#[gpui_kit::test]
fn arrow_keys_stop_on_the_blank_lines_between_blocks(cx: &mut TestAppContext) {
    // Two blank lines between the paragraphs, and two that end the note.
    const SPACED: &str = "# Title\n\nfirst paragraph\n\n\n\nsecond\n\n\n";
    let (_scratch, window, workspace) = open_note("blank-arrows", SPACED, cx);
    let second = SPACED.find("second").unwrap();

    // Down from the first paragraph: a line at a time, then the next one.
    edit("first", Caret::End, &workspace, window, cx);
    for line in [second - 2, second - 1] {
        press("down", window, cx);
        assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
        assert_eq!(caret_offset(&workspace, cx), Some(line));
    }
    press("down", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("second"));

    // And up again the same way.
    for line in [second - 1, second - 2] {
        press("up", window, cx);
        assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
        assert_eq!(caret_offset(&workspace, cx), Some(line));
    }
    press("up", window, cx);
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("first paragraph")
    );

    // Under the last block the lines that end the note are stepped onto
    // too, and there it ends.
    edit("second", Caret::End, &workspace, window, cx);
    for line in [SPACED.len() - 1, SPACED.len(), SPACED.len()] {
        press("down", window, cx);
        assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
        assert_eq!(caret_offset(&workspace, cx), Some(line));
    }
    press("up", window, cx);
    assert_eq!(caret_offset(&workspace, cx), Some(SPACED.len() - 1));
    press("up", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("second"));

    // Walking through the lines has written nothing.
    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), SPACED);
    assert!(!is_dirty(&workspace, cx));
}

#[gpui_kit::test]
fn delete_at_the_end_takes_the_blank_lines_below_away_one_at_a_time(cx: &mut TestAppContext) {
    const SPACED: &str = "# Title\n\nfirst paragraph\n\n\n\nsecond\n\n\n";
    let (_scratch, window, workspace) = open_note("blank-delete", SPACED, cx);

    edit("first", Caret::End, &workspace, window, cx);
    press("delete", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\n\nsecond\n\n\n"
    );
    press("delete", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\nsecond\n\n\n"
    );
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("first paragraph")
    );
    // Only then is the next paragraph joined on.
    press("delete", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraphsecond\n\n\n"
    );

    // The lines that end the note go the same way, and then nothing does.
    edit("first", Caret::End, &workspace, window, cx);
    press("delete", window, cx);
    assert_eq!(text(&workspace, cx), "# Title\n\nfirst paragraphsecond\n\n");
    press("delete", window, cx);
    press("delete", window, cx);
    assert_eq!(text(&workspace, cx), "# Title\n\nfirst paragraphsecond\n");
}

#[gpui_kit::test]
fn a_press_above_a_paragraph_that_was_only_offered_is_on_that_line(cx: &mut TestAppContext) {
    // Three blank lines end the note.
    const SPACED: &str = "# Title\n\nsecond\n\n\n\n";
    let (_scratch, window, workspace) = open_note("blank-offered", SPACED, cx);
    let live = live(&workspace, cx);
    let room = blank_line_height(&workspace, cx);

    // A paragraph offered under them, by a press in the space below.
    let under = space_under_the_text(&workspace, cx);
    click_at(
        point(under.left() + px(80.), under.top() + room * 3. + px(30.)),
        window,
        cx,
    );
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    assert_eq!(caret_offset(&workspace, cx), Some(SPACED.len() + 1));

    // The three lines are above it now. A press on the second is on the
    // second, though the offer is taken back as the caret leaves it.
    let offered = cx
        .update(|cx| {
            let live = live.read(cx);
            live.row_bounds(live.region_row().expect("a paragraph is open"))
        })
        .expect("the paragraph is laid out");
    click_at(
        point(offered.left() + px(80.), offered.top() + room * 1.5),
        window,
        cx,
    );
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    assert_eq!(caret_offset(&workspace, cx), Some(SPACED.len() - 1));

    click_row(0, 20., &workspace, window, cx);
    assert_eq!(text(&workspace, cx), SPACED);
    assert!(!is_dirty(&workspace, cx));
}

#[gpui_kit::test]
fn blank_lines_inside_an_item_of_a_list_show_and_leave_the_item_whole(cx: &mut TestAppContext) {
    // The same list twice over: once with one blank line between the two
    // paragraphs of its first item and above the list in it, once with two
    // more in each place.
    const PLAIN: &str = "- [ ] one\n\n  more of one\n\n  - inner\n- two\n";
    const SPACED: &str = "- [ ] one\n\n\n\n  more of one\n\n\n\n  - inner\n- two\n";
    let heights = |name: &str, source: &str, cx: &mut TestAppContext| {
        let (_scratch, window, workspace) = open_note(name, source, cx);
        let live = live(&workspace, cx);
        // The blank lines are inside the first item: it is one block still,
        // from its marker to the end of the list in it.
        assert_eq!(block_count(&workspace, cx), 2);
        let first = cx
            .update(|cx| live.read(cx).row_bounds(0))
            .expect("the item is laid out");
        (first.size.height, window, workspace)
    };
    let (plain, ..) = heights("in-item-plain", PLAIN, cx);
    let (spaced, window, workspace) = heights("in-item-spaced", SPACED, cx);
    // Each of the four lines shows as a line of the item.
    let line = blank_line_height(&workspace, cx) * 0.5;
    assert!(
        spaced > plain + line * 4.,
        "the item is {spaced:?} high, and {plain:?} without the lines"
    );

    // The box of the task is found where it is in the file, though what
    // was drawn has more in it.
    let live = live(&workspace, cx);
    let (row, margin) = cx.update(|cx| {
        let live = live.read(cx);
        let margin = fasttext::preview::page_margin(
            live.viewport_bounds().size.width,
            fasttext::settings::PageWidth::default(),
        );
        (live.row_bounds(0).unwrap(), margin)
    });
    click_at(
        point(row.left() + margin + px(6.), row.top() + px(12.)),
        window,
        cx,
    );
    assert_eq!(text(&workspace, cx), SPACED.replace("[ ]", "[x]"));

    // Opened, the item is its source, all of it and no more.
    edit("one", Caret::End, &workspace, window, cx);
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("- [x] one\n\n\n\n  more of one\n\n\n\n  - inner")
    );
    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), SPACED.replace("[ ]", "[x]"));

    // A box under an item with such lines in it: what was drawn above it
    // is longer than the file by what was put in for them, and the box is
    // still found where it is in the file.
    const BELOW: &str = "- zero\n\n\n\n  more of zero\n- [ ] one\n";
    let (_scratch, window, workspace) = open_note("in-item-below", BELOW, cx);
    let live = self::live(&workspace, cx);
    let row = cx
        .update(|cx| live.read(cx).row_bounds(1))
        .expect("the task is laid out");
    click_at(
        point(row.left() + margin + px(6.), row.center().y),
        window,
        cx,
    );
    assert_eq!(text(&workspace, cx), BELOW.replace("[ ]", "[x]"));
}

#[gpui_kit::test]
fn a_blank_line_between_two_items_is_a_line_of_the_list(cx: &mut TestAppContext) {
    const PLAIN: &str = "- one\n\n- two\n\nafter\n";
    // Two more blank lines between the items.
    const SPACED: &str = "- one\n\n\n\n- two\n\nafter\n";
    // How far below the first item the paragraph after the list starts.
    let span = |name: &str, source: &str, cx: &mut TestAppContext| {
        let (_scratch, _window, workspace) = open_note(name, source, cx);
        let live = live(&workspace, cx);
        cx.update(|cx| {
            let live = live.read(cx);
            live.row_bounds(2).unwrap().top() - live.row_bounds(0).unwrap().top()
        })
    };
    let plain = span("list-line-plain", PLAIN, cx);
    let spaced = span("list-line-spaced", SPACED, cx);

    let (_scratch, window, workspace) = open_note("list-line", SPACED, cx);
    let live = live(&workspace, cx);
    let row = |row: usize, cx: &mut TestAppContext| {
        cx.update(|cx| live.read(cx).row_bounds(row))
            .expect("the row is laid out")
    };
    // Each is as high as a line of text, as one between two blocks is.
    let line = cx.update(|cx| live.read(cx).blank_line_height_in_list());
    assert_eq!(line, blank_line_height(&workspace, cx));
    assert!(
        (spaced - plain - line * 2.).abs() < px(1.),
        "two lines made the list {:?} longer, and a line is {line:?}",
        spaced - plain
    );

    // A press on the first puts the caret on it, and nothing under it
    // moves: the paragraph being written in is that line, and as high.
    let after = row(2, cx).top();
    let second = row(1, cx);
    click_at(
        point(second.left() + px(80.), second.top() + line * 0.5),
        window,
        cx,
    );
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    assert_eq!(caret_offset(&workspace, cx), Some("- one\n\n".len()));
    assert!(
        (row(3, cx).top() - after).abs() < px(1.),
        "what is under the list moved from {after:?} to {:?}",
        row(3, cx).top()
    );
    // Nor when the caret steps down a line, or back into the item.
    press("down", window, cx);
    assert_eq!(caret_offset(&workspace, cx), Some("- one\n\n\n".len()));
    assert!((row(3, cx).top() - after).abs() < px(1.));
    press("down", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("- two"));
    assert!((row(2, cx).top() - after).abs() < px(1.));

    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), SPACED);
    assert!(!is_dirty(&workspace, cx));
    assert!((row(2, cx).top() - after).abs() < px(1.));
}

/// How far below the first block of `source` its last block starts, as the
/// live view lays it out and as the preview does.
fn spans_in_both_views(name: &str, source: &str, cx: &mut TestAppContext) -> (Pixels, Pixels) {
    let scratch = Scratch::new(name);
    let path = scratch.file("note.md", source);

    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    open(&path, &workspace, window, cx);
    let live = live(&workspace, cx);
    let in_live = cx.update(|cx| {
        let live = live.read(cx);
        let last = live.block_count() - 1;
        live.row_bounds(last).unwrap().top() - live.row_bounds(0).unwrap().top()
    });

    let (window, workspace) = open_workspace_in(ViewMode::Preview, cx);
    open(&path, &workspace, window, cx);
    let in_preview = cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        let rows = document.preview().read(cx).list_state().clone();
        let last = rows.item_count() - 1;
        rows.bounds_for_item(last)
            .expect("the preview is laid out")
            .top()
            - rows.bounds_for_item(0).unwrap().top()
    });
    (in_live, in_preview)
}

#[gpui_kit::test]
fn a_blank_line_takes_the_same_room_in_the_live_view_and_the_preview(cx: &mut TestAppContext) {
    // The same text twice, the second time with blank lines added, and how
    // many of them. What they add to the page is the same in both views,
    // wherever they are: between paragraphs, above a table, between the
    // items of a list, between the paragraphs of an item, above a list in
    // an item and between the items of that list.
    let cases: [(&str, &str, &str); 6] = [
        (
            "paragraphs",
            "one\n\ntwo\n\nafter\n",
            "one\n\n\n\n\ntwo\n\nafter\n",
        ),
        (
            "table",
            "one\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\nafter\n",
            "one\n\n\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\nafter\n",
        ),
        (
            "items",
            "- one\n\n- two\n\nafter\n",
            "- one\n\n\n\n- two\n\nafter\n",
        ),
        (
            "numbered",
            "1. one\n\n1. two\n\n1. three\n\nafter\n",
            "1. one\n\n\n1. two\n\n\n\n1. three\n\nafter\n",
        ),
        (
            "in-an-item",
            "- one\n\n  more of one\n\n  - inner\n\n  - inner too\n- two\n\nafter\n",
            "- one\n\n\n  more of one\n\n\n\n  - inner\n\n\n  - inner too\n- two\n\nafter\n",
        ),
        (
            "kinds",
            "- one\n\n1. two\n\nafter\n",
            "- one\n\n\n\n1. two\n\nafter\n",
        ),
    ];
    for (name, plain, spaced) in cases {
        let (live_plain, preview_plain) = spans_in_both_views(&format!("{name}-plain"), plain, cx);
        let (live_spaced, preview_spaced) =
            spans_in_both_views(&format!("{name}-spaced"), spaced, cx);
        let (in_live, in_preview) = (live_spaced - live_plain, preview_spaced - preview_plain);
        assert!(in_live > px(20.), "{name}: {in_live:?} in the live view");
        assert!(
            (in_live - in_preview).abs() < px(2.),
            "{name}: the lines add {in_live:?} in the live view and {in_preview:?} in the preview"
        );
    }
}

#[gpui_kit::test]
fn a_document_that_opens_with_a_rule_has_its_lists_and_quotes(cx: &mut TestAppContext) {
    // The parser takes a rule on the first line for the start of
    // frontmatter, and then no longer tells a list or a quote from text.
    const RULED: &str = "---\n\n- one\n- two\n\n> quote\n\n1. first\n\ntext\n";
    let (_scratch, window, workspace) = open_note("rule-first", RULED, cx);

    // The rule, two items, the quote, an item, the text: each a block.
    assert_eq!(block_count(&workspace, cx), 6);
    // An item opens by itself, which only an item of a list does.
    edit("two", Caret::End, &workspace, window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("- two"));
    // Return goes on with the list, and the file is the user's own: the
    // rule in it is the one they wrote.
    press("enter", window, cx);
    type_text("three", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "---\n\n- one\n- two\n- three\n\n> quote\n\n1. first\n\ntext\n"
    );
    press("escape", window, cx);
    assert_eq!(block_count(&workspace, cx), 7);

    // The preview lays the same blocks out: as with a rule of another kind
    // in its place, row for row.
    let rows = |name: &str, source: &str, cx: &mut TestAppContext| {
        let scratch = Scratch::new(name);
        let path = scratch.file("note.md", source);
        let (window, workspace) = open_workspace_in(ViewMode::Preview, cx);
        open(&path, &workspace, window, cx);
        cx.update(|cx| {
            let document = workspace.read(cx).active_document().read(cx);
            let rows = document.preview().read(cx).list_state().clone();
            assert_eq!(document.blocks().len(), rows.item_count());
            (0..rows.item_count())
                .map(|row| rows.bounds_for_item(row).expect("laid out").size.height)
                .collect::<Vec<_>>()
        })
    };
    let ruled = rows("rule-first-preview", RULED, cx);
    let starred = rows("rule-first-control", &RULED.replacen("---", "***", 1), cx);
    assert_eq!(
        ruled.len(),
        5,
        "the rule, a list, the quote, a list, the text"
    );
    assert_eq!(ruled, starred);
    // A list of two items is taller than its two lines run together.
    assert!(ruled[1] > ruled[4] * 1.5, "{ruled:?}");
}

#[gpui_kit::test]
fn a_press_above_the_open_block_is_on_the_blank_line_there(cx: &mut TestAppContext) {
    const SPACED: &str = "# Title\n\nfirst paragraph\n\n\n\nsecond\n";
    let (_scratch, window, workspace) = open_note("blank-above-open", SPACED, cx);
    let live = live(&workspace, cx);
    let room = blank_line_height(&workspace, cx);

    // The block under the two lines is the one open.
    edit("second", Caret::End, &workspace, window, cx);
    let open = cx
        .update(|cx| live.read(cx).row_bounds(2))
        .expect("the open block is laid out");
    click_at(
        point(open.left() + px(80.), open.top() + room * 1.5),
        window,
        cx,
    );

    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    assert_eq!(
        caret_offset(&workspace, cx),
        Some(SPACED.find("second").unwrap() - 1)
    );
    click_row(0, 20., &workspace, window, cx);
    assert_eq!(text(&workspace, cx), SPACED);
    assert!(!is_dirty(&workspace, cx));
}

#[gpui_kit::test]
fn stepping_down_out_of_the_last_block_changes_nothing_by_itself(cx: &mut TestAppContext) {
    const CODE: &str = "text\n\n```\ncode\n```\n";
    let (_scratch, window, workspace) = open_note("step-out", CODE, cx);

    edit("```", Caret::End, &workspace, window, cx);
    press("down", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    click_row(0, 20., &workspace, window, cx);

    assert_eq!(text(&workspace, cx), CODE);
    assert!(!is_dirty(&workspace, cx));
}

#[gpui_kit::test]
fn backspace_at_the_start_joins_the_block_above(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("join", NOTE, cx);
    edit("second", Caret::Start, &workspace, window, cx);

    press("backspace", window, cx);

    assert_eq!(text(&workspace, cx), "# Title\n\nfirst paragraphsecond\n");
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("first paragraphsecond")
    );
    // The caret is at the seam.
    type_text(" ", window, cx);
    assert_eq!(text(&workspace, cx), "# Title\n\nfirst paragraph second\n");
}

#[gpui_kit::test]
fn a_paragraph_started_and_left_empty_leaves_no_trace(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("empty", NOTE, cx);
    edit("first", Caret::Start, &workspace, window, cx);

    press("cmd-enter", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    assert_eq!(block_count(&workspace, cx), 3);

    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), NOTE);
    assert_eq!(block_count(&workspace, cx), 3);
}

#[gpui_kit::test]
fn undo_and_redo_follow_the_document_across_blocks(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("undo", NOTE, cx);
    edit("first", Caret::End, &workspace, window, cx);
    type_text(" one", window, cx);
    edit("second", Caret::End, &workspace, window, cx);
    type_text(" two", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph one\n\nsecond two\n"
    );

    dispatch(Undo, window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph one\n\nsecond\n"
    );
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("second"));

    // The step before was made in another block, which opens to show it.
    dispatch(Undo, window, cx);
    assert_eq!(text(&workspace, cx), NOTE);
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("first paragraph")
    );
    assert!(!is_dirty(&workspace, cx));

    dispatch(Redo, window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph one\n\nsecond\n"
    );
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("first paragraph one")
    );
}

#[gpui_kit::test]
fn format_commands_act_on_the_open_block(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("format", NOTE, cx);
    edit("first", Caret::Start, &workspace, window, cx);
    let live = live(&workspace, cx);
    cx.update(|cx| {
        let editor = live.read(cx).region_editor().unwrap().clone();
        editor.update(cx, |editor, cx| editor.set_selected_range(0..5, cx));
    });

    dispatch(Bold, window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\n**first** paragraph\n\nsecond\n"
    );

    dispatch(Heading2, window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\n## **first** paragraph\n\nsecond\n"
    );
    cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        assert_eq!(document.outline().len(), 2);
    });
}

#[gpui_kit::test]
fn an_empty_document_is_ready_to_type_into(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));

    type_text("# 新文档\n正文", window, cx);

    assert_eq!(text(&workspace, cx), "# 新文档\n\n正文");
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("正文"));
    assert_eq!(block_count(&workspace, cx), 1);
}

#[gpui_kit::test]
fn the_caret_survives_switching_to_the_source_and_back(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("switch", NOTE, cx);
    let offset = NOTE.find("paragraph").unwrap();
    edit("first", Caret::Document(offset), &workspace, window, cx);

    dispatch(ToggleSource, window, cx);
    assert_eq!(
        cx.update(|cx| workspace.read(cx).view_mode()),
        ViewMode::Editor
    );
    let caret = cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        document.editor().read(cx).cursor()
    });
    assert_eq!(caret, offset);
    // Typing goes to the source editor now.
    type_text("X", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst Xparagraph\n\nsecond\n"
    );

    dispatch(ToggleSource, window, cx);
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("first Xparagraph")
    );
    let caret = cx.update(|cx| workspace.read(cx).active_live().read(cx).caret_offset(cx));
    assert_eq!(caret, Some(offset + 1));
}

#[gpui_kit::test]
fn every_block_of_the_syntax_guide_is_a_row(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    dispatch(OpenSyntaxGuide, window, cx);

    let guide = text(&workspace, cx);
    // One row per block, and one per item of each list.
    let blocks = cx.update(|cx| workspace.read(cx).active_document().read(cx).blocks().len());
    let expected = block_count(&workspace, cx);
    assert!(blocks > 40);
    assert_eq!(expected, blocks + 7);

    // Opening and closing every kind of block leaves the text as it was.
    for needle in [
        "title: Markdown",
        "## 引用",
        "> [!NOTE]",
        "- [x]",
        "```rust",
        "$$",
        "[^1]:",
    ] {
        edit(needle, Caret::Start, &workspace, window, cx);
        assert!(
            open_source(&workspace, cx).is_some_and(|source| source.contains(needle)),
            "{needle}"
        );
        press("escape", window, cx);
        assert_eq!(text(&workspace, cx), guide, "{needle}");
    }
    // A table opens a cell at a time.
    edit("| 阶段", Caret::Start, &workspace, window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("阶段"));
    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), guide);
    assert_eq!(block_count(&workspace, cx), expected);
}

#[gpui_kit::test]
fn typing_after_scrolling_away_goes_to_the_caret(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    dispatch(OpenSyntaxGuide, window, cx);
    edit("这份文档覆盖", Caret::Start, &workspace, window, cx);
    let live = live(&workspace, cx);

    cx.update(|cx| live.update(cx, |live, cx| live.scroll_by(px(4000.), cx)));
    settle(window, cx);
    type_text("X", window, cx);
    type_text("Y", window, cx);

    assert!(text(&workspace, cx).contains("XY这份文档覆盖"));
    // The block came back into view.
    let (row, viewport) = cx.update(|cx| {
        let live = live.read(cx);
        (live.row_bounds(2), live.viewport_bounds())
    });
    let row = row.expect("the open block is laid out");
    assert!(row.top() >= viewport.top() && row.top() < viewport.bottom());
}

#[gpui_kit::test]
fn the_wheel_scrolls_the_page_over_the_open_block(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    dispatch(OpenSyntaxGuide, window, cx);
    edit("这份文档覆盖", Caret::Start, &workspace, window, cx);
    let live = live(&workspace, cx);
    let before = cx.update(|cx| live.read(cx).row_bounds(2)).unwrap();

    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::Scroll(gpui_kit::ScrollEvent {
                position: before.center(),
                delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-120.))),
                ..Default::default()
            }),
            cx,
        );
    })
    .unwrap();
    settle(window, cx);

    let after = cx.update(|cx| live.read(cx).row_bounds(2)).unwrap();
    assert_eq!(after.top(), before.top() - px(120.));
}

#[gpui_kit::test]
fn the_keyboard_opens_a_block_and_find_goes_to_the_source(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("keys", NOTE, cx);
    assert_eq!(open_source(&workspace, cx), None);

    press("down", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("# Title"));

    press("cmd-f", window, cx);
    assert_eq!(
        cx.update(|cx| workspace.read(cx).view_mode()),
        ViewMode::Editor
    );
    assert_eq!(text(&workspace, cx), NOTE);
}

#[gpui_kit::test]
fn the_outline_scrolls_the_live_view_to_a_heading(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    dispatch(OpenSyntaxGuide, window, cx);
    let heading = cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        document
            .outline()
            .iter()
            .find(|heading| heading.title == "表格")
            .cloned()
            .expect("the guide has the heading")
    });

    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.jump_to_line(heading.offset, heading.line, window, cx);
        });
    })
    .unwrap();
    settle(window, cx);

    let top = cx.update(|cx| workspace.read(cx).active_live().read(cx).top_offset());
    assert_eq!(top, heading.offset);
}

#[gpui_kit::test]
fn a_blank_line_is_as_high_as_a_line_of_text_in_both_renderings(cx: &mut TestAppContext) {
    use fasttext::settings::LineSpacing;

    // Four blank lines: three beyond the one between two paragraphs. They
    // used to be an empty paragraph each, a line and the gap under a
    // paragraph, and stood close to twice as high beside the source as in
    // it.
    const SPACED: &str = "above\n\n\n\n\nbelow\n";
    let (_scratch, window, workspace) = open_note("blank-high", SPACED, cx);
    let live = live(&workspace, cx);
    for (spacing, lines, gap) in [
        (LineSpacing::Regular, 1.7, 1.0),
        (LineSpacing::Compact, 1.5, 0.7),
        (LineSpacing::Loose, 1.9, 1.3),
    ] {
        cx.update(|cx| {
            workspace.update(cx, |workspace, cx| workspace.set_line_spacing(spacing, cx))
        });
        settle(window, cx);
        let (line, gap) = (px(16. * lines), px(16. * gap));
        assert_eq!(blank_line_height(&workspace, cx), line);

        // The live view leaves the room for them above the second
        // paragraph, in its row: its text is a paragraph, a gap and three
        // lines under where the first starts.
        let row = |row: usize, cx: &mut TestAppContext| {
            cx.update(|cx| live.read(cx).row_bounds(row))
                .expect("the row is laid out")
        };
        let in_live = row(1, cx).top() + line * 3. - row(0, cx).top();
        assert!(
            (in_live - (line * 4. + gap)).abs() <= px(1.),
            "{spacing:?}: {in_live:?}"
        );

        // The preview has a row for each, a line high, and the second
        // paragraph where the live view has it.
        dispatch(ShowPreview, window, cx);
        let list = cx.update(|cx| {
            let document = workspace.read(cx).active_document().read(cx);
            document.preview().read(cx).list_state().clone()
        });
        assert_eq!(list.item_count(), 5);
        let shown = |row: usize| list.bounds_for_item(row).expect("the row is laid out");
        for blank in 1..=3 {
            let height = shown(blank).size.height;
            assert!(
                (height - line).abs() <= px(0.5),
                "{spacing:?}: blank line {blank} is {height:?} high, a line is {line:?}"
            );
        }
        let in_preview = shown(4).top() - shown(0).top();
        assert!(
            (in_preview - in_live).abs() <= px(1.),
            "{spacing:?}: {in_preview:?} in the preview, {in_live:?} in the live view"
        );
        dispatch(ShowLive, window, cx);
    }
}

#[gpui_kit::test]
fn a_blank_line_between_blocks_takes_the_caret_and_nothing_moves(cx: &mut TestAppContext) {
    const SPACED: &str = "above\n\n\n\n\nbelow\n";
    let (_scratch, window, workspace) = open_note("blank-open", SPACED, cx);
    let live = live(&workspace, cx);
    let line = blank_line_height(&workspace, cx);
    // Where the text ends: the top of the space kept under it, the last
    // row there is.
    let end = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let live = live.read(cx);
            (0..)
                .map_while(|row| live.row_bounds(row))
                .last()
                .expect("the rows are laid out")
                .top()
        })
    };
    let shut = end(cx);

    // A press on the second of the three: the caret is on that line, in
    // an editor as high as the line was, and what is below stays.
    let below = cx
        .update(|cx| live.read(cx).row_bounds(1))
        .expect("the row is laid out");
    click_at(
        point(below.left() + px(20.), below.top() + line * 1.5),
        window,
        cx,
    );
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    assert_eq!(caret_offset(&workspace, cx), Some("above\n\n\n".len()));
    let open = end(cx);
    assert!(
        (open - shut).abs() <= px(1.),
        "the text below moved from {shut:?} to {open:?}"
    );

    // The caret taken elsewhere, it is a blank line as before, and
    // nothing has moved or changed. (Escape would give the line up.)
    click_row(0, 20., &workspace, window, cx);
    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), SPACED);
    assert!(!is_dirty(&workspace, cx));
    let left = end(cx);
    assert!(
        (left - shut).abs() <= px(1.),
        "{left:?} after, {shut:?} before"
    );

    // Something written there is a paragraph, with the gap of one under
    // it: that much further down is what follows, and no more.
    click_at(
        point(below.left() + px(20.), below.top() + line * 1.5),
        window,
        cx,
    );
    type_text("x", window, cx);
    let written = end(cx);
    let gap = px(16.);
    assert!(
        (written - shut - gap).abs() <= px(1.),
        "the text below is at {written:?}, was at {shut:?}"
    );
    click_row(0, 20., &workspace, window, cx);
    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), "above\n\n\nx\n\n\nbelow\n");
    let shown = end(cx);
    assert!(
        (shown - written).abs() <= px(1.),
        "{shown:?} rendered, {written:?} while written"
    );
}

#[gpui_kit::test]
fn text_set_closer_or_further_apart_stays_where_it_is_when_a_block_opens(cx: &mut TestAppContext) {
    use fasttext::settings::{BodyFont, LineSpacing};

    const TEXT: &str = "# Title\n\nfirst paragraph\n\nsecond paragraph\n\n\n\nthird\n";
    let (_scratch, window, workspace) = open_note("spacing", TEXT, cx);
    let live = live(&workspace, cx);
    let rows = |cx: &mut TestAppContext| -> Vec<Bounds<Pixels>> {
        (0..4)
            .map(|row| {
                cx.update(|cx| live.read(cx).row_bounds(row))
                    .expect("the row is laid out")
            })
            .collect()
    };
    // The rows as they read, and with the second paragraph open: what is
    // below it is where it was, and so it is as high open as shut.
    let measured = |cx: &mut TestAppContext| {
        press("escape", window, cx);
        let shut = rows(cx);
        edit("second", Caret::End, &workspace, window, cx);
        let open = rows(cx);
        for (shut, open) in shut.iter().zip(&open) {
            assert!(
                (shut.top() - open.top()).abs() <= px(1.)
                    && (shut.size.height - open.size.height).abs() <= px(1.),
                "{shut:?} became {open:?}"
            );
        }
        press("escape", window, cx);
        shut
    };
    let set_spacing = |spacing: LineSpacing, cx: &mut TestAppContext| {
        cx.update(|cx| {
            workspace.update(cx, |workspace, cx| workspace.set_line_spacing(spacing, cx))
        });
        settle(window, cx);
    };

    let regular = measured(cx);
    set_spacing(LineSpacing::Compact, cx);
    let compact = measured(cx);
    set_spacing(LineSpacing::Loose, cx);
    let loose = measured(cx);
    // A paragraph is a line and a gap, and both follow the setting; so
    // does the room a blank line left on purpose is given, above the last:
    // a line.
    for row in [1, 2, 3] {
        assert!(
            compact[row].size.height < regular[row].size.height,
            "row {row}"
        );
        assert!(
            regular[row].size.height < loose[row].size.height,
            "row {row}"
        );
    }
    let room = |rows: &[Bounds<Pixels>]| rows[3].size.height - rows[1].size.height;
    assert!(room(&compact) < room(&regular) && room(&regular) < room(&loose));
    assert_eq!(
        cx.update(|cx| live.read(cx).blank_line_height()),
        px(16. * 1.9)
    );

    // Set in another family, the text is measured again, and a block
    // still opens where it reads.
    set_spacing(LineSpacing::Regular, cx);
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.set_body_font(BodyFont::Serif, window, cx);
        });
    })
    .unwrap();
    settle(window, cx);
    let serif = measured(cx);
    assert_eq!(serif.len(), regular.len());
}

/// A long document is laid out where it is looked at: laying out every
/// row of it before showing the first took most of the time it took to
/// open. The rows out of sight count with an estimated height until they
/// are scrolled to, and are laid out then.
#[gpui_kit::test]
fn a_long_document_lays_out_only_the_rows_in_view(cx: &mut TestAppContext) {
    let long: String = (0..20)
        .map(|copy| format!("第 {copy} 份\n\n{}\n\n", fasttext::SYNTAX_GUIDE.trim_end()))
        .collect();
    let (_scratch, window, workspace) = open_note("long-rows", &long, cx);
    let live = live(&workspace, cx);
    let last = block_count(&workspace, cx) - 1;
    let laid_out = |row: usize, cx: &mut TestAppContext| {
        cx.update(|cx| live.read(cx).row_bounds(row).is_some())
    };
    assert!(laid_out(0, cx));
    assert!(
        !laid_out(last, cx),
        "the last of {last} rows was laid out too"
    );

    // The scrollbar goes by an estimate of how tall the rest is, near what
    // it turns out to be once every row has been scrolled past.
    let height = |cx: &mut TestAppContext| cx.update(|cx| live.read(cx).scroll_height());
    let estimated = height(cx);
    let pane = cx
        .update_window(window, |_, window, _| window.find("live-pane").bounds())
        .unwrap();
    let mut top = None;
    while top != Some(cx.update(|cx| live.read(cx).top_offset())) {
        top = Some(cx.update(|cx| live.read(cx).top_offset()));
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::Scroll(gpui_kit::ScrollEvent {
                    position: pane.center(),
                    delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-1500.))),
                    ..Default::default()
                }),
                cx,
            );
        })
        .unwrap();
        settle(window, cx);
    }
    let measured = height(cx);
    assert!(
        (estimated - measured).abs() < measured * 0.1,
        "estimated {estimated:?}, measured {measured:?}"
    );
    cx.update(|cx| live.update(cx, |live, cx| live.scroll_to_offset(0, cx)));
    settle(window, cx);

    // Scrolled to the end, the rows there are laid out, and the place is
    // where it was scrolled to.
    let end = long.rfind("第 19 份").unwrap();
    cx.update(|cx| live.update(cx, |live, cx| live.scroll_to_offset(end, cx)));
    settle(window, cx);
    assert!(laid_out(cx.update(|cx| live.read(cx).row_of(end)), cx));
    assert_eq!(cx.update(|cx| live.read(cx).top_offset()), end);
}

#[gpui_kit::test]
fn the_outline_of_a_long_document_makes_only_the_rows_in_view(cx: &mut TestAppContext) {
    // Four hundred headings, each with a paragraph under it.
    let long: String = (0..400)
        .map(|n| format!("## 第 {n} 节\n\n正文 {n}\n\n"))
        .collect();
    let (_scratch, window, workspace) = open_note("long-outline", &long, cx);
    if cx.update(|cx| workspace.read(cx).sidebar_tab()) != Some(SidebarTab::Outline) {
        dispatch(ShowOutline, window, cx);
        settle(window, cx);
    }
    let rows_made =
        |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).outline_rows_made());
    let headings = cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        document.outline().to_vec()
    });
    assert_eq!(headings.len(), 400);

    // All of them made into rows at once were laid out with every frame,
    // which is what made a long document slow with the outline showing.
    let made = rows_made(cx);
    assert_eq!(made.start, 0);
    assert!((5..100).contains(&made.len()), "{made:?} of 400 were made");

    // A row is where it is drawn: a press on one goes to its heading, and a
    // press further down to a heading further on.
    let pane = cx
        .update_window(window, |_, window, _| {
            window.find("sidebar-content").bounds()
        })
        .unwrap();
    let heading_pressed = |down: f32, cx: &mut TestAppContext| {
        click_at(point(pane.center().x, pane.top() + px(down)), window, cx);
        let top = cx.update(|cx| workspace.read(cx).active_live().read(cx).top_offset());
        headings
            .iter()
            .position(|heading| heading.offset == top)
            .expect("the view is at a heading")
    };
    let (upper, lower) = (heading_pressed(120., cx), heading_pressed(320., cx));
    assert!(upper > 0 && upper < lower, "{upper} and {lower}");
    assert!(made.contains(&lower), "{lower} is one of {made:?}");

    // Scrolled, it makes the rows that came into view instead.
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::Scroll(gpui_kit::ScrollEvent {
                position: pane.center(),
                delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-3000.))),
                ..Default::default()
            }),
            cx,
        );
    })
    .unwrap();
    settle(window, cx);
    let scrolled = rows_made(cx);
    assert!(scrolled.start > made.end, "{scrolled:?} after {made:?}");
    assert!(scrolled.len() < 100, "{scrolled:?}");
    let far = heading_pressed(320., cx);
    assert!(
        scrolled.contains(&far) && far > lower,
        "{far} of {scrolled:?}"
    );
}

#[gpui_kit::test]
fn a_paragraph_started_below_undoes_with_its_separator(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("below", NOTE, cx);
    edit("first", Caret::End, &workspace, window, cx);

    press("cmd-enter", window, cx);
    type_text("added", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\nadded\n\nsecond\n"
    );

    // One step takes back the paragraph and the blank line made for it.
    dispatch(Undo, window, cx);
    assert_eq!(text(&workspace, cx), NOTE);
    assert!(!is_dirty(&workspace, cx));
}

#[gpui_kit::test]
fn the_caret_at_the_end_of_a_block_stays_in_that_block(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("end", NOTE, cx);
    let end = NOTE.find("first paragraph").unwrap() + "first paragraph".len();

    edit("first", Caret::Document(end), &workspace, window, cx);
    dispatch(ToggleSource, window, cx);
    dispatch(ToggleSource, window, cx);

    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("first paragraph")
    );
    let caret = cx.update(|cx| workspace.read(cx).active_live().read(cx).caret_offset(cx));
    assert_eq!(caret, Some(end));
}

#[gpui_kit::test]
fn every_way_of_marking_the_open_block_leaves_the_page_and_the_caret_alone(
    cx: &mut TestAppContext,
) {
    use fasttext::settings::BlockStyle;

    let (_scratch, window, workspace) = open_note("block-styles", NOTE, cx);
    let live = live(&workspace, cx);
    edit("first", Caret::End, &workspace, window, cx);
    let rows = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let live = live.read(cx);
            (0..3).map(|row| live.row_bounds(row)).collect::<Vec<_>>()
        })
    };
    // Where everything is under the style the app starts with.
    let expected = rows(cx);
    assert!(expected.iter().all(Option::is_some));

    let mut written = String::from("first paragraph");
    for style in [
        BlockStyle::Starry,
        BlockStyle::Plain,
        BlockStyle::Off,
        BlockStyle::Rainbow,
    ] {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.set_block_style(style, window, cx);
            });
        })
        .unwrap();
        settle(window, cx);

        let (shown, has_panel) = cx.update(|cx| {
            let live = live.read(cx);
            (live.region_style(), live.region_has_panel())
        });
        assert_eq!(shown, style);
        // Switched off, there is no panel; the block is open all the same.
        assert_eq!(has_panel, style != BlockStyle::Off);
        // The panel takes no room, whatever it is made of or whether it is
        // there, so nothing on the page has moved.
        assert_eq!(rows(cx), expected, "{style:?}");

        // The caret is still in the block, and what is typed goes there.
        type_text("。", window, cx);
        written.push('。');
        assert_eq!(
            open_source(&workspace, cx).as_deref(),
            Some(written.as_str()),
            "{style:?}"
        );
    }
}

/// The top of the row showing `needle`, as last laid out.
fn top_of(
    needle: &str,
    workspace: &Entity<Workspace>,
    cx: &mut TestAppContext,
) -> (usize, gpui_kit::Pixels) {
    let offset = text(workspace, cx).find(needle).expect("the text is there");
    let live = live(workspace, cx);
    cx.update(|cx| {
        let live = live.read(cx);
        let row = live.row_of(offset);
        let bounds = live.row_bounds(row).expect("the row is laid out");
        (row, bounds.top())
    })
}

#[gpui_kit::test]
fn a_click_does_not_move_what_was_clicked(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    dispatch(OpenSyntaxGuide, window, cx);
    let live = live(&workspace, cx);

    // A block is open, and the view has scrolled on past it.
    edit("这份文档覆盖", Caret::Start, &workspace, window, cx);
    cx.update(|cx| live.update(cx, |live, cx| live.scroll_by(px(420.), cx)));
    settle(window, cx);

    for needle in ["一篇好文章", "## 引用", "> 外层引用"] {
        let (row, before) = top_of(needle, &workspace, cx);
        click_row(row, 300., &workspace, window, cx);
        assert!(
            open_source(&workspace, cx).is_some_and(|source| source.contains(needle)),
            "{needle} is open"
        );
        let (_, after) = top_of(needle, &workspace, cx);
        assert!(
            (after - before).abs() < px(2.),
            "{needle} moved from {before:?} to {after:?}"
        );
    }
}

#[gpui_kit::test]
fn closing_a_block_of_another_height_does_not_move_the_one_clicked(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    dispatch(OpenSyntaxGuide, window, cx);
    let live = live(&workspace, cx);

    // Source and rendering differ most in height for tables, code and
    // images. Each is opened, then a block below it is pressed.
    for (tall, below) in [
        ("| 阶段", "## 图片"),
        ("```rust", "```python"),
        ("![相对路径图片]", "## 数学公式"),
    ] {
        press("escape", window, cx);
        let offset = text(&workspace, cx).find(tall).unwrap();
        cx.update(|cx| live.update(cx, |live, cx| live.scroll_to_offset(offset, cx)));
        settle(window, cx);
        let (row, _) = top_of(tall, &workspace, cx);
        if tall.starts_with("![") {
            // A press picks a picture up; its source is opened by two.
            click_row(row, 300., &workspace, window, cx);
            assert!(cx.update(|cx| live.read(cx).selected_picture()).is_some());
            press("enter", window, cx);
        } else {
            click_row(row, 300., &workspace, window, cx);
        }
        let in_table = cx.update(|cx| live.read(cx).in_table());
        assert!(
            in_table || open_source(&workspace, cx).is_some_and(|source| source.contains(tall)),
            "{tall} is open"
        );

        let (row, before) = top_of(below, &workspace, cx);
        let bounds = cx.update(|cx| live.read(cx).row_bounds(row)).unwrap();
        let viewport = cx.update(|cx| live.read(cx).viewport_bounds());
        assert!(
            before < viewport.bottom() - px(20.),
            "{below} is in view at {before:?}"
        );
        let position = point(bounds.left() + px(300.), bounds.top() + px(8.));
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
        })
        .unwrap();

        // The very next frame already shows it where it was.
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        let (_, first_frame) = top_of(below, &workspace, cx);
        assert!(
            (first_frame - before).abs() < px(2.),
            "{below} moved from {before:?} to {first_frame:?} in the first frame"
        );

        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                }),
                cx,
            );
        })
        .unwrap();
        settle(window, cx);
        let (_, after) = top_of(below, &workspace, cx);
        assert!(
            (after - before).abs() < px(2.),
            "{below} moved from {before:?} to {after:?}"
        );
        assert!(open_source(&workspace, cx).is_some_and(|source| source.contains(below)));
    }
}

#[gpui_kit::test]
fn a_command_click_is_left_to_links(cx: &mut TestAppContext) {
    let note = "see [the site](https://example.com) for more\n";
    let (_scratch, window, workspace) = open_note("links", note, cx);
    let live = live(&workspace, cx);
    let bounds = cx.update(|cx| live.read(cx).row_bounds(0)).unwrap();
    let position = point(bounds.left() + px(300.), bounds.center().y);
    let command = Modifiers {
        platform: true,
        ..Default::default()
    };

    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: command,
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
    })
    .unwrap();
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: command,
                click_count: 1,
            }),
            cx,
        );
    })
    .unwrap();
    settle(window, cx);

    // The block stays rendered; a plain click opens it.
    assert_eq!(open_source(&workspace, cx), None);
    click_row(0, 300., &workspace, window, cx);
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some(note.trim_end())
    );
}

// Tables

const TABLE: &str =
    "intro\n\n| 名称 | 数量 |\n| ---- | ---: |\n| 苹果 |    3 |\n| 梨   |   12 |\n\noutro\n";
/// The row of the list the table of [`TABLE`] is in.
const TABLE_ROW: usize = 1;

fn table_cell(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> Option<(usize, usize)> {
    let live = live(workspace, cx);
    cx.update(|cx| live.read(cx).table_cell())
}

fn cell_bounds(
    row: usize,
    cell: (usize, usize),
    workspace: &Entity<Workspace>,
    cx: &mut TestAppContext,
) -> Bounds<Pixels> {
    let live = live(workspace, cx);
    cx.update(|cx| live.read(cx).cell_bounds(row, cell))
        .expect("the cell is laid out")
}

/// Opens a cell of the table of [`TABLE`] with all of its text selected.
fn edit_cell(
    cell: (usize, usize),
    workspace: &Entity<Workspace>,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
) {
    let caret = Caret::Cell {
        row: cell.0,
        column: cell.1,
        at: CellCaret::All,
    };
    edit("| 名称", caret, workspace, window, cx);
}

#[gpui_kit::test]
fn a_click_on_a_table_opens_the_cell_under_the_pointer(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("table-click", TABLE, cx);
    let live = live(&workspace, cx);
    let row_before = cx.update(|cx| live.read(cx).row_bounds(TABLE_ROW)).unwrap();
    let cells_before: Vec<_> = [(0, 0), (1, 0), (2, 1)]
        .into_iter()
        .map(|cell| cell_bounds(TABLE_ROW, cell, &workspace, cx))
        .collect();

    click_at(cells_before[1].center(), window, cx);

    assert_eq!(table_cell(&workspace, cx), Some((1, 0)));
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("苹果"));
    // Looking at a cell changes nothing in the file.
    assert_eq!(text(&workspace, cx), TABLE);
    assert!(!is_dirty(&workspace, cx));

    // The table stays a table, where it was and as large as it was.
    let row_after = cx.update(|cx| live.read(cx).row_bounds(TABLE_ROW)).unwrap();
    assert_eq!(row_after, row_before);
    for (cell, before) in [(0, 0), (1, 0), (2, 1)].into_iter().zip(&cells_before) {
        let after = cell_bounds(TABLE_ROW, cell, &workspace, cx);
        assert!(
            (after.origin.x - before.origin.x).abs() < px(1.)
                && (after.origin.y - before.origin.y).abs() < px(1.)
                && (after.size.width - before.size.width).abs() < px(1.)
                && (after.size.height - before.size.height).abs() < px(1.),
            "cell {cell:?} moved from {before:?} to {after:?}"
        );
    }

    // Another cell of the open table opens the same way, with the caret
    // under the pointer rather than at the start.
    let target = cell_bounds(TABLE_ROW, (2, 1), &workspace, cx);
    click_at(
        point(target.right() - px(14.), target.center().y),
        window,
        cx,
    );
    assert_eq!(table_cell(&workspace, cx), Some((2, 1)));
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("12"));
    let cursor = cx.update(|cx| live.read(cx).region_editor().unwrap().read(cx).cursor());
    assert!(cursor > 0, "the caret is at {cursor}");

    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), TABLE);
    assert!(!is_dirty(&workspace, cx));
}

#[gpui_kit::test]
fn blank_lines_above_a_table_show_and_take_the_caret(cx: &mut TestAppContext) {
    const SPACED: &str = "intro\n\n\n\n| 名称 | 数量 |\n| ---- | ---: |\n| 苹果 |    3 |\n| 梨   |   12 |\n\noutro\n";
    let (_scratch, window, workspace) = open_note("table-blank", SPACED, cx);
    let live = live(&workspace, cx);
    let room = blank_line_height(&workspace, cx);
    let row = |cx: &mut TestAppContext| {
        cx.update(|cx| live.read(cx).row_bounds(TABLE_ROW))
            .expect("the table is laid out")
    };

    // The two lines have their room above the table, inside its row.
    let header = cell_bounds(TABLE_ROW, (0, 0), &workspace, cx);
    assert!(header.top() >= row(cx).top() + room * 2.);

    // A press on the first puts the caret on that line, not into a cell.
    click_at(
        point(header.left() + px(20.), row(cx).top() + room * 0.5),
        window,
        cx,
    );
    assert_eq!(table_cell(&workspace, cx), None);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    assert_eq!(caret_offset(&workspace, cx), Some("intro\n\n".len()));
    click_row(0, 20., &workspace, window, cx);
    assert_eq!(text(&workspace, cx), SPACED);
    assert!(!is_dirty(&workspace, cx));
    press("escape", window, cx);

    // A cell opens where it was drawn: the room stays above the table.
    click_at(header.center(), window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((0, 0)));
    let open = cell_bounds(TABLE_ROW, (0, 0), &workspace, cx);
    assert!(
        (open.top() - header.top()).abs() < px(1.),
        "the cell moved from {header:?} to {open:?}"
    );

    // With a cell open, a press on the second line is still on that line.
    // (At the edge of the column: over its middle stands the handle of the
    // column, a line high itself, and a press there is on the handle.)
    click_at(
        point(header.left() + px(2.), row(cx).top() + room * 1.5),
        window,
        cx,
    );
    assert_eq!(table_cell(&workspace, cx), None);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    type_text("x", window, cx);
    click_row(0, 20., &workspace, window, cx);
    assert_eq!(
        text(&workspace, cx),
        "intro\n\n\nx\n\n| 名称 | 数量 |\n| ---- | ---: |\n| 苹果 |    3 |\n| 梨   |   12 |\n\noutro\n"
    );
}

#[gpui_kit::test]
fn typing_in_a_cell_changes_that_cell_and_leaving_lines_the_table_up(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("table-type", TABLE, cx);
    edit_cell((2, 0), &workspace, window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("梨"));

    type_text("西瓜和 a|b", window, cx);

    // Only the cell was rewritten, and the pipe does not end it.
    assert_eq!(
        text(&workspace, cx),
        TABLE.replace("| 梨   |", "| 西瓜和 a\\|b   |")
    );
    assert_eq!(table_cell(&workspace, cx), Some((2, 0)));

    press("escape", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "intro\n\n| 名称        | 数量 |\n| ----------- | ---: |\n| 苹果        |    3 |\n| 西瓜和 a\\|b |   12 |\n\noutro\n"
    );

    // One step back is the table as it was.
    dispatch(Undo, window, cx);
    assert_eq!(text(&workspace, cx), TABLE);
    assert_eq!(table_cell(&workspace, cx), Some((2, 0)));
}

#[gpui_kit::test]
fn tab_and_enter_move_between_cells_and_add_rows(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("table-keys", TABLE, cx);
    edit_cell((1, 1), &workspace, window, cx);

    press("tab", window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((2, 0)));
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("梨"));
    press("shift-tab", window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((1, 1)));
    // Moving about changes nothing.
    assert_eq!(text(&workspace, cx), TABLE);

    // The cell Tab lands on is selected, so typing replaces it.
    press("tab", window, cx);
    type_text("桃", window, cx);
    press("tab", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("12"));

    // Past the last cell, a row is added.
    press("tab", window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((3, 0)));
    type_text("杏", window, cx);
    press("enter", window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((4, 0)));
    press("shift-enter", window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((3, 0)));
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("杏"));

    press("escape", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "intro\n\n| 名称 | 数量 |\n| ---- | ---: |\n| 苹果 |    3 |\n| 桃   |   12 |\n| 杏   |      |\n|      |      |\n\noutro\n"
    );
}

#[gpui_kit::test]
fn arrow_keys_cross_a_table_cell_by_cell(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("table-arrows", TABLE, cx);
    edit("intro", Caret::End, &workspace, window, cx);

    // Down into the table, through its rows, and out below it.
    press("down", window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((0, 0)));
    press("down", window, cx);
    press("down", window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((2, 0)));
    press("down", window, cx);
    assert_eq!(table_cell(&workspace, cx), None);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("outro"));

    // Back up into the last cell, and left through the cells before it.
    press("up", window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((2, 1)));
    press("left", window, cx);
    press("left", window, cx);
    press("left", window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((2, 0)));
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("梨"));

    // Backspace at the start of a cell stays in the cell.
    press("left", window, cx);
    press("backspace", window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((2, 0)));
    assert_eq!(text(&workspace, cx), TABLE);
}

#[gpui_kit::test]
fn table_commands_change_rows_columns_and_alignment(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("table-commands", TABLE, cx);
    edit_cell((1, 0), &workspace, window, cx);

    // The commands of the Format menu, which the menus on the table's
    // handles run as well.
    dispatch(InsertRowBelow, window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((2, 0)));
    type_text("桃", window, cx);
    dispatch(InsertColumnRight, window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((2, 1)));
    type_text("甜", window, cx);
    dispatch(AlignColumnCenter, window, cx);
    assert_eq!(
        text(&workspace, cx),
        "intro\n\n| 名称 |     | 数量 |\n| ---- | :-: | ---: |\n| 苹果 |     |    3 |\n| 桃   | 甜  |      |\n| 梨   |     |   12 |\n\noutro\n"
    );
    // The caret stays in the cell it was in.
    assert_eq!(table_cell(&workspace, cx), Some((2, 1)));
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("甜"));

    dispatch(DeleteColumn, window, cx);
    dispatch(DeleteRow, window, cx);
    assert_eq!(text(&workspace, cx), TABLE);

    // Each command is a step of its own to take back.
    dispatch(Undo, window, cx);
    assert!(text(&workspace, cx).contains("| 桃   |"));
    dispatch(Redo, window, cx);
    assert_eq!(text(&workspace, cx), TABLE);

    // Commands for blocks have no place in a cell.
    edit_cell((1, 0), &workspace, window, cx);
    dispatch(Heading1, window, cx);
    dispatch(CodeBlock, window, cx);
    assert_eq!(text(&workspace, cx), TABLE);

    // Removing the last of its rows removes the table.
    dispatch(DeleteRow, window, cx);
    dispatch(DeleteRow, window, cx);
    dispatch(DeleteRow, window, cx);
    assert_eq!(text(&workspace, cx), "intro\n\noutro\n");
    assert_eq!(open_source(&workspace, cx), None);
}

#[gpui_kit::test]
fn the_table_command_starts_a_table_with_its_first_cell_selected(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("table-insert", NOTE, cx);
    edit("first paragraph", Caret::Start, &workspace, window, cx);

    dispatch(Table, window, cx);

    assert_eq!(table_cell(&workspace, cx), Some((0, 0)));
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("列 1"));
    type_text("名称", window, cx);
    press("escape", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "# Title\n\nfirst paragraph\n\n| 名称 | 列 2 | 列 3 |\n| ---- | ---- | ---- |\n|      |      |      |\n|      |      |      |\n\nsecond\n"
    );
}

#[gpui_kit::test]
fn looking_through_a_table_leaves_its_source_alone(cx: &mut TestAppContext) {
    // Written by hand: no pipes at the edges, uneven spacing, a row short
    // of a cell and an escaped pipe.
    let source = "a | b\n:-: | --:\n1\nx \\| y |   z\n";
    let (_scratch, window, workspace) = open_note("table-loose", source, cx);
    edit("a | b", Caret::Start, &workspace, window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((0, 0)));

    for _ in 0..4 {
        press("tab", window, cx);
    }
    assert_eq!(table_cell(&workspace, cx), Some((2, 0)));
    // The pipe reads as a pipe while it is edited.
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("x | y"));
    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), source);
    assert!(!is_dirty(&workspace, cx));

    // Once a cell changes, the table is written out in full.
    edit("a | b", Caret::Start, &workspace, window, cx);
    for _ in 0..3 {
        press("tab", window, cx);
    }
    type_text("2", window, cx);
    press("escape", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "|   a    |   b |\n| :----: | --: |\n|   1    |   2 |\n| x \\| y |   z |\n"
    );
}

#[gpui_kit::test]
fn format_commands_act_on_the_open_cell(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("table-format", TABLE, cx);
    edit_cell((1, 0), &workspace, window, cx);

    dispatch(Bold, window, cx);

    assert_eq!(open_source(&workspace, cx).as_deref(), Some("**苹果**"));
    assert_eq!(table_cell(&workspace, cx), Some((1, 0)));
    press("escape", window, cx);
    assert!(text(&workspace, cx).contains("| **苹果** |    3 |"));
}

#[gpui_kit::test]
fn a_long_table_keeps_its_place_and_follows_the_caret(cx: &mut TestAppContext) {
    let mut source = String::from("| 序号 | 内容 |\n| ---- | ---- |\n");
    for row in 1..=60 {
        source.push_str(&format!("| {row:<4} | 第 {row} 行 |\n"));
    }
    let (_scratch, window, workspace) = open_note("table-long", &source, cx);
    let live = live(&workspace, cx);
    cx.update(|cx| live.update(cx, |live, cx| live.scroll_by(px(900.), cx)));
    settle(window, cx);

    // A cell in view is pressed while the top of the table is far above.
    let viewport = cx.update(|cx| live.read(cx).viewport_bounds());
    let cell = (30, 1);
    let before = cell_bounds(0, cell, &workspace, cx);
    assert!(viewport.contains(&before.center()), "{before:?} is in view");
    click_at(before.center(), window, cx);
    assert_eq!(table_cell(&workspace, cx), Some(cell));
    let after = cell_bounds(0, cell, &workspace, cx);
    assert!(
        (after.top() - before.top()).abs() < px(1.),
        "the cell moved from {before:?} to {after:?}"
    );

    // Stepping down row by row, the view follows the caret, and no more.
    for _ in 0..25 {
        press("enter", window, cx);
    }
    assert_eq!(table_cell(&workspace, cx), Some((55, 1)));
    let open = cell_bounds(0, (55, 1), &workspace, cx);
    assert!(
        open.top() >= viewport.top() && open.bottom() <= viewport.bottom(),
        "{open:?} is in view of {viewport:?}"
    );
    // The table was only looked at.
    assert_eq!(text(&workspace, cx), source);
}

#[gpui_kit::test]
fn a_cell_pressed_where_the_table_bar_comes_up_stays_in_view(cx: &mut TestAppContext) {
    let mut source = String::from("| 序号 | 内容 |\n| ---- | ---- |\n");
    for row in 1..=60 {
        source.push_str(&format!("| {row:<4} | 第 {row} 行 |\n"));
    }
    let (_scratch, window, workspace) = open_note("table-bar", &source, cx);
    let live = live(&workspace, cx);
    let viewport = cx.update(|cx| live.read(cx).viewport_bounds());

    // The lowest cell whose middle is still in view: the bar of table
    // commands is about to cover it.
    let (cell, before) = (0..60)
        .map(|row| ((row, 1), cell_bounds(0, (row, 1), &workspace, cx)))
        .take_while(|(_, bounds)| bounds.center().y < viewport.bottom() - px(2.))
        .last()
        .unwrap();
    click_at(before.center(), window, cx);

    assert_eq!(table_cell(&workspace, cx), Some(cell));
    let viewport = cx.update(|cx| live.read(cx).viewport_bounds());
    let after = cell_bounds(0, cell, &workspace, cx);
    assert!(
        after.top() >= viewport.top() && after.bottom() <= viewport.bottom(),
        "{after:?} is in view of {viewport:?}"
    );
    // It moved no further than it had to.
    assert!(
        before.top() - after.top() < px(80.),
        "{before:?} to {after:?}"
    );
}

#[gpui_kit::test]
fn the_open_cell_shows_its_source_on_one_line(cx: &mut TestAppContext) {
    // Source that an editor highlighting Markdown would set in bold and
    // italics, wider than the plain text that sizes the cell.
    let source = "| a | b |\n| - | - |\n| **Bold words that run on** and *some in italics* | x |\n";
    let (_scratch, window, workspace) = open_note("table-wide-cell", source, cx);
    let live = live(&workspace, cx);
    // Rendered, the row is as tall as the one above it.
    let header = cell_bounds(0, (0, 0), &workspace, cx).size.height;
    let rendered = cell_bounds(0, (1, 0), &workspace, cx).size.height;
    assert!((rendered - header).abs() <= px(1.), "{rendered:?}");
    edit(
        "**Bold",
        Caret::Document(source.find("**Bold").unwrap()),
        &workspace,
        window,
        cx,
    );
    assert_eq!(table_cell(&workspace, cx), Some((1, 0)));

    let rows = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let editor = live.read(cx).region_editor().unwrap().read(cx);
            editor.display_map().wrap_row_count()
        })
    };
    assert_eq!(rows(cx), 1);

    // It stays on one line while it grows: the column grows with it.
    let before = cell_bounds(0, (1, 0), &workspace, cx);
    type_text("more **bold** ", window, cx);
    assert_eq!(rows(cx), 1);
    let after = cell_bounds(0, (1, 0), &workspace, cx);
    assert_eq!(after.size.height, before.size.height);
    assert!(after.size.width > before.size.width);
}

#[gpui_kit::test]
fn cells_of_a_table_that_fits_the_page_take_one_line_at_any_size(cx: &mut TestAppContext) {
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    dispatch(OpenSyntaxGuide, window, cx);
    let live = live(&workspace, cx);
    let offset = text(&workspace, cx).find("| 阶段").unwrap();

    // Sizes at which widths do not fall on whole pixels.
    for _ in 0..4 {
        press("escape", window, cx);
        cx.update(|cx| live.update(cx, |live, cx| live.scroll_to_offset(offset, cx)));
        settle(window, cx);
        let row = cx.update(|cx| live.read(cx).row_of(offset));
        let cells = [(0, 0), (1, 1), (2, 1), (3, 1), (3, 2)];
        let heights: Vec<_> = cells
            .iter()
            .map(|cell| cell_bounds(row, *cell, &workspace, cx).size.height)
            .collect();
        // All but the last row carry the line under them.
        assert!(
            heights
                .iter()
                .all(|height| (*height - heights[0]).abs() <= px(1.)),
            "rows differ in height: {heights:?}"
        );

        // Opening each cell keeps it on its line, source and all.
        for cell in cells {
            let caret = Caret::Cell {
                row: cell.0,
                column: cell.1,
                at: CellCaret::End,
            };
            edit("| 阶段", caret, &workspace, window, cx);
            let row = cx.update(|cx| live.read(cx).row_of(offset));
            let open = cell_bounds(row, cell, &workspace, cx).size.height;
            assert!((open - heights[0]).abs() <= px(1.), "cell {cell:?} open");
        }
        dispatch(ZoomIn, window, cx);
    }
}

#[gpui_kit::test]
fn the_caret_in_a_cell_survives_switching_to_the_source_and_back(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("table-switch", TABLE, cx);
    let offset = TABLE.find("12").unwrap() + 1;
    edit("| 名称", Caret::Document(offset), &workspace, window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((2, 1)));
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("12"));

    dispatch(ToggleSource, window, cx);
    let caret = cx.update(|cx| {
        let document = workspace.read(cx).active_document().read(cx);
        document.editor().read(cx).cursor()
    });
    assert_eq!(caret, offset);
    // Nothing was typed in the cell, so the table is as it was.
    assert_eq!(text(&workspace, cx), TABLE);

    dispatch(ToggleSource, window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((2, 1)));
    let live = live(&workspace, cx);
    let cursor = cx.update(|cx| live.read(cx).region_editor().unwrap().read(cx).cursor());
    assert_eq!(cursor, 1);
}

/// Where the controls of the table in [`TABLE_ROW`] are, going by where
/// its cells were drawn: the strips along its bottom and right edge, the
/// handles beside the row and above the column of `cell`, and the items of
/// the menus those open.
struct TableControls {
    add_row: Point<Pixels>,
    add_column: Point<Pixels>,
    row_handle: Point<Pixels>,
    /// In the row's menu: insert above, remove, insert below.
    row: [Point<Pixels>; 3],
    column_handle: Point<Pixels>,
    /// In the column's menu: insert left, remove, insert right.
    column: [Point<Pixels>; 3],
    /// In the column's menu: align left, center, right.
    align: [Point<Pixels>; 3],
}

fn table_controls(
    cell: (usize, usize),
    size: (usize, usize),
    workspace: &Entity<Workspace>,
    cx: &mut TestAppContext,
) -> TableControls {
    let first = cell_bounds(TABLE_ROW, (0, 0), workspace, cx);
    let last = cell_bounds(TABLE_ROW, (size.0 - 1, size.1 - 1), workspace, cx);
    let at = cell_bounds(TABLE_ROW, cell, workspace, cx);
    let (left, top) = (first.left(), first.top());
    let (right, bottom) = (last.right(), last.bottom());
    // A handle is 18px across and stands 4px off the table. Its menu opens
    // 4px under it, from its left edge: 172px wide, with 4px around items
    // 28px high, and another 4px above the one that removes.
    let handle = px(18.);
    let row_handle = point(left - px(4.) - handle / 2., at.center().y);
    let column_handle = point(at.center().x, top - px(4.) - handle / 2.);
    let item = |handle_at: Point<Pixels>, nth: f32, apart: bool| {
        let menu = point(
            handle_at.x - handle / 2.,
            handle_at.y + handle / 2. + px(4.),
        );
        let apart = if apart { px(4.) } else { px(0.) };
        point(
            menu.x + px(60.),
            menu.y + px(4.) + px(28.) * nth + px(14.) + apart,
        )
    };
    // The three that align a column are 24px each, 2px apart, at the right
    // end of the menu's third line.
    let align = |nth: f32| {
        let line = item(column_handle, 2., false);
        let menu_right = column_handle.x - handle / 2. + px(172.);
        point(
            menu_right - px(4.) - px(8.) - px(12.) - px(26.) * (2. - nth),
            line.y,
        )
    };
    TableControls {
        add_row: point((left + right) / 2., bottom + px(9.)),
        add_column: point(right + px(11.), (top + bottom) / 2.),
        row_handle,
        row: [
            item(row_handle, 0., false),
            item(row_handle, 2., true),
            item(row_handle, 1., false),
        ],
        column_handle,
        column: [
            item(column_handle, 0., false),
            item(column_handle, 3., true),
            item(column_handle, 1., false),
        ],
        align: [align(0.), align(1.), align(2.)],
    }
}

#[gpui_kit::test]
fn the_controls_on_a_table_add_and_remove_rows_and_columns(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("table-controls", TABLE, cx);
    let hover = |position: Point<Pixels>, cx: &mut TestAppContext| {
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
        .unwrap();
        settle(window, cx);
    };

    // On a table that is only shown, the strips that add a row and a
    // column come up with the pointer. Without it, a press where the strip
    // would be opens the nearest cell, as anywhere beside the table.
    let controls = table_controls((0, 0), (3, 2), &workspace, cx);
    hover(controls.add_row, cx);
    click_at(controls.add_row, window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((3, 0)));
    type_text("桃", window, cx);

    let controls = table_controls((3, 0), (4, 2), &workspace, cx);
    click_at(controls.add_column, window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((3, 2)));
    type_text("甜", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "intro\n\n| 名称 | 数量 |     |\n| ---- | ---: | --- |\n| 苹果 |    3 |     |\n| 梨   |   12 |     |\n| 桃   |      | 甜    |\n\noutro\n"
    );

    // Beside the open cell's row is its handle, whose menu inserts above,
    // removes, and inserts below. A command puts the menu away again.
    let live = live(&workspace, cx);
    let menu = |cx: &mut TestAppContext| cx.update(|cx| live.read(cx).table_menu_open());
    let press = |control: fn(&TableControls) -> (Point<Pixels>, Point<Pixels>),
                 cell: (usize, usize),
                 size: (usize, usize),
                 cx: &mut TestAppContext| {
        let controls = table_controls(cell, size, &workspace, cx);
        let (handle, item) = control(&controls);
        assert_eq!(menu(cx), None);
        click_at(handle, window, cx);
        assert!(menu(cx).is_some());
        click_at(item, window, cx);
        assert_eq!(menu(cx), None);
    };
    press(
        |controls| (controls.row_handle, controls.row[0]),
        (3, 2),
        (4, 3),
        cx,
    );
    assert_eq!(table_cell(&workspace, cx), Some((3, 2)));
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    press(
        |controls| (controls.row_handle, controls.row[1]),
        (3, 2),
        (5, 3),
        cx,
    );
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("甜"));
    press(
        |controls| (controls.row_handle, controls.row[2]),
        (3, 2),
        (4, 3),
        cx,
    );
    assert_eq!(table_cell(&workspace, cx), Some((4, 2)));
    press(
        |controls| (controls.row_handle, controls.row[1]),
        (4, 2),
        (5, 3),
        cx,
    );
    assert_eq!(table_cell(&workspace, cx), Some((3, 2)));

    // Above its column: insert left, remove, insert right.
    press(
        |controls| (controls.column_handle, controls.column[0]),
        (3, 2),
        (4, 3),
        cx,
    );
    assert_eq!(table_cell(&workspace, cx), Some((3, 2)));
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));
    press(
        |controls| (controls.column_handle, controls.column[1]),
        (3, 2),
        (4, 4),
        cx,
    );
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("甜"));
    press(
        |controls| (controls.column_handle, controls.column[2]),
        (3, 2),
        (4, 3),
        cx,
    );
    assert_eq!(table_cell(&workspace, cx), Some((3, 3)));
    press(
        |controls| (controls.column_handle, controls.column[1]),
        (3, 3),
        (4, 4),
        cx,
    );
    assert_eq!(table_cell(&workspace, cx), Some((3, 2)));
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("甜"));

    // What was added goes the same way.
    press(
        |controls| (controls.column_handle, controls.column[1]),
        (3, 2),
        (4, 3),
        cx,
    );
    press(
        |controls| (controls.row_handle, controls.row[1]),
        (3, 1),
        (4, 2),
        cx,
    );
    assert_eq!(text(&workspace, cx), TABLE);
    // The paragraphs around the table were never opened by a press meant
    // for a control.
    assert!(table_cell(&workspace, cx).is_some());
}

#[gpui_kit::test]
fn a_handle_on_a_table_opens_a_menu_that_is_put_away_without_closing_the_cell(
    cx: &mut TestAppContext,
) {
    use fasttext::live::TableMenu;

    let (_scratch, window, workspace) = open_note("table-menu", TABLE, cx);
    edit_cell((1, 0), &workspace, window, cx);
    let live = live(&workspace, cx);
    let menu = |cx: &mut TestAppContext| cx.update(|cx| live.read(cx).table_menu_open());
    let controls = |cell, cx: &mut TestAppContext| table_controls(cell, (3, 2), &workspace, cx);
    assert_eq!(menu(cx), None);

    // The handle opens its menu and, pressed again, puts it away.
    click_at(controls((1, 0), cx).row_handle, window, cx);
    assert_eq!(menu(cx), Some(TableMenu::Row));
    click_at(controls((1, 0), cx).row_handle, window, cx);
    assert_eq!(menu(cx), None);

    // One menu at a time: the other handle's takes its place.
    click_at(controls((1, 0), cx).row_handle, window, cx);
    click_at(controls((1, 0), cx).column_handle, window, cx);
    assert_eq!(menu(cx), Some(TableMenu::Column));

    // Escape puts the menu away and leaves the cell open; only the next
    // one closes the cell.
    press("escape", window, cx);
    assert_eq!(menu(cx), None);
    assert_eq!(table_cell(&workspace, cx), Some((1, 0)));
    // The caret never left the cell, nor did its selection: what is typed
    // takes the place of the text the cell was opened with.
    type_text("大", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("大"));

    // A press elsewhere puts it away too, and does what it would have:
    // here it opens the cell that was pressed. The menu lies over most of
    // this small table, so the press is at the cell's left end, clear of it.
    click_at(controls((1, 0), cx).column_handle, window, cx);
    assert_eq!(menu(cx), Some(TableMenu::Column));
    let other = cell_bounds(TABLE_ROW, (2, 0), &workspace, cx);
    click_at(point(other.left() + px(4.), other.center().y), window, cx);
    assert_eq!(menu(cx), None);
    assert_eq!(table_cell(&workspace, cx), Some((2, 0)));

    // The column's menu aligns it as well; a second time clears that.
    edit_cell((2, 1), &workspace, window, cx);
    let source = |cx: &mut TestAppContext| text(&workspace, cx);
    assert!(source(cx).contains("| ---- | ---: |"), "{}", source(cx));
    click_at(controls((2, 1), cx).column_handle, window, cx);
    click_at(controls((2, 1), cx).align[1], window, cx);
    assert_eq!(menu(cx), None);
    assert!(source(cx).contains("| :--: |"), "{}", source(cx));
    click_at(controls((2, 1), cx).column_handle, window, cx);
    click_at(controls((2, 1), cx).align[0], window, cx);
    assert!(source(cx).contains("| :--- |"), "{}", source(cx));
    click_at(controls((2, 1), cx).column_handle, window, cx);
    click_at(controls((2, 1), cx).align[0], window, cx);
    assert!(!source(cx).contains(':'), "{}", source(cx));
    assert_eq!(table_cell(&workspace, cx), Some((2, 1)));
}

#[gpui_kit::test]
fn a_paragraph_started_below_keeps_its_distance_from_the_last_block(cx: &mut TestAppContext) {
    let source = "# Title\n\nfirst paragraph\n\nsecond\n\nthird\n";
    let (_scratch, window, workspace) = open_note("gap-below", source, cx);
    let live = live(&workspace, cx);
    let row = |row: usize, cx: &mut TestAppContext| {
        cx.update(|cx| live.read(cx).row_bounds(row))
            .expect("the row is laid out")
    };
    // Paragraphs follow each other at one distance.
    let step = row(2, cx).top() - row(1, cx).top();
    assert_eq!(row(3, cx).top() - row(2, cx).top(), step);
    let below = row(4, cx);

    click_at(
        point(below.left() + px(200.), below.top() + px(30.)),
        window,
        cx,
    );
    assert_eq!(open_source(&workspace, cx).as_deref(), Some(""));

    // The new paragraph is as far below the last one as that is below the
    // one before: the last block has the gap under it that the others have.
    assert_eq!(row(4, cx).top() - row(3, cx).top(), step);
    // It stays there once it has text and is closed.
    type_text("fourth", window, cx);
    press("escape", window, cx);
    assert_eq!(open_source(&workspace, cx), None);
    assert_eq!(row(4, cx).top() - row(3, cx).top(), step);
}

/// Opens an empty paragraph at the end of the note, ready to type into.
fn start_paragraph_below(
    workspace: &Entity<Workspace>,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
) {
    let live = live(workspace, cx);
    cx.update_window(window, |_, window, cx| {
        live.update(cx, |live, cx| live.append_paragraph(window, cx));
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(open_source(workspace, cx).as_deref(), Some(""));
}

fn slash_menu(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> Vec<String> {
    let live = live(workspace, cx);
    cx.update(|cx| live.read(cx).slash_menu_items(cx))
}

#[gpui_kit::test]
fn a_slash_at_the_start_of_a_line_offers_commands(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("slash", NOTE, cx);
    start_paragraph_below(&workspace, window, cx);

    type_text("/", window, cx);
    let offered = slash_menu(&workspace, cx);
    assert_eq!(offered.len(), fasttext::markdown::SLASH_COMMANDS.len());
    assert_eq!(offered[0], "一级标题");

    // What is typed after the slash narrows the menu down.
    type_text("标题", window, cx);
    assert_eq!(
        slash_menu(&workspace, cx),
        ["一级标题", "二级标题", "三级标题"]
    );

    // Down and Enter are the menu's while it is open: the second command
    // is chosen, and what was typed gives way to what it writes.
    press("down", window, cx);
    press("enter", window, cx);
    assert!(slash_menu(&workspace, cx).is_empty());
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("## "));

    // The block is still open, with the caret after the marker.
    type_text("小节", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("## 小节"));
    assert!(text(&workspace, cx).ends_with("second\n\n## 小节\n"));
}

#[gpui_kit::test]
fn the_slash_menu_works_with_the_key_a_chinese_input_method_types(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("slash-cjk", NOTE, cx);
    start_paragraph_below(&workspace, window, cx);

    type_text("、", window, cx);
    assert_eq!(
        slash_menu(&workspace, cx).len(),
        fasttext::markdown::SLASH_COMMANDS.len()
    );
    type_text("表格", window, cx);
    assert_eq!(slash_menu(&workspace, cx), ["表格"]);
    press("enter", window, cx);

    // A table at once, its first heading open and chosen: what is typed
    // takes its place. Nothing is left of what was typed for the menu.
    let live = live(&workspace, cx);
    assert!(cx.update(|cx| live.read(cx).in_table()));
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("列 1"));
    let written = text(&workspace, cx);
    assert!(written.contains("| 列 1 | 列 2 |"), "{written:?}");
    assert!(!written.contains('、'));
    type_text("名字", window, cx);
    assert!(
        text(&workspace, cx).contains("| 名字 |"),
        "{:?}",
        text(&workspace, cx)
    );
}

#[gpui_kit::test]
fn a_code_block_from_the_slash_menu_is_typed_between_its_fences(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("slash-code", NOTE, cx);
    start_paragraph_below(&workspace, window, cx);

    type_text("/code", window, cx);
    assert_eq!(slash_menu(&workspace, cx), ["代码块"]);
    press("enter", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("```\n\n```"));

    type_text("let x = 1;", window, cx);
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("```\nlet x = 1;\n```")
    );
}

#[gpui_kit::test]
fn escape_closes_the_slash_menu_before_it_closes_the_block(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("slash-escape", NOTE, cx);
    start_paragraph_below(&workspace, window, cx);
    type_text("/", window, cx);
    assert!(!slash_menu(&workspace, cx).is_empty());

    press("escape", window, cx);
    assert!(slash_menu(&workspace, cx).is_empty());
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("/"));

    press("escape", window, cx);
    assert_eq!(open_source(&workspace, cx), None);
}

/// Where the slash menu is drawn, the command at `ix` of it, and the caret
/// of the block it is open in.
fn slash_menu_at(
    ix: usize,
    workspace: &Entity<Workspace>,
    cx: &mut TestAppContext,
) -> (Bounds<Pixels>, Bounds<Pixels>, Bounds<Pixels>) {
    let live = live(workspace, cx);
    cx.update(|cx| {
        let live = live.read(cx);
        let caret = live
            .region_editor()
            .and_then(|editor| editor.read(cx).prepaint_caret_geometry())
            .expect("the caret is drawn")
            .cursor_bounds();
        (
            live.slash_menu_bounds().expect("the menu is drawn"),
            live.slash_command_bounds(ix).expect("the command is drawn"),
            caret,
        )
    })
}

#[gpui_kit::test]
fn the_slash_menu_is_one_column_in_named_groups(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("slash-groups", NOTE, cx);
    let live = live(&workspace, cx);
    let marked = |cx: &mut TestAppContext| cx.update(|cx| live.read(cx).slash_menu_selected());
    let groups = |cx: &mut TestAppContext| cx.update(|cx| live.read(cx).slash_menu_groups());
    start_paragraph_below(&workspace, window, cx);
    type_text("/", window, cx);

    // All the commands in one column, what a document is made of first
    // and the rest under a name of its own.
    let offered = slash_menu(&workspace, cx);
    assert_eq!(offered.len(), fasttext::markdown::SLASH_COMMANDS.len());
    assert_eq!(
        &offered[..5],
        ["一级标题", "二级标题", "三级标题", "有序列表", "无序列表"]
    );
    assert_eq!(&offered[9..], ["任务列表", "表格", "图片", "公式"]);
    assert_eq!(groups(cx), [("基础", 9), ("常用", 4)]);
    assert_eq!(marked(cx), Some(0));

    // Up from the first is the last, and down from the last the first.
    let count = offered.len();
    press("up", window, cx);
    assert_eq!(marked(cx), Some(count - 1));
    press("down", window, cx);
    assert_eq!(marked(cx), Some(0));
    press("down", window, cx);
    press("down", window, cx);
    assert_eq!(marked(cx), Some(2));
    // The keys are the menu's: the caret has not left the block.
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("/"));

    // It is drawn under the caret, all of it, inside the window. The name
    // of a group is over the first of its commands, which are that much
    // further down.
    let (menu, first, caret) = slash_menu_at(0, &workspace, cx);
    assert!(menu.top() >= caret.bottom(), "{menu:?} by {caret:?}");
    assert!(menu.left() <= caret.left() && caret.left() < menu.right());
    assert!(menu.bottom() <= px(800.) && menu.right() <= px(1200.));
    assert!(first.top() - menu.top() > px(24.), "{first:?} in {menu:?}");
    let (_, ninth, _) = slash_menu_at(8, &workspace, cx);
    let (_, tenth, _) = slash_menu_at(9, &workspace, cx);
    let (_, last, _) = slash_menu_at(count - 1, &workspace, cx);
    assert!(
        tenth.top() - ninth.bottom() > px(24.),
        "{ninth:?} {tenth:?}"
    );
    assert!(last.bottom() <= menu.bottom());

    // The pointer over a command marks it; a press chooses it. The press
    // is the menu's: the block under it stays open, with the caret in it.
    let (_, table, _) = slash_menu_at(10, &workspace, cx);
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: table.center(),
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
            cx,
        );
    })
    .unwrap();
    settle(window, cx);
    assert_eq!(marked(cx), Some(10));
    click_at(table.center(), window, cx);
    assert!(slash_menu(&workspace, cx).is_empty());
    // The table, with its first heading open and chosen.
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("列 1"),
        "the table's first cell is open"
    );
    type_text("x", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("x"));

    // What is typed after the slash is looked for among all of them, and
    // what it finds is listed without the names of the groups.
    start_paragraph_below(&workspace, window, cx);
    type_text("/标题", window, cx);
    assert!(groups(cx).is_empty());
    assert_eq!(
        slash_menu(&workspace, cx),
        ["一级标题", "二级标题", "三级标题"]
    );
    press("up", window, cx);
    assert_eq!(marked(cx), Some(2));
    press("enter", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("### "));
}

#[gpui_kit::test]
fn the_slash_menu_opens_on_what_is_typed_and_closes_on_a_press_elsewhere(cx: &mut TestAppContext) {
    // A line that reads as a command already: the caret put on it opens
    // nothing, typing on does.
    let (_scratch, window, workspace) = open_note("slash-typed", "first\n\n/tab\n", cx);
    edit("/tab", Caret::End, &workspace, window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("/tab"));
    assert!(slash_menu(&workspace, cx).is_empty());
    type_text("l", window, cx);
    assert_eq!(slash_menu(&workspace, cx), ["表格"]);

    // Left with the arrow keys, the caret is still in the command: the
    // menu goes by what is before the caret, which is `/ta` now and finds
    // more.
    press("left", window, cx);
    press("left", window, cx);
    assert_eq!(slash_menu(&workspace, cx), ["任务列表", "表格"]);
    // Out of it, before the slash, there is no command.
    for _ in 0..3 {
        press("left", window, cx);
    }
    assert!(slash_menu(&workspace, cx).is_empty());
    press("right", window, cx);
    assert!(slash_menu(&workspace, cx).is_empty());

    // A press anywhere else puts the menu away, and does what it would
    // have done: here it opens the block pressed on.
    press("escape", window, cx);
    edit("/tabl", Caret::End, &workspace, window, cx);
    press("backspace", window, cx);
    assert_eq!(slash_menu(&workspace, cx), ["表格"]);
    click_row(0, 20., &workspace, window, cx);
    assert!(slash_menu(&workspace, cx).is_empty());
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("first"));
    assert!(text(&workspace, cx).contains("/tab"));
}

#[gpui_kit::test]
fn the_slash_menu_goes_above_the_caret_where_there_is_no_room_under_it(cx: &mut TestAppContext) {
    // A page full of text, and the caret under the last of it.
    let long = (1..=30)
        .map(|n| format!("paragraph {n}\n"))
        .collect::<Vec<_>>()
        .join("\n");
    let (_scratch, window, workspace) = open_note("slash-above", &long, cx);
    start_paragraph_below(&workspace, window, cx);
    type_text("/", window, cx);
    let count = fasttext::markdown::SLASH_COMMANDS.len();
    let (menu, last, caret) = slash_menu_at(count - 1, &workspace, cx);
    assert!(menu.bottom() <= caret.top(), "{menu:?} by {caret:?}");
    assert!(menu.top() >= px(0.));
    // All of the commands show: nothing is left to scroll to.
    assert!(
        menu.top() <= last.top() && last.bottom() <= menu.bottom(),
        "{last:?} in {menu:?}"
    );
}

#[gpui_kit::test]
fn a_slash_inside_a_line_opens_no_menu(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("slash-inline", NOTE, cx);
    edit("second", Caret::End, &workspace, window, cx);

    type_text("/", window, cx);
    assert!(slash_menu(&workspace, cx).is_empty());
    type_text("or", window, cx);
    assert!(slash_menu(&workspace, cx).is_empty());
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("second/or"));

    // Nor does one in a cell of a table.
    let (_scratch, window, workspace) =
        open_note("slash-cell", "| a | b |\n| --- | --- |\n| c | d |\n", cx);
    edit("c", Caret::Start, &workspace, window, cx);
    type_text("/", window, cx);
    assert!(slash_menu(&workspace, cx).is_empty());
}

#[gpui_kit::test]
fn a_cell_holding_only_a_wide_space_opens_and_takes_typing(cx: &mut TestAppContext) {
    // U+3000, the space a Chinese input method types, is three bytes long.
    let source = "| 甲 | 乙 |\n| --- | --- |\n|\u{3000}| 丙 |\n|\u{3000}\u{3000}|  |\n";
    let (_scratch, window, workspace) = open_note("wide-space", source, cx);

    // The line of dashes is not a row: the cell of one wide space is in
    // row 1, the one of two in row 2.
    let caret = Caret::Cell {
        row: 1,
        column: 0,
        at: CellCaret::All,
    };
    edit("| 甲", caret, &workspace, window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((1, 0)));
    type_text("字", window, cx);
    assert!(text(&workspace, cx).contains("字"));

    // From one such cell to the next, and out of the table.
    press("enter", window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((2, 0)));
    press("tab", window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((2, 1)));
    press("escape", window, cx);
    assert!(text(&workspace, cx).contains("字"));
    assert!(text(&workspace, cx).contains("丙"));
}

#[gpui_kit::test]
fn text_pasted_that_reads_like_a_command_of_the_menu_is_text(cx: &mut TestAppContext) {
    use gpui_kit::ClipboardItem;

    // What the menu writes for a link, a code block and a formula, pasted.
    for pasted in ["[](https://)", "```\n\n```", "$$\n\n$$"] {
        let (_scratch, window, workspace) = open_note("paste-command", "first\n", cx);
        edit("first", Caret::Document(5), &workspace, window, cx);
        type_text(" ", window, cx);
        cx.write_to_clipboard(ClipboardItem::new_string(pasted.to_string()));
        press("cmd-v", window, cx);
        // The caret is after what was pasted, where typing goes on.
        type_text("X", window, cx);
        assert_eq!(
            text(&workspace, cx),
            format!("first {pasted}X\n"),
            "{pasted:?}"
        );
    }
}

#[gpui_kit::test]
fn a_link_chosen_from_the_menu_still_has_the_caret_put_inside_it(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("slash-link", NOTE, cx);
    start_paragraph_below(&workspace, window, cx);
    type_text("/link", window, cx);
    assert_eq!(slash_menu(&workspace, cx), ["链接"]);
    press("enter", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("[](https://)"));
    type_text("X", window, cx);
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("[X](https://)")
    );
}

#[gpui_kit::test]
fn cells_past_the_header_are_a_column_waiting_for_a_name(cx: &mut TestAppContext) {
    // Other renderers show two columns; the third cell is what the user
    // wrote all the same. Here it is a column of its own, which can be
    // edited like any other and is kept where it was.
    let source = "| h | j |\n| - | - |\n| a | b | extra text |\n";
    let (_scratch, window, workspace) = open_note("table-extra-cells", source, cx);
    edit(
        "a | b",
        Caret::Cell {
            row: 1,
            column: 0,
            at: CellCaret::End,
        },
        &workspace,
        window,
        cx,
    );
    assert_eq!(table_cell(&workspace, cx), Some((1, 0)));
    type_text("x", window, cx);
    assert!(
        text(&workspace, cx).contains("| ax  | b   | extra text |"),
        "{}",
        text(&workspace, cx)
    );
    // Tab goes on into it.
    press("tab", window, cx);
    press("tab", window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((1, 2)));
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("extra text"));
    press("escape", window, cx);
    // Its header is still unnamed: the file has it as it was written.
    assert_eq!(
        text(&workspace, cx),
        "| h   | j   |\n| --- | --- |\n| ax  | b   | extra text |\n"
    );

    // Named, it is a column like the others, in every renderer.
    edit(
        "h",
        Caret::Cell {
            row: 0,
            column: 2,
            at: CellCaret::End,
        },
        &workspace,
        window,
        cx,
    );
    assert_eq!(table_cell(&workspace, cx), Some((0, 2)));
    type_text("备注", window, cx);
    press("escape", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "| h   | j   | 备注       |\n| --- | --- | ---------- |\n| ax  | b   | extra text |\n"
    );
    press("cmd-z", window, cx);
    assert_eq!(
        text(&workspace, cx),
        "| h   | j   |\n| --- | --- |\n| ax  | b   | extra text |\n"
    );
}

#[gpui_kit::test]
fn wide_spaces_in_a_cell_are_its_text(cx: &mut TestAppContext) {
    // The space a Chinese input method types is part of the cell to the
    // renderer, not padding; editing the cell beside it keeps it.
    let source = "| h | j |\n| - | - |\n| \u{3000}中\u{3000} | safe |\n";
    let (_scratch, window, workspace) = open_note("table-wide-spaces", source, cx);
    edit(
        "safe",
        Caret::Cell {
            row: 1,
            column: 1,
            at: CellCaret::End,
        },
        &workspace,
        window,
        cx,
    );
    assert_eq!(table_cell(&workspace, cx), Some((1, 1)));
    type_text("x", window, cx);
    press("escape", window, cx);
    let text = text(&workspace, cx);
    assert!(text.contains("| \u{3000}中\u{3000} | safex |"), "{text:?}");
}

/// What moving about a long document costs, each step with the frame drawn
/// after it; for a look now and then:
/// `cargo test --release --test live what_moving_about_a_long_document_costs -- --ignored --nocapture`
#[gpui_kit::test]
#[ignore]
fn what_moving_about_a_long_document_costs(cx: &mut TestAppContext) {
    use std::time::{Duration, Instant};

    // `COST_COPIES=100 COST_TIMES=2000 COST_ONLY=down` runs one of them for
    // long enough to look at with a profiler.
    let only = std::env::var("COST_ONLY").ok();
    let wanted = |what: &str| only.as_deref().is_none_or(|only| what.contains(only));
    let times: u32 = std::env::var("COST_TIMES")
        .ok()
        .and_then(|times| times.parse().ok())
        .unwrap_or(20);
    let sizes = match std::env::var("COST_COPIES")
        .ok()
        .and_then(|n| n.parse().ok())
    {
        Some(copies) => vec![copies],
        None => vec![1usize, 20, 100],
    };
    for copies in sizes {
        let long: String = (0..copies)
            .map(|copy| format!("第 {copy} 份\n\n{}\n\n", fasttext::SYNTAX_GUIDE.trim_end()))
            .collect();
        let started = Instant::now();
        let (_scratch, window, workspace) = open_note("long-note", &long, cx);
        println!(
            "{} KB, {} lines: opened and settled in {:.2?}",
            long.len() / 1024,
            long.lines().count(),
            started.elapsed()
        );
        let step =
            |what: &str, cx: &mut TestAppContext, act: &mut dyn FnMut(&mut TestAppContext)| {
                if !wanted(what) {
                    return;
                }
                let (mut acted, mut drawn) = (Duration::ZERO, Duration::ZERO);
                for _ in 0..times {
                    let started = Instant::now();
                    act(cx);
                    cx.run_until_parked();
                    acted += started.elapsed();
                    let started = Instant::now();
                    cx.update_window(window, |_, window, cx| window.render_frame(cx))
                        .unwrap();
                    cx.run_until_parked();
                    drawn += started.elapsed();
                }
                println!(
                    "  {what:<34} {:>10.2?}  and the frame after {:>10.2?}",
                    acted / times,
                    drawn / times
                );
            };

        let middle = long.len() / 2;
        let offset = long[middle..]
            .find("先把想法写下来")
            .map_or(0, |at| at + middle);
        let live = live(&workspace, cx);
        cx.update_window(window, |_, window, cx| {
            live.update(cx, |live, cx| live.edit_at(offset, Caret::End, window, cx));
        })
        .unwrap();
        settle(window, cx);
        step("the caret a block down", cx, &mut |cx| {
            cx.update_window(window, |_, window, cx| window.press("down", cx))
                .unwrap();
        });
        step("the caret a block up", cx, &mut |cx| {
            cx.update_window(window, |_, window, cx| window.press("up", cx))
                .unwrap();
        });
        // The key alone: what follows a pause in typing is further down.
        step("a letter typed", cx, &mut |cx| {
            cx.update_window(window, |_, window, cx| window.input("a", cx))
                .unwrap();
        });
        // With the outline showing, which lists every heading, and
        // without the sidebar.
        if cx.update(|cx| workspace.read(cx).sidebar_tab()) != Some(SidebarTab::Outline) {
            dispatch(ShowOutline, window, cx);
            settle(window, cx);
        }
        step("a frame, the outline showing", cx, &mut |_| {});
        dispatch(ToggleSidebar, window, cx);
        settle(window, cx);
        step("a frame, the sidebar hidden", cx, &mut |_| {});
        dispatch(ToggleSidebar, window, cx);
        settle(window, cx);
        // The refresh that follows a pause in typing: what of it is done
        // at once, and then all of it, with what in the application is
        // left to other threads.
        let document = cx.update(|cx| workspace.read(cx).active_document().clone());
        let started = Instant::now();
        cx.update(|cx| document.update(cx, |document, cx| document.refresh(cx)));
        println!(
            "  {:<34} {:>10.2?}",
            "the refresh after a pause, at once",
            started.elapsed()
        );
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
        println!(
            "  {:<34} {:>10.2?}",
            "and with what other threads do",
            started.elapsed()
        );
        // The first of what they do: the preview is handed the text when
        // the rows it will have are known, and is that much later.
        let started = Instant::now();
        let rows = fasttext::markdown::BlockMap::parse(&long).len();
        println!(
            "  {:<34} {:>10.2?}  ({rows} rows)",
            "of which the rows of the preview",
            started.elapsed()
        );
    }
}

/// What the waits a person notices cost: the window opening, a long
/// document opening, the view switched, and another tab shown. Each is timed
/// up to the frame that shows it, with what other threads do in between.
/// Run with
/// `cargo test --release --test live what_the_waits_cost -- --ignored --nocapture`
#[gpui_kit::test]
#[ignore]
fn what_the_waits_cost(cx: &mut TestAppContext) {
    use std::time::Instant;

    let shown = |window: AnyWindowHandle, cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.run_until_parked();
    };
    let started = Instant::now();
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    println!(
        "the window, empty                  {:>10.2?}",
        started.elapsed()
    );
    let only = std::env::var("COST_ONLY").ok();
    let times: u32 = std::env::var("COST_TIMES")
        .ok()
        .and_then(|times| times.parse().ok())
        .unwrap_or(5);
    let sizes = match std::env::var("COST_COPIES")
        .ok()
        .and_then(|n| n.parse().ok())
    {
        Some(copies) => vec![copies],
        None => vec![1usize, 20, 100],
    };
    for copies in sizes {
        let long: String = (0..copies)
            .map(|copy| format!("第 {copy} 份\n\n{}\n\n", fasttext::SYNTAX_GUIDE.trim_end()))
            .collect();
        let scratch = Scratch::new(&format!("waits-{copies}"));
        let first = scratch.file("first.md", &long);
        let second = scratch.file("second.md", &long);
        println!("{} KB, {} lines", long.len() / 1024, long.lines().count());
        // What is not asked for is left out, but for the documents being
        // opened: what follows needs them.
        let time =
            |what: &str, cx: &mut TestAppContext, act: &mut dyn FnMut(&mut TestAppContext)| {
                let wanted = only.as_deref().is_none_or(|only| what.contains(only));
                if !wanted && what != "a document opened" {
                    return;
                }
                let started = Instant::now();
                act(cx);
                shown(window, cx);
                if wanted {
                    println!("  {what:<34} {:>10.2?}", started.elapsed());
                }
            };
        for path in [&first, &second] {
            time("a document opened", cx, &mut |cx| {
                cx.update_window(window, |_, window, cx| {
                    workspace.update(cx, |workspace, cx| {
                        workspace.open_paths(vec![path.to_path_buf()], window, cx);
                    });
                })
                .unwrap();
            });
        }
        settle(window, cx);
        for _ in 0..times {
            time("the other tab", cx, &mut |cx| {
                cx.update_window(window, |_, window, cx| {
                    window.dispatch_action(Box::new(NextDocument), cx);
                })
                .unwrap();
            });
        }
        // The first time round, what is shown for the first time.
        for round in 0..times.min(2) {
            for (what, mode) in [
                (
                    "to source",
                    Box::new(ShowEditor) as Box<dyn gpui_kit::Action>,
                ),
                ("to split", Box::new(ShowSplit)),
                ("to preview", Box::new(ShowPreview)),
                ("back to live", Box::new(ShowLive)),
            ] {
                let what = if round == 0 {
                    what.to_string()
                } else {
                    format!("{what}, again")
                };
                time(&what, cx, &mut |cx| {
                    let mode = mode.boxed_clone();
                    cx.update_window(window, |_, window, cx| window.dispatch_action(mode, cx))
                        .unwrap();
                });
            }
        }
        // Both closed, so the next size starts as this one did.
        for _ in 0..2 {
            cx.update_window(window, |_, window, cx| {
                window.dispatch_action(Box::new(CloseDocument), cx);
            })
            .unwrap();
            settle(window, cx);
        }
    }
}

/// What a view costs the first time a document is shown in it, over and
/// over, for a profiler to look at: `COST_TIMES=200 COST_MODE=source`.
#[gpui_kit::test]
#[ignore]
fn what_a_view_costs_the_first_time(cx: &mut TestAppContext) {
    use std::time::{Duration, Instant};

    let times: usize = std::env::var("COST_TIMES")
        .ok()
        .and_then(|times| times.parse().ok())
        .unwrap_or(20);
    let mode: Box<dyn gpui_kit::Action> = match std::env::var("COST_MODE").as_deref() {
        Ok("split") => Box::new(ShowSplit),
        Ok("preview") => Box::new(ShowPreview),
        _ => Box::new(ShowEditor),
    };
    // `COST_COPIES=100` makes it a long document.
    let copies: usize = std::env::var("COST_COPIES")
        .ok()
        .and_then(|copies| copies.parse().ok())
        .unwrap_or(1);
    let text: String = (0..copies)
        .map(|copy| format!("第 {copy} 份\n\n{}\n\n", fasttext::SYNTAX_GUIDE.trim_end()))
        .collect();
    let (window, workspace) = open_workspace_in(ViewMode::Live, cx);
    let scratch = Scratch::new("first-time");
    let mut spent = Duration::ZERO;
    for nth in 0..times {
        let path = scratch.file(&format!("{nth}.md"), &text);
        open(&path, &workspace, window, cx);
        let started = Instant::now();
        let mode = mode.boxed_clone();
        cx.update_window(window, |_, window, cx| window.dispatch_action(mode, cx))
            .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.run_until_parked();
        spent += started.elapsed();
        dispatch(ShowLive, window, cx);
        dispatch(CloseDocument, window, cx);
    }
    println!("the first time: {:.2?}", spent / times as u32);
}

/// What opening a document costs the main thread, from the text read to
/// the first frames that show it, without what other threads do meanwhile
/// (the preview's parse): what keeps the window from answering. Run with
/// `cargo test --release --test live what_opening_costs_the_main_thread -- --ignored --nocapture`
#[gpui_kit::test]
#[ignore]
fn what_opening_costs_the_main_thread(cx: &mut TestAppContext) {
    use std::time::{Duration, Instant};

    // For the app to be set up; this window is not used.
    let _ = open_workspace_in(ViewMode::Live, cx);
    let times: u32 = std::env::var("COST_TIMES")
        .ok()
        .and_then(|times| times.parse().ok())
        .unwrap_or(5);
    for copies in [1usize, 20, 100] {
        let long: String = (0..copies)
            .map(|copy| format!("第 {copy} 份\n\n{}\n\n", fasttext::SYNTAX_GUIDE.trim_end()))
            .collect();
        let (mut made, mut first, mut second) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
        for _ in 0..times {
            let started = Instant::now();
            let window = cx.add_window(|window, cx| {
                let document = cx.new(|cx| {
                    fasttext::document::Document::new(
                        None,
                        long.clone(),
                        fasttext::preview::preview_extensions(
                            fasttext::preview::embedded_images(),
                            Default::default(),
                        ),
                        window,
                        cx,
                    )
                });
                let options = fasttext::preview::PreviewOptions {
                    font_size: px(16.),
                    margin: px(48.),
                    remote_images: false,
                    spacing: Default::default(),
                };
                LiveEditor::new(document, options, cx)
            });
            made += started.elapsed();
            let started = Instant::now();
            cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
                .unwrap();
            first += started.elapsed();
            // The second frame is the one that knows the width.
            let started = Instant::now();
            cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
                .unwrap();
            second += started.elapsed();
            cx.update_window(window.into(), |_, window, _| window.remove_window())
                .unwrap();
            cx.run_until_parked();
        }
        println!(
            "{:>4} KB: made {:>10.2?}, first frame {:>10.2?}, second {:>10.2?}",
            long.len() / 1024,
            made / times,
            first / times,
            second / times
        );
    }
}

/// A press on a link puts the caret in it, as on any text. Then a card
/// under it says where it leads, opens it at a press, and tells how a
/// command-click opens a link without the card: nothing else on the page
/// says so.
#[gpui_kit::test]
fn a_link_the_caret_is_in_has_a_card_that_opens_it(cx: &mut TestAppContext) {
    let note = "see [the site](https://example.com/page) for more\n\nand [by name][Site] too, or https://example.net/a.\n\n`[code](https://example.com)`\n\n[site]: https://example.org\n";
    let (_scratch, window, workspace) = open_note("link-card", note, cx);
    let live = live(&workspace, cx);
    let card = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            let live = live.read(cx);
            live.link_at_caret(window, cx)
                .map(|address| (address.to_string(), live.link_card_bounds()))
        })
        .unwrap()
    };
    let caret_in = |needle: &str, cx: &mut TestAppContext| {
        let offset = note.find(needle).unwrap() + 2;
        edit(needle, Caret::Document(offset), &workspace, window, cx);
    };

    caret_in("the site", cx);
    let (address, bounds) = card(cx).expect("a card under the link");
    assert_eq!(address, "https://example.com/page");
    let bounds = bounds.expect("the card is drawn");
    let caret = cx.update(|cx| live.read(cx).caret_offset(cx));
    let caret_line = cx
        .update(|cx| {
            live.read(cx)
                .region_editor()
                .and_then(|editor| editor.read(cx).prepaint_caret_geometry())
        })
        .expect("the caret is drawn")
        .cursor_bounds();
    // The link is on the page's first line: there is no room over it, and
    // the card is under it instead.
    assert!(
        bounds.top() >= caret_line.bottom(),
        "under the caret's line"
    );

    // A press on it opens the link, and leaves the block as it was.
    click_at(bounds.center(), window, cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/page"));
    assert!(open_source(&workspace, cx).is_some());
    assert_eq!(cx.update(|cx| live.read(cx).caret_offset(cx)), caret);

    // Elsewhere in the paragraph there is none.
    caret_in("for more", cx);
    assert_eq!(card(cx), None);

    // A link by a name leads where its definition says; an address written
    // out is a link too; in code there is none.
    caret_in("by name", cx);
    assert_eq!(
        card(cx).map(|(address, _)| address).as_deref(),
        Some("https://example.org")
    );
    caret_in("example.net", cx);
    assert_eq!(
        card(cx).map(|(address, _)| address).as_deref(),
        Some("https://example.net/a")
    );
    caret_in("[code]", cx);
    assert_eq!(card(cx), None);
}

/// A press on a link that is drawn puts the caret in that link, and so
/// brings up its card. The press is made again on the source where it was
/// made on what was drawn, and the source is wider by its marks: the `**`
/// and backticks before the link on its line, and its own `[`, pushed the
/// link out from under the pointer, and the caret landed short of it, with
/// no card (the user saw none).
#[gpui_kit::test]
fn a_press_on_a_link_puts_the_caret_in_it(cx: &mut TestAppContext) {
    let note = "first\n\n- 第三项里有 **加粗**、`代码` 和 [链接](https://commonmark.org)\n";
    let (_scratch, window, workspace) = open_note("press-on-link", note, cx);
    let live = live(&workspace, cx);
    let bounds = cx
        .update(|cx| live.read(cx).row_bounds(1))
        .expect("the item is laid out");
    let move_to = |position: Point<Pixels>, cx: &mut TestAppContext| {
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
        .unwrap();
    };
    // Where the link is drawn, as the pointer finds it, going along the
    // line.
    let on_link = (0..120)
        .map(|step| point(bounds.left() + px(step as f32 * 8.), bounds.center().y))
        .find(|position| {
            move_to(*position, cx);
            gpui_kit::base::text::editor_host::link_at_pointer(*position).is_some()
        })
        .expect("the link is drawn on the line");
    // The middle of its text, not its first pixel.
    let position = point(on_link.x + px(12.), on_link.y);
    move_to(position, cx);
    click_at(position, window, cx);

    let written = written(&workspace, cx).expect("the item is open");
    let link = written.find("[链接]").unwrap();
    let caret = caret_in_editor(&workspace, cx);
    assert!(
        (link + 1..=link + "[链接".len()).contains(&caret),
        "the caret is at {caret}, the link's text from {}",
        link + 1
    );
    let card = cx
        .update_window(window, |_, window, cx| {
            live.read(cx).link_at_caret(window, cx)
        })
        .unwrap();
    assert_eq!(card.as_deref(), Some("https://commonmark.org"));
}

/// The card of a link shows already while the pointer rests on the link,
/// drawn and not opened: the user asked for it there, before any press.
/// A press on it opens the link and leaves the block as it was; it stays
/// while the pointer goes over to it, and goes once the pointer has left.
#[gpui_kit::test]
fn a_link_the_pointer_rests_on_has_its_card(cx: &mut TestAppContext) {
    let note = "开头\n\n第二段\n\n一级标题在最上面。标题里也可以有 `代码`、**加粗** 和 [链接](https://commonmark.org)。\n\nmore\n";
    let (_scratch, window, workspace) = open_note("hover-link", note, cx);
    let live = live(&workspace, cx);
    let bounds = cx
        .update(|cx| live.read(cx).row_bounds(2))
        .expect("the paragraph is laid out");
    let move_to = |position: Point<Pixels>, cx: &mut TestAppContext| {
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
        .unwrap();
    };
    let hovered = |cx: &mut TestAppContext| cx.update(|cx| live.read(cx).hovered_link());
    let on_link = (0..150)
        .map(|step| point(bounds.left() + px(step as f32 * 8.), bounds.center().y))
        .find(|position| {
            move_to(*position, cx);
            gpui_kit::base::text::editor_host::link_at_pointer(*position).is_some()
        })
        .expect("the link is drawn on the line");
    let position = point(on_link.x + px(10.), on_link.y);
    move_to(position, cx);

    // Not at once: a pointer passing over a link brings up nothing.
    assert_eq!(hovered(cx), None);
    settle(window, cx);
    assert_eq!(hovered(cx).as_deref(), Some("https://commonmark.org"));
    let card = cx
        .update(|cx| live.read(cx).link_card_bounds())
        .expect("the card is drawn");
    // Over the link, its start by the link's.
    assert!(
        card.bottom() < bounds.top() + px(4.),
        "over the link: {card:?}, line {bounds:?}"
    );
    assert!(
        card.left() < on_link.x,
        "{card:?} starts by the link at {on_link:?}"
    );

    // Over to it, which it stays for, and a press on it opens the link.
    move_to(point(card.center().x, card.bottom() + px(2.)), cx);
    move_to(card.center(), cx);
    settle(window, cx);
    assert_eq!(hovered(cx).as_deref(), Some("https://commonmark.org"));
    click_at(card.center(), window, cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://commonmark.org"));
    assert_eq!(
        open_source(&workspace, cx),
        None,
        "the block stays as it is drawn"
    );

    // Away from the link and the card, it goes.
    move_to(point(bounds.left() + px(4.), bounds.bottom() + px(60.)), cx);
    settle(window, cx);
    assert_eq!(hovered(cx), None);
    assert_eq!(cx.update(|cx| live.read(cx).link_card_bounds()), None);
}

/// A link that takes more than one line has its card over all of it,
/// wherever on it the pointer rests: put over the line the pointer was on,
/// it covered the link's own first line (the user's screenshot). An arrow
/// on its edge points at where the link starts.
#[gpui_kit::test]
fn the_card_of_a_link_over_lines_is_over_all_of_it(cx: &mut TestAppContext) {
    let long = format!(
        "https://example.com/{}",
        "a/very/long/address/that/goes/on/".repeat(8)
    );
    let note = format!("开头\n\n第二段\n\n- 很长的地址：{long}\n\nmore\n");
    let (_scratch, window, workspace) = open_note("hover-long-link", &note, cx);
    let live = live(&workspace, cx);
    let row = cx
        .update(|cx| live.read(cx).row_bounds(2))
        .expect("the item is laid out");
    let move_to = |position: Point<Pixels>, cx: &mut TestAppContext| {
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
        .unwrap();
    };
    // On the link's last line: up from the foot of the item, along it.
    let (position, drawn) = (0..40)
        .flat_map(|up| {
            (0..60).map(move |along| {
                point(
                    row.left() + px(40. + along as f32 * 10.),
                    row.bottom() - px(6. + up as f32 * 4.),
                )
            })
        })
        .find_map(|position| {
            move_to(position, cx);
            gpui_kit::base::text::editor_host::link_bounds_at_pointer(position)
                .map(|(_, drawn)| (position, drawn))
        })
        .expect("the link is drawn");
    assert!(
        drawn.size.height > px(40.),
        "the link takes more than one line: {drawn:?}"
    );
    assert!(
        position.y > drawn.top() + px(20.),
        "the pointer is below its first line"
    );
    settle(window, cx);
    let card = cx
        .update(|cx| live.read(cx).link_card_bounds())
        .expect("the card is drawn");
    assert!(
        card.bottom() <= drawn.top(),
        "the card {card:?} is over all of the link {drawn:?}"
    );
}

/// A table only just put in and given up with Escape before anything is
/// written in it goes again, as an empty paragraph given up does: the user
/// put one in, pressed Escape, and was left with a table there was no way
/// to take out. One that has had something written in it stays.
#[gpui_kit::test]
fn a_new_table_given_up_with_escape_goes(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("table-escape", NOTE, cx);
    let before = text(&workspace, cx);
    let put_in = |cx: &mut TestAppContext| {
        start_paragraph_below(&workspace, window, cx);
        type_text("/表格", window, cx);
        press("enter", window, cx);
        assert!(text(&workspace, cx).contains("| 列 1 | 列 2 |"));
    };

    put_in(cx);
    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), before);
    assert_eq!(open_source(&workspace, cx), None);

    // Put in from the menu, it is edited cell by cell; the same.
    edit("second", Caret::End, &workspace, window, cx);
    dispatch(Table, window, cx);
    assert!(text(&workspace, cx).contains("| 列 1 | 列 2 | 列 3 |"));
    press("escape", window, cx);
    assert_eq!(text(&workspace, cx), before);

    // Written in, it stays.
    put_in(cx);
    type_text("名字", window, cx);
    press("escape", window, cx);
    assert!(
        text(&workspace, cx).contains("名字"),
        "{:?}",
        text(&workspace, cx)
    );
}

/// A table with something in it is taken out by its own command, in the
/// menus of its handles and under Format, and comes back with undo.
#[gpui_kit::test]
fn a_table_is_deleted_by_its_command_and_comes_back_with_undo(cx: &mut TestAppContext) {
    let note = "above\n\n| 名字 | 年龄 |\n| --- | --- |\n| 张三 | 20 |\n\nbelow\n";
    let (_scratch, window, workspace) = open_note("table-delete", note, cx);
    edit("张三", Caret::End, &workspace, window, cx);
    dispatch(DeleteTable, window, cx);
    assert_eq!(text(&workspace, cx), "above\n\nbelow\n");
    press("cmd-z", window, cx);
    assert_eq!(text(&workspace, cx), note);
}

/// A table with nothing written in it goes with Backspace or Delete, as an
/// empty paragraph does: from the block under it, from the block over it,
/// and from a cell of its own that was empty when the caret came into it.
/// Under such a table the user pressed Backspace and was taken into its
/// last cell, and pressing again there did nothing. A table with something
/// in it is gone into as before; and a cell emptied by the key, pressed on
/// past its last character as a held key would, takes nothing along.
#[gpui_kit::test]
fn an_empty_table_goes_with_backspace_and_delete(cx: &mut TestAppContext) {
    let note = "above\n\n| 列 1 | 列 2 |\n| --- | --- |\n|  |  |\n\nbelow\n";
    let without = "above\n\nbelow\n";
    let (_scratch, window, workspace) = open_note("table-backspace", note, cx);
    let cell = |row: usize, column: usize, at: CellCaret| Caret::Cell { row, column, at };

    // From the block under it, which stays open with the caret where it was.
    edit("below", Caret::Start, &workspace, window, cx);
    press("backspace", window, cx);
    assert_eq!(text(&workspace, cx), without);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("below"));
    assert_eq!(caret_in_editor(&workspace, cx), 0);
    press("cmd-z", window, cx);
    assert_eq!(text(&workspace, cx), note);

    // From the block over it.
    edit("above", Caret::End, &workspace, window, cx);
    press("delete", window, cx);
    assert_eq!(text(&workspace, cx), without);
    press("cmd-z", window, cx);
    assert_eq!(text(&workspace, cx), note);

    // From an empty cell of its own.
    edit(
        "| 列 1",
        cell(1, 1, CellCaret::Start),
        &workspace,
        window,
        cx,
    );
    assert_eq!(table_cell(&workspace, cx), Some((1, 1)));
    press("backspace", window, cx);
    assert_eq!(text(&workspace, cx), without);
    press("cmd-z", window, cx);
    assert_eq!(text(&workspace, cx), note);

    // A heading emptied with the key, and the key pressed twice more.
    edit("| 列 1", cell(0, 0, CellCaret::End), &workspace, window, cx);
    for _ in 0.."列 1".chars().count() + 2 {
        press("backspace", window, cx);
    }
    assert_eq!(table_cell(&workspace, cx), Some((0, 0)));
    assert!(
        text(&workspace, cx).contains("列 2"),
        "{:?}",
        text(&workspace, cx)
    );
}

/// Backspace under a table with something in it goes into its last cell,
/// as it did: the table stays.
#[gpui_kit::test]
fn backspace_under_a_written_table_goes_into_it(cx: &mut TestAppContext) {
    let note = "above\n\n| 名字 |\n| --- |\n| 张三 |\n\nbelow\n";
    let (_scratch, window, workspace) = open_note("table-backspace-written", note, cx);
    edit("below", Caret::Start, &workspace, window, cx);
    press("backspace", window, cx);
    assert_eq!(table_cell(&workspace, cx), Some((1, 0)));
    assert_eq!(text(&workspace, cx), note);
    press("backspace", window, cx);
    assert!(text(&workspace, cx).contains("名字"));
}

fn all_selected(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> bool {
    let live = live(workspace, cx);
    cx.update(|cx| live.read(cx).is_all_selected())
}

#[gpui_kit::test]
fn the_key_to_select_all_selects_all_of_the_document(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("select-all", NOTE, cx);
    // From a block that is open: all of the document, not the block's own
    // text, and the block closes.
    edit("first paragraph", Caret::End, &workspace, window, cx);
    press("cmd-a", window, cx);
    assert!(all_selected(&workspace, cx));
    assert_eq!(open_source(&workspace, cx), None);
    // It is all copied.
    press("cmd-c", window, cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(NOTE));
    // Delete takes it all away, as one change undo brings back.
    press("backspace", window, cx);
    assert_eq!(text(&workspace, cx), "");
    assert!(!all_selected(&workspace, cx));
    dispatch(Undo, window, cx);
    assert_eq!(text(&workspace, cx), NOTE);

    // With no block open, the same; cut takes it all.
    press("cmd-a", window, cx);
    assert!(all_selected(&workspace, cx));
    press("cmd-x", window, cx);
    assert_eq!(text(&workspace, cx), "");
    let cut = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(cut.as_deref(), Some(NOTE));
}

#[gpui_kit::test]
fn a_press_or_another_key_lets_go_of_all_of_the_document(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("select-all-let-go", NOTE, cx);
    press("cmd-a", window, cx);
    assert!(all_selected(&workspace, cx));
    press("escape", window, cx);
    assert!(!all_selected(&workspace, cx));
    assert_eq!(text(&workspace, cx), NOTE);

    // A press on a block lets go, and opens the block as a press does.
    press("cmd-a", window, cx);
    click_row(1, 20., &workspace, window, cx);
    assert!(!all_selected(&workspace, cx));
    assert_eq!(
        open_source(&workspace, cx).as_deref(),
        Some("first paragraph")
    );
    assert_eq!(text(&workspace, cx), NOTE);
}

#[gpui_kit::test]
fn a_key_selects_the_text_of_the_block_that_is_open(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("select-paragraph", NOTE, cx);
    edit("first paragraph", Caret::Offset(3), &workspace, window, cx);
    press("cmd-l", window, cx);
    let live = live(&workspace, cx);
    let selected = cx.update(|cx| {
        let editor = live.read(cx).region_editor().expect("a block is open");
        editor.read(cx).selected_range()
    });
    assert_eq!(selected, 0.."first paragraph".len());
    assert!(!all_selected(&workspace, cx));
    // What is typed then takes its place.
    type_text("replaced", window, cx);
    assert_eq!(text(&workspace, cx), "# Title\n\nreplaced\n\nsecond\n");
}

// Selecting past the block the selection began in: whole blocks.

fn selected_blocks(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> Option<String> {
    let live = live(workspace, cx);
    let range = cx.update(|cx| live.read(cx).selected_blocks_range())?;
    Some(text(workspace, cx)[range].to_string())
}

/// Presses and releases the mouse halfway down a row with the shift key.
fn shift_click_row(
    row: usize,
    workspace: &Entity<Workspace>,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
) {
    let live = live(workspace, cx);
    let bounds = cx
        .update(|cx| live.read(cx).row_bounds(row))
        .expect("the row is laid out");
    let position = point(bounds.left() + px(20.), bounds.center().y);
    let modifiers = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 1,
            }),
            cx,
        );
    })
    .unwrap();
    settle(window, cx);
}

const THREE: &str = "first\n\nsecond\n\nthird\n\nfourth\n";

#[gpui_kit::test]
fn a_click_with_shift_on_another_block_selects_the_blocks_between(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("blocks-shift-click", THREE, cx);
    edit("second", Caret::Offset(2), &workspace, window, cx);
    // The rows: first, the open block, third, fourth.
    shift_click_row(2, &workspace, window, cx);
    assert_eq!(open_source(&workspace, cx), None);
    assert_eq!(
        selected_blocks(&workspace, cx).as_deref(),
        Some("second\n\nthird")
    );
    // Further, with no block open now; and back above where it began.
    shift_click_row(3, &workspace, window, cx);
    assert_eq!(
        selected_blocks(&workspace, cx).as_deref(),
        Some("second\n\nthird\n\nfourth")
    );
    shift_click_row(0, &workspace, window, cx);
    assert_eq!(
        selected_blocks(&workspace, cx).as_deref(),
        Some("first\n\nsecond")
    );

    // Copied as their source.
    press("cmd-c", window, cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("first\n\nsecond"));
    assert_eq!(text(&workspace, cx), THREE);

    // Delete takes them away with the gap that set them apart, as one
    // change, and the caret is where they were.
    press("backspace", window, cx);
    assert_eq!(text(&workspace, cx), "third\n\nfourth\n");
    assert_eq!(selected_blocks(&workspace, cx), None);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("third"));
    assert_eq!(caret_offset(&workspace, cx), Some(0));
    dispatch(Undo, window, cx);
    assert_eq!(text(&workspace, cx), THREE);
}

#[gpui_kit::test]
fn a_click_with_shift_and_nothing_open_opens_the_block(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("blocks-shift-click-closed", THREE, cx);
    shift_click_row(1, &workspace, window, cx);
    assert_eq!(selected_blocks(&workspace, cx), None);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("second"));
}

#[gpui_kit::test]
fn a_drag_out_of_a_block_selects_whole_blocks(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("blocks-drag", THREE, cx);
    let live = live(&workspace, cx);
    let row = |row: usize, cx: &mut TestAppContext| {
        cx.update(|cx| live.read(cx).row_bounds(row))
            .expect("the row is laid out")
    };
    let from = row(1, cx);
    let to = row(3, cx);
    drag(
        point(from.left() + px(30.), from.center().y),
        point(to.left() + px(10.), to.center().y),
        window,
        cx,
    );
    settle(window, cx);
    assert_eq!(open_source(&workspace, cx), None);
    assert_eq!(
        selected_blocks(&workspace, cx).as_deref(),
        Some("second\n\nthird\n\nfourth")
    );
    // Cut takes them, the gap above them with them.
    press("cmd-x", window, cx);
    assert_eq!(text(&workspace, cx), "first\n");
    let cut = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(cut.as_deref(), Some("second\n\nthird\n\nfourth"));
    dispatch(Undo, window, cx);
    assert_eq!(text(&workspace, cx), THREE);
}

#[gpui_kit::test]
fn a_drag_inside_a_block_still_selects_its_text(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("blocks-drag-inside", THREE, cx);
    edit("second", Caret::Start, &workspace, window, cx);
    let live = live(&workspace, cx);
    let bounds = cx
        .update(|cx| live.read(cx).row_bounds(1))
        .expect("the row is laid out");
    // Along the line, and a little past its bottom: still the block's text.
    drag(
        point(bounds.left() + px(60.), bounds.center().y),
        point(bounds.left() + px(200.), bounds.bottom() + px(3.)),
        window,
        cx,
    );
    settle(window, cx);
    assert_eq!(selected_blocks(&workspace, cx), None);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("second"));
    assert_eq!(text(&workspace, cx), THREE);
}

#[gpui_kit::test]
fn shift_with_an_arrow_at_the_edge_of_a_block_selects_on_block_by_block(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("blocks-shift-arrows", THREE, cx);
    // Not at the end yet: the text of the block is selected first.
    edit("second", Caret::Offset(2), &workspace, window, cx);
    press("shift-right", window, cx);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("second"));
    edit("second", Caret::End, &workspace, window, cx);
    press("shift-down", window, cx);
    assert_eq!(
        selected_blocks(&workspace, cx).as_deref(),
        Some("second\n\nthird")
    );
    press("shift-down", window, cx);
    assert_eq!(
        selected_blocks(&workspace, cx).as_deref(),
        Some("second\n\nthird\n\nfourth")
    );
    // Back, and past where it began.
    press("shift-up", window, cx);
    press("shift-up", window, cx);
    press("shift-up", window, cx);
    assert_eq!(
        selected_blocks(&workspace, cx).as_deref(),
        Some("first\n\nsecond")
    );
    // An arrow alone lets go, and opens the block at that end.
    press("up", window, cx);
    assert_eq!(selected_blocks(&workspace, cx), None);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("first"));
    assert_eq!(text(&workspace, cx), THREE);

    // From the start of a block, upwards.
    edit("third", Caret::Start, &workspace, window, cx);
    press("shift-up", window, cx);
    assert_eq!(
        selected_blocks(&workspace, cx).as_deref(),
        Some("second\n\nthird")
    );
    // Escape lets go and changes nothing.
    press("escape", window, cx);
    assert_eq!(selected_blocks(&workspace, cx), None);
    assert_eq!(text(&workspace, cx), THREE);
}

#[gpui_kit::test]
fn a_plain_click_lets_go_of_the_blocks(cx: &mut TestAppContext) {
    let (_scratch, window, workspace) = open_note("blocks-let-go", THREE, cx);
    edit("second", Caret::End, &workspace, window, cx);
    press("shift-down", window, cx);
    assert!(selected_blocks(&workspace, cx).is_some());
    click_row(3, 20., &workspace, window, cx);
    assert_eq!(selected_blocks(&workspace, cx), None);
    assert_eq!(open_source(&workspace, cx).as_deref(), Some("fourth"));
    assert_eq!(text(&workspace, cx), THREE);
}
