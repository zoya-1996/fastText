//! Selecting past the block the selection began in.
//!
//! Only the open block is an editor; the others are drawn text, which
//! cannot tell which character is under the pointer. So a selection that
//! leaves its block selects whole blocks, as in Notion: from the one it
//! began in to the one the pointer, a click with the shift key, or the
//! shift key with an arrow has reached. No block is open then, the blocks
//! are drawn as selected, and delete, cut and copy act on their source.

use super::*;

/// Blocks selected whole, by their place in `LiveEditor::blocks` while no
/// region is open. `anchor` is where the selection began, `head` where it
/// has been taken to; either may be above the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BlockSpan {
    pub(super) anchor: usize,
    pub(super) head: usize,
}

impl BlockSpan {
    fn blocks(self) -> std::ops::RangeInclusive<usize> {
        self.anchor.min(self.head)..=self.anchor.max(self.head)
    }
}

/// How far the pointer must be past the open block before a drag leaves it.
/// A drag that overshoots the end of a line a little still selects text.
const DRAG_LEAVES_BLOCK: Pixels = px(6.);
/// How far the pointer must have gone from where it was pressed before the
/// press is a drag that may leave its block: a hand does not hold still
/// for a press.
const DRAG_BEGINS: Pixels = px(4.);
/// How far the list scrolls for each move of a drag held past its edge, at
/// most.
const DRAG_SCROLL_STEP: Pixels = px(40.);

impl LiveEditor {
    /// The source of the blocks selected whole, if some are.
    pub fn selected_blocks_range(&self) -> Option<Range<usize>> {
        let span = self.selected_blocks?;
        let blocks = span.blocks();
        let first = self.blocks.get(*blocks.start())?;
        let last = self.blocks.get(*blocks.end())?;
        Some(first.range.start..last.range.end)
    }

    /// Whether the block at `ix` is drawn as selected.
    pub(super) fn is_block_selected(&self, ix: usize) -> bool {
        self.all_selected
            || self
                .selected_blocks
                .is_some_and(|span| span.blocks().contains(&ix))
    }

    /// Closes the open block and selects it whole, with every block from it
    /// to the one holding `other` (an offset of the document as it is).
    pub(super) fn select_from_region(
        &mut self,
        other: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(region) = self.region.as_ref() else {
            return;
        };
        let mut offsets = [region.range.start, other];
        let rows_before = self.rows_before(cx);
        self.settle_region_keeping(&mut offsets, window, cx);
        self.show_region(None, Caret::Start, rows_before, window, cx);
        let (Some(anchor), Some(head)) = (
            self.block_holding(offsets[0]),
            self.block_holding(offsets[1]),
        ) else {
            return;
        };
        self.all_selected = false;
        self.selected_blocks = Some(BlockSpan { anchor, head });
        self.list.scroll_to_reveal_item(head);
        cx.notify();
    }

    /// Takes the selection to the block at `ix`: from the open block, or
    /// from where the selection of blocks began. False with neither.
    pub(super) fn extend_selection_to(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.region.is_some() {
            let Some(start) = self.blocks.get(ix).map(|block| block.range.start) else {
                return false;
            };
            self.select_from_region(start, window, cx);
            return true;
        }
        let Some(span) = self.selected_blocks.as_mut() else {
            return false;
        };
        let ix = ix.min(self.blocks.len().saturating_sub(1));
        if span.head != ix {
            span.head = ix;
            // With no region open, a block's row is its place.
            self.list.scroll_to_reveal_item(ix);
            cx.notify();
        }
        true
    }

    /// The shift key with an arrow at the edge of the open block: the
    /// selection goes on into the block beyond, whole. False where the
    /// editor still has text to select that way, or there is no block.
    pub(super) fn select_past_edge(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(region) = self.region.as_ref() else {
            return false;
        };
        let editor = region.editor.read(cx);
        let at_edge = if forward {
            editor.cursor() >= editor.text().len()
        } else {
            editor.cursor() == 0
        };
        // Blocks above the region come before it in `blocks`, those below
        // after it.
        let beyond = if forward {
            Some(region.row)
        } else {
            region.row.checked_sub(1)
        };
        let Some(ix) = beyond.filter(|ix| at_edge && *ix < self.blocks.len()) else {
            return false;
        };
        self.extend_selection_to(ix, window, cx)
    }

