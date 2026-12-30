//! The marks of inline elements, kept out of the block that is open.
//!
//! Rendered, a word set in bold is that word. Opened as its source it stood
//! between four asterisks, and so did every other element of the block,
//! wherever in it the caret was: a press on a paragraph pushed its words
//! along the line by every mark before them, and a highlight opened with a
//! tag forty letters long.
//!
//! So the editor of a block holds its source without the marks of its
//! inline elements, set as the renderer sets them: bold in bold, a link in
//! the color of links. The marks of an element are put back while the
//! caret is in it, which is when they are there to be changed, and taken
//! out again when it is left. That moves what follows the element on its
//! line, there and then, and nothing else: there is no margin to hang a
//! mark in the middle of a line in, as there is for the number signs of a
//! heading.
//!
//! Text that moves is in the way of whoever is pointing at it, so marks
//! come and go for a caret that rests and for nothing else. Selecting
//! brings none out: the first build showed the marks of everything a
//! selection reached, and a paragraph selected to be copied was set anew
//! under the pointer. And a press of the pointer brings them out only
//! once it has settled (see `press_is_over`): put back at once, they moved
//! the word that was pressed before the second press of two had come, and
//! that one selected the word beside it.
//!
//! What the editor holds is then not the source. [`markdown::Concealed`]
//! keeps the marks that are left out and where each stands: the source is
//! made of the two ([`Region::written`]), and a place in the editor is
//! told as a place in the source and back. What is done to the text by a
//! command, which is worked out on the source, is done with every mark
//! back in the editor ([`LiveEditor::show_all_marks`]).
//!
//! Code, a formula, a table as its source and raw HTML have no such
//! elements and are left as they are written.

use std::borrow::Cow;

use gpui_kit::component::input::{TextDecoration, TextDecorationCollection};

use super::*;
use crate::markdown::{Concealed, Inline, InlineKind, InlineSpan};

/// The color a highlight is drawn in where its tag names none, as the
/// renderer has it.
const DEFAULT_HIGHLIGHT: u32 = 0xfef08a;
/// How long after a press of the pointer is over the marks it brings out
/// wait: about as long as the second press of two takes to come. It was
/// twice this, and the user found the number signs of a heading slow to
/// show; a second press that comes later than this still selects the word
/// the first was on (see `aim_double_press`).
const MARKS_WAIT: Duration = Duration::from_millis(200);
/// What the text of a cell of a table is read after: a letter and a space
/// make of anything a line of a paragraph, as the text of a cell is, and
/// of `# 一` or `- 一` no heading and no list.
const CELL_LEAD: &str = "a ";

/// What the editor of a region shows in place of its source.
pub(super) struct Marks {
    /// What the text is read after, to tell its elements: what the region
    /// opens with, or for a cell of a table [`CELL_LEAD`].
    lead: String,
    /// The marks left out of what the editor holds.
    concealed: Concealed,
    /// What the editor held when they were last brought in step with it.
    shown: String,
    /// The elements of the region's source, by the fingerprint of the
    /// source they were read from: reading them is parsing it.
    read: Option<(u64, Rc<Inline>)>,
    /// How the elements are set in the editor.
    decorations: Option<TextDecorationCollection>,
    /// The selection the marks were last put out or back for.
    seen: Option<Range<usize>>,
    /// Where the caret last rested, in what the editor stands for: the
    /// elements it was at then go on showing their marks while text is
    /// selected. Forgotten once the text is another.
    rested: Option<usize>,
    /// Where what the editor holds is set in bold or in italics, each
    /// stretch once: what makes it run wider or narrower than plain text.
    faces: Vec<(Range<usize>, HighlightStyle)>,
}

