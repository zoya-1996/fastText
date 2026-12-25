//! Bringing what was changed in one copy of a text into another copy of
//! it: a merge of three texts, a line at a time.
//!
//! `base` is what both copies were when they parted; `ours` and `theirs`
//! are the two copies now. What each did to `base` is taken as changes to
//! its lines: a line changed, lines taken away, lines put in between two
//! lines. A change only one of them made is taken as that one has it, and
//! so it is right beside a change of the other's: a line put in after one
//! the other changed, a line changed above one the other took away. Lines
//! both put in at the same place are all kept, ours first, unless they are
//! the same lines put in twice with something different about them. That,
//! and where both changed the same line, each its own way, is a conflict,
//! and `prefer` says whose is kept.

use std::{
    ops::Range,
    time::{Duration, Instant},
};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

use super::TextEdit;

/// How long finding the lines two texts have in common may take. Past it
/// the lines found so far are taken, which makes for larger stretches but
/// never a wrong merge.
const PATIENCE: Duration = Duration::from_secs(2);

/// How like a line put in is to one taken away for the first to be the
/// second changed: the share of their words that are the same, in order.
const ALIKE: f32 = 0.5;

/// A stretch of lines changed whole is looked at for lines changed one by
/// one only up to this many pairs of a line taken away and one put in.
const PAIRS_AT_MOST: usize = 4096;

/// How many words of a line are looked at to tell how like another it is.
const WORDS_LOOKED_AT: usize = 64;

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
    /// In how many places the text is `theirs` where `ours` differed: how
    /// many places of `ours` the merge changed.
    pub taken: usize,
    /// In how many places both had changed the same lines, each its own
    /// way.
    pub conflicts: usize,
    /// In how many places both had made the same change: what is in
    /// `theirs` and not in `base` that `ours` has already.
    pub same: usize,
    /// The places both had changed, in the order they come.
    pub conflicted: Vec<Conflict>,
}

/// A place both copies changed, each its own way: the lines as each has
/// them, and as they were.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub base: String,
    pub ours: String,
    pub theirs: String,
}

impl Conflict {
    /// Whether what `ours` has here is more what `theirs` has than what was
    /// there before: theirs with more done to it, and not what was there
    /// with something else done to it, or nothing at all.
    pub fn ours_is_of_theirs(&self) -> bool {
        likeness(&self.ours, &self.theirs, usize::MAX)
            > likeness(&self.ours, &self.base, usize::MAX)
    }
}

/// Merges `ours` and `theirs`, the two copies `base` became.
pub fn merge(base: &str, ours: &str, theirs: &str, prefer: Prefer) -> Merged {
    merge_lines(base, ours, theirs, prefer, false)
}

/// As [`merge`], and where both changed the same line, what each did to it
/// is taken where they did it to different words of the line. For copies
/// one of which writes the same things another way (a list after `*` for
/// one after `-`): its way stays in a line the other changed the words of,
/// and an item the other put into a list of its is marked as that list is.
pub fn merge_within_lines(base: &str, ours: &str, theirs: &str, prefer: Prefer) -> Merged {
    merge_lines(base, ours, theirs, prefer, true)
}