    /// A key while blocks are selected. Delete takes them away; the shift
    /// key with an arrow moves the end of the selection; an arrow alone
    /// lets go and opens the block the selection ended at; any other key
    /// lets go of them and then does what it does. True when the key was
    /// spent here.
    pub(super) fn on_key_with_blocks_selected(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(span) = self.selected_blocks else {
            return false;
        };
        let modifiers = keystroke.modifiers;
        if modifiers.platform || modifiers.control {
            // Copy, cut and select all are actions; see `with_keys`.
            return false;
        }
        match keystroke.key.as_str() {
            "backspace" | "delete" => {
                self.delete_selected_blocks(window, cx);
                true
            }
            "up" | "down" if modifiers.shift => {
                let ix = if keystroke.key == "up" {
                    span.head.saturating_sub(1)
                } else {
                    span.head + 1
                };
                self.extend_selection_to(ix, window, cx);
                true
            }
            "up" | "down" if !modifiers.alt => {
                let up = keystroke.key == "up";
                let (top, bottom) = (*span.blocks().start(), *span.blocks().end());
                let ix = if up { top } else { bottom };
                self.let_go_of_all(cx);
                if let Some(block) = self.blocks.get(ix) {
                    let start = block.range.start;
                    let caret = if up { Caret::Start } else { Caret::End };
                    self.edit_at(start, caret, window, cx);
                }
                true
            }
            _ => {
                self.let_go_of_all(cx);
                false
            }
        }
    }

    /// Puts the source of the selected blocks on the clipboard.
    pub(super) fn copy_selected_blocks(&self, cx: &mut Context<Self>) {
        let Some(range) = self.selected_blocks_range() else {
            return;
        };
        let text = self.document.read(cx).text(cx);
        if let Some(source) = text.get(range) {
            cx.write_to_clipboard(ClipboardItem::new_string(source.to_string()));
        }
    }

    /// Takes the selected blocks away, as one change undo brings back, and
    /// puts the caret where they were.
    pub(super) fn delete_selected_blocks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(span) = self.selected_blocks.take() else {
            return;
        };
        let text = self.document.read(cx).text(cx);
        let ranges: Vec<Range<usize>> = self.blocks.iter().map(|b| b.range.clone()).collect();
        let Some(range) = blocks_removal(&text, &ranges, span.blocks()) else {
            return;
        };
        if range.start == 0 && range.end >= text.len() {
            self.delete_all(window, cx);
            return;
        }
        let at = range.start;
        self.document.update(cx, |document, cx| {
            document.apply_edit(
                TextEdit {
                    range,
                    replacement: String::new(),
                    selection: at..at,
                },
                window,
                cx,
            );
            document.seal_history(cx);
        });
        self.reload(cx);
        self.edit_at(at, Caret::Document(at), window, cx);
    }

    /// While a press that may select is held: past the edge of the open
    /// block it selects blocks whole, and with blocks selected it moves the
    /// end of the selection to the block under the pointer.
    pub(super) fn on_pointer_move_for_blocks(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.dragging || event.pressed_button != Some(MouseButton::Left) {
            self.dragging = false;
            return;
        }
        if self.blocks.is_empty() || self.picture_drag.is_some() {
            return;
        }
        // A press is a drag only once the pointer has gone somewhere.
        let gone = event.position - self.dragged_from;
        if self.selected_blocks.is_none() && gone.x.abs().max(gone.y.abs()) < DRAG_BEGINS {
            return;
        }
        let y = event.position.y;
        if self.region.is_some() {
            let Some(region) = self.region.as_ref() else {
                return;
            };
            // Where the block is. A press that opened it has yet to be
            // made on its editor, and until then it may not be where it
            // was pressed: the block that was open before takes another
            // height as it closes, more by lines where the address of a
            // link showed in it, and what is below moves by as much. The
            // pointer, which had not moved, was then found far outside of
            // the block, and the least move of the hand selected blocks
            // whole (the user asked why a press sometimes selected all of
            // a text). Until the press has brought the block back under
            // the pointer (`take_click`), the block is where it was
            // pressed.
            let pressed = self
                .pending_click
                .as_ref()
                .and_then(|click| click.row_bounds);
            let Some(bounds) = pressed.or_else(|| self.list.bounds_for_item(region.row)) else {
                return;
            };
            if y >= bounds.top() - DRAG_LEAVES_BLOCK && y < bounds.bottom() + DRAG_LEAVES_BLOCK {
                return;
            }
            let region_row = region.row;
            self.scroll_while_dragging(y, cx);
            let Some(row) = self.row_under(y) else {
                return;
            };
            let ix = match self.row(row) {
                Row::Block(ix) => ix,
                Row::Region => return,
                // Under the last block, which is above the region unless
                // the region is the last.
                Row::Footer if region_row < self.blocks.len() => self.blocks.len() - 1,
                Row::Footer => return,
            };
            self.extend_selection_to(ix, window, cx);
        } else if self.selected_blocks.is_some() {
            self.scroll_while_dragging(y, cx);
            if let Some(row) = self.row_under(y) {
                self.extend_selection_to(row, window, cx);
            }
        }
    }

    /// The row under the height `y` of the window, among those laid out;
    /// the first or last of them above or below them all.
    fn row_under(&self, y: Pixels) -> Option<usize> {
        let rows = self.row_ids().len();
        let start = self
            .list
            .logical_scroll_top()
            .item_ix
            .min(rows.saturating_sub(1));
        let mut last = None;
        for row in start..rows {
            let Some(bounds) = self.list.bounds_for_item(row) else {
                break;
            };
            if y < bounds.top() {
                return Some(last.unwrap_or(row));
            }
            if y < bounds.bottom() {
                return Some(row);
            }
            last = Some(row);
        }
        last.or(Some(start))
    }

    /// Scrolls a little towards the pointer when a drag is held past the
    /// top or bottom of the list.
    fn scroll_while_dragging(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let viewport = self.list.viewport_bounds();
        let distance = if y < viewport.top() {
            -(viewport.top() - y).min(DRAG_SCROLL_STEP)
        } else if y > viewport.bottom() {
            (y - viewport.bottom()).min(DRAG_SCROLL_STEP)
        } else {
            return;
        };
        self.list.scroll_by(distance);
        cx.notify();
    }

    /// The block holding `offset`, or the first one after it; the last
    /// past them all.
    fn block_holding(&self, offset: usize) -> Option<usize> {
        self.blocks
            .iter()
            .position(|block| offset <= block.range.end)
            .or_else(|| self.blocks.len().checked_sub(1))
    }
}