impl Marks {
    /// The marks left out of `text`, which the editor holds now with the
    /// caret at `caret`: as they are known, or as they follow what was
    /// written since they were last looked at.
    fn in_step(&self, text: &str, caret: usize) -> Cow<'_, Concealed> {
        if text == self.shown {
            return Cow::Borrowed(&self.concealed);
        }
        let mut concealed = self.concealed.clone();
        concealed.follow(&self.shown, text, caret);
        Cow::Owned(concealed)
    }

    /// Brings the marks in step with `text`, which the editor holds now.
    fn follow(&mut self, text: &str, caret: usize) {
        if text != self.shown {
            self.concealed.follow(&self.shown, text, caret);
            self.shown = text.to_string();
            self.rested = None;
        }
    }

    /// Where `text`, which the editor holds, is set in bold or in italics.
    /// Nothing is said of a text the marks have not been brought in step
    /// with, one an input method is composing in say: the places would be
    /// those of another text.
    pub(super) fn faces_of(&self, text: &str) -> &[(Range<usize>, HighlightStyle)] {
        match text == self.shown {
            true => &self.faces,
            false => &[],
        }
    }

    /// The source that `text`, which the editor holds now with the caret
    /// at `caret`, stands for.
    pub(super) fn source_of(&mut self, text: &str, caret: usize) -> String {
        self.follow(text, caret);
        self.concealed.source(text)
    }

    /// The elements of `source`, read once for each source.
    fn read<'a>(&mut self, source: &str, defined: impl IntoIterator<Item = &'a str>) -> Rc<Inline> {
        let key = fingerprint(source);
        match &self.read {
            Some((read, inline)) if *read == key => inline.clone(),
            _ => {
                let inline = Rc::new(markdown::inline_spans(source, defined));
                self.read = Some((key, inline.clone()));
                inline
            }
        }
    }
}

/// `written`, the source of a region after what it opens with, which is
/// `lead` bytes long, as its editor is to hold it: without the marks of
/// the elements in `inline`, but for those a caret at `caret` of it is at.
/// `inline` was read from the whole source, and tells places in that.
fn shown_with(
    written: &str,
    lead: usize,
    inline: &Inline,
    caret: Option<usize>,
) -> (String, Concealed) {
    let spans: Vec<InlineSpan> = inline
        .spans
        .iter()
        .filter(|span| span.range.start >= lead)
        .map(|span| InlineSpan {
            kind: span.kind,
            range: span.range.start - lead..span.range.end - lead,
            content: span.content.start - lead..span.content.end - lead,
        })
        .collect();
    Concealed::of(written, &spans, |span| {
        caret.is_some_and(|caret| span.holds(caret))
    })
}

impl Region {
    /// The source of the region after what it opens with, and what is
    /// selected in it: what the editor holds with the marks it is shown
    /// without put back. For a table, the cell that is open as it is.
    pub(super) fn written(&self, cx: &App) -> (String, Range<usize>) {
        let editor = self.editor.read(cx);
        let (text, selection) = (editor.value(), editor.selected_range());
        match &self.marks {
            Some(marks) => {
                let concealed = marks.in_step(&text, editor.cursor());
                (
                    concealed.source(&text),
                    concealed.selection_to_source(&selection),
                )
            }
            None => (text.to_string(), selection),
        }
    }

    /// Where in the editor the place `offset` of [`Self::written`] is.
    pub(super) fn shown_offset(&self, offset: usize, cx: &App) -> usize {
        let editor = self.editor.read(cx);
        match &self.marks {
            Some(marks) => marks
                .in_step(&editor.value(), editor.cursor())
                .to_shown(offset),
            None => offset,
        }
    }

    /// Where in [`Self::written`] the letter is that starts at `offset` of
    /// what the editor holds.
    pub(super) fn letter_place(&self, offset: usize, cx: &App) -> usize {
        let editor = self.editor.read(cx);
        match &self.marks {
            Some(marks) => marks
                .in_step(&editor.value(), editor.cursor())
                .letter_to_source(offset),
            None => offset,
        }
    }

    /// What is selected in the editor as it is to be copied: its source,
    /// with the marks of the elements all of which are selected. `None`
    /// where the editor holds what it shows, and copies it itself.
    pub(super) fn copied(&self, cx: &App) -> Option<String> {
        let editor = self.editor.read(cx);
        let (text, selection) = (editor.value(), editor.selected_range());
        let concealed = self.marks.as_ref()?.in_step(&text, editor.cursor());
        (!selection.is_empty() && !concealed.is_empty())
            .then(|| concealed.copied(&text, &selection))
    }

