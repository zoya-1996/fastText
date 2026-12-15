use super::scan::{Fence, frontmatter_end};

/// One heading of the document outline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineHeading {
    /// Heading level, 1 to 6.
    pub level: u8,
    /// The heading text with inline markup removed.
    pub title: String,
    /// Zero-based line of the heading in the source.
    pub line: usize,
    /// Byte offset of the heading line in the source.
    pub offset: usize,
}

/// Whether heading `ix` has headings under it: the one after it is of a
/// deeper level. Only such a heading can be folded.
pub fn has_subheadings(headings: &[OutlineHeading], ix: usize) -> bool {
    headings
        .get(ix + 1)
        .is_some_and(|next| next.level > headings[ix].level)
}

/// The headings that show when some are folded: every heading but those
/// under a folded one, as places in `headings`. What is under a heading is
/// all that follows it down to the next heading of its level or above, so
/// folding one folds away the ones under the ones under it too, whether
/// or not those are folded themselves.
pub fn unfolded(headings: &[OutlineHeading], folded: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut shown = Vec::with_capacity(headings.len());
    // The level of the folded heading that what follows is hidden under.
    let mut under: Option<u8> = None;
    for (ix, heading) in headings.iter().enumerate() {
        if let Some(level) = under {
            if heading.level > level {
                continue;
            }
            under = None;
        }
        shown.push(ix);
        if folded(ix) && has_subheadings(headings, ix) {
            under = Some(heading.level);
        }
    }
    shown
}

/// Tells one heading of a document from the others while the document is
/// written in: its level, what it says, and how many like it stand before
/// it. Where it is, in lines or among the headings, moves with every line
/// added above it, and a heading folded by that would unfold, or another
/// fold in its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HeadingMark {
    level: u8,
    /// A hash of the title: enough to tell headings apart, and nothing to
    /// copy for every heading of a long document.
    title: u64,
    nth: u32,
}

/// The mark of each heading, in the order they stand in.
pub fn heading_marks(headings: &[OutlineHeading]) -> Vec<HeadingMark> {
    use std::hash::{Hash as _, Hasher as _};
    let mut seen: std::collections::HashMap<(u8, u64), u32> = std::collections::HashMap::new();
    headings
        .iter()
        .map(|heading| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            heading.title.hash(&mut hasher);
            let title = hasher.finish();
            let nth = seen.entry((heading.level, title)).or_insert(0);
            let mark = HeadingMark {
                level: heading.level,
                title,
                nth: *nth,
            };
            *nth += 1;
            mark
        })
        .collect()
}

/// Collects ATX (`## Title`) and setext (`Title` over `===` / `---`) headings,
/// skipping fenced code blocks, math blocks and YAML frontmatter.
///
/// A math block is what lies between two lines that are `$$` and nothing
/// else. What is in it is a formula, and the page draws it as one: a line
/// of a matrix over a lone `=` is no heading there, but an equals sign.
pub fn extract_outline(source: &str) -> Vec<OutlineHeading> {
    let mut headings = Vec::new();
    let mut fence: Option<Fence> = None;
    let mut math = false;
    let mut previous: Option<(usize, usize, &str)> = None;
    let skip_until = frontmatter_end(source);

    let mut offset = 0;
    for (line_ix, raw) in source.split_inclusive('\n').enumerate() {
        let line_offset = offset;
        offset += raw.len();
        let line = raw.trim_end_matches(['\n', '\r']);
        if line_offset < skip_until {
            continue;
        }

        if let Some(open) = fence {
            if open.is_closed_by(line) {
                fence = None;
            }
            previous = None;
            continue;
        }
        // A fence in a formula is part of it, as `$$` in code is code.
        if math {
            math = line.trim() != "$$";
            previous = None;
            continue;
        }
        if let Some(open) = Fence::open(line) {
            fence = Some(open);
            previous = None;
            continue;
        }
        if line.trim() == "$$" {
            math = true;
            previous = None;
            continue;
        }

        if let Some((level, title)) = atx_heading(line) {
            headings.push(OutlineHeading {
                level,
                title: plain_inline(title),
                line: line_ix,
                offset: line_offset,
            });
            previous = None;
            continue;
        }

        if let Some(level) = setext_underline(line)
            && let Some((prev_ix, prev_offset, prev_line)) = previous
        {
            headings.push(OutlineHeading {
                level,
                title: plain_inline(prev_line.trim()),
                line: prev_ix,
                offset: prev_offset,
            });
            previous = None;
            continue;
        }

        previous = is_paragraph_text(line).then_some((line_ix, line_offset, line));
    }

    headings
}

