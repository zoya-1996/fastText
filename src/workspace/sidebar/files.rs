//! The sidebar's list of files: the ones opened one by one, with a tab or
//! put away, in the order they came into the list.

use super::*;
use crate::ui::{drags_out, row_close, unsaved_dot};
use crate::workspace::{
    Leave,
    chrome::{whole_name, with_gone},
};

/// What the rows of the list are grouped by, for the button the pointer
/// brings out on each.
const ROW: &str = "open-document";

impl Workspace {
    /// The files opened one by one, and the documents never saved: what
    /// the user is working with that is not of a folder. What is opened in
    /// a folder is shown there, and goes when the folder does; these stay,
    /// whichever folder comes and goes, and whether or not each has a tab
    /// just now.
    ///
    /// The button on a row takes the file out of the list; a right click
    /// on one that is open offers what its tab does.
    pub(super) fn render_single_files(&self, cx: &mut Context<Self>) -> AnyElement {
        // Each with its place in the list: the ones that have a tab and
        // the ones put away are listed among each other.
        let mut rows = self.open_file_rows(cx);
        rows.extend(self.shelved_file_rows(cx));
        rows.sort_by_key(|(place, _)| *place);
        v_flex()
            .id("open-documents")
            .test_support()
            .min_h_0()
            .flex_1()
            .child(self.render_files_head(cx))
            .child(
                v_flex()
                    .id("open-document-rows")
                    .test_support()
                    .track_focus(&self.sidebar.list_focus)
                    .key_context(OPEN_LIST_CONTEXT)
                    .on_action(cx.listener(|this, _: &Escape, window, cx| {
                        this.focus_active_pane(window, cx);
                    }))
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_1()
                    .text_sm()
                    .children(rows.into_iter().map(|(_, row)| row)),
            )
            // The room under the list is the way to one more, laid out as
            // the way to a folder is on the folder's tab; see `empty_state`.
            .child(
                empty_state(
                    "open-file-hint",
                    Icon::default().data(RAIL_OPEN),
                    "打开一个文件",
                    None,
                    Some(open_file_button().into_any_element()),
                    cx,
                )
                .flex_1()
                .min_h(px(160.))
                .test_support(),
            )
            .into_any_element()
    }

