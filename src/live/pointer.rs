//! What the pointer does in the live view: a press on a block opens it
//! with the caret where the press was, a press on a blank line puts the
//! caret on that line, and a drag selects.

use super::*;

/// How far apart two presses may be and still be on the same place.
const SAME_PLACE: Pixels = px(4.);

/// The letter of the block that is open which a press was on.
#[derive(Debug, Clone, Copy)]
pub(super) struct PressedLetter {
    /// Where the press was.
    pub(super) position: Point<Pixels>,
    /// Where the letter is in what the block says, see [`Region::written`].
    pub(super) place: usize,
    /// How long what the block says was then: a place in it is one in
    /// that text.
    pub(super) said: usize,
    /// Whether the pointer was on the letter as it is drawn, and not
    /// beside the line it is the nearest letter of.
    pub(super) on_it: bool,
}

impl LiveEditor {
    pub(super) fn on_block_mouse_down(
        &mut self,
        id: u64,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // With the command key held, the press is for a link. One of the
        // controls of a table may reach over this block.
        //
        // The right button opens the block as the left one does, and is
        // then pressed again on the editor that takes the block's place:
        // the editor puts the caret there and brings up its menu, which is
        // where what can be done to the text is.
        let asks_for_menu = event.button == MouseButton::Right;
        if !(event.button == MouseButton::Left || asks_for_menu)
            || event.modifiers.platform
            || self.on_table_control(event.position)
            || self.on_picture_control(event.position)
        {
            return;
        }
        let Some(ix) = self.blocks.iter().position(|block| block.id == id) else {
            return;
        };
        cx.stop_propagation();
        window.prevent_default();
        // With the shift key, a press on another block takes the selection
        // there, whole blocks at a time; see `selection`.
        if event.modifiers.shift && !asks_for_menu && self.extend_selection_to(ix, window, cx) {
            return;
        }
        // A picture is picked up by a press, and opened as source by two;
        // see `picture`.
        let opens = event.click_count >= 2 || asks_for_menu;
        if self.blocks[ix].picture.is_some() && !(opens && !asks_for_menu) {
            self.select_picture(id, window, cx);
            return;
        }
        self.deselect_picture(cx);
        let row = match &self.region {
            Some(region) if ix >= region.row => ix + 1,
            _ => ix,
        };
        let row_bounds = self.list.bounds_for_item(row);
        let block = &self.blocks[ix];
        if let (Some((marker, checked)), Some(bounds)) = (block.task.clone(), row_bounds) {
            // The checkbox leads the first line of the item, under the room
            // left for blank lines above it.
            let left = bounds.left() + self.options.margin;
            let line = self.options.font_size * preview::line_height(self.options.spacing);
            let top = bounds.top() + self.space_above(block.range.start);
            let on_checkbox = event.position.x >= left - CHECKBOX_SLACK
                && event.position.x <= left + self.options.font_size + CHECKBOX_SLACK
                && event.position.y >= top - CHECKBOX_SLACK
                && event.position.y <= top + line + CHECKBOX_SLACK;
            if on_checkbox && !asks_for_menu {
                self.toggle_task(marker, !checked, window, cx);
                return;
            }
        }
        // A press in the room above the block is on one of the blank lines
        // it stands for: the caret goes to that line, not into the block.
        if let Some(bounds) = row_bounds
            && !asks_for_menu
            && let Some(line) =
                self.blank_line_under(self.blocks[ix].range.start, bounds, event.position, cx)
        {
            self.edit_blank_line(line, window, cx);
            return;
        }
        if asks_for_menu {
            self.pending_button = MouseButton::Right;
        }
        let block = &self.blocks[ix];
        let caret = match self.cell_near(id, event.position) {
            // In a table, the cell that was pressed on opens.
            Some((row, column)) if block.table.is_some() => Caret::Cell {
                row,
                column,
                at: CellCaret::Pointer {
                    position: event.position,
                    row_bounds,
                },
            },
            _ => Caret::Pointer {
                position: event.position,
                row_bounds,
            },
        };
        let offset = block.range.start;
        if asks_for_menu || event.click_count > 1 {
            self.pressed_link = None;
        } else {
            self.note_pressed_link(event.position);
        }
        self.edit_at(offset, caret, window, cx);
    }

