//! The sidebar's outline: the headings of the document showing, each set
//! in by its level, the one the caret is under marked. A press on one goes
//! to it.
//!
//! A heading that has others under it can be folded, by the arrow before
//! it: what is under it leaves the list until it is unfolded. Which are
//! folded is kept for each document while it is open, by what the heading
//! says and not by where it stands (see [`markdown::HeadingMark`]), so
//! that writing above a folded heading leaves it folded.

use super::*;
use crate::markdown;

/// How far a heading is set in for each level under the shallowest.
const STEP: Pixels = px(12.);

/// The room before a heading for the arrow that folds it. Kept before
/// every heading of an outline that has anything to fold, so that the
/// headings of a level stand under each other whether or not they fold.
const ARROW: Pixels = px(16.);

impl Workspace {
    pub(super) fn render_outline(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let outline = self.outline_shown(cx);
        if outline.headings == 0 {
            return v_flex()
                .size_full()
                .child(pane_head().child(pane_title("大纲", cx)))
                .child(
                    div()
                        .pt_6()
                        .px_4()
                        .text_sm()
                        .text_center()
                        .text_color(cx.theme().muted_foreground)
                        .child("文档里还没有标题"),
                )
                .into_any_element();
        }

        // A long document has headings by the thousand. Only those in view
        // are made into rows: made all at once, they were laid out and
        // painted again with every frame, and a frame of a long document
        // took several times as long with the outline showing as without.
        let rows_made = self.sidebar.outline_rows.clone();
        let count = outline.rows();
        let outline = std::rc::Rc::new(outline);
        let list = uniform_list(
            "outline",
            count,
            cx.processor(move |this, rows: std::ops::Range<usize>, _, cx| {
                let rows = rows.start.min(count)..rows.end.min(count);
                rows_made.set(rows.clone());
                rows.filter_map(|row| this.render_heading(&outline, row, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .flex_1()
        .min_h_0()
        .p_1()
        .text_sm();
        v_flex()
            .size_full()
            .child(pane_head().child(pane_title("大纲", cx)))
            .child(list)
            .into_any_element()
    }

    /// The row of the outline that is `row` of what shows.
    fn render_heading(
        &self,
        outline: &Shown,
        row: usize,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ix = outline.heading(row);
        let headings = self.active_document().read(cx).outline();
        let heading = headings.get(ix)?;
        let depth = heading.level.saturating_sub(outline.top_level) as usize;
        let (offset, line) = (heading.offset, heading.line);
        let title: SharedString = if heading.title.is_empty() {
            "（无标题）".into()
        } else {
            heading.title.clone().into()
        };
        let folds = markdown::has_subheadings(headings, ix);
        let is_folded = outline.folded.contains(&ix);
        let is_current = outline.current == Some(ix);
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        // The arrow, in room that every heading has where any can fold.
        let arrow = outline.folds.then(|| {
            div()
                .id(("outline-fold", ix))
                .flex_none()
                .w(ARROW)
                .h(ARROW)
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.radius)
                .when(folds, |this| {
                    this.cursor_pointer()
                        .hover(|style| style.bg(theme.secondary_active))
                        .child(
                            Icon::new(if is_folded {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            })
                            .xsmall()
                            .text_color(muted.opacity(0.8)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            // The arrow folds; it does not go to the heading.
                            cx.stop_propagation();
                            this.toggle_outline_fold(ix, cx);
                        }))
                })
        });
        let before = if outline.folds { px(2.) } else { px(8.) };
        Some(
            h_flex()
                .id(("outline-heading", ix))
                // As wide as the list, whatever the heading says: the mark
                // of the heading the caret is under is the whole row.
                .w_full()
                .rounded(theme.radius)
                .py_1()
                .pr_2()
                .pl(STEP * depth + before)
                .when(heading.level == outline.top_level, |this| {
                    this.font_weight(FontWeight::MEDIUM)
                })
                .when(is_current, |this| {
                    this.bg(theme.sidebar_accent)
                        .text_color(theme.sidebar_accent_foreground)
                })
                .when(!is_current, |this| {
                    this.hover(|style| style.bg(theme.sidebar_accent.opacity(0.6)))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.jump_to_line(offset, line, window, cx);
                }))
                .children(arrow)
                .child(div().flex_1().min_w_0().truncate().child(title))
                .into_any_element(),
        )
    }

    /// What the outline shows of the document that is showing.
    fn outline_shown(&self, cx: &App) -> Shown {
        let document = self.active_document();
        let folded_marks = self.sidebar.outline_folded.get(&document.entity_id());
        let document = document.read(cx);
        let headings = document.outline();
        let caret = document.editor().read(cx).cursor();
        // They are in the order they stand in the document.
        let under_caret = headings
            .partition_point(|heading| heading.offset <= caret)
            .checked_sub(1);
        // Worked out only for a document that has folded headings: most
        // have none, and a long one has headings by the thousand.
        let (folded, shown) = match folded_marks.filter(|marks| !marks.is_empty()) {
            Some(marks) => {
                let folded: HashSet<usize> = markdown::heading_marks(headings)
                    .iter()
                    .enumerate()
                    .filter(|(ix, mark)| {
                        marks.contains(mark) && markdown::has_subheadings(headings, *ix)
                    })
                    .map(|(ix, _)| ix)
                    .collect();
                let shown = markdown::unfolded(headings, |ix| folded.contains(&ix));
                (folded, Some(shown))
            }
            None => (HashSet::new(), None),
        };
        // The heading the caret is under is marked, or where that one is
        // folded away, the folded one it is under: the last that shows of
        // those up to it.
        let current = match (&shown, under_caret) {
            (Some(shown), Some(at)) => shown
                .partition_point(|ix| *ix <= at)
                .checked_sub(1)
                .map(|row| shown[row]),
            (None, at) => at,
            (_, None) => None,
        };
        Shown {
            headings: headings.len(),
            // Indent relative to the shallowest heading the document uses.
            top_level: headings
                .iter()
                .map(|heading| heading.level)
                .min()
                .unwrap_or(1),
            folds: headings
                .windows(2)
                .any(|pair| pair[1].level > pair[0].level),
            folded,
            shown,
            current,
        }
    }

    /// The headings the outline lists, as what each says: all of them but
    /// those under a folded one.
    pub fn outline_titles(&self, cx: &App) -> Vec<String> {
        let outline = self.outline_shown(cx);
        let headings = self.active_document().read(cx).outline();
        (0..outline.rows())
            .map(|row| headings[outline.heading(row)].title.clone())
            .collect()
    }

    /// The heading the outline marks as the one the caret is under, as
    /// what it says.
    pub fn outline_marked(&self, cx: &App) -> Option<String> {
        let current = self.outline_shown(cx).current?;
        let headings = self.active_document().read(cx).outline();
        Some(headings.get(current)?.title.clone())
    }

    /// Folds heading `ix` of the document's outline, or unfolds it. A
    /// heading with nothing under it has nothing to fold.
    pub fn toggle_outline_fold(&mut self, ix: usize, cx: &mut Context<Self>) {
        let document = self.active_document();
        let id = document.entity_id();
        let mark = {
            let headings = document.read(cx).outline();
            if !markdown::has_subheadings(headings, ix) {
                return;
            }
            markdown::heading_marks(headings)[ix]
        };
        let folded = self.sidebar.outline_folded.entry(id).or_default();
        if !folded.remove(&mark) {
            folded.insert(mark);
        }
        cx.notify();
    }

    /// Forgets what was folded in the outline of a document that has left
    /// the window.
    pub(in crate::workspace) fn forget_outline_of(&mut self, document: EntityId) {
        self.sidebar.outline_folded.remove(&document);
    }

    /// Which headings of the outline were last made into rows. For tests:
    /// a long document's outline is to make only those in view.
    pub fn outline_rows_made(&self) -> std::ops::Range<usize> {
        let rows = self.sidebar.outline_rows.take();
        self.sidebar.outline_rows.set(rows.clone());
        rows
    }
}

/// What the outline shows of a document, worked out once for a frame.
struct Shown {
    /// How many headings the document has.
    headings: usize,
    /// The shallowest level it uses.
    top_level: u8,
    /// Whether any heading has others under it, and so can be folded.
    folds: bool,
    /// The headings that are folded, as places in the document's outline.
    folded: HashSet<usize>,
    /// The headings that show, where some are folded away; all of them
    /// otherwise, and then nothing is listed here.
    shown: Option<Vec<usize>>,
    /// The heading that is marked.
    current: Option<usize>,
}

impl Shown {
    /// How many rows the outline has.
    fn rows(&self) -> usize {
        self.shown.as_ref().map_or(self.headings, Vec::len)
    }

    /// Which heading of the document `row` shows.
    fn heading(&self, row: usize) -> usize {
        match &self.shown {
            Some(shown) => shown.get(row).copied().unwrap_or(usize::MAX),
            None => row,
        }
    }
}
