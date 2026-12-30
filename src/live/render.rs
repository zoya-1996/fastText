//! Drawing the live view: its rows, the block that is open among them,
//! and the keys the view takes before the editor of that block does.

use super::*;

impl LiveEditor {
    /// The room left above the block starting at `start` for the blank
    /// lines the user put there beyond the one between blocks: a line of
    /// body text each, which is what the preview draws for them (see
    /// [`markdown::show_blank_lines`]). A renderer would close them up, and
    /// then Return on an empty line would seem to do nothing.
    pub(super) fn space_above(&self, start: usize) -> Pixels {
        self.room_above(start) * self.rooms_above(start) as f32
    }

    /// The room one blank line is given: a line of text, as it is one line
    /// of the source. It was a line and the gap under a paragraph, an
    /// empty paragraph, and four of them were close to twice as high in
    /// the preview as in the source beside it.
    pub(super) fn room_height(&self) -> Pixels {
        self.options.font_size * preview::line_height(self.options.spacing)
    }

    /// The room a blank line between two items of a list is given: a line
    /// of text. A renderer sets the paragraphs of an item under each other
    /// without a gap, and that is what the preview has to make such a line
    /// of (see [`markdown::show_blank_lines`]).
    pub(super) fn list_room_height(&self) -> Pixels {
        self.options.font_size * preview::line_height(self.options.spacing)
    }

    /// The room given to each blank line above the block or region that
    /// starts at `start`.
    pub(super) fn room_above(&self, start: usize) -> Pixels {
        if self
            .row_starting_at(start)
            .is_some_and(|(_, in_list)| in_list)
        {
            self.list_room_height()
        } else {
            self.room_height()
        }
    }

    /// For the block or region that starts at `start`: how many blank
    /// lines are left above it on purpose, and whether they are lines of a
    /// list. Known from when the document was last parsed.
    pub(super) fn row_starting_at(&self, start: usize) -> Option<(usize, bool)> {
        match &self.region {
            Some(region) if region.range.start == start => Some((region.rooms, region.in_list)),
            _ => self
                .blocks
                .binary_search_by_key(&start, |block| block.range.start)
                .ok()
                .map(|ix| (self.blocks[ix].rooms, self.blocks[ix].in_list)),
        }
    }

    /// How many blank lines stand above the block starting at `start`
    /// beyond the one between blocks. An empty paragraph being written in
    /// counts as what is above: the lines between it and the block are the
    /// block's, less the two breaks that make the paragraph writable.
    pub(super) fn rooms_above(&self, start: usize) -> usize {
        // Asked for every row as it is drawn: answered from what was
        // counted when the document was parsed, not by reading it again.
        self.row_starting_at(start).map_or(0, |(rooms, _)| rooms)
    }

    /// How many blank lines end the document, each with room of its own at
    /// the top of the space kept under the text (see
    /// [`markdown::blank_lines_at_end`]). Under an empty paragraph being
    /// written in they are the lines after its own.
    pub(super) fn rooms_at_end(&self) -> usize {
        self.rooms_at_end
    }

    /// The empty paragraph being written in, if that is what is open.
    pub(super) fn empty_paragraph(&self) -> Option<Range<usize>> {
        let region = self.region.as_ref()?;
        (region.table.is_none() && region.range.is_empty()).then(|| region.range.clone())
    }

    /// The empty paragraph being written in, where nothing but blank lines
    /// is between it and the block that starts at `start` of `text`: the
    /// lines there are counted from it, not from the block above it.
    pub(super) fn empty_paragraph_above(&self, start: usize, text: &str) -> Option<Range<usize>> {
        let written = self.empty_paragraph()?;
        (written.start < start && text.get(written.end..start)?.trim().is_empty())
            .then_some(written)
    }

    /// The empty paragraph being written in, where nothing but blank lines
    /// follows it in `text`.
    pub(super) fn empty_paragraph_at_end(&self, text: &str) -> Option<Range<usize>> {
        let written = self.empty_paragraph()?;
        text.get(written.end..)?
            .trim()
            .is_empty()
            .then_some(written)
    }