    /// Where the caret is in [`Self::written`].
    pub(super) fn caret(&self, cx: &App) -> usize {
        let editor = self.editor.read(cx);
        let (caret, selection) = (editor.cursor(), editor.selected_range());
        match &self.marks {
            Some(marks) => {
                let concealed = marks.in_step(&editor.value(), caret);
                let selection = concealed.selection_to_source(&selection);
                match caret == editor.selected_range().start {
                    true => selection.start,
                    false => selection.end,
                }
            }
            None => caret,
        }
    }
}

impl LiveEditor {
    /// What the editor of a region is opened with: `source`, the source of
    /// the region, after its `lead` bytes, without the marks of its inline
    /// elements but for those a caret at `selection` of that is at. With
    /// text selected, or nothing given, as when the pointer is about to
    /// place the caret, none are shown. Answers also what is selected in
    /// what the editor holds.
    ///
    /// `None` for source whose letters all count, which is shown as it is.
    pub(super) fn open_marks(
        &self,
        source: &str,
        lead: usize,
        selection: Option<Range<usize>>,
    ) -> Option<(Marks, Range<usize>)> {
        if markdown::source_kind(source) == SourceKind::Verbatim {
            return None;
        }
        Some(self.marks_of(&source[..lead], &source[lead..], selection))
    }

    /// As [`Self::open_marks`], for the text of a cell of a table.
    pub(super) fn open_cell_marks(
        &self,
        text: &str,
        selection: Option<Range<usize>>,
    ) -> (Marks, Range<usize>) {
        self.marks_of(CELL_LEAD, text, selection)
    }

    fn marks_of(
        &self,
        lead: &str,
        written: &str,
        selection: Option<Range<usize>>,
    ) -> (Marks, Range<usize>) {
        let mut marks = Marks {
            lead: lead.to_string(),
            concealed: Concealed::default(),
            shown: String::new(),
            read: None,
            decorations: None,
            seen: None,
            rested: None,
            faces: Vec::new(),
        };
        let defined = self.link_references.iter().map(|(name, _)| name.as_ref());
        let inline = marks.read(&format!("{lead}{written}"), defined);
        let caret = selection
            .as_ref()
            .filter(|selection| selection.is_empty())
            .map(|selection| selection.start);
        let (shown, concealed) = shown_with(written, lead.len(), &inline, caret);
        marks.rested = caret;
        let selection = selection.unwrap_or(0..0);
        let selection = concealed.to_shown(selection.start)..concealed.to_shown(selection.end);
        marks.concealed = concealed;
        marks.shown = shown;
        marks.seen = Some(selection.clone());
        (marks, selection)
    }

