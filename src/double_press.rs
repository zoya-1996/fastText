//! Two presses of the pointer on a letter select the word that letter is
//! of, in the editors of this app.
//!
//! The editor reads a press as the place between two letters that is
//! nearest to it, and on the second press of two selects the word *after*
//! that place. A press on the right half of a letter is nearest to the
//! place after the letter: pressed there twice, the last letter of a word
//! had the word after it selected (the user pressed twice on `二` in
//! `二、背景` and saw the comma selected). And a press anywhere on the last
//! letter of a line is read as one at the end of the line, where there is
//! no word: pressed twice, it selected nothing.
//!
//! That is the doing of the component, which is kept in `vendor/`. It is
//! put right here and not there: what is changed in that copy has to be
//! changed again whenever the component is taken anew, and this asks no
//! more of the component than it offers anyone, which letter is under a
//! point and where a letter is drawn. The view an editor is drawn in sees
//! a press before the editor does, and has [`aim`] look at it.

use std::{cell::Cell, ops::Range};

use gpui_kit::component::input::{EditorState, RopeExt as _};
use gpui_kit::*;

thread_local! {
    /// Set while a press made again is on its way to the editor: that one
    /// is the editor's as it is.
    static MADE_AGAIN: Cell<bool> = const { Cell::new(false) };
}

/// Looks at a press that is about to reach `editor`. The second press of
/// two on a letter is taken from the editor, and made again on the left
/// half of that letter, where the editor reads it as that letter's; should
/// the editor still not have the letter in what it selected, as on the
/// last letter of a line, the word is selected for it (see [`word_of`]).
///
/// Answers whether it took the press, which is then to go no further.
pub fn aim(
    editor: &Entity<EditorState>,
    event: &MouseDownEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    aim_at(editor, event, None, window, cx)
}

/// The letter of `editor` that is under `position`: where it starts in
/// the editor's text.
pub fn letter_under(
    editor: &Entity<EditorState>,
    position: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Option<usize> {
    // The editor tells it as it tells an input method: counted in units
    // of UTF-16.
    let under = editor.update(cx, |editor, cx| {
        EntityInputHandler::character_index_for_point(editor, position, window, cx)
    })?;
    Some(editor.read(cx).text().offset_utf16_to_offset(under))
}

/// As [`aim`], for the word of the letter that starts at `letter` of the
/// editor's text where one is given: the letter the first press of the
/// two was on, which what the view did since may have moved out from
/// under the pointer.
pub fn aim_at(
    editor: &Entity<EditorState>,
    event: &MouseDownEvent,
    letter: Option<usize>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    // The press made again.
    if MADE_AGAIN.replace(false) {
        return false;
    }
    if event.button != MouseButton::Left || event.click_count != 2 || event.modifiers.modified() {
        return false;
    }
    let pressed = letter;
    let Some(at) = pressed.or_else(|| letter_under(editor, event.position, window, cx)) else {
        return false;
    };
    let state = editor.read(cx);
    let text = state.text();
    // A word is of one line, and a document may be long: only the line
    // is read.
    let row = text.offset_to_point(at).row;
    let line = text.line_start_offset(row)..text.line_end_offset(row);
    if !line.contains(&at) {
        return false;
    }
    let written = text.slice(line.clone()).to_string();
    let Some(letter) = written
        .get(at - line.start..)
        .and_then(|rest| rest.chars().next())
    else {
        return false;
    };
    let word = word_of(&written, at - line.start);
    let word = line.start + word.start..line.start + word.end;
    // Where the letter is drawn, if that is one place: a letter a line
    // wraps at is told as reaching into the next.
    let drawn = state
        .range_to_bounds(&(at..at + letter.len_utf8()))
        .filter(|drawn| {
            let on_one_line = state
                .line_height()
                .is_some_and(|line| drawn.size.height < line * 1.5);
            let under_the_pointer = pressed.is_some() || drawn.contains(&event.position);
            on_one_line && drawn.size.width > px(0.) && under_the_pointer
        });
    let editor = editor.clone();
    let Some(drawn) = drawn else {
        editor.update(cx, |editor, cx| editor.set_selected_range(word, cx));
        return true;
    };
    // On the line the letter is on, which is the pointer's unless the
    // letter has moved.
    let line = match pressed {
        Some(_) => drawn.center().y,
        None => event.position.y,
    };
    let again = MouseDownEvent {
        position: point(drawn.left() + drawn.size.width / 4., line),
        ..event.clone()
    };
    // Once this press has been dealt with: the one made again reaches the
    // view that is dealing with it, too.
    window.defer(cx, move |window, cx| {
        MADE_AGAIN.set(true);
        window.dispatch_event(PlatformInput::MouseDown(again), cx);
        MADE_AGAIN.set(false);
        editor.update(cx, |editor, cx| {
            let selected = editor.selected_range();
            if !(selected.start <= at && at < selected.end) {
                editor.set_selected_range(word, cx);
            }
        });
    });
    true
}

/// The word the letter at `at` of `text` is of, as the editor tells words
/// when one is pressed twice: letters of the Latin and Cyrillic alphabets,
/// digits and `_` run together, and anything else is a word by itself, a
/// character of Chinese or a mark.
fn word_of(text: &str, at: usize) -> Range<usize> {
    let joins = |letter: char| {
        letter == '_'
            || letter.is_ascii_alphanumeric()
            || matches!(
                letter,
                '\u{00C0}'..='\u{024F}'
                    | '\u{0400}'..='\u{04FF}'
                    | '\u{1E00}'..='\u{1EFF}'
                    | '\u{0300}'..='\u{036F}'
            )
    };
    let Some(letter) = text.get(at..).and_then(|rest| rest.chars().next()) else {
        return at..at;
    };
    let end = at + letter.len_utf8();
    if !joins(letter) {
        return at..end;
    }
    let before = text[..at].chars().rev().take_while(|letter| joins(*letter));
    let after = text[end..].chars().take_while(|letter| joins(*letter));
    before
        .map(char::len_utf8)
        .fold(at, |start, len| start - len)
        ..after.map(char::len_utf8).fold(end, |end, len| end + len)
}

#[cfg(test)]
mod tests {
    // `gpui_kit::*` also carries GPUI's `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_word_is_a_run_of_letters_and_anything_else_stands_alone() {
        let word = |text: &str, letter: &str| {
            let at = text.find(letter).unwrap();
            text[word_of(text, at)].to_string()
        };
        assert_eq!(word("alpha beta_2 gamma", "t"), "beta_2");
        assert_eq!(word("alpha beta", "a b"), "alpha");
        assert_eq!(word("二、背景", "二"), "二");
        assert_eq!(word("二、背景", "、"), "、");
        assert_eq!(word("二、背景", "景"), "景");
        assert_eq!(word("naïve café", "ï"), "naïve");
        assert_eq!(word("a  b", " "), " ");
        assert_eq!(word_of("", 0), 0..0);
        assert_eq!(word_of("ab", 2), 2..2);
    }
}