    /// The blank line a press at `position` is on: one of those shown as
    /// room above the block or region that starts at `start` and is laid
    /// out in `bounds`. `None` for a press anywhere else.
    pub(super) fn blank_line_under(
        &self,
        start: usize,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
        cx: &App,
    ) -> Option<BlankLine> {
        let rooms = self.rooms_above(start);
        let room = self.room_above(start);
        let into = position.y - bounds.top();
        if rooms == 0 || into < px(0.) || into >= room * rooms as f32 {
            return None;
        }
        let nth = ((into / room) as usize).min(rooms - 1);
        let text = self.document.read(cx).text(cx);
        match self.empty_paragraph_above(start, &text) {
            // The room there is counted from the paragraph.
            Some(_) => Some(BlankLine::Under(nth)),
            None => markdown::blank_line_start(&text, start, nth).map(BlankLine::At),
        }
    }

    /// Puts the caret on a blank line, one of those left on purpose. The
    /// line is given a break of its own, so that what is written on it
    /// stands apart from what follows; left empty, it is as it was once the
    /// caret is gone (see [`markdown::settle_keeping_room`]).
    pub(super) fn edit_blank_line(
        &mut self,
        line: BlankLine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows_before = self.rows_before(cx);
        let length = |this: &Self, cx: &App| this.document.read(cx).editor().read(cx).text().len();
        let offset = match line {
            BlankLine::At(offset) => self.settle_region(offset, window, cx),
            BlankLine::Under(nth) => {
                let Some(written) = self.empty_paragraph() else {
                    return;
                };
                let before = length(self, cx);
                self.settle_region(written.start, window, cx);
                // Closing took one break away if the paragraph stays as a
                // line, and two if it went. Staying, it is the line where
                // it stood, and the ones under it follow; gone, they have
                // moved up into its place.
                let stays = before.saturating_sub(length(self, cx)) < 2;
                written.start + usize::from(stays) + nth
            }
        };
        // Whatever was worked out, the caret goes to the start of a line.
        let text = self.document.read(cx).text(cx);
        let mut offset = offset.min(text.len());
        while !text.is_char_boundary(offset) {
            offset -= 1;
        }
        let offset = text[..offset].rfind('\n').map_or(0, |at| at + 1);
        self.document.update(cx, |document, cx| {
            document.apply_edit(
                TextEdit {
                    range: offset..offset,
                    replacement: "\n".to_string(),
                    selection: offset..offset,
                },
                window,
                cx,
            );
            // Not an undo step of its own: it is there for what is typed.
            document.glue_next_change(cx);
        });
        self.show_region(Some(offset..offset), Caret::Start, rows_before, window, cx);
    }