fn merge_lines(base: &str, ours: &str, theirs: &str, prefer: Prefer, within: bool) -> Merged {
    let base: Vec<&str> = base.split_inclusive('\n').collect();
    let ours: Vec<&str> = ours.split_inclusive('\n').collect();
    let theirs: Vec<&str> = theirs.split_inclusive('\n').collect();
    let mine = changes_of(&base, &ours, true);
    let others = changes_of(&base, &theirs, true);

    let mut merged = Merged {
        text: String::new(),
        taken: 0,
        conflicts: 0,
        same: 0,
        conflicted: Vec::new(),
    };
    let mut at = 0;
    for met in meetings(&mine, &others) {
        merged
            .text
            .extend(base[at..met.lines.start].iter().copied());
        at = met.lines.end;
        let all_mine = &mine;
        let (mine, others) = (&mine[met.ours.clone()], &others[met.theirs.clone()]);
        let as_ours = told(&base, &ours, mine, &met.lines);
        if others.is_empty() {
            merged.text.extend(as_ours);
            continue;
        }
        let as_theirs = told(&base, &theirs, others, &met.lines);
        if mine.is_empty() {
            merged.taken += 1;
            if within {
                // An item put into a list goes by the mark of the items it
                // is put among, as ours has them.
                let after = ours_line_at(&base, &ours, all_mine, met.lines.end);
                for (ix, line) in as_theirs.iter().enumerate() {
                    let before = merged.text[..merged.text.len().saturating_sub(1)]
                        .rfind('\n')
                        .map_or(merged.text.as_str(), |end| &merged.text[end + 1..]);
                    let after = as_theirs.get(ix + 1).copied().or(after);
                    let line = marked_as_around(line, before, after);
                    merged.text.push_str(&line);
                }
            } else {
                merged.text.extend(as_theirs);
            }
        } else if as_ours == as_theirs {
            merged.same += 1;
            merged.text.extend(as_ours);
        } else if met.lines.is_empty() && holds(&as_theirs, &as_ours) {
            // Both put lines in here, and theirs are ours with more.
            merged.taken += 1;
            merged.same += usize::from(says_something(&as_ours));
            merged.text.extend(as_theirs);
        } else if met.lines.is_empty() && holds(&as_ours, &as_theirs) {
            merged.same += usize::from(says_something(&as_theirs));
            merged.text.extend(as_ours);
        } else if met.lines.is_empty() && !alike(&as_ours, &as_theirs) {
            // Both put lines in here that have nothing to do with each
            // other: all of them stay, ours first.
            merged.taken += 1;
            merged.text.extend(as_ours);
            merged.text.extend(as_theirs);
        } else if let Some(line) = within
            .then(|| in_one_line(&base[met.lines.clone()], &as_ours, &as_theirs))
            .flatten()
        {
            merged.taken += usize::from(line != as_ours[0]);
            merged.text.push_str(&line);
        } else {
            merged.conflicts += 1;
            merged.conflicted.push(Conflict {
                base: base[met.lines.clone()].concat(),
                ours: as_ours.concat(),
                theirs: as_theirs.concat(),
            });
            match prefer {
                Prefer::Ours => merged.text.extend(as_ours),
                Prefer::Theirs => {
                    merged.taken += 1;
                    merged.text.extend(as_theirs);
                }
            }
        }
    }
    merged.text.extend(base[at..].iter().copied());
    merged
}

/// What a copy did to a stretch of `base`: put `now`, of its own, in the
/// place of `was`. With `was` empty, `now` is put in before what `was` is
/// at.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    was: Range<usize>,
    now: Range<usize>,
}

/// What `copy` did to `base`, in the order it comes. With `line_by_line`,
/// a stretch changed whole is told as the lines of it that were changed,
/// each a change of its own, where what was put in is like what was there.
fn changes_of(base: &[&str], copy: &[&str], line_by_line: bool) -> Vec<Change> {
    let met = common_lines(base, copy);
    let mut changes = Vec::new();
    let (mut b, mut c) = (0, 0);
    loop {
        let next = (b..base.len()).find_map(|line| Some((line, met[line]?)));
        let (b_end, c_end) = next.unwrap_or((base.len(), copy.len()));
        if b_end > b || c_end > c {
            let change = Change {
                was: b..b_end,
                now: c..c_end,
            };
            if line_by_line {
                line_by_line_of(base, copy, change, &mut changes);
            } else {
                changes.push(change);
            }
        }
        match next {
            Some((line, at)) => (b, c) = (line + 1, at + 1),
            None => break,
        }
    }
    changes
}