    /// What the editor of the region just opened is to hold.
    pub(super) fn text_shown<'a>(
        marks: &'a Option<(Marks, Range<usize>)>,
        written: &'a str,
    ) -> &'a str {
        match marks {
            Some((marks, _)) => &marks.shown,
            None => written,
        }
    }

    /// What the block that is open says where the caret is: its source
    /// after what it opens with, whatever of it the editor shows, and the
    /// caret's place in that. Of a table, the cell that is open.
    pub fn written_at_caret(&self, cx: &App) -> Option<(String, usize)> {
        let region = self.region.as_ref()?;
        Some((region.written(cx).0, region.caret(cx)))
    }

    /// Whether the block that is open shows its inline elements without
    /// their marks, but for those the caret is at.
    pub fn conceals_marks(&self) -> bool {
        self.region
            .as_ref()
            .is_some_and(|region| region.marks.is_some())
    }

    /// Whether what was written made the region one whose marks are to be
    /// dealt with otherwise than they are: code begun in what was text,
    /// whose letters all count from then on, or text made of what was
    /// code. Such a region is opened again, see `follow_heading`.
    pub(super) fn marks_are_out_of_step(&self) -> bool {
        self.region.as_ref().is_some_and(|region| {
            region.table.is_none()
                && region.marks.is_some() == (region.kind == SourceKind::Verbatim)
        })
    }

    /// Whether the pointer is at work on the text: a press of it is held,
    /// or has yet to be made on the editor of the block it opened, or is
    /// only just over. Until it has settled, what would move the text or
    /// show beside it waits: marks, and the number signs of a heading.
    ///
    /// A press that is over is settled at once by a key: the caret a key
    /// moved, or the text it wrote, is not what the press left, and is
    /// answered as any key is.
    pub(super) fn pointer_is_busy(&self, cx: &App) -> bool {
        self.pointer_held
            || self.pending_click.is_some()
            || (self.press_settling && self.press_left == self.editor_as_it_is(cx))
    }

    /// What is selected in the editor of the block that is open, and how
    /// long its text is: what a key changes, one or the other.
    fn editor_as_it_is(&self, cx: &App) -> Option<(Range<usize>, usize)> {
        let editor = self.region.as_ref()?.editor.read(cx);
        Some((editor.selected_range(), editor.text().len()))
    }

    /// Takes the caret to be where the press left it, as it is now: for
    /// what moves it as a part of the press, into a link that was pressed.
    pub(super) fn press_left_the_caret_here(&mut self, cx: &App) {
        self.press_left = self.editor_as_it_is(cx);
    }

    /// A press of the left button is over. What it would bring out waits
    /// for as long as a second press may follow it: brought out at once,
    /// the marks of the word that was pressed moved that word aside before
    /// the second press of two came, which then selected its neighbour;
    /// and the signs of a heading showed between the two.
    pub(super) fn press_is_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer_held = false;
        self.press_settling = true;
        // The editor put the caret where it is as the button went down:
        // that is where the press leaves it. Noted here and now, before
        // anything looks at the marks again.
        self.press_left_the_caret_here(cx);
        self.press_settles = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(MARKS_WAIT).await;
            _ = this.update_in(cx, |this, window, cx| {
                this.press_settling = false;
                this.enter_pressed_element(window, cx);
                this.tend_marks(window, cx);
                cx.notify();
            });
        }));
    }

    /// Once a press has settled: puts the caret in the element whose
    /// first letter was pressed, where the press left it before that
    /// element. Its marks come out as for a caret anywhere else in it.
    ///
    /// The editor reads a press as the place between two letters nearest
    /// to it, and one on the left half of the first letter of an element
    /// as the place before the element, where a caret is outside of it
    /// (see [`InlineSpan::holds`]): what is typed there is no part of it.
    /// That is so for a caret a key brought there. A press is on a
    /// letter, and that letter is the element's: the user pressed on the
    /// head of a path set as code, to change it, and no backticks came.
    ///
    /// Not for a press beside the line, which the editor reads as one
    /// before its first letter: that one is for the head of the line, and
    /// moves nothing. Nor once a key has moved the caret or written.
    pub(super) fn enter_pressed_element(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pressed) = self.pressed_letter.filter(|pressed| pressed.on_it) else {
            return;
        };
        if self.pointer_held
            || self.pending_click.is_some()
            || self.press_left != self.editor_as_it_is(cx)
        {
            return;
        }
        let Self {
            region,
            link_references,
            ..
        } = self;
        let Some(region) = region.as_mut() else {
            return;
        };
        let (written, selection) = region.written(cx);
        if !selection.is_empty() || written.len() != pressed.said {
            return;
        }
        // The caret is right before the letter that was pressed.
        if region.shown_offset(pressed.place, cx) != region.editor.read(cx).cursor() {
            return;
        }
        let Some(marks) = region.marks.as_mut() else {
            return;
        };
        let opens_with = marks.lead.clone();
        let lead = opens_with.len();
        let inline = marks.read(
            &format!("{opens_with}{written}"),
            link_references.iter().map(|(name, _)| name.as_ref()),
        );
        let (caret, letter) = (selection.start + lead, pressed.place + lead);
        let pressed_into = inline.spans.iter().any(|span| {
            span.content.start <= letter && letter < span.content.end && !span.holds(caret)
        });
        if pressed_into {
            self.select_written(pressed.place..pressed.place, window, cx);
        }
    }

    /// Puts what is selected in the block that is open on the clipboard
    /// as its source: the editor would put there what it shows. Answers
    /// whether it did; where the editor shows its source, it does not.
    pub(super) fn copy_written(&self, cx: &mut Context<Self>) -> bool {
        let Some(copied) = self.region.as_ref().and_then(|region| region.copied(cx)) else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(copied));
        true
    }

    /// Takes away what is selected in the block that is open, as a cut
    /// does once it is copied.
    pub(super) fn delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(region) = self.region.as_ref() {
            region
                .editor
                .update(cx, |editor, cx| editor.replace("", window, cx));
        }
    }

    /// Puts the marks of the elements the caret has come to back into the
    /// editor, and takes out those of the elements it has left. Called for
    /// every change the editor tells of, a blink of its caret among them:
    /// with nothing new it reads nothing.
    ///
    /// While the pointer is at work nothing is put back or taken out (see
    /// [`Self::pointer_is_busy`]), and with text selected the marks are
    /// those of where the caret last rested: selecting moves nothing. An
    /// input method is left to compose in the text as it stands.
    pub(super) fn tend_marks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.put_marks(None, false, window, cx);
    }

    /// Selects `selection` of what the region's editor stands for (see
    /// [`Region::written`]); a caret put there shows the marks of what it
    /// is in at once, as one put by a key does.
    pub(super) fn select_written(
        &mut self,
        selection: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_written_showing(selection, false, window, cx);
    }

    /// As [`Self::select_written`], with the marks of what the selection
    /// begins in brought out, as a caret there brings them out: for
    /// selecting what is otherwise out of sight, the address of a link
    /// say, which a search has found.
    pub(super) fn select_written_in_sight(
        &mut self,
        selection: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_written_showing(selection, true, window, cx);
    }

    fn select_written_showing(
        &mut self,
        selection: Range<usize>,
        in_sight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.conceals_marks() {
            self.put_marks(Some(selection), in_sight, window, cx);
            return;
        }
        let Some(region) = self.region.as_ref() else {
            return;
        };
        region.editor.update(cx, |editor, cx| {
            let end = editor.text().len();
            editor.set_selected_range(selection.start.min(end)..selection.end.min(end), cx);
        });
    }

    /// `in_sight` is for a selection asked for with `select`: the marks
    /// of what it begins in are shown with it, see
    /// [`Self::select_written_in_sight`].
    fn put_marks(
        &mut self,
        select: Option<Range<usize>>,
        in_sight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let held = self.pointer_is_busy(cx);
        let Self {
            region,
            link_references,
            ..
        } = self;
        let Some(region) = region.as_mut() else {
            return;
        };
        let Some(marks) = region.marks.as_mut() else {
            return;
        };
        let opens_with = marks.lead.clone();
        let lead = opens_with.len();
        let editor = region.editor.clone();
        let (text, selection, reversed) = {
            let editor = editor.read(cx);
            (
                editor.value(),
                editor.selected_range(),
                editor.is_selection_reversed(),
            )
        };
        let same_text = text.as_ref() == marks.shown;
        if select.is_none() {
            if same_text && (held || marks.seen.as_ref() == Some(&selection)) {
                return;
            }
            let composing = editor.update(cx, |editor, cx| {
                EntityInputHandler::marked_text_range(editor, window, cx).is_some()
            });
            if composing {
                return;
            }
        }
        marks.follow(&text, selection.end);
        let written = marks.concealed.source(&text);
        let source = format!("{opens_with}{written}");
        let inline = marks.read(
            &source,
            link_references.iter().map(|(name, _)| name.as_ref()),
        );
        if held && select.is_none() {
            // Written in while the pointer is held: the marks stay as they
            // are, and what was written is set as what it is.
            marks.seen = Some(selection);
            decorate(marks, &inline, lead, &written, cx);
            return;
        }
        let selected = select
            .clone()
            .unwrap_or_else(|| marks.concealed.selection_to_source(&selection));
        let selected = selected.start.min(written.len())..selected.end.min(written.len());
        // A caret shows the marks of what it is in. With text selected
        // they are those of where the caret last rested, if the text is
        // still the one it rested in: none come out for a selection, and
        // none for one a command made.
        if selected.is_empty() || in_sight {
            marks.rested = Some(selected.start);
        } else if select.is_some() {
            marks.rested = None;
        }
        let (shown, concealed) = shown_with(&written, lead, &inline, marks.rested);
        let select_shown = concealed.to_shown(selected.start)..concealed.to_shown(selected.end);
        if shown != text.as_ref() {
            editor.update(cx, |editor, cx| {
                // No change of the text is told of: the source is as it was.
                editor.set_value(shown.clone(), window, cx);
                editor.set_selected_range_with_direction(select_shown.clone(), reversed, cx);
            });
        } else if select_shown != selection {
            editor.update(cx, |editor, cx| {
                editor.set_selected_range_with_direction(select_shown.clone(), reversed, cx);
            });
        }
        marks.concealed = concealed;
        marks.shown = shown;
        marks.seen = Some(select_shown);
        decorate(marks, &inline, lead, &written, cx);
        cx.notify();
    }

    /// Puts every mark back into the editor of the region, which then
    /// holds its source: for what is about to be done to the text as the
    /// source says it. The marks go out of sight again once that is done,
    /// when the editor next tells of a change.
    pub(super) fn show_all_marks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(region) = self.region.as_mut() else {
            return;
        };
        let Some(marks) = region.marks.as_mut() else {
            return;
        };
        let editor = region.editor.clone();
        let (text, selection, reversed) = {
            let editor = editor.read(cx);
            (
                editor.value(),
                editor.selected_range(),
                editor.is_selection_reversed(),
            )
        };
        marks.follow(&text, selection.end);
        if marks.concealed.is_empty() {
            return;
        }
        let written = marks.concealed.source(&text);
        let selection = marks.concealed.selection_to_source(&selection);
        editor.update(cx, |editor, cx| {
            editor.set_value(written.clone(), window, cx);
            editor.set_selected_range_with_direction(selection, reversed, cx);
        });
        marks.concealed = Concealed::default();
        marks.shown = written;
        // Looked at again whatever the selection is by then.
        marks.seen = None;
    }

    /// Sets the elements of the region just opened as they are drawn.
    pub(super) fn style_marks(&mut self, cx: &mut Context<Self>) {
        let Self {
            region,
            link_references,
            ..
        } = self;
        let Some(region) = region.as_mut() else {
            return;
        };
        let Some(marks) = region.marks.as_mut() else {
            return;
        };
        let opens_with = marks.lead.clone();
        let lead = opens_with.len();
        let text = region.editor.read(cx).value();
        let written = marks.concealed.source(&text);
        let source = format!("{opens_with}{written}");
        let inline = marks.read(
            &source,
            link_references.iter().map(|(name, _)| name.as_ref()),
        );
        if marks.decorations.is_none() {
            marks.decorations = Some(region.editor.update(cx, |editor, cx| {
                editor.create_decorations_collection(Vec::new(), cx)
            }));
        }
        decorate(marks, &inline, lead, &written, cx);
    }
}

