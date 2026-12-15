//! A linear log of text changes that can be walked back and forth.

/// One replacement: at `start`, `old` gave way to `new`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Byte offset of the replaced text.
    pub start: usize,
    pub old: String,
    pub new: String,
}

impl Change {
    /// Describes the replacement of `old` by `new`, both starting at `start`,
    /// by the part of them that differs.
    pub fn between(start: usize, old: &str, new: &str) -> Self {
        let prefix = common_prefix(old, new);
        let suffix = common_suffix(&old[prefix..], &new[prefix..]);
        Self {
            start: start + prefix,
            old: old[prefix..old.len() - suffix].to_string(),
            new: new[prefix..new.len() - suffix].to_string(),
        }
    }

    pub fn is_noop(&self) -> bool {
        self.old == self.new
    }

    /// Byte offset just past the text this change left behind.
    pub fn end(&self) -> usize {
        self.start + self.new.len()
    }

    fn inverse(&self) -> Self {
        Self {
            start: self.start,
            old: self.new.clone(),
            new: self.old.clone(),
        }
    }
}

/// Length of the longest prefix `a` and `b` share, on a character boundary.
fn common_prefix(a: &str, b: &str) -> usize {
    let mut len = a.bytes().zip(b.bytes()).take_while(|(a, b)| a == b).count();
    while !a.is_char_boundary(len) {
        len -= 1;
    }
    len
}

/// Length of the longest suffix `a` and `b` share, on a character boundary.
fn common_suffix(a: &str, b: &str) -> usize {
    let mut len = a
        .bytes()
        .rev()
        .zip(b.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while !a.is_char_boundary(a.len() - len) {
        len -= 1;
    }
    len
}

/// The most steps kept; older ones are forgotten.
const MAX_STEPS: usize = 500;

/// The changes made to a text, grouped into the steps undo takes back.
///
/// The log only describes changes; whoever owns the text applies what
/// [`Self::undo`] and [`Self::redo`] return.
#[derive(Debug, Default)]
pub struct History {
    undo: Vec<Vec<Change>>,
    redo: Vec<Vec<Change>>,
    /// The next change starts a step of its own, however soon it comes.
    sealed: bool,
    /// The next change joins the latest step, however late it comes.
    glued: bool,
}

impl History {
    /// Records a change that was just made. With `joins_previous` it becomes
    /// part of the latest step, unless that step was sealed.
    pub fn record(&mut self, change: Change, joins_previous: bool) {
        let (sealed, glued) = (self.sealed, self.glued);
        if change.is_noop() {
            return;
        }
        self.sealed = false;
        self.glued = false;
        self.redo.clear();
        match self.undo.last_mut() {
            Some(step) if glued || (joins_previous && !sealed) => step.push(change),
            _ => {
                if self.undo.len() == MAX_STEPS {
                    self.undo.remove(0);
                }
                self.undo.push(vec![change]);
            }
        }
    }

    /// Ends the latest step: the next change starts a new one.
    pub fn seal(&mut self) {
        self.sealed = true;
        self.glued = false;
    }

    /// Makes the next change part of the latest step, for a change that only
    /// tidies up after it.
    pub fn glue(&mut self) {
        self.glued = true;
    }

    /// Takes back the latest step. Returns the changes to apply, in order.
    pub fn undo(&mut self) -> Option<Vec<Change>> {
        let step = self.undo.pop()?;
        let changes = step.iter().rev().map(Change::inverse).collect();
        self.redo.push(step);
        self.seal();
        Some(changes)
    }

    /// Makes the step last taken back again. Returns the changes to apply,
    /// in order.
    pub fn redo(&mut self) -> Option<Vec<Change>> {
        let step = self.redo.pop()?;
        let changes = step.clone();
        self.undo.push(step);
        self.seal();
        Some(changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &mut String, changes: &[Change]) {
        for change in changes {
            assert_eq!(
                &text[change.start..change.start + change.old.len()],
                change.old
            );
            text.replace_range(change.start..change.start + change.old.len(), &change.new);
        }
    }

    fn insert(start: usize, new: &str) -> Change {
        Change {
            start,
            old: String::new(),
            new: new.to_string(),
        }
    }

    #[test]
    fn a_change_is_reduced_to_what_differs() {
        assert_eq!(
            Change::between(10, "标题一", "标题二"),
            Change {
                start: 16,
                old: "一".to_string(),
                new: "二".to_string(),
            }
        );
        assert_eq!(Change::between(0, "abc", "abXc"), insert(2, "X"));
        assert!(Change::between(3, "same", "same").is_noop());
        // "é" and "è" share their first byte; the change starts before it.
        assert_eq!(Change::between(0, "é", "è").start, 0);
    }

    #[test]
    fn joined_changes_undo_as_one_step() {
        let mut text = String::new();
        let mut history = History::default();
        for (ix, ch) in ["a", "b", "c"].into_iter().enumerate() {
            let change = insert(ix, ch);
            apply(&mut text, std::slice::from_ref(&change));
            history.record(change, true);
        }
        assert_eq!(text, "abc");

        apply(&mut text, &history.undo().unwrap());
        assert_eq!(text, "");
        assert!(history.undo().is_none());

        apply(&mut text, &history.redo().unwrap());
        assert_eq!(text, "abc");
        assert!(history.redo().is_none());
    }

    #[test]
    fn a_seal_separates_steps_and_glue_joins_them() {
        let mut text = String::new();
        let mut history = History::default();
        let type_text = |history: &mut History, text: &mut String, new: &str, joins: bool| {
            let change = insert(text.len(), new);
            apply(text, std::slice::from_ref(&change));
            history.record(change, joins);
        };

        type_text(&mut history, &mut text, "one", true);
        history.seal();
        type_text(&mut history, &mut text, " two", true);
        history.glue();
        type_text(&mut history, &mut text, "\n", false);
        assert_eq!(text, "one two\n");

        apply(&mut text, &history.undo().unwrap());
        assert_eq!(text, "one");
        apply(&mut text, &history.undo().unwrap());
        assert_eq!(text, "");
    }

    #[test]
    fn a_new_change_discards_what_could_be_redone() {
        let mut history = History::default();
        history.record(insert(0, "a"), false);
        history.undo().unwrap();
        history.record(insert(0, "b"), false);
        assert!(history.redo().is_none());
    }

    #[test]
    fn noop_changes_leave_no_step() {
        let mut history = History::default();
        history.seal();
        history.record(Change::between(0, "x", "x"), false);
        assert!(history.undo().is_none());
    }
}