/// Puts `change` into `changes`: as the changes of single lines it is,
/// with what is between them, where lines it put in are like lines that
/// were there, and whole where none is or there are too many to look.
fn line_by_line_of(base: &[&str], copy: &[&str], change: Change, changes: &mut Vec<Change>) {
    let (was, now) = (&base[change.was.clone()], &copy[change.now.clone()]);
    let (n, m) = (was.len(), now.len());
    if n == 0 || m == 0 || (n == 1 && m == 1) || n * m > PAIRS_AT_MOST {
        changes.push(change);
        return;
    }
    let alike: Vec<Vec<f32>> = was
        .iter()
        .map(|was| {
            now.iter()
                .map(|now| likeness(was, now, WORDS_LOOKED_AT))
                .collect()
        })
        .collect();
    // The most likeness there is in pairs of the lines from each on.
    let mut most = vec![vec![0f32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let mut best = most[i + 1][j].max(most[i][j + 1]);
            if alike[i][j] >= ALIKE {
                best = best.max(most[i + 1][j + 1] + alike[i][j]);
            }
            most[i][j] = best;
        }
    }
    let (first_was, first_now) = (change.was.start, change.now.start);
    let mut between = |from: (usize, usize), to: (usize, usize)| {
        if from != to {
            changes.push(Change {
                was: first_was + from.0..first_was + to.0,
                now: first_now + from.1..first_now + to.1,
            });
        }
    };
    let (mut i, mut j) = (0, 0);
    let mut from = (0, 0);
    while i < n && j < m {
        if alike[i][j] >= ALIKE && most[i][j] == most[i + 1][j + 1] + alike[i][j] {
            between(from, (i, j));
            // A line that is the same is no change.
            from = if was[i] == now[j] {
                (i + 1, j + 1)
            } else {
                (i, j)
            };
            between(from, (i + 1, j + 1));
            (i, j) = (i + 1, j + 1);
            from = (i, j);
        } else if most[i][j] == most[i + 1][j] {
            i += 1;
        } else {
            j += 1;
        }
    }
    between(from, (n, m));
}

/// The words of a line: each run of letters and digits of ASCII, and each
/// other character by itself.
fn words(line: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut start = 0;
    let mut in_word = false;
    for (at, c) in line.char_indices() {
        let of_word = c.is_ascii_alphanumeric();
        if at > start && !(in_word && of_word) {
            words.push(&line[start..at]);
            start = at;
        }
        in_word = of_word;
    }
    if start < line.len() {
        words.push(&line[start..]);
    }
    words
}

/// How like two lines are, from 0 to 1: the share of their words, the
/// first `looked_at` of each, that are the same and in the same order. A
/// blank line is like nothing but itself.
fn likeness(a: &str, b: &str, looked_at: usize) -> f32 {
    if a == b {
        return 1.0;
    }
    let (a, b) = (words(a.trim()), words(b.trim()));
    let a = &a[..a.len().min(looked_at)];
    let b = &b[..b.len().min(looked_at)];
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    // The longest run of words, not all next to each other, that both have.
    let mut row = vec![0usize; b.len() + 1];
    for word in a {
        let mut before = 0;
        for (j, other) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if word == other {
                before + 1
            } else {
                above.max(row[j])
            };
            before = above;
        }
    }
    2.0 * row[b.len()] as f32 / (a.len() + b.len()) as f32
}

/// Changes of the two copies that are of the same lines of `base`, and so
/// are to be made one of: those of each, by where they are among all of
/// its changes, and the lines they are of together. Or a change of one
/// copy alone, with none of the other's.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Meeting {
    ours: Range<usize>,
    theirs: Range<usize>,
    lines: Range<usize>,
}

/// Whether two changes, one of each copy, are of the same lines: they
/// share a line, or one puts lines in among those the other changed, or
/// both put lines in at the same place. Lines put in right before or
/// after what the other changed are not of the same lines.
fn meet(a: &Change, b: &Change) -> bool {
    match (a.was.is_empty(), b.was.is_empty()) {
        (true, true) => a.was.start == b.was.start,
        (true, false) => b.was.start < a.was.start && a.was.start < b.was.end,
        (false, true) => a.was.start < b.was.start && b.was.start < a.was.end,
        (false, false) => a.was.start < b.was.end && b.was.start < a.was.end,
    }
}

