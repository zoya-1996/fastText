//! Keeps the editor and the preview showing the same part of the document.
//!
//! The preview lays out one list row per top-level block, and the block map
//! knows which source lines each block covers. Whichever pane the user
//! scrolls leads; the other follows to the matching block. And where the
//! caret is put or text is typed, the preview shows that place beside it.

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::component::input::{BufferPoint, RopeExt as _};
use gpui_kit::*;

use super::Workspace;
use crate::document::Document;

/// How long editor movement after a preview scroll counts as its echo.
const ECHO_WINDOW: Duration = Duration::from_millis(250);

/// How near the bottom of the preview the place of the caret may be and
/// still be in view: what is at the very edge is as good as not seen, least
/// of all an empty line.
const FOLLOW_MARGIN: Pixels = px(72.);

/// How near the top it is put at the nearest.
const FOLLOW_HEAD: Pixels = px(28.);

/// How many frames the preview is given to measure the row the caret is in.
const FOLLOW_TRIES: u8 = 4;

#[derive(Default)]
pub(super) struct ScrollSync {
    /// While this lies in the future the preview is leading, and editor
    /// movement must not be sent back to it.
    preview_leads_until: Option<Instant>,
    /// Where the caret was last seen.
    caret: Option<usize>,
    /// What is known while a frame is drawn as well as between frames.
    seen: Rc<Seen>,
}

/// What of the editor the preview has been brought in step with, shared
/// with [`Workspace::caret_follower`], which works while a frame is drawn.
#[derive(Default)]
struct Seen {
    /// The source line last seen at the top of the editor.
    editor_top: Cell<Option<usize>>,
    /// Set from when the caret has moved until the frame after: the editor
    /// scrolls to keep the caret in view when it lays itself out, and the
    /// line at its top then is not one the user scrolled to.
    caret_led: Cell<bool>,
    /// Not zero from when the caret has moved until the preview shows
    /// where it is: how many frames are left to do that in.
    follow: Cell<u8>,
}

impl Workspace {
    /// Scrolls the preview to the block at the top of the editor, once the
    /// editor's top line has moved.
    pub(super) fn sync_preview_to_editor(&mut self, cx: &mut Context<Self>) {
        let document = self.active_document().read(cx);
        let Some(top) = document
            .editor()
            .read(cx)
            .visible_row_range()
            .map(|rows| rows.start)
        else {
            return;
        };
        // The caret has moved and no frame was drawn since: where the
        // editor ends up is seen then, and the preview follows the caret.
        if self.scroll_sync.seen.caret_led.get() {
            return;
        }
        if self.scroll_sync.seen.editor_top.replace(Some(top)) == Some(top) {
            return;
        }
        if self
            .scroll_sync
            .preview_leads_until
            .is_some_and(|until| Instant::now() < until)
        {
            return;
        }
        scroll_preview_to_line(document, top, cx);
    }

    /// Notes where the caret of the source editor is. Once it has moved in
    /// the split view, by a press, a key or typing, the preview is brought
    /// to show that place: see [`Self::caret_follower`].
    pub(super) fn note_caret(&mut self, cx: &mut Context<Self>) {
        let caret = self.active_document().read(cx).editor().read(cx).cursor();
        let moved = self
            .scroll_sync
            .caret
            .replace(caret)
            .is_some_and(|was| was != caret);
        if moved && self.view_mode == super::ViewMode::Split {
            self.scroll_sync.seen.follow.set(FOLLOW_TRIES);
            self.scroll_sync.seen.caret_led.set(true);
            // The follower is drawn with the workspace.
            cx.notify();
        }
    }

