//! Bringing what was changed in one copy of a text into another copy of
//! it: a merge of three texts, a line at a time.
//!
//! `base` is what both copies were when they parted; `ours` and `theirs`
//! are the two copies now. A stretch of lines only one of them changed is
//! taken as that one has it; a stretch both changed, each its own way, is
//! a conflict, and `prefer` says whose is kept.

use std::time::{Duration, Instant};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

use super::TextEdit;

/// How long finding the lines two texts have in common may take. Past it
/// the lines found so far are taken, which makes for larger stretches but
/// never a wrong merge.
const PATIENCE: Duration = Duration::from_secs(2);

/// Whose change is kept where both changed the same lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prefer {
    Ours,
    Theirs,
}

/// What a merge came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merged {
    pub text: String,
    /// In how many stretches the text is `theirs` where `ours` differed:
    /// how many places of `ours` the merge changed.
    pub taken: usize,
    /// In how many stretches both had changed, each its own way.
    pub conflicts: usize,
}

/// Merges `ours` and `theirs`, the two copies `base` became.
pub fn merge(base: &str, ours: &str, theirs: &str, prefer: Prefer) -> Merged {
    let base: Vec<&str> = base.split_inclusive('\n').collect();
    let ours: Vec<&str> = ours.split_inclusive('\n').collect();
    let theirs: Vec<&str> = theirs.split_inclusive('\n').collect();
    let in_ours = common_lines(&base, &ours);
    let in_theirs = common_lines(&base, &theirs);

    let mut merged = Merged {
        text: String::new(),
        taken: 0,
        conflicts: 0,
    };
    let (mut b, mut o, mut t) = (0, 0, 0);
    while b < base.len() || o < ours.len() || t < theirs.len() {
        // A line all three have, where all three are.
        if b < base.len() && in_ours[b] == Some(o) && in_theirs[b] == Some(t) {
            merged.text.push_str(base[b]);
            (b, o, t) = (b + 1, o + 1, t + 1);
            continue;
        }
        // Up to the next line all three have: what is common to two of the
        // texts comes in the same order in both, so it is ahead of all
        // three places.
        let (b_end, o_end, t_end) = (b..base.len())
            .find_map(|line| Some((line, in_ours[line]?, in_theirs[line]?)))
            .unwrap_or((base.len(), ours.len(), theirs.len()));
        let (was, mine, other) = (&base[b..b_end], &ours[o..o_end], &theirs[t..t_end]);
        let kept = if other == was || mine == other {
            mine
        } else if mine == was {
            merged.taken += 1;
            other
        } else {
            merged.conflicts += 1;
            match prefer {
                Prefer::Ours => mine,
                Prefer::Theirs => {
                    merged.taken += 1;
                    other
                }
            }
        };
        merged.text.extend(kept.iter().copied());
        (b, o, t) = (b_end, o_end, t_end);
    }
    merged
}