/// The changes of both copies in the order they come in `base`, those
/// that meet together.
fn meetings(ours: &[Change], theirs: &[Change]) -> Vec<Meeting> {
    // Lines put in before a line come before a change of that line.
    let place = |change: &Change| (change.was.start, !change.was.is_empty());
    let mut meetings = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < ours.len() || j < theirs.len() {
        let ours_first = match (ours.get(i), theirs.get(j)) {
            (Some(mine), Some(other)) => place(mine) <= place(other),
            (mine, _) => mine.is_some(),
        };
        let (mut i_end, mut j_end) = if ours_first { (i + 1, j) } else { (i, j + 1) };
        loop {
            if ours
                .get(i_end)
                .is_some_and(|mine| theirs[j..j_end].iter().any(|other| meet(mine, other)))
            {
                i_end += 1;
            } else if theirs
                .get(j_end)
                .is_some_and(|other| ours[i..i_end].iter().any(|mine| meet(mine, other)))
            {
                j_end += 1;
            } else {
                break;
            }
        }
        let all = || ours[i..i_end].iter().chain(&theirs[j..j_end]);
        let start = all().map(|change| change.was.start).min().unwrap_or(0);
        let end = all().map(|change| change.was.end).max().unwrap_or(0);
        meetings.push(Meeting {
            ours: i..i_end,
            theirs: j..j_end,
            lines: start..end,
        });
        (i, j) = (i_end, j_end);
    }
    meetings
}

/// What `copy` has for the lines `lines` of `base`, given the changes it
/// made among them.
fn told<'t>(
    base: &[&'t str],
    copy: &[&'t str],
    changes: &[Change],
    lines: &Range<usize>,
) -> Vec<&'t str> {
    let mut told = Vec::new();
    let mut at = lines.start;
    for change in changes {
        told.extend(&base[at..change.was.start]);
        told.extend(&copy[change.now.clone()]);
        at = change.was.end;
    }
    told.extend(&base[at..lines.end]);
    told
}

/// What `copy` has for the line `line` of `base`, where it kept that line
/// or changed it for one line; none past the end, or where it did more.
fn ours_line_at<'t>(
    base: &[&'t str],
    copy: &[&'t str],
    changes: &[Change],
    line: usize,
) -> Option<&'t str> {
    let kept = *base.get(line)?;
    let Some(change) = changes
        .iter()
        .find(|change| change.was.start <= line && line < change.was.end)
    else {
        return Some(kept);
    };
    (change.was.len() == 1 && change.now.len() == 1).then(|| copy[change.now.start])
}

/// The mark of a line that is an item of a list: how far it is set in,
/// where its mark is in it, and whether the list is a numbered one. For an
/// item after a bullet the mark is the bullet, and for a numbered one what
/// comes after the number.
fn item_mark(line: &str) -> Option<(usize, usize, bool)> {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let (at, numbered) = if digits == 0 {
        (indent, false)
    } else {
        (indent + digits, true)
    };
    let mark = *line.as_bytes().get(at)?;
    let is_mark = if numbered {
        digits <= 9 && matches!(mark, b'.' | b')')
    } else {
        matches!(mark, b'-' | b'*' | b'+')
    };
    let spaced = matches!(line.as_bytes().get(at + 1), Some(b' ' | b'\t'));
    (is_mark && spaced).then_some((indent, at, numbered))
}

/// `line` with the mark of the item of a list before or after it, where
/// it is an item of the same kind set in as far and marked otherwise: in
/// Markdown another mark begins another list.
fn marked_as_around<'t>(
    line: &'t str,
    before: &str,
    after: Option<&str>,
) -> std::borrow::Cow<'t, str> {
    let Some((indent, at, numbered)) = item_mark(line) else {
        return line.into();
    };
    for around in [Some(before), after].into_iter().flatten() {
        let Some((its_indent, its_at, its_numbered)) = item_mark(around) else {
            continue;
        };
        if (its_indent, its_numbered) != (indent, numbered) {
            continue;
        }
        let mark = &around[its_at..its_at + 1];
        if mark == &line[at..at + 1] {
            break;
        }
        return format!("{}{mark}{}", &line[..at], &line[at + 1..]).into();
    }
    line.into()
}