/// What to take out of `text` to take away the blocks `selected` of
/// `blocks` (their ranges, in order) with the blank lines that set one of
/// them apart: the more of the two runs around them stays, so that what
/// was above and what was below are set apart as much as they were.
fn blocks_removal(
    text: &str,
    blocks: &[Range<usize>],
    selected: std::ops::RangeInclusive<usize>,
) -> Option<Range<usize>> {
    let first = blocks.get(*selected.start())?;
    let last = blocks.get(*selected.end())?;
    let before = selected
        .start()
        .checked_sub(1)
        .and_then(|ix| blocks.get(ix))
        .map(|block| block.end..first.start);
    let after = blocks
        .get(selected.end() + 1)
        .map(|block| last.end..block.start);
    let blank = |range: &Range<usize>| {
        text.get(range.clone())
            .is_some_and(|between| between.trim().is_empty())
    };
    Some(match (before.filter(blank), after.filter(blank)) {
        (Some(before), Some(after)) if before.len() >= after.len() => first.start..after.end,
        (Some(before), Some(_)) => before.start..last.end,
        // The last blocks go with the gap above them, and the first with
        // the gap below; what ends the document stays.
        (Some(before), None) if *selected.end() + 1 == blocks.len() => before.start..last.end,
        (None, Some(after)) if *selected.start() == 0 => first.start..after.end,
        _ => first.start..last.end,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn removed(text: &str, selected: std::ops::RangeInclusive<usize>) -> String {
        // Blocks of these tests are their lines that are not blank.
        let mut blocks = Vec::new();
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            let content = line.trim_end_matches('\n');
            if !content.is_empty() {
                blocks.push(start..start + content.len());
            }
            start += line.len();
        }
        let range = blocks_removal(text, &blocks, selected).expect("blocks");
        let mut text = text.to_string();
        text.replace_range(range, "");
        text
    }

    #[test]
    fn blocks_in_the_middle_go_with_the_gap_on_one_side() {
        assert_eq!(removed("A\n\nB\n\nC\n", 1..=1), "A\n\nC\n");
        assert_eq!(removed("A\n\nB\n\nC\n\nD\n", 1..=2), "A\n\nD\n");
    }

    #[test]
    fn the_wider_gap_stays() {
        assert_eq!(removed("A\n\n\n\nB\nC\n", 1..=1), "A\n\n\n\nC\n");
        assert_eq!(removed("- a\n- b\n\nPara\n", 1..=1), "- a\n\nPara\n");
    }

    #[test]
    fn the_first_or_last_blocks_go_with_the_gap_beside_them() {
        assert_eq!(removed("A\n\nB\n\nC\n", 0..=0), "B\n\nC\n");
        assert_eq!(removed("A\n\nB\n\nC\n", 2..=2), "A\n\nB\n");
        assert_eq!(removed("A\n\nB\n\nC\n", 1..=2), "A\n");
    }
}