    pub(super) fn render_row(
        &mut self,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let margin = self.options.margin;
        match self.row(row) {
            Row::Footer => div()
                .id("live-footer")
                // The blank lines that end the document have their room at
                // the top of it, as those above a block have above it.
                .h(FOOTER_HEIGHT + self.room_height() * self.rooms_at_end() as f32)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        // The press is spent here. Left to go on, it would
                        // reach the view itself, which takes the focus when
                        // pressed, and the new paragraph would be left
                        // without its caret.
                        cx.stop_propagation();
                        window.prevent_default();
                        this.on_footer_mouse_down(event, window, cx);
                    }),
                )
                .into_any_element(),
            Row::Region => self.render_region(window, cx),
            Row::Block(ix) => {
                // While text is looked for, the places it is at in this
                // block are painted behind what the block draws.
                self.mark_block(ix, cx);
                let marks = self.row_marks(ix, cx);
                let block = &self.blocks[ix];
                let id = block.id;
                if let Some(cells) = &block.table {
                    let cells = marks
                        .as_ref()
                        .and_then(|marks| marks.cells)
                        .unwrap_or(cells);
                    // A wash is the table's own to lay: it is no wider
                    // than the table, as the row is.
                    let wash = marks.as_ref().and_then(|marks| marks.wash(cx));
                    let table = self.render_table_block(id, cells, wash, window, cx);
                    let table = match marks {
                        Some(marks) => marks.over(table, false, cx),
                        None => table,
                    };
                    return div()
                        .id(("live-row", id as usize))
                        .group(table::TABLE_GROUP)
                        .relative()
                        .px(margin)
                        .pt(self.space_above(block.range.start))
                        .cursor_text()
                        .capture_any_mouse_down(cx.listener(
                            move |this, event: &MouseDownEvent, window, cx| {
                                this.on_block_mouse_down(id, event, window, cx)
                            },
                        ))
                        .child(self.selected_wash(table, ix, cx))
                        .child(self.row_canvas(id, false, cx))
                        .into_any_element();
                }
                let content = match (&block.raw, self.context_of(&block.node)) {
                    _ if block.picture.is_some() => {
                        let picture = block.picture.as_ref().expect("checked above");
                        self.render_picture(block, picture, cx)
                    }
                    (Some(raw), _) => div()
                        .pb(self.options.font_size)
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(self.options.font_size * 0.86)
                        .text_color(cx.theme().muted_foreground)
                        .child(raw.clone())
                        .into_any_element(),
                    (None, Some(context)) => marks
                        .as_ref()
                        .and_then(|marks| marks.node)
                        .unwrap_or(&block.node)
                        .render_with_id(
                            ("live-block", id as usize),
                            block.flow,
                            context,
                            window,
                            cx,
                        ),
                    (None, None) => div().into_any_element(),
                };
                let content = match marks {
                    Some(marks) => marks.over(content, true, cx),
                    None => content,
                };
                // The pointer says what a press would do: text that opens
                // to be written in shows the caret of text.
                let opens_on_a_press = block.picture.is_none();
                let item_gap = if block.tight.0 {
                    self.options.font_size * ITEM_GAP
                } else {
                    px(0.)
                };
                let space_above = self.space_above(block.range.start);
                div()
                    .id(("live-row", id as usize))
                    .px(margin)
                    .pt(item_gap + space_above)
                    .when(opens_on_a_press, |this| this.cursor_text())
                    .capture_any_mouse_down(cx.listener(
                        move |this, event: &MouseDownEvent, window, cx| {
                            this.on_block_mouse_down(id, event, window, cx)
                        },
                    ))
                    .child(self.selected_wash(content, ix, cx))
                    .into_any_element()
            }
        }
    }

    /// `content`, the block at `ix`, washed over with the color of selected
    /// text while it is selected: over it, not behind it, for what is drawn
    /// on a ground of its own (code, a table, a picture) shows as selected
    /// too. The color lets what is under it through, and the wash takes no
    /// room: nothing moves.
    fn selected_wash(&self, content: impl IntoElement, ix: usize, cx: &App) -> AnyElement {
        if !self.is_block_selected(ix) {
            return content.into_any_element();
        }
        div()
            .relative()
            .child(content)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(3.))
                    .bg(cx.theme().selection),
            )
            .into_any_element()
    }

    /// The mark at the head of the panel: a small star with a smaller one
    /// beside it, level with the first line. They twinkle when the block
    /// opens and then rest, so that a block being written in is not a
    /// reason to redraw the window sixty times a second. `block` tells one
    /// opening from the next.
    pub(super) fn render_star(&self, block: EntityId, line_height: Pixels, cx: &App) -> AnyElement {
        let color = cx.theme().yellow;
        let star = move |size: Pixels, glow: f32, turn: f32| {
            Icon::new(IconName::Sparkle)
                .size(size)
                .text_color(color.opacity(glow))
                .rotate(radians(turn))
        };
        // The stars are drawn about a fixed center each, so that swelling
        // does not shift them.
        let slot = |center: Point<Pixels>, child: Icon, size: Pixels| {
            div()
                .absolute()
                .left(center.x - size / 2.)
                .top(center.y - size / 2.)
                .child(child)
        };
        let first_line = FOCUS_REACH.1 + line_height / 2.;
        let large_at = point(FOCUS_REACH.0 / 2. - px(1.), first_line + px(1.));
        let small_at = point(large_at.x + px(6.), large_at.y - px(7.));
        let stars = move |moment: f32| {
            let (large, small) = (twinkle(moment), twinkle((moment + 0.17).min(1.)));
            let large_size = STAR_SIZE.0 * (1. + 0.3 * large);
            let small_size = STAR_SIZE.1 * (1. + 0.6 * small);
            div()
                .absolute()
                .top_0()
                .left_0()
                .child(slot(
                    large_at,
                    star(large_size, 0.7 + 0.3 * large, moment * 1.2),
                    large_size,
                ))
                .child(slot(
                    small_at,
                    star(small_size, 0.45 + 0.55 * small, -moment * 2.),
                    small_size,
                ))
        };
        if cx.reduce_motion() {
            return stars(1.).into_any_element();
        }
        div()
            .absolute()
            .top_0()
            .left_0()
            .with_animation(
                ("region-star", block),
                Animation::new(STAR_TWINKLE),
                move |_, moment| stars(moment),
            )
            .into_any_element()
    }

    /// The region's editor, sized to its text.
    pub(super) fn render_region(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(region) = self.region.as_ref() else {
            return div().into_any_element();
        };
        if region.table.is_some() {
            return self.render_table_region(window, cx);
        }
        // As above the block it took the place of, so that nothing moves.
        let space_above = self.space_above(region.range.start);
        let style = SourceStyle::of_region(region, self.options);
        // The number signs of a heading, shown while the caret is where
        // they are reached from.
        let heading_mark = self.heading_mark(cx);
        let state = region.editor.read(cx);
        let line_height = state
            .line_height()
            .unwrap_or_else(|| (style.size * style.line_height).round());
        let rows = state.display_map().wrap_row_count().max(1);
        let height = line_height * rows as f32;
        if let Some(gutter) = state.text_origin_offset() {
            self.gutter = gutter;
        }
        let gutter = self.gutter;
        let theme = cx.theme();
        // What the panel behind the block is made of, from the bottom up.
        let own_color = self.region_background;
        let base = match (own_color, &self.wallpaper) {
            // A color the user chose is used as it is.
            (Some(color), _) => Panel::Color(color.into()),
            // Over a wallpaper the panel is frosted glass: the wallpaper
            // softened to its colors, under the page's own. The picture as
            // it is, with its lines and edges, does not show through the
            // text being written.
            (None, Some(wallpaper)) => Panel::Glass(wallpaper.clone()),
            // Otherwise a little of the text's color, lighter at the top,
            // which lifts the block off the page.
            (None, None) => {
                let (top, bottom) = if theme.is_dark() {
                    (0.085, 0.055)
                } else {
                    (0.035, 0.055)
                };
                Panel::Color(linear_gradient(
                    180.,
                    linear_color_stop(theme.foreground.opacity(top), 0.),
                    linear_color_stop(theme.foreground.opacity(bottom), 1.),
                ))
            }
        };
        // The style is a wash over that, unless the user has a color of
        // their own.
        let block = region.editor.entity_id();
        let wash = match (own_color, self.region_style) {
            (None, BlockStyle::Rainbow) => {
                Some(rainbow(if theme.is_dark() { 0.2 } else { 0.17 }).into_any_element())
            }
            (None, BlockStyle::Starry) => {
                let lines = sky::Lines {
                    first: FOCUS_REACH.1.into(),
                    height: line_height.into(),
                };
                Some(sky::starry(("region-sky", block), lines, cx))
            }
            _ => None,
        };
        // Marks the block as the one open for editing: a soft panel behind
        // its text. It carries no mark of its own at its edge: a bar there
        // reads as a second caret, and a tint as a picture that does not
        // belong. It is painted under the text and takes no room, so it
        // moves nothing. With the style switched off there is none.
        let panel = self.region_has_panel().then(|| {
            div()
                .absolute()
                .left(self.options.margin - FOCUS_REACH.0)
                .right(self.options.margin - FOCUS_REACH.0)
                .top(space_above + style.padding.0 - FOCUS_REACH.1)
                .h(height + FOCUS_REACH.1 * 2.)
                .rounded(px(8.))
                .map(|frame| match base {
                    Panel::Color(color) => frame.bg(color),
                    Panel::Glass(wallpaper) => frame
                        .child(
                            img(wallpaper)
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .object_fit(ObjectFit::Cover)
                                .rounded(px(8.)),
                        )
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .rounded(px(8.))
                                .bg(theme.background.opacity(GLASS_VEIL)),
                        ),
                })
                .children(wash)
                // Over everything the panel is made of. The signs of a
                // heading stand where the star does, and the star gives
                // way to them: laid out still, so that it does not twinkle
                // anew each time it is back.
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .when(heading_mark.is_some(), |star| star.invisible())
                        .child(self.render_star(block, line_height, cx)),
                )
        });
        let heading_mark = heading_mark.map(|level| {
            let top = space_above + style.padding.0;
            self.render_heading_mark(level, &style, top, line_height, window, cx)
        });

        // The editor reaches into the page margin by its own padding and
        // gutter, so that its text starts and wraps where the rendered
        // text does. An item of a list is drawn by the renderer, marker
        // and all, with the editor where its text goes.
        let written = item::Written {
            editor: region.editor.clone(),
            style,
            height,
            gutter,
        };
        let text = match &region.item {
            Some(item) => item.render(written, self.options, window, cx),
            None => written.render(cx).into_any_element(),
        };

        div()
            .id("live-region")
            .relative()
            .px(self.options.margin)
            .pt(space_above + style.padding.0)
            .pb(style.padding.1)
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                this.on_region_mouse_down(event, window, cx);
            }))
            .children(panel)
            .children(heading_mark)
            .child(text)
            // Runs each frame the row is drawn, to keep the caret in view.
            .child(
                canvas(
                    {
                        let this = cx.weak_entity();
                        move |_, window, cx| {
                            window.defer(cx, move |_, cx| {
                                _ = this.update(cx, |this, cx| this.keep_caret_visible(cx));
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }
}

impl Focusable for LiveEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.region {
            Some(region) => region.editor.focus_handle(cx),
            None => self.focus_handle.clone(),
        }
    }
}

impl Render for LiveEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare_to_draw(window, cx);

        let this = cx.weak_entity();
        let rows = list(self.list.clone(), move |row, window, cx| {
            this.update(cx, |this, cx| this.render_row(row, window, cx))
                .unwrap_or_else(|_| div().into_any_element())
        })
        .size_full();

        let in_table = self.in_table();
        div()
            .id("live-editor")
            .key_context(LIVE_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.on_picture_key(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            // With all of the document selected, delete takes it all away;
            // any other key lets go of it, and then does what it does.
            // Blocks selected whole are much the same; see `selection`.
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.on_key_with_blocks_selected(&event.keystroke, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if !this.all_selected {
                    return;
                }
                let modifiers = event.keystroke.modifiers;
                if modifiers.platform || modifiers.control {
                    return;
                }
                if matches!(event.keystroke.key.as_str(), "backspace" | "delete") {
                    cx.stop_propagation();
                    this.delete_all(window, cx);
                } else {
                    this.let_go_of_all(cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(Self::on_background_mouse_down),
            )
            // Before the editor has the release: a press on a link puts the
            // caret in it once the press is over.
            .capture_any_mouse_up(cx.listener(|this, event: &MouseUpEvent, _, cx| {
                if event.button == MouseButton::Left && this.pending_click.is_none() {
                    this.enter_pressed_link(cx);
                }
            }))
            .flex()
            .flex_col()
            .size_full()
            .pt(preview::PAGE_TOP)
            .text_size(self.options.font_size)
            .font_family(preview::body_font_family(cx))
            .line_height(relative(preview::line_height(self.options.spacing)))
            .text_color(cx.theme().foreground)
            .map(|root| self.with_keys(root, in_table, cx))
            // Reached only while no block is open: an editor takes its keys.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let opens = matches!(event.keystroke.key.as_str(), "enter" | "down" | "up")
                    && !event.keystroke.modifiers.modified();
                if opens && this.region.is_none() {
                    cx.stop_propagation();
                    this.edit_at(this.top_offset(), Caret::Start, window, cx);
                }
            }))
            .on_mouse_move(cx.listener(Self::on_pointer_move_for_links))
            .on_mouse_move(cx.listener(Self::on_pointer_move_for_blocks))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                // A press that ended where this view did not see it
                // end, outside of the window say.
                if this.pointer_held && event.pressed_button.is_none() {
                    this.press_is_over(window, cx);
                }
            }))
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                // A press twice on the right half of a letter is made
                // again on its left half, and is dealt with then.
                if this.aim_double_press(event, window, cx) {
                    cx.stop_propagation();
                    window.prevent_default();
                    return;
                }
                this.note_pressed_letter(event, window, cx);
                if this.pending_click.is_none() {
                    // Where the caret is as the press is made, whatever
                    // the press is on: what the status bar tells until
                    // the caret is where the press puts it.
                    this.caret_before_press = this.caret_offset(cx);
                }
                this.pressed_at = Some(Instant::now());
                if event.button == MouseButton::Left {
                    this.pointer_held = true;
                    this.press_settling = false;
                    this.press_settles = None;
                }
                // A press anywhere lets go of what is selected first, but
                // for one with the shift key, which takes it further.
                if !(event.modifiers.shift && this.selected_blocks.is_some()) {
                    this.let_go_of_all(cx);
                }
                // A plain press on the text may become a drag that selects
                // past the block it began in.
                this.dragging = event.button == MouseButton::Left
                    && !event.modifiers.modified()
                    && event.click_count == 1
                    && !this.on_table_control(event.position)
                    && !this.on_picture_control(event.position)
                    && !this.on_slash_menu(event.position)
                    && !this.on_link_card(event.position);
                this.dragged_from = event.position;
                // The card of a link under the pointer goes, unless it is
                // what is pressed.
                if !this.on_link_card(event.position) {
                    this.forget_hovered_link(cx);
                }
                // A press anywhere but on a table's menu or handles puts
                // the menu away, and then does what it would have done.
                if this.table_menu.is_some() && !this.on_table_control(event.position) {
                    this.table_menu = None;
                    cx.notify();
                }
                // Likewise the menu of slash commands.
                if !this.on_slash_menu(event.position) {
                    this.close_slash_menu(cx);
                }
            }))
            .capture_any_mouse_up(cx.listener(|this, event: &MouseUpEvent, window, cx| {
                this.dragging = false;
                if let Some(click) = this.pending_click.as_mut() {
                    click.released = true;
                }
                if event.button == MouseButton::Left && this.pointer_held {
                    // The press is over. What it brings out waits until
                    // it has settled, see `press_is_over`.
                    this.press_is_over(window, cx);
                }
            }))
            .child(
                div().relative().flex_1().min_h_0().child(rows).child(
                    div()
                        .absolute()
                        .inset_0()
                        .child(Scrollbar::vertical(&self.list)),
                ),
            )
            .children(self.render_slash_menu(cx))
            .children(self.render_link_card(window, cx))
            .children(self.render_table_bar(cx))
    }
}