/// The edit that makes `old` into `new` by replacing only what differs, with
/// the caret at `caret` kept where it was in what did not change, or put at
/// the end of what did, where it was in that.
pub fn edit_between(old: &str, new: &str, caret: usize) -> TextEdit {
    let same_start = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let mut start = same_start;
    while !(old.is_char_boundary(start) && new.is_char_boundary(start)) {
        start -= 1;
    }
    let same_end = old[start..]
        .bytes()
        .rev()
        .zip(new[start..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut end = same_end;
    while !(old.is_char_boundary(old.len() - end) && new.is_char_boundary(new.len() - end)) {
        end -= 1;
    }
    let range = start..old.len() - end;
    let replacement = new[start..new.len() - end].to_string();
    let caret = caret.min(old.len());
    let caret = if caret <= range.start {
        caret
    } else if caret >= range.end {
        caret - range.end + range.start + replacement.len()
    } else {
        range.start + replacement.len()
    };
    TextEdit {
        range,
        replacement,
        selection: caret..caret,
    }
}

/// For each line of `base`, where `other` has it, if it is one of the
/// lines the two have in common.
fn common_lines(base: &[&str], other: &[&str]) -> Vec<Option<usize>> {
    let mut at = vec![None; base.len()];
    let deadline = Instant::now() + PATIENCE;
    for op in capture_diff_slices_deadline(Algorithm::Patience, base, other, Some(deadline)) {
        if let DiffOp::Equal {
            old_index,
            new_index,
            len,
        } = op
        {
            for line in 0..len {
                at[old_index + line] = Some(new_index + line);
            }
        }
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_made_on_one_side_alone_is_taken() {
        let base = "# 标题\n\n第一段\n\n第二段\n";
        let theirs = "# 标题\n\n第一段，改过\n\n第二段\n";
        let merged = merge(base, base, theirs, Prefer::Ours);
        assert_eq!(merged.text, theirs);
        assert_eq!((merged.taken, merged.conflicts), (1, 0));

        // Unchanged on their side: ours stays as it is, however it differs.
        let ours = "# 标题\n\n第一段\n\n第二段\n\n第三段\n";
        let merged = merge(base, ours, base, Prefer::Theirs);
        assert_eq!(merged.text, ours);
        assert_eq!((merged.taken, merged.conflicts), (0, 0));
    }

    #[test]
    fn changes_to_different_lines_are_both_kept() {
        let base = "一\n\n二\n\n三\n";
        let ours = "一，这里改的\n\n二\n\n三\n";
        let theirs = "一\n\n二\n\n三，那边改的\n\n四\n";
        let merged = merge(base, ours, theirs, Prefer::Ours);
        assert_eq!(merged.text, "一，这里改的\n\n二\n\n三，那边改的\n\n四\n");
        assert_eq!((merged.taken, merged.conflicts), (1, 0));
    }

    #[test]
    fn where_both_changed_the_same_lines_the_preferred_side_is_kept() {
        let base = "一\n\n二\n";
        let ours = "一\n\n二，这里\n";
        let theirs = "一\n\n二，那边\n";
        let kept = merge(base, ours, theirs, Prefer::Ours);
        assert_eq!(kept.text, ours);
        assert_eq!((kept.taken, kept.conflicts), (0, 1));
        let taken = merge(base, ours, theirs, Prefer::Theirs);
        assert_eq!(taken.text, theirs);
        assert_eq!((taken.taken, taken.conflicts), (1, 1));
        // The same change on both sides is no conflict.
        let same = merge(base, theirs, theirs, Prefer::Ours);
        assert_eq!(same.text, theirs);
        assert_eq!((same.taken, same.conflicts), (0, 0));
    }

    #[test]
    fn lines_added_and_taken_away_at_the_ends_are_merged() {
        let base = "a\nb\nc";
        let theirs = "start\na\nb\nc\nend";
        let ours = "a\nb\nc";
        assert_eq!(merge(base, ours, theirs, Prefer::Ours).text, theirs);
        // Taken away on their side, at the start and at the end.
        assert_eq!(merge(base, ours, "b\n", Prefer::Ours).text, "b\n");
        // Nothing at all, on any side.
        assert_eq!(merge("", "", "", Prefer::Ours).text, "");
        // Everything new on one side.
        assert_eq!(merge("", "", "x\ny\n", Prefer::Ours).text, "x\ny\n");
    }

    #[test]
    fn the_edit_between_two_texts_replaces_only_what_differs() {
        let apply = |old: &str, edit: &TextEdit| {
            let mut text = old.to_string();
            text.replace_range(edit.range.clone(), &edit.replacement);
            text
        };
        let (old, new) = ("一\n\n二\n\n三\n", "一\n\n二，改过\n\n三\n");
        let edit = edit_between(old, new, 0);
        assert_eq!(&old[edit.range.clone()], "");
        assert_eq!(edit.replacement, "，改过");
        assert_eq!(apply(old, &edit), new);
        // The caret before the change stays; after it, it moves with the
        // text; in it, it goes to its end.
        assert_eq!(edit_between(old, new, 1).selection, 1..1);
        let after = old.len() - 1;
        assert_eq!(edit_between(old, new, after).selection.start, new.len() - 1);
        let (old, new) = ("甲乙丙", "甲丁丙");
        let edit = edit_between(old, new, "甲乙".len());
        assert_eq!(edit.range, "甲".len().."甲乙".len());
        assert_eq!(edit.selection.start, "甲丁".len());
        // Characters that share their first bytes are not split.
        let edit = edit_between("é", "ê", 0);
        assert_eq!((edit.range, edit.replacement.as_str()), (0.."é".len(), "ê"));
        // The same text, and texts one of which holds the other.
        assert!(edit_between("abc", "abc", 1).replacement.is_empty());
        assert_eq!(apply("ab", &edit_between("ab", "abab", 0)), "abab");
        assert_eq!(apply("abab", &edit_between("abab", "ab", 4)), "ab");
    }

    #[test]
    fn a_merge_of_texts_with_much_in_common_finds_it_quickly() {
        // Thousands of lines, most of them the same blank line: lines that
        // are not unique must not make the merge slow or lose its place.
        let paragraph = |n: usize| format!("第 {n} 段，写了一些字。\n\n");
        let base: String = (0..3000).map(paragraph).collect();
        let theirs = base.replace("第 1500 段", "第 1500 段（改过）");
        let ours = base.replace("第 10 段", "第 10 段（这里改的）");
        let started = Instant::now();
        let merged = merge(&base, &ours, &theirs, Prefer::Ours);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(merged.text.contains("第 1500 段（改过）"));
        assert!(merged.text.contains("第 10 段（这里改的）"));
        assert_eq!(merged.text.len(), base.len() + "（改过）（这里改的）".len());
        assert_eq!((merged.taken, merged.conflicts), (1, 0));
    }
}