    /// What the list is called, with the ways to one more document and to
    /// closing several.
    fn render_files_head(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        pane_head()
            .justify_between()
            .pr_1p5()
            .child(pane_title("文件", cx))
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_0p5()
                    .child(
                        Button::new("new-document")
                            .ghost()
                            .xsmall()
                            .icon(Icon::default().data(NEW_FILE))
                            .tooltip_with_action("新建", &NewDocument, Some(WORKSPACE_CONTEXT))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.on_new_document(&NewDocument, window, cx);
                            })),
                    )
                    .child(
                        Button::new("close-open-documents")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Ellipsis)
                            .tooltip("关闭已保存的、全部关闭")
                            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                                this.show_close_all_menu(event.position(), window, cx);
                            })),
                    ),
            )
    }

    /// The rows of the files that have a tab, each with its place in the
    /// list. A press shows the document, and a second names it again.
    fn open_file_rows(&self, cx: &mut Context<Self>) -> Vec<(u64, AnyElement)> {
        let mut rename_field = self
            .renaming
            .as_ref()
            .filter(|renaming| renaming.place == RenamePlace::Row)
            .map(|renaming| {
                let input = renaming.input.clone();
                (
                    renaming.document.clone(),
                    self.render_rename_field(&input, cx),
                )
            });
        let mut rows = Vec::new();
        for (ix, open) in self.documents.iter().enumerate() {
            if open.of_folder {
                continue;
            }
            let (title, is_dirty, whole, is_gone, file) = {
                let document = open.document.read(cx);
                let title = document.title();
                let whole = with_gone(whole_name(&title, document.path()), document.gone());
                // What the row can be dragged out as: its file, where it
                // has one that is there.
                let file = document
                    .path()
                    .filter(|_| !document.is_gone())
                    .map(|path| path.to_path_buf());
                (title, document.is_dirty(), whole, document.is_gone(), file)
            };
            let field = rename_field
                .take_if(|(renamed, _)| renamed == &open.document)
                .map(|(_, field)| field);
            let renaming_here = field.is_some();
            let document = open.document.clone();
            let (close_target, menu_target) = (document.clone(), document.clone());
            let id = document.entity_id();
            let dragged_as = title.clone();
            let name = field.unwrap_or_else(|| {
                div()
                    .id(("open-document-name", id))
                    .flex_1()
                    .truncate()
                    .when(is_gone, |this| this.line_through())
                    .child(title)
                    .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
                    .into_any_element()
            });
            let remove = row_close(("close-open-document", id), ROW, cx).on_click(cx.listener(
                move |this, _, window, cx| {
                    // Out of the list, and its tab with it; not shown first.
                    cx.stop_propagation();
                    this.close_document(close_target.clone(), Leave::List, window, cx)
                        .detach_and_log_err(cx);
                },
            ));
            let state = FileRow {
                unsaved: is_dirty,
                put_away: false,
            };
            let row = file_row(("open-document", id), name, state, remove, cx)
                .when(ix == self.active, |this| {
                    this.bg(cx.theme().sidebar_accent)
                        .text_color(cx.theme().sidebar_accent_foreground)
                })
                // Out of the window, into another application; not while
                // its name is being written.
                .when_some(file.filter(|_| !renaming_here), |this, file| {
                    drags_out(this, file, false, dragged_as)
                })
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if renaming_here {
                        return;
                    }
                    if let Some(ix) = this.position_of(&document) {
                        this.activate(ix, window, cx);
                    }
                    // The document shows; the keys stay with the list, where
                    // Return renames it and Escape goes over to it.
                    window.focus(&this.sidebar.list_focus, cx);
                    // A double click names it again, as in the file manager.
                    if event.click_count() == 2 {
                        this.start_renaming(document.clone(), RenamePlace::Row, window, cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.show_closing_menu(&menu_target, true, event.position, window, cx);
                    }),
                );
            rows.push((open.place, row.into_any_element()));
        }
        rows
    }

    /// The rows of the files that have no tab just now: a press opens one
    /// where it stands. They are set back a little, as what is not in
    /// front.
    fn shelved_file_rows(&self, cx: &mut Context<Self>) -> Vec<(u64, AnyElement)> {
        self.shelf
            .iter()
            .map(|shelved| {
                let place = shelved.place;
                let whole = whole_name(&shelved.name, shelved.path.as_deref());
                let name = div()
                    .id(("shelved-document-name", place as usize))
                    .flex_1()
                    .truncate()
                    .child(shelved.name.clone())
                    .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
                    .into_any_element();
                let remove = row_close(("remove-shelved-document", place as usize), ROW, cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.remove_shelved(place, window, cx);
                    }));
                let state = FileRow {
                    // One never saved has its text kept here: the mark of
                    // what is not saved says so.
                    unsaved: shelved.draft.is_some(),
                    put_away: true,
                };
                let row = file_row(
                    ("shelved-document", place as usize),
                    name,
                    state,
                    remove,
                    cx,
                )
                .when_some(shelved.path.clone(), |this, file| {
                    drags_out(this, file, false, shelved.name.clone())
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_shelved(place, window, cx);
                }));
                (place, row.into_any_element())
            })
            .collect()
    }
}

/// What a row of the list shows of its file besides the name.
#[derive(Clone, Copy)]
struct FileRow {
    /// It has text that is in no file.
    unsaved: bool,
    /// It has no tab just now, and is drawn fainter.
    put_away: bool,
}

/// A row of the list: the file's picture, what it is called, and at its
/// end the mark of what is not saved, which gives way to the button that
/// takes the file out of the list when the pointer is over the row.
fn file_row(
    id: impl Into<ElementId>,
    name: AnyElement,
    state: FileRow,
    remove: Stateful<Div>,
    cx: &App,
) -> ListItem {
    let muted = cx.theme().muted_foreground;
    let picture = if state.put_away {
        muted.opacity(0.7)
    } else {
        muted
    };
    ListItem::new(id)
        .group(ROW)
        .w_full()
        .rounded(cx.theme().radius)
        .py_1()
        .pr_1()
        .pl_2()
        .child(
            h_flex()
                .gap_1p5()
                .min_w_0()
                .text_sm()
                .when(state.put_away, |this| this.text_color(muted))
                .child(Icon::new(IconName::FileText).small().text_color(picture))
                .child(name)
                .child(
                    div()
                        .flex_shrink_0()
                        .size_5()
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(state.unsaved, |this| this.child(unsaved_dot(ROW, cx)))
                        .child(remove.test_support().absolute().tooltip(|window, cx| {
                            Tooltip::new(REMOVE_FROM_LIST).build(window, cx)
                        })),
                ),
        )
}