    /// What has the preview show where the caret is, in the split view.
    ///
    /// It is an element and not a step of some update, because of when it
    /// has to happen: after the editor has laid itself out, having
    /// scrolled to keep the caret in view, and before the preview lays out
    /// its rows. An element drawn between the two is prepainted then, in
    /// the same frame, and the preview is never seen anywhere else.
    pub(super) fn caret_follower(&self, document: &Entity<Document>) -> impl IntoElement + use<> {
        let seen = self.scroll_sync.seen.clone();
        let document = document.clone();
        canvas(
            move |_, window, cx| {
                let document = document.read(cx);
                if seen.caret_led.take() {
                    // Where keeping the caret in view has left the editor:
                    // not somewhere the user scrolled to, which the
                    // preview would be scrolled after.
                    let top = document.editor().read(cx).visible_row_range();
                    if let Some(top) = top {
                        seen.editor_top.set(Some(top.start));
                    }
                }
                let tries = seen.follow.get();
                if tries == 0 {
                    return;
                }
                match follow_caret(document, cx) {
                    Followed::Done => seen.follow.set(0),
                    // The preview says when it has caught up, and a frame
                    // is drawn then.
                    Followed::Behind => {}
                    Followed::Unmeasured => {
                        seen.follow.set(tries - 1);
                        window.request_animation_frame();
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0()
    }

    /// Makes scrolling the preview of `document` move its editor along.
    pub(super) fn install_preview_scroll_handler(
        &mut self,
        document: &Entity<Document>,
        cx: &mut Context<Self>,
    ) {
        let workspace = cx.weak_entity();
        let target = document.downgrade();
        let list = document.read(cx).preview().read(cx).list_state().clone();
        list.set_scroll_handler(move |_, window, cx| {
            let (workspace, target) = (workspace.clone(), target.clone());
            // The list is still mid-scroll here; read it once it has settled.
            window.defer(cx, move |_, cx| {
                _ = workspace.update(cx, |this, cx| {
                    if let Some(document) = target.upgrade() {
                        this.sync_editor_to_preview(&document, cx);
                    }
                });
            });
        });
    }

    fn sync_editor_to_preview(&mut self, document: &Entity<Document>, cx: &mut Context<Self>) {
        if self.view_mode != super::ViewMode::Split
            || self.active_document().entity_id() != document.entity_id()
        {
            return;
        }
        let Some(line) = preview_top_line(document.read(cx), cx) else {
            return;
        };
        self.scroll_sync.preview_leads_until = Some(Instant::now() + ECHO_WINDOW);
        scroll_editor_to_line(document, line, cx);
    }

    /// Scrolls the visible panes of the active document down by `distance`.
    pub fn scroll_by(&mut self, distance: Pixels, cx: &mut Context<Self>) {
        if self.view_mode == super::ViewMode::Live {
            let live = self.active_live().clone();
            live.update(cx, |live, cx| live.scroll_by(distance, cx));
            return;
        }
        let document = self.active_document().read(cx);
        document.preview().read(cx).list_state().scroll_by(distance);
        let editor = document.editor().clone();
        editor.update(cx, |editor, cx| {
            editor.scroll_by_y_f64(-f64::from(f32::from(distance)), cx);
        });
        cx.notify();
    }

    /// Shows a heading at the top of whichever panes are visible.
    pub fn jump_to_line(
        &mut self,
        offset: usize,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.view_mode == super::ViewMode::Live {
            let live = self.active_live().clone();
            live.update(cx, |live, cx| live.scroll_to_offset(offset, cx));
            return;
        }
        let document = self.active_document().clone();
        if self.view_mode != super::ViewMode::Preview {
            document.update(cx, |document, cx| {
                document.reveal_offset(offset, window, cx)
            });
            scroll_editor_to_line(&document, line, cx);
        }
        // Remember the line, so the editor moving does not scroll the
        // preview a second time; and the caret, which went there with it:
        // the heading is at the top of both panes, and stays there.
        self.scroll_sync.seen.editor_top.set(Some(line));
        self.scroll_sync.caret = Some(document.read(cx).editor().read(cx).cursor());
        self.scroll_sync.seen.follow.set(0);
        self.scroll_sync.seen.caret_led.set(false);
        scroll_preview_to_line(document.read(cx), line, cx);
        cx.notify();
    }
}

/// How bringing the preview to the caret went.
enum Followed {
    /// The place is in view, or there is nothing to go by.
    Done,
    /// The preview has yet to show the text as it is now.
    Behind,
    /// The row has yet to be measured: the next frame knows.
    Unmeasured,
}

/// Has the preview show where the caret of the editor is, if it does not:
/// at the height the caret is at, so that the two are side by side.
///
/// A place that is in view already is left where it is: the preview does
/// not move for every press in the editor, only when what is pressed or
/// typed would otherwise not be seen.
fn follow_caret(document: &Document, cx: &App) -> Followed {
    if document.preview_is_behind() {
        return Followed::Behind;
    }
    let editor = document.editor().read(cx);
    let list = document.preview().read(cx).list_state().clone();
    let blocks = document.blocks();
    let viewport = list.viewport_bounds();
    let Some(caret) = editor.prepaint_caret_geometry() else {
        return Followed::Done;
    };
    if blocks.is_empty()
        || blocks.len() != list.item_count()
        || viewport.size.height <= FOLLOW_MARGIN + FOLLOW_HEAD
    {
        return Followed::Done;
    }

    // The row the caret is in, and how far down it: by the rows the editor
    // wraps the block into, which a long line has many of. A blank line
    // under a block is its end.
    let offset = editor.cursor();
    let text = editor.text();
    let line = text.offset_to_position(offset).line as usize;
    let Some((block, _)) = blocks.block_at_line(line) else {
        return Followed::Done;
    };
    let Some((first, last)) = blocks.lines_of(block) else {
        return Followed::Done;
    };
    let rows = editor.display_map();
    let column = offset.saturating_sub(text.line_start_offset(line));
    let row = rows
        .buffer_pos_to_display_pos(BufferPoint::new(line, column))
        .row;
    let start = rows.buffer_line_to_display_row(first);
    let end = rows
        .buffer_line_to_display_row_range(last)
        .map_or(start + 1, |rows| rows.end)
        .max(start + 1);
    let fraction = if row >= end {
        1.
    } else {
        (row.saturating_sub(start) as f32 + 0.5) / (end - start) as f32
    };

    let top = list.logical_scroll_top();
    if block >= top.item_ix {
        let Some(bounds) = list.bounds_for_item(block) else {
            return Followed::Unmeasured;
        };
        let place = bounds.top() + bounds.size.height * fraction;
        // A row that starts in view is seen from its first line; one cut
        // off by the top edge has to show well below it.
        let head = if bounds.top() >= viewport.top() {
            px(0.)
        } else {
            FOLLOW_HEAD
        };
        if place >= viewport.top() + head && place <= viewport.bottom() - FOLLOW_MARGIN {
            return Followed::Done;
        }
    }

    // Beside the caret, but never at the very edge.
    let beside = (caret.cursor_bounds().center().y - viewport.top())
        .clamp(FOLLOW_HEAD, viewport.size.height - FOLLOW_MARGIN);
    list.scroll_to(ListOffset {
        item_ix: block,
        offset_in_item: px(0.),
    });
    let Some(bounds) = list.bounds_for_item(block) else {
        list.scroll_to(top);
        return Followed::Unmeasured;
    };
    list.scroll_by(bounds.size.height * fraction - beside);
    Followed::Done
}

/// Puts the block containing `line` at the top of the preview, offset by how
/// far into the block the line is.
pub(super) fn scroll_preview_to_line(document: &Document, line: usize, cx: &App) {
    let list = document.preview().read(cx).list_state().clone();
    let blocks = document.blocks();
    if blocks.is_empty() || blocks.len() != list.item_count() {
        return;
    }
    let Some((block, fraction)) = blocks.block_at_line(line) else {
        list.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: px(0.),
        });
        return;
    };
    // Rows off screen have no measured height yet; their top is close enough.
    let offset_in_item = list
        .bounds_for_item(block)
        .map_or(px(0.), |bounds| bounds.size.height * fraction);
    list.scroll_to(ListOffset {
        item_ix: block,
        offset_in_item,
    });
}

/// The source line shown at the top of the preview.
pub(super) fn preview_top_line(document: &Document, cx: &App) -> Option<usize> {
    let list = document.preview().read(cx).list_state().clone();
    let blocks = document.blocks();
    if blocks.len() != list.item_count() {
        return None;
    }
    let top = list.logical_scroll_top();
    let fraction = list
        .bounds_for_item(top.item_ix)
        .filter(|bounds| bounds.size.height > px(0.))
        .map_or(0., |bounds| top.offset_in_item / bounds.size.height);
    blocks.line_in_block(top.item_ix, fraction)
}

fn scroll_editor_to_line(document: &Entity<Document>, line: usize, cx: &mut App) {
    let editor = document.read(cx).editor().clone();
    editor.update(cx, |editor, cx| {
        let Some(line_height) = editor.line_height() else {
            return;
        };
        let row = editor.display_map().buffer_line_to_display_row(line);
        editor.set_scroll_y_f64(-(f64::from(f32::from(line_height)) * row as f64), cx);
    });
}