impl LiveEditor {
    /// What is settled before the view is drawn: that it is in step with
    /// the document, that the block which is open has the caret, and what
    /// the blocks are rendered with this time.
    /// What `node`, a block of the document, is rendered with: a heading
    /// with the context of its level.
    fn context_of(&self, node: &BlockNode) -> Option<&RenderContext> {
        match node {
            BlockNode::Heading { level, .. } => self
                .heading_contexts
                .get(usize::from(level.saturating_sub(1)))
                .or(self.render_context.as_ref()),
            _ => self.render_context.as_ref(),
        }
    }

    fn prepare_to_draw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.estimate_rows_at_new_width(window, cx);
        self.prepare_found(window, cx);
        // The controls on tables report where they are as they are drawn.
        self.table_controls.borrow_mut().clear();
        self.picture_controls.borrow_mut().clear();
        // A picture stays selected only while it is where it was.
        if self.picture.is_some() && self.selected_picture_block().is_none() {
            self.picture = None;
            self.picture_drag = None;
        }
        let (text_len, base_dir) = {
            let document = self.document.read(cx);
            (
                document.editor().read(cx).text().len(),
                document.base_dir().map(|dir| dir.to_path_buf()),
            )
        };
        if text_len != self.text_len {
            // Changed by something other than this view, such as the source
            // editor in another mode.
            self.reset(window, cx);
        }
        if let Some(region) = &self.region
            && self.pending_click.is_none()
            && self.focus_handle.is_focused(window)
        {
            // The view itself was given the focus, by a press on a part of
            // it that is no row, say. A block that is open keeps the caret:
            // without it the block looks ready to be typed into and is not.
            let editor = region.editor.clone();
            window.defer(cx, move |window, cx| {
                editor.update(cx, |editor, cx| editor.focus(window, cx));
            });
        }
        if self.blocks.is_empty() && self.region.is_none() && text_len == 0 {
            // An empty document is ready to be typed into.
            cx.defer_in(window, |this, window, cx| {
                if this.blocks.is_empty() && this.region.is_none() {
                    let rows_before = this.rows_before(cx);
                    this.show_region(Some(0..0), Caret::Start, rows_before, window, cx);
                }
            });
        }