/// Parses `## Title ##` into its level and title text.
fn atx_heading(line: &str) -> Option<(u8, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let level = rest.bytes().take_while(|b| *b == b'#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let after = &rest[level..];
    if !after.is_empty() && !after.starts_with([' ', '\t']) {
        return None;
    }
    let title = after.trim();
    // A closing run of `#` only counts when a space separates it from the title.
    let stripped = title.trim_end_matches('#');
    let title = if stripped.len() != title.len() && (stripped.is_empty() || stripped.ends_with(' '))
    {
        stripped.trim_end()
    } else {
        title
    };
    Some((level as u8, title))
}

fn setext_underline(line: &str) -> Option<u8> {
    let trimmed = line.trim();
    if trimmed.is_empty() || line.len() - line.trim_start_matches(' ').len() > 3 {
        return None;
    }
    if trimmed.bytes().all(|b| b == b'=') {
        Some(1)
    } else if trimmed.bytes().all(|b| b == b'-') {
        Some(2)
    } else {
        None
    }
}

/// Whether a line can be the text line of a setext heading: plain paragraph
/// text rather than a quote, list item, table row or indented code.
fn is_paragraph_text(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.is_empty() || line.starts_with("    ") || line.starts_with('\t') {
        return false;
    }
    if trimmed.starts_with(['>', '|', '#']) {
        return false;
    }
    if let Some(rest) = trimmed.strip_prefix(['-', '*', '+'])
        && (rest.is_empty() || rest.starts_with(' '))
    {
        return false;
    }
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    // `1.` and `1)` open an ordered list item.
    !(digits > 0 && trimmed[digits..].starts_with(['.', ')']))
}

/// Drops the inline markup a heading may carry, keeping its readable text.
fn plain_inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    while let Some((ix, ch)) = chars.next() {
        match ch {
            '\\' => {
                if let Some((_, escaped)) = chars.next() {
                    out.push(escaped);
                }
            }
            '*' | '_' | '`' | '~' => {}
            '!' if text[ix + 1..].starts_with('[') => {}
            '[' => {
                // `[label](target)` and `[label][ref]` keep only the label.
                if let Some(close) = text[ix..].find(']') {
                    let label = &text[ix + 1..ix + close];
                    let after = &text[ix + close + 1..];
                    let skip = if after.starts_with('(') {
                        after.find(')').map(|end| end + 1)
                    } else if after.starts_with('[') {
                        after.find(']').map(|end| end + 1)
                    } else {
                        Some(0)
                    };
                    if let Some(skip) = skip {
                        out.push_str(&plain_inline(label));
                        let resume = ix + close + 1 + skip;
                        while chars.peek().is_some_and(|(next, _)| *next < resume) {
                            chars.next();
                        }
                        continue;
                    }
                }
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The titles that show of `source` with the headings so called folded.
    fn showing(source: &str, folded: &[&str]) -> Vec<String> {
        let headings = extract_outline(source);
        unfolded(&headings, |ix| {
            folded.contains(&headings[ix].title.as_str())
        })
        .into_iter()
        .map(|ix| headings[ix].title.clone())
        .collect()
    }

    #[test]
    fn what_is_in_a_math_block_is_no_heading() {
        // A line of a matrix over a lone `=`: to Markdown that is a heading,
        // and to the page, which draws a formula, an equals sign.
        let matrix = "# 文档\n\n$$\n\\begin{pmatrix} a \\\\ b \\end{pmatrix}\n=\n\\begin{pmatrix} c \\\\ d \\end{pmatrix}\n$$\n\n## 后面\n";
        assert_eq!(
            titles(matrix),
            [(1, "文档".to_string()), (2, "后面".to_string())]
        );
        // Nor is a line that opens with `#` in one.
        assert_eq!(titles("$$\n# x\n$$\n# 标题\n"), [(1, "标题".to_string())]);
        // A `$$` in code is code, and opens nothing.
        assert_eq!(titles("```\n$$\n```\n# 标题\n"), [(1, "标题".to_string())]);
        // A formula on one line opens no block.
        assert_eq!(titles("$$ x = 1 $$\n\n# 标题\n"), [(1, "标题".to_string())]);
    }

    #[test]
    fn a_folded_heading_hides_what_is_under_it_and_nothing_else() {
        let source = "# 甲\n## 乙\n### 丙\n## 丁\n# 戊\n";
        assert_eq!(showing(source, &[]), ["甲", "乙", "丙", "丁", "戊"]);
        assert_eq!(showing(source, &["乙"]), ["甲", "乙", "丁", "戊"]);
        // All that is under it, the ones under those too.
        assert_eq!(showing(source, &["甲"]), ["甲", "戊"]);
        // One folded under one that is folded stays as it is, for when the
        // one above is opened again.
        assert_eq!(showing(source, &["甲", "乙"]), ["甲", "戊"]);
        // A heading with nothing under it has nothing to hide.
        assert_eq!(
            showing(source, &["丙", "戊"]),
            ["甲", "乙", "丙", "丁", "戊"]
        );
        // Levels that skip: what is deeper is under it, however deep.
        let skipping = "## 甲\n#### 乙\n### 丙\n## 丁\n# 戊\n### 己\n";
        assert_eq!(showing(skipping, &["甲"]), ["甲", "丁", "戊", "己"]);
        assert_eq!(showing(skipping, &["戊"]), ["甲", "乙", "丙", "丁", "戊"]);
    }

    #[test]
    fn which_headings_have_others_under_them() {
        let headings = extract_outline("# 甲\n## 乙\n## 丙\n# 丁\n");
        let under: Vec<bool> = (0..headings.len())
            .map(|ix| has_subheadings(&headings, ix))
            .collect();
        assert_eq!(under, [true, false, false, false]);
    }

    #[test]
    fn a_heading_is_known_again_when_lines_are_written_above_it() {
        let before = extract_outline("# 甲\n## 小结\n# 乙\n## 小结\n");
        let after = extract_outline("# 新的\n\n一段\n\n# 甲\n## 小结\n# 乙\n## 小结\n");
        let (before, after) = (heading_marks(&before), heading_marks(&after));
        // The two called the same are told apart by which comes first.
        assert_ne!(before[1], before[3]);
        // Each is the heading it was, though it stands elsewhere now.
        assert_eq!(before[..], after[1..]);
        // A heading of another level that says the same is another.
        let other = heading_marks(&extract_outline("# 小结\n## 小结\n"));
        assert_ne!(other[0], other[1]);
    }

    fn titles(source: &str) -> Vec<(u8, String)> {
        extract_outline(source)
            .into_iter()
            .map(|heading| (heading.level, heading.title))
            .collect()
    }

    #[test]
    fn collects_atx_headings_with_levels_and_lines() {
        let outline = extract_outline("# 标题\n\n正文\n\n## Second ##\n###### Six\n");
        assert_eq!(outline.len(), 3);
        assert_eq!(
            (outline[0].level, outline[0].title.as_str(), outline[0].line),
            (1, "标题", 0)
        );
        assert_eq!(
            (outline[1].level, outline[1].title.as_str(), outline[1].line),
            (2, "Second", 4)
        );
        assert_eq!(outline[1].offset, "# 标题\n\n正文\n\n".len());
        assert_eq!(outline[2].level, 6);
    }

    #[test]
    fn ignores_headings_inside_fences_and_frontmatter() {
        let source = "---\ntitle: x\n# not a heading\n---\n\n# Real\n\n```md\n# in code\n```\n\n~~~\n## also code\n~~~\n## After\n";
        assert_eq!(
            titles(source),
            vec![(1, "Real".into()), (2, "After".into())]
        );
    }

    #[test]
    fn a_longer_fence_is_not_closed_by_a_shorter_one() {
        let source = "````markdown\n```swift\n# inner\n```\n````\n# Outer\n";
        assert_eq!(titles(source), vec![(1, "Outer".into())]);
    }

    #[test]
    fn rejects_hashes_without_a_space_and_deep_indents() {
        assert_eq!(
            titles("#hashtag\n####### seven\n    # indented code\n"),
            vec![]
        );
        assert_eq!(titles("#\n"), vec![(1, String::new())]);
    }

    #[test]
    fn collects_setext_headings_but_not_rules_or_lists() {
        let source = "Title\n=====\n\nSub\n---\n\n---\n\n- item\n---\n";
        assert_eq!(titles(source), vec![(1, "Title".into()), (2, "Sub".into())]);
    }

    #[test]
    fn strips_inline_markup_from_titles() {
        assert_eq!(
            titles("## **Bold** `code` [link](https://x.y) ~~gone~~ \\# kept\n"),
            vec![(2, "Bold code link gone # kept".into())]
        );
    }
}
