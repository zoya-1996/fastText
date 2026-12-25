//! A heading, open to be written in.
//!
//! Rendered, a heading is its text, set large. As source it is number
//! signs, a space, and the text. Opened as its source, the text stood
//! further in by as much as the signs are wide, a letter of a first-level
//! heading and two of a third-level one, and wrapped elsewhere for it: the
//! caret went in beside the letter that was pressed, and the line moved
//! under the pointer.
//!
//! So a heading opens as an item of a list does (see [`item`]). The editor
//! holds what the heading says, set where the renderer set it, and what
//! the heading opens with (its [`markdown::HeadingLead`]) stays in the
//! document and out of the editor. Nothing is drawn for it where the text
//! is: a press on a heading shows a caret and no more.
//!
//! The signs are what the level is changed by, and in the source they are
//! before the text. That is where they are reached from here: with the
//! caret at the head of the text the signs show, as they are written, in
//! the margin before it, where they take no room; a number sign typed
//! there makes the heading one level deeper, and Backspace makes it a
//! paragraph, as it takes the marker off an item.

use super::*;

/// How far the signs shown in the margin stand from the text, relative to
/// their size: about the space that is after them in the source.
const SIGNS_GAP: f32 = 0.3;
/// How far from the edge of the page the signs keep.
const SIGNS_INSET: Pixels = px(4.);

/// The heading that is open.
pub(super) struct OpenHeading {
    /// What the heading opens with in the source, which is not in the
    /// editor.
    pub(super) lead: String,
    /// From 1 to 6.
    pub(super) level: u8,
}

impl OpenHeading {
    /// What `source`, the source of a block, is opened with if it is a
    /// heading written with number signs. `None` for anything else, and
    /// that opens as its source, all of it: a heading written as a line
    /// with a rule under it has no signs to keep out of the editor.
    pub(super) fn of(source: &str) -> Option<Self> {
        let lead = markdown::heading_lead(source)?;
        Some(Self {
            lead: source[..lead.len].to_string(),
            level: lead.level,
        })
    }
}

impl LiveEditor {
    /// The level of the heading whose signs show in the margin: the one
    /// that is open, while the caret is at the head of its text with
    /// nothing selected. `None` anywhere else, where none are drawn.
    ///
    /// And none while the pointer is at work (see `pointer_is_busy`). A
    /// press that opened the heading has yet to put the caret where it was
    /// made, and until then the caret is at the head of the text, where
    /// nobody put it: the signs showed for a frame or two at every press
    /// on a heading. And the first press of two on the first word of a
    /// heading puts the caret at its head for as long as the second takes
    /// to come: the signs showed for that long, and went as the word was
    /// selected. The user saw them flash, both times.
    pub fn heading_mark(&self, cx: &App) -> Option<u8> {
        if self.pointer_is_busy(cx) {
            return None;
        }
        let region = self.region.as_ref()?;
        let heading = region.heading.as_ref()?;
        let selection = region.editor.read(cx).selected_range();
        (selection.is_empty() && selection.start == 0).then_some(heading.level)
    }

    /// Whether what was written in the region changed what it opens with:
    /// text that number signs and a space were put before is a heading
    /// from then on, with its signs to be kept out of the editor; a
    /// heading given a second line is no heading, and is to show its
    /// source again, signs and all; and space brought to the head of a
    /// heading's text, as pasted text may bring it, is space after the
    /// signs, which is not shown.
    pub(super) fn heading_is_out_of_step(&self, cx: &App) -> bool {
        let Some(region) = self
            .region
            .as_ref()
            .filter(|region| region.table.is_none() && region.item.is_none())
        else {
            return false;
        };
        let editor = region.editor.read(cx);
        // Asked after every key. Text that does not start with a sign is
        // no heading in the making, and is not read any further: a block
        // may be long.
        if region.heading.is_none() && editor.text().chars().next() != Some('#') {
            return false;
        }
        let source = format!("{}{}", region.lead(), region.written(cx).0);
        let lead = markdown::heading_lead(&source).map(|lead| lead.len);
        lead != region.heading.as_ref().map(|heading| heading.lead.len())
    }

    /// Opens the region again on what its source has become, where that
    /// changed what it opens with (see [`Self::heading_is_out_of_step`]),
    /// or whether it is shown without the marks of its inline elements
    /// (see `marks_are_out_of_step`). The document is given what the
    /// editor holds first, and is not changed otherwise.
    pub(super) fn follow_heading(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What was done to the editor since may not have reached the
        // document yet, and the editor is about to be let go of.
        self.forward_region(window, cx);
        if !self.heading_is_out_of_step(cx) && !self.marks_are_out_of_step() {
            return;
        }
        let Some(region) = self.region.as_ref() else {
            return;
        };
        let at = region.text_start();
        let selection = region.written(cx).1;
        let selection = at + selection.start..at + selection.end;
        let range = region.range.clone();
        let rows_before = self.rows_before(cx);
        self.show_region(
            Some(range),
            Caret::Document(selection.end),
            rows_before,
            window,
            cx,
        );
        self.select_in_region(selection, window, cx);
    }