    /// A press on the block being edited. In the room above it, it is on
    /// one of the blank lines there, as above any other block; anywhere
    /// else it is the editor's.
    pub(super) fn on_region_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.button != MouseButton::Left
            || event.modifiers.platform
            || self.on_table_control(event.position)
        {
            return false;
        }
        let Some(region) = self.region.as_ref() else {
            return false;
        };
        let line = self.list.bounds_for_item(region.row).and_then(|bounds| {
            self.blank_line_under(region.range.start, bounds, event.position, cx)
        });
        let Some(line) = line else {
            return false;
        };
        cx.stop_propagation();
        window.prevent_default();
        self.edit_blank_line(line, window, cx);
        true
    }

    /// A press on the space kept under the text. The blank lines that end
    /// the document are at the top of it: on one of them the caret goes to
    /// that line, and under them a paragraph is started.
    pub(super) fn on_footer_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rooms = self.rooms_at_end();
        let room = self.room_height();
        let footer = self.row_ids().len() - 1;
        let nth = self.list.bounds_for_item(footer).and_then(|bounds| {
            let into = event.position.y - bounds.top();
            (rooms > 0 && into >= px(0.) && into < room * rooms as f32)
                .then(|| ((into / room) as usize).min(rooms - 1))
        });
        let text = self.document.read(cx).text(cx);
        let line = nth.and_then(|nth| match self.empty_paragraph_at_end(&text) {
            Some(_) => Some(BlankLine::Under(nth)),
            None => markdown::blank_line_at_end(&text, nth).map(BlankLine::At),
        });
        match line {
            Some(line) => self.edit_blank_line(line, window, cx),
            None => self.append_paragraph(window, cx),
        }
    }

    /// A press no row took. In the empty space under a short document it
    /// starts a paragraph at the end, as a press right under the text does.
    pub(super) fn on_background_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The last row is the space kept under the text.
        let last_row = self.row_ids().len() - 1;
        let under_the_text = self
            .list
            .bounds_for_item(last_row)
            .is_some_and(|row| event.position.y >= row.bottom())
            && self.list.viewport_bounds().contains(&event.position);
        // The handle of a picture lets its press through, for the drag
        // that may follow; it is not a press on the page.
        if self.on_picture_control(event.position) {
            return;
        }
        self.deselect_picture(cx);
        if under_the_text {
            cx.stop_propagation();
            window.prevent_default();
            self.append_paragraph(window, cx);
        }
    }

    /// Rewrites the `[ ]` of a task item, as its own undo step.
    pub(super) fn toggle_task(
        &mut self,
        marker: Range<usize>,
        checked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows_before = self.rows_before(cx);
        // Closing the region may move the marker.
        let start = self.settle_region(marker.start, window, cx);
        let marker = start..start + marker.len();
        self.document.update(cx, |document, cx| {
            document.apply_edit(
                TextEdit {
                    range: marker.clone(),
                    replacement: if checked { "[x]" } else { "[ ]" }.to_string(),
                    selection: marker.end..marker.end,
                },
                window,
                cx,
            );
            document.seal_history(cx);
        });
        self.show_region(None, Caret::Start, rows_before, window, cx);
    }

    /// Notes the letter a first press is on, for the second press that may
    /// follow it; see [`Self::aim_double_press`].
    pub(super) fn note_pressed_letter(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left || event.click_count != 1 {
            return;
        }
        self.pressed_letter = None;
        let Some(region) = self
            .region
            .as_ref()
            .filter(|_| self.pending_click.is_none())
        else {
            return;
        };
        let editor = region.editor.clone();
        let Some(letter) = crate::double_press::letter_under(&editor, event.position, window, cx)
        else {
            return;
        };
        let Some(region) = self.region.as_ref() else {
            return;
        };
        // The editor answers with the first letter of a line for a press
        // in the margin before it: whether the pointer is on the letter
        // is told by where the letter is drawn.
        let on_it = {
            let state = editor.read(cx);
            let value = state.value();
            let long = value
                .get(letter..)
                .and_then(|rest| rest.chars().next())
                .map_or(0, char::len_utf8);
            // A letter a line wraps at is told as reaching into the next.
            let on_one_line = |drawn: &Bounds<Pixels>| {
                state
                    .line_height()
                    .is_some_and(|line| drawn.size.height < line * 1.5)
            };
            state
                .range_to_bounds(&(letter..letter + long))
                .filter(on_one_line)
                .is_some_and(|drawn| drawn.contains(&event.position))
        };
        self.pressed_letter = Some(PressedLetter {
            position: event.position,
            place: region.letter_place(letter, cx),
            said: region.written(cx).0.len(),
            on_it,
        });
    }

    /// Has the second press of two on the block that is open select the
    /// word of the letter under the pointer, which the editor by itself
    /// does not always; see [`crate::double_press`]. Not a press on what
    /// is drawn over the block, a menu or the card of a link, nor one
    /// that has yet to be made on the editor of a block it opened.
    ///
    /// The word is that of the letter the first press was on. The marks
    /// of what that press was in may have come out since, where the second
    /// press was slow to come, and moved the letter out from under the
    /// pointer: it is the word that was pressed all the same.
    ///
    /// Answers whether it took the press, which is then made again.
    pub(super) fn aim_double_press(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.pending_click.is_some()
            || self.on_table_control(event.position)
            || self.on_picture_control(event.position)
            || self.on_slash_menu(event.position)
            || self.on_link_card(event.position)
        {
            return false;
        }
        let Some(region) = self.region.as_ref() else {
            return false;
        };
        let editor = region.editor.clone();
        // The letter of the first press, if this press is where that was
        // and the block says what it said.
        let first = self.pressed_letter.filter(|pressed| {
            let gone = event.position - pressed.position;
            gone.x.abs().max(gone.y.abs()) <= SAME_PLACE
                && region.written(cx).0.len() == pressed.said
        });
        let letter = first.map(|pressed| region.shown_offset(pressed.place, cx));
        crate::double_press::aim_at(&editor, event, letter, window, cx)
    }

    /// Repeats the press that opened the region on its editor, once the
    /// editor has been laid out, so the caret lands under the pointer and a
    /// drag selects.
    pub(super) fn repeat_click_when_laid_out(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            for _ in 0..LAYOUT_ATTEMPTS {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let Poll::Ready(click) = this.update(cx, |this, cx| this.take_click(cx))? else {
                    continue;
                };
                let Some((position, released)) = click else {
                    break;
                };
                // Outside of any update of this view: the events reach its
                // own listeners too.
                // The button that opened the block. The right one came up
                // long before there was an editor to see it; the menu
                // shows when it does.
                let button = this.update(cx, |this, _| {
                    std::mem::replace(&mut this.pending_button, MouseButton::Left)
                })?;
                let released = released || button == MouseButton::Right;
                cx.update(|window, cx| {
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button,
                            position,
                            modifiers: Modifiers::default(),
                            click_count: 1,
                            first_mouse: false,
                        }),
                        cx,
                    );
                    if released {
                        window.dispatch_event(
                            PlatformInput::MouseUp(MouseUpEvent {
                                button,
                                position,
                                modifiers: Modifiers::default(),
                                click_count: 1,
                            }),
                            cx,
                        );
                    }
                })?;
                this.update(cx, |this, cx| {
                    if released {
                        this.enter_pressed_link(cx);
                    }
                    this.accept_caret_place(cx)
                })?;
                break;
            }
            this.update(cx, |this, cx| {
                this.pending_click = None;
                // Drawn again: a press that never landed left the block
                // without the focus, which it is given as it is drawn.
                cx.notify();
            })
        })
        .detach_and_log_err(cx);
    }

    /// Takes the press waiting to be repeated: where to press, and whether
    /// the button has come up since. Pending until the editor is laid out
    /// where the block it replaces was.
    pub(super) fn take_click(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Poll<Option<(Point<Pixels>, bool)>> {
        let (Some(click), Some(region)) = (self.pending_click.as_mut(), self.region.as_ref())
        else {
            return Poll::Ready(None);
        };
        let laid_out = region.editor.read(cx).line_height().is_some();
        let Some(bounds) = self.list.bounds_for_item(region.row).filter(|_| laid_out) else {
            return Poll::Pending;
        };

        // Closing the block that was open changed its height, and with it
        // where everything below it is. What was pressed stays put.
        if let Some(old) = click.row_bounds.filter(|_| !click.pinned) {
            click.pinned = true;
            let moved = bounds.top() - old.top();
            if moved.abs() > px(0.5) {
                self.list.scroll_by(moved);
                cx.notify();
                return Poll::Pending;
            }
        }

        if region.table.is_some() {
            // The table is laid out as it was; the caret goes where the
            // press was, or to the nearest place in the cell's text.
            let click_position = click.position;
            let released = click.released;
            let Some(text) = self.open_cell_box() else {
                return Poll::Pending;
            };
            let position = point(
                click_position.x.clamp(
                    text.left() + px(1.),
                    (text.right() - px(1.)).max(text.left() + px(1.)),
                ),
                click_position.y.clamp(
                    text.top() + px(1.),
                    (text.bottom() - px(1.)).max(text.top() + px(1.)),
                ),
            );
            self.pending_click = None;
            return Poll::Ready(Some((position, released)));
        }

        // The source is laid out differently from what was pressed on; aim
        // for the same share of the way down the row.
        let fraction = match click.row_bounds {
            Some(old) if old.size.height > px(0.) => {
                ((click.position.y - old.top()) / old.size.height).clamp(0., 1.)
            }
            _ => 0.,
        };
        let position = point(
            click.position.x,
            bounds.top() + px(1.) + (bounds.size.height - px(2.)).max(px(0.)) * fraction,
        );
        let released = click.released;
        self.pending_click = None;
        Poll::Ready(Some((position, released)))
    }

    /// Takes the caret to be in view where it is, as after a press put it
    /// there: nobody wants what they pressed on to move.
    pub(super) fn accept_caret_place(&mut self, cx: &App) {
        // Opening a table brought up its bar of commands, over the bottom
        // of the page. Whether the cell is still in view is looked at again.
        let region = self.region.as_ref().filter(|region| region.table.is_none());
        self.revealed_caret = region.map(|region| {
            let editor = region.editor.read(cx);
            (
                region.editor.entity_id(),
                editor.cursor(),
                editor.text().len(),
            )
        });
    }

    /// Brings the caret of a region that was just opened into view once
    /// its row has a place. The row reports that itself when it is painted
    /// (see `render_region`), which a row outside the viewport is not.
    pub(super) fn reveal_caret_when_laid_out(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.region.as_ref().map(|region| region.editor.entity_id()) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            for _ in 0..LAYOUT_ATTEMPTS {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let done = this.update(cx, |this, cx| {
                    let Some(region) = this
                        .region
                        .as_ref()
                        .filter(|region| region.editor.entity_id() == editor)
                    else {
                        return true;
                    };
                    if this.list.bounds_for_item(region.row).is_none() {
                        return false;
                    }
                    this.revealed_caret = None;
                    this.keep_caret_visible(cx);
                    true
                })?;
                if done {
                    break;
                }
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    /// Scrolls the caret back into view after it moved or the text changed.
    /// Scrolling the view away from a resting caret is left alone.
    ///
    /// The caret's place is worked out from the list and the text rather
    /// than taken from where the editor was drawn: the list draws a focused
    /// row that is out of view below the rows that are in view, which is
    /// not where it is.
    pub(super) fn keep_caret_visible(&mut self, cx: &mut Context<Self>) {
        let Some(region) = self.region.as_ref() else {
            return;
        };
        let editor = region.editor.read(cx);
        let state = (
            region.editor.entity_id(),
            editor.cursor(),
            editor.text().len(),
        );
        if self.revealed_caret.replace(state) == Some(state) {
            return;
        }
        // A press put the caret where it is, in plain sight. Scrolling now
        // would move what was pressed away from under the pointer.
        let pressed = self
            .pressed_at
            .is_some_and(|at| at.elapsed() < PRESS_SETTLES);
        if pressed && (region.table.is_none() || self.pending_click.is_some()) {
            if region.table.is_some() {
                // Looked at again once the press has been repeated.
                self.revealed_caret = None;
            }
            return;
        }
        let Some(row) = self.list.bounds_for_item(region.row) else {
            // The row is above everything in view. Bring it in; the next
            // frame finds the caret in it.
            self.list.scroll_to_reveal_item(region.row);
            self.revealed_caret = None;
            cx.notify();
            return;
        };
        let style = SourceStyle::of_region(region, self.options);
        let line_height = editor
            .line_height()
            .unwrap_or_else(|| (style.size * style.line_height).round());
        let caret_row = {
            let point = editor.text().offset_to_point(editor.cursor());
            let point = BufferPoint::new(point.row, point.column);
            editor.display_map().buffer_pos_to_display_pos(point).row
        };
        let text_top = if region.table.is_some() {
            let Some(top) = self.open_cell_top() else {
                // Where the cell is shows once the table has been drawn.
                self.revealed_caret = None;
                return;
            };
            top
        } else {
            self.space_above(region.range.start) + style.padding.0
        };
        let caret = Bounds::new(
            point(
                row.left(),
                row.top() + text_top + line_height * caret_row as f32,
            ),
            size(row.size.width, line_height),
        );
        let viewport = self.list.viewport_bounds();
        // A cell that was pressed moves only if the bar of table commands
        // came up over it, and then no further than into view.
        let margin = if pressed {
            table::CELL_EDGE
        } else {
            CARET_MARGIN.min(viewport.size.height / 4.)
        };
        let distance = if caret.top() < viewport.top() + margin {
            caret.top() - viewport.top() - margin
        } else if caret.bottom() > viewport.bottom() - margin {
            caret.bottom() - viewport.bottom() + margin
        } else {
            return;
        };
        self.list.scroll_by(distance);
        cx.notify();
    }
}