/// Sets the elements of `written`, the source the editor stands for, as
/// the renderer draws them, each where the editor has it; the marks that
/// show, and those of blocks, in a quieter color.
fn decorate(marks: &mut Marks, inline: &Inline, lead: usize, written: &str, cx: &mut App) {
    let Some(collection) = marks.decorations.clone() else {
        return;
    };
    let theme = cx.theme();
    // Code has behind it what the renderer draws behind the code of a
    // block of this view.
    let well = preview::written_code_shade(cx);
    let (muted, link, page) = (theme.muted_foreground, theme.link, theme.background);
    let shown = |range: &Range<usize>| -> Option<Range<usize>> {
        let range = range.start.checked_sub(lead)?..range.end.checked_sub(lead)?;
        let range = marks.concealed.to_shown(range.start)..marks.concealed.to_shown(range.end);
        (!range.is_empty()).then_some(range)
    };
    let quiet = HighlightStyle {
        color: Some(muted),
        ..Default::default()
    };
    let mut decorations = Vec::new();
    for range in &inline.quiet {
        if let Some(range) = shown(range) {
            decorations.push(TextDecoration::new(range, quiet));
        }
    }
    // Each before those inside it, whose setting counts where both say.
    for span in &inline.spans {
        let style = match span.kind {
            InlineKind::Strong => HighlightStyle {
                font_weight: Some(FontWeight::BOLD),
                ..Default::default()
            },
            InlineKind::Emphasis => HighlightStyle {
                font_style: Some(FontStyle::Italic),
                ..Default::default()
            },
            InlineKind::Strikethrough => HighlightStyle {
                strikethrough: Some(StrikethroughStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
                ..Default::default()
            },
            InlineKind::Underline => HighlightStyle {
                underline: Some(UnderlineStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
                ..Default::default()
            },
            InlineKind::Code => HighlightStyle {
                background_color: Some(well),
                ..Default::default()
            },
            InlineKind::Link => HighlightStyle {
                color: Some(link),
                underline: Some(UnderlineStyle {
                    thickness: px(1.),
                    color: Some(link.opacity(0.4)),
                    ..Default::default()
                }),
                ..Default::default()
            },
            InlineKind::Highlight => {
                let tag = span
                    .opens()
                    .start
                    .checked_sub(lead)
                    .and_then(|start| written.get(start..span.opens().end - lead));
                let color = highlight_color(tag.and_then(markdown::mark_color));
                HighlightStyle {
                    background_color: Some(color),
                    color: (color.a > 0.).then(|| text_color_over(color, page)),
                    ..Default::default()
                }
            }
        };
        if let Some(range) = shown(&span.content) {
            decorations.push(TextDecoration::new(range, style));
        }
        for mark in [span.opens(), span.closes()] {
            if let Some(range) = shown(&mark) {
                decorations.push(TextDecoration::new(range, quiet));
            }
        }
    }
    marks.faces = faces(&decorations);
    collection.set(decorations, cx);
}

/// Where `decorations` set the text in bold or in italics, each stretch
/// of it once, a later one counting over an earlier where both say.
fn faces(decorations: &[TextDecoration]) -> Vec<(Range<usize>, HighlightStyle)> {
    let shapes = |decoration: &&TextDecoration| {
        decoration.style.font_weight.is_some() || decoration.style.font_style.is_some()
    };
    let shaping: Vec<&TextDecoration> = decorations.iter().filter(shapes).collect();
    let mut cuts: Vec<usize> = shaping
        .iter()
        .flat_map(|decoration| [decoration.range.start, decoration.range.end])
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut faces: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for stretch in cuts.windows(2) {
        let (start, end) = (stretch[0], stretch[1]);
        let mut face = HighlightStyle::default();
        for decoration in &shaping {
            if decoration.range.start <= start && end <= decoration.range.end {
                face.font_weight = decoration.style.font_weight.or(face.font_weight);
                face.font_style = decoration.style.font_style.or(face.font_style);
            }
        }
        if face != HighlightStyle::default() {
            faces.push((start..end, face));
        }
    }
    faces
}

/// The color a highlight is drawn in: the one its tag names, `named`, as
/// far as the renderer knows it, or else its own.
fn highlight_color(named: Option<&str>) -> Hsla {
    let known = named.and_then(|named| {
        if named.starts_with('#') {
            return Rgba::try_from(named).ok().map(Hsla::from);
        }
        Some(Hsla::from(rgb(match named.to_ascii_lowercase().as_str() {
            "black" => 0x000000,
            "white" => 0xffffff,
            "blue" => 0x3b82f6,
            "yellow" => 0xfacc15,
            _ => return None,
        })))
    });
    known.unwrap_or_else(|| rgb(DEFAULT_HIGHLIGHT).into())
}

/// Black or white, whichever is read better over `highlight` on a page of
/// the color `page`: as the renderer sets the text of a highlight.
fn text_color_over(highlight: Hsla, page: Hsla) -> Hsla {
    fn channel(value: f32) -> f32 {
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }
    let rgb = page.to_rgb().blend(highlight.to_rgb());
    let luminance = 0.2126 * channel(rgb.r) + 0.7152 * channel(rgb.g) + 0.0722 * channel(rgb.b);
    if (luminance + 0.05) * (luminance + 0.05) > 0.0525 {
        black()
    } else {
        white()
    }
}