        let mut context = preview::block_render_context(base_dir.as_deref(), self.options, cx)
            // A plain press opens the block; only a command-click gets here.
            .on_link_click({
                let base_dir = base_dir.clone();
                move |url, _, _, cx| link::open_link(url, base_dir.as_deref(), cx)
            });
        for (identifier, link) in &self.link_references {
            context = context.with_link_reference(identifier.clone(), link.clone());
        }
        self.heading_contexts = (1..=6)
            .map(|level| preview::heading_render_context(&context, level, self.options, cx))
            .collect();
        self.render_context = Some(context);
        self.images = Some(preview::document_images(
            base_dir.as_deref(),
            self.options.remote_images,
        ));
    }

    /// Has the view take the keys that mean something between blocks
    /// before the editor of the open block takes them: undoing, going from
    /// one block to the next at its edge, joining and splitting blocks,
    /// and in a table going from cell to cell.
    fn with_keys(
        &self,
        root: Stateful<Div>,
        in_table: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        root.capture_action(cx.listener(|this, _: &SelectAll, window, cx| {
            // All of the document, from a block that is open or not; the
            // block's own text alone is a press and a drag, or a click
            // three times.
            cx.stop_propagation();
            this.select_all(window, cx);
        }))
        .capture_action(cx.listener(|this, _: &Copy, _, cx| {
            if this.all_selected {
                cx.stop_propagation();
                this.copy_all(cx);
            } else if this.selected_blocks.is_some() {
                cx.stop_propagation();
                this.copy_selected_blocks(cx);
            } else if this.copy_written(cx) {
                // Text selected in the block that is open: its source,
                // which is more than the editor shows of it.
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &Cut, window, cx| {
            if this.all_selected {
                cx.stop_propagation();
                this.copy_all(cx);
                this.delete_all(window, cx);
            } else if this.selected_blocks.is_some() {
                cx.stop_propagation();
                this.copy_selected_blocks(cx);
                this.delete_selected_blocks(window, cx);
            } else if this.copy_written(cx) {
                cx.stop_propagation();
                this.delete_selected(window, cx);
            }
        }))
        // The shift key with an arrow at the edge of the open block
        // selects on into the next block, whole.
        .capture_action(cx.listener(|this, _: &SelectUp, window, cx| {
            if this.select_past_edge(false, window, cx) {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &SelectDown, window, cx| {
            if this.select_past_edge(true, window, cx) {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &Undo, window, cx| {
            cx.stop_propagation();
            this.undo(window, cx);
        }))
        .capture_action(cx.listener(|this, _: &Redo, window, cx| {
            cx.stop_propagation();
            this.redo(window, cx);
        }))
        // In a table the arrow keys go from cell to cell first, and
        // leave the table at its edges like any other block.
        .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
            // In the menu of slash commands first, while it is open.
            if this.move_in_slash_menu(false, cx) {
                cx.stop_propagation();
                return;
            }
            if this.caret_at_edge(false, cx)
                && (this.table_move_vertically(false, false, window, cx)
                    || this.step(false, window, cx))
            {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
            if this.move_in_slash_menu(true, cx) {
                cx.stop_propagation();
                return;
            }
            if this.caret_at_edge(true, cx)
                && (this.table_move_vertically(true, false, window, cx)
                    || this.step(true, window, cx))
            {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &MoveLeft, window, cx| {
            if this.caret_at_end(false, cx)
                && (this.table_move_sideways(false, window, cx) || this.step(false, window, cx))
            {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &MoveRight, window, cx| {
            if this.caret_at_end(true, cx)
                && (this.table_move_sideways(true, window, cx) || this.step(true, window, cx))
            {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &Backspace, window, cx| {
            // A cell has nothing before it to join; in an empty table, an
            // empty cell is for the table, which goes.
            // An item of a list gives up its marker before it is joined
            // onto anything, and a heading its number signs.
            if this.caret_at_end(false, cx)
                && (this.in_table()
                    || this.unmark_item(window, cx)
                    || this.unmark_heading(window, cx)
                    || this.merge_with_previous(window, cx))
            {
                cx.stop_propagation();
                if this.deletes_the_table(cx) {
                    this.delete_table(window, cx);
                }
            }
        }))
        .capture_action(cx.listener(|this, _: &Delete, window, cx| {
            if this.caret_at_end(true, cx) && (this.in_table() || this.merge_with_next(window, cx))
            {
                cx.stop_propagation();
                if this.deletes_the_table(cx) {
                    this.delete_table(window, cx);
                }
            }
        }))
        .capture_action(cx.listener(|this, action: &Enter, window, cx| {
            // Enter chooses the command that is marked.
            if this.choose_slash_command(None, window, cx) {
                cx.stop_propagation();
                return;
            }
            if action.secondary && this.region.is_some() {
                cx.stop_propagation();
                this.insert_paragraph_below(false, window, cx);
            } else if this.in_table() {
                // A cell is one line: Enter goes down a row, adding
                // one below the last, and with Shift up a row.
                cx.stop_propagation();
                this.table_move_vertically(!action.shift, !action.shift, window, cx);
            }
        }))
        .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
            if this.in_table() {
                cx.stop_propagation();
                this.table_step(true, window, cx);
            } else if this.indent_item(window, cx) {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &OutdentInline, window, cx| {
            if this.in_table() {
                cx.stop_propagation();
                this.table_step(false, window, cx);
            }
        }))
        // Only while a table is open, so that the menu offers them
        // only then.
        .when(in_table, |this| {
            let command = |command: TableCommand| {
                move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    this.table_command(command, window, cx)
                }
            };
            this.on_action(cx.listener({
                let run = command(TableCommand::InsertRowAbove);
                move |this, _: &InsertRowAbove, window, cx| run(this, window, cx)
            }))
            .on_action(cx.listener({
                let run = command(TableCommand::InsertRowBelow);
                move |this, _: &InsertRowBelow, window, cx| run(this, window, cx)
            }))
            .on_action(cx.listener({
                let run = command(TableCommand::InsertColumnLeft);
                move |this, _: &InsertColumnLeft, window, cx| run(this, window, cx)
            }))
            .on_action(cx.listener({
                let run = command(TableCommand::InsertColumnRight);
                move |this, _: &InsertColumnRight, window, cx| run(this, window, cx)
            }))
            .on_action(cx.listener({
                let run = command(TableCommand::DeleteRow);
                move |this, _: &DeleteRow, window, cx| run(this, window, cx)
            }))
            .on_action(cx.listener({
                let run = command(TableCommand::DeleteColumn);
                move |this, _: &DeleteColumn, window, cx| run(this, window, cx)
            }))
            .on_action(cx.listener({
                let run = command(TableCommand::DeleteTable);
                move |this, _: &DeleteTable, window, cx| run(this, window, cx)
            }))
            .on_action(cx.listener({
                let run = command(TableCommand::Align(ColumnAlign::Left));
                move |this, _: &AlignColumnLeft, window, cx| run(this, window, cx)
            }))
            .on_action(cx.listener({
                let run = command(TableCommand::Align(ColumnAlign::Center));
                move |this, _: &AlignColumnCenter, window, cx| run(this, window, cx)
            }))
            .on_action(cx.listener({
                let run = command(TableCommand::Align(ColumnAlign::Right));
                move |this, _: &AlignColumnRight, window, cx| run(this, window, cx)
            }))
        })
        .capture_action(cx.listener(|this, _: &Escape, window, cx| {
            if this.table_menu.take().is_some() {
                // Likewise for a menu on a table: the cell stays open.
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if this.close_slash_menu(cx) {
                // Escape closes the menu first, and the block the next
                // time.
                cx.stop_propagation();
                return;
            }
            if this.open_table_is_untouched(cx) {
                // A table only just put in, given up before anything was
                // written in it, goes again.
                cx.stop_propagation();
                this.delete_table(window, cx);
                return;
            }
            if this.region.is_some() {
                this.discard_empty = true;
                cx.stop_propagation();
                this.close(window, cx);
            }
        }))
    }
}