    /// Takes a number sign typed at the head of a heading's text for one
    /// of its signs: the heading is one level deeper, and the sign is with
    /// the others, in the document and not in the text. That is where a
    /// sign is typed in the source to do the same.
    ///
    /// A sign more than the six a heading may have would make of it no
    /// heading at all, and space at the head of its text says nothing,
    /// whether it is one space or as much as Tab gives: neither is written.
    /// Answers whether what the editor was just given was one of these,
    /// and is dealt with.
    pub(super) fn type_into_heading_signs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(region) = self.region.as_ref() else {
            return false;
        };
        let Some(heading) = region.heading.as_ref() else {
            return false;
        };
        let editor = region.editor.read(cx);
        // Of the source: what is typed at the head of the text is at the
        // head of that too, whatever marks the editor is shown without.
        let written = region.written(cx).0;
        // What was put before the text: a sign, or a run of space.
        let sign = written.starts_with('#');
        let given = match sign {
            true => 1,
            false => written.len() - written.trim_start_matches([' ', '\t']).len(),
        };
        if given == 0 || editor.selected_range() != (given..given) {
            return false;
        }
        // Only what was put before text that is otherwise as the document
        // has it, with the caret left after it: what was typed just now.
        let said = {
            let document = self.document.read(cx).editor().read(cx).text();
            if document.len() != self.text_len || region.range.end > document.len() {
                return false;
            }
            document
                .slice(region.text_start()..region.range.end)
                .to_string()
        };
        if said != written[given..] {
            return false;
        }
        if sign && heading.level < 6 {
            let at = region.range.start;
            let caret = region.text_start() + 1;
            self.document
                .update(cx, |document, cx| document.seal_history(cx));
            // The editor is let go of with the sign it was given, and the
            // region opened on what the document says now.
            self.edit_region(
                TextEdit {
                    range: at..at,
                    replacement: "#".to_string(),
                    selection: caret..caret,
                },
                window,
                cx,
            );
            return true;
        }
        let editor = region.editor.clone();
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(0..given, cx);
            editor.replace("", window, cx);
            editor.set_selected_range(0..0, cx);
        });
        true
    }

    /// Takes the signs off the heading that is open, as Backspace at the
    /// head of its text does: what was the heading is a paragraph, with the
    /// caret where it was. Answers whether there were signs to take.
    pub(super) fn unmark_heading(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(region) = self
            .region
            .as_ref()
            .filter(|region| region.heading.is_some())
        else {
            return false;
        };
        let (range, lead) = (region.range.clone(), region.lead().len());
        let signs = range.start..range.start + lead;
        let rows_before = self.rows_before(cx);
        self.document.update(cx, |document, cx| {
            document.seal_history(cx);
            document.apply_edit(
                TextEdit {
                    selection: signs.start..signs.start,
                    range: signs,
                    replacement: String::new(),
                },
                window,
                cx,
            );
        });
        self.show_region(
            Some(range.start..range.end - lead),
            Caret::Start,
            rows_before,
            window,
            cx,
        );
        true
    }

    /// The number signs of the heading that is open, in the margin before
    /// the first line of its text, which is `line_height` high and starts
    /// `top` down the row. They are set as the heading is, `style`, on its
    /// line, and end a space before its text: where they would be in the
    /// source, had the text not kept its place. They are drawn over the
    /// row and take no room, so nothing moves as they come and go.
    ///
    /// Six signs of a small heading are wider than the margin of a narrow
    /// page. Where they do not fit they are set smaller, as small as it
    /// takes: fewer of them would say another level.
    pub(super) fn render_heading_mark(
        &self,
        level: u8,
        style: &SourceStyle,
        top: Pixels,
        line_height: Pixels,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let signs = "#".repeat(usize::from(level));
        let family = style.font_family(cx);
        let mut text_style = window.text_style();
        text_style.font_family = family.clone();
        text_style.font_weight = style.weight;
        let run = TextRun {
            len: signs.len(),
            font: text_style.font(),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let width = window
            .text_system()
            .shape_line(signs.clone().into(), style.size, &[run], None)
            .width;
        let room = (self.options.margin - SIGNS_INSET).max(px(1.));
        let fit = (room / (width + style.size * SIGNS_GAP)).min(1.);
        let size = style.size * fit;
        div()
            .absolute()
            .left_0()
            .top(top)
            .w(self.options.margin)
            .h(line_height)
            .pr(size * SIGNS_GAP)
            .flex()
            .items_center()
            .justify_end()
            .font_family(family)
            .font_weight(style.weight)
            .text_size(size)
            .line_height(relative(style.line_height))
            .text_color(cx.theme().muted_foreground.opacity(0.8))
            .child(signs)
            .into_any_element()
    }
}