/// Whether `longer` is `shorter` with more before it or after it.
fn holds(longer: &[&str], shorter: &[&str]) -> bool {
    longer.starts_with(shorter) || longer.ends_with(shorter)
}

/// Whether any of `lines` is not blank.
fn says_something(lines: &[&str]) -> bool {
    lines.iter().any(|line| !line.trim().is_empty())
}

/// Whether lines both copies put in at the same place are the same lines
/// put in twice, each with something of its own to them, and not two
/// things put in: they have a line that says something in common, or a
/// line of one is like a line of the other.
fn alike(ours: &[&str], theirs: &[&str]) -> bool {
    let changes = changes_of(ours, theirs, true);
    let mut at = 0;
    for change in &changes {
        if says_something(&ours[at..change.was.start]) {
            return true;
        }
        at = change.was.end;
    }
    says_something(&ours[at..])
        || changes.iter().any(|change| {
            change.was.len() == 1
                && change.now.len() == 1
                && likeness(
                    ours[change.was.start],
                    theirs[change.now.start],
                    WORDS_LOOKED_AT,
                ) >= ALIKE
        })
}

/// One line both copies changed, with what each did to it, where they did
/// it to different words of it; none where it is not a single line for
/// each, or both changed the same words.
fn in_one_line(base: &[&str], ours: &[&str], theirs: &[&str]) -> Option<String> {
    let (&[base], &[ours], &[theirs]) = (base, ours, theirs) else {
        return None;
    };
    let (base, ours, theirs) = (words(base), words(ours), words(theirs));
    let mine = changes_of(&base, &ours, false);
    let others = changes_of(&base, &theirs, false);
    let mut line = String::new();
    let mut at = 0;
    for met in meetings(&mine, &others) {
        line.extend(base[at..met.lines.start].iter().copied());
        at = met.lines.end;
        let (mine, others) = (&mine[met.ours.clone()], &others[met.theirs.clone()]);
        let as_ours = told(&base, &ours, mine, &met.lines);
        let as_theirs = told(&base, &theirs, others, &met.lines);
        if others.is_empty() || as_ours == as_theirs {
            line.extend(as_ours);
        } else if mine.is_empty() {
            line.extend(as_theirs);
        } else {
            return None;
        }
    }
    line.extend(base[at..].iter().copied());
    Some(line)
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
    fn the_places_both_changed_are_told_as_each_has_them() {
        let base = "# 标题\n\n第一段\n\n第二段\n";
        let ours = "# 标题\n\n第一段，这里改\n\n第二段\n";
        let theirs = "# 标题\n\n第一段，那边改\n\n第二段，那边也改\n";
        for prefer in [Prefer::Ours, Prefer::Theirs] {
            let merged = merge(base, ours, theirs, prefer);
            assert_eq!(merged.conflicts, 1);
            assert_eq!(
                merged.conflicted,
                [Conflict {
                    base: "第一段\n".into(),
                    ours: "第一段，这里改\n".into(),
                    theirs: "第一段，那边改\n".into(),
                }]
            );
        }
        assert_eq!(
            merge(base, ours, theirs, Prefer::Theirs).text,
            "# 标题\n\n第一段，那边改\n\n第二段，那边也改\n"
        );
        assert_eq!(
            merge(base, ours, theirs, Prefer::Ours).text,
            "# 标题\n\n第一段，这里改\n\n第二段，那边也改\n"
        );
    }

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
    fn a_change_right_beside_one_of_the_others_is_not_a_conflict() {
        // Here a line was changed and the one after it taken away; there a
        // line was put in between the two. No line between them is as it
        // was, and still neither changed what the other did.
        let base = "# 纪要\n\n> 参会人：甲、乙\n> 222\n\n正文\n";
        let ours = "# 纪要\n\n> 参会人：甲、某人\n\n正文\n";
        let theirs = "# 纪要\n\n> 参会人：甲、乙\n> [群名片](https://x)\n> 222\n\n正文\n";
        let merged = merge(base, ours, theirs, Prefer::Ours);
        assert_eq!(
            merged.text,
            "# 纪要\n\n> 参会人：甲、某人\n> [群名片](https://x)\n\n正文\n"
        );
        assert_eq!((merged.taken, merged.conflicts, merged.same), (1, 0, 0));

        // Where both changed the first line it is a conflict of that line
        // alone: what was put in after it comes whichever way it goes.
        let theirs = "# 纪要\n\n> 参会人：甲、丙\n> [群名片](https://x)\n> 222\n\n正文\n";
        let merged = merge(base, ours, theirs, Prefer::Ours);
        assert_eq!(
            merged.conflicted,
            [Conflict {
                base: "> 参会人：甲、乙\n".into(),
                ours: "> 参会人：甲、某人\n".into(),
                theirs: "> 参会人：甲、丙\n".into(),
            }]
        );
        assert_eq!(
            merged.text,
            "# 纪要\n\n> 参会人：甲、某人\n> [群名片](https://x)\n\n正文\n"
        );
        assert_eq!(
            merge(base, ours, theirs, Prefer::Theirs).text,
            "# 纪要\n\n> 参会人：甲、丙\n> [群名片](https://x)\n\n正文\n"
        );

        // A line taken away here and changed there is one too.
        let merged = merge("一\n二\n三\n", "一\n三\n", "一\n二，改\n三\n", Prefer::Ours);
        assert_eq!((merged.text.as_str(), merged.conflicts), ("一\n三\n", 1));
        assert_eq!(merged.conflicted[0].ours, "");
        assert!(!merged.conflicted[0].ours_is_of_theirs());
    }

    #[test]
    fn lines_both_put_in_at_the_same_place_all_stay() {
        let base = "一\n";
        let merged = merge(base, "一\n\n这里加\n", "一\n\n那边加\n", Prefer::Ours);
        assert_eq!(merged.text, "一\n\n这里加\n\n那边加\n");
        assert_eq!((merged.taken, merged.conflicts), (1, 0));
        // The same lines, and more after them on one side: once.
        let merged = merge(base, "一\n\n同\n", "一\n\n同\n\n那边加\n", Prefer::Ours);
        assert_eq!(merged.text, "一\n\n同\n\n那边加\n");
        assert_eq!((merged.taken, merged.conflicts, merged.same), (1, 0, 1));
        // The same lines with one of them otherwise on each side are not
        // two things put in, to be kept both: whose stays is asked.
        let ours = "一\n\n> 参会人\n> 333\n";
        let theirs = "一\n\n> 参会人\n> 222\n";
        let merged = merge(base, ours, theirs, Prefer::Ours);
        assert_eq!((merged.text.as_str(), merged.conflicts), (ours, 1));
        assert!(merged.conflicted[0].ours_is_of_theirs());
        assert_eq!(merge(base, ours, theirs, Prefer::Theirs).text, theirs);
        let merged = merge(base, "一\n\n同\n\n这里加\n", "一\n\n同\n", Prefer::Theirs);
        assert_eq!(merged.text, "一\n\n同\n\n这里加\n");
        // And the very same on both: that is no change to ours at all.
        let merged = merge(base, "一\n\n同\n", "一\n\n同\n", Prefer::Ours);
        assert_eq!(
            (merged.text.as_str(), merged.taken, merged.same),
            ("一\n\n同\n", 0, 1)
        );
    }

    #[test]
    fn what_ours_has_of_theirs_with_more_done_to_it_is_told_from_what_it_never_had() {
        let conflict = |ours: &str| {
            merge("第二段\n", ours, "第二段，在飞书里改过\n", Prefer::Ours)
                .conflicted
                .remove(0)
        };
        assert!(conflict("第二段，在飞书里改过，这里又补了\n").ours_is_of_theirs());
        assert!(!conflict("第二段（这里补的）\n").ours_is_of_theirs());
        assert!(!conflict("").ours_is_of_theirs());
    }

    #[test]
    fn a_way_of_writing_stays_in_the_lines_the_other_changed() {
        // Ours writes its list after `*` and its bold between underscores;
        // theirs changed an item, added one, and changed a paragraph.
        let base = "- 一\n- 二\n- 三\n\n这是 **重点** 的一段\n";
        let ours = "* 一\n* 二\n* 三\n\n这是 __重点__ 的一段\n";
        let theirs = "- 一\n- 二，改过\n- 三\n- 四\n\n这是 **重点** 的一段，补充\n";
        let merged = merge_within_lines(base, ours, theirs, Prefer::Theirs);
        assert_eq!(
            merged.text,
            "* 一\n* 二，改过\n* 三\n* 四\n\n这是 __重点__ 的一段，补充\n"
        );
        assert_eq!(merged.conflicts, 0);
        // Line by line alone, a line both changed is one side's whole.
        let merged = merge(base, ours, theirs, Prefer::Theirs);
        assert_eq!(merged.conflicts, 2);
        assert!(merged.text.contains("- 二，改过\n") && merged.text.contains("* 一\n"));

        // Both changed the same words: theirs, as asked.
        let merged = merge_within_lines("- 一\n", "* 一\n", "+ 一\n", Prefer::Theirs);
        assert_eq!((merged.text.as_str(), merged.conflicts), ("+ 一\n", 1));

        // An item put in at the start of a list, in one set further in,
        // and in a numbered one.
        let merged = merge_within_lines("- 二\n", "* 二\n", "- 一\n- 二\n  - 里\n", Prefer::Theirs);
        assert_eq!(merged.text, "* 一\n* 二\n  - 里\n");
        let merged = merge_within_lines("1. 一\n", "1) 一\n", "1. 一\n2. 二\n", Prefer::Theirs);
        assert_eq!(merged.text, "1) 一\n2) 二\n");
        // A list of theirs alone is as they wrote it.
        let merged = merge_within_lines("甲\n", "甲\n", "甲\n\n- 一\n- 二\n", Prefer::Theirs);
        assert_eq!(merged.text, "甲\n\n- 一\n- 二\n");
    }

    #[test]
    fn a_merge_with_one_side_unchanged_is_the_other_side() {
        // Texts put together at random from a few lines, so that lines
        // alike and lines the same come in every order.
        let lines = [
            "一\n",
            "一，改\n",
            "\n",
            "二\n",
            "- 甲\n",
            "* 甲\n",
            "- 乙\n",
            "三三三\n",
        ];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % below as u64) as usize
        };
        let text = |next: &mut dyn FnMut(usize) -> usize| -> String {
            (0..next(9)).map(|_| lines[next(lines.len())]).collect()
        };
        for _ in 0..2000 {
            let (base, other) = (text(&mut next), text(&mut next));
            for prefer in [Prefer::Ours, Prefer::Theirs] {
                assert_eq!(merge(&base, &base, &other, prefer).text, other, "{base:?}");
                assert_eq!(merge(&base, &other, &base, prefer).text, other, "{base:?}");
                let same = merge(&base, &other, &other, prefer);
                assert_eq!((same.text.as_str(), same.conflicts), (other.as_str(), 0));
                assert_eq!(merge_within_lines(&base, &other, &base, prefer).text, other);
            }
            // Whatever the three are, nothing is lost that both kept, and
            // it ends: the lines all three have are in what comes of it.
            let third = text(&mut next);
            let merged = merge(&base, &other, &third, Prefer::Ours);
            assert_eq!(merged.conflicts, merged.conflicted.len());
        }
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
