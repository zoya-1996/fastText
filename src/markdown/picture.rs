//! A picture that is a block of the document by itself, and how wide it is
//! shown.
//!
//! Markdown has no way to say how large a picture is. Where the user gives
//! one a width, the block is written as the HTML that says it,
//! `<img src="…" alt="…" width="320" />`, which every renderer that shows
//! Markdown understands; without a width it is the Markdown it always was.
//! Only what this module wrote, or could have written, is read as a picture
//! block: an `<img>` with attributes it does not know is left to be edited
//! as the source it is.
//!
//! An address is read more freely than Markdown reads it. A path typed or
//! pasted by hand has the spaces of the names in it, `截屏 12.01.png`, and
//! to Markdown that is not a picture at all but a line of text. Here, where
//! a line is `![…](…)` and nothing else, what is between the parentheses is
//! taken for the address whatever spaces it has: whoever wrote that meant a
//! picture.

/// A picture that stands alone as a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureBlock {
    /// What stands for the picture where it cannot be shown.
    pub alt: String,
    /// Where it is, as the document writes it: escaped as a link's address
    /// is, see `pictures::link_to`.
    pub address: String,
    pub title: Option<String>,
    /// How wide it is shown, or `None` for as wide as it is.
    pub width: Option<u32>,
}

impl PictureBlock {
    /// Reads `source`, the whole of a block, if it is a picture and nothing
    /// else.
    pub fn parse(source: &str) -> Option<Self> {
        let source = source.trim();
        if source.contains('\n') {
            return None;
        }
        if source.starts_with("![") {
            Self::parse_markdown(source)
        } else if source
            .get(..4)
            .is_some_and(|head| head.eq_ignore_ascii_case("<img"))
        {
            Self::parse_html(source)
        } else {
            None
        }
    }

    /// `![alt](address "title")`.
    fn parse_markdown(source: &str) -> Option<Self> {
        let rest = source.strip_prefix("![")?;
        // The alt ends at the bracket that is not one of its own.
        let mut depth = 0usize;
        let mut alt_end = None;
        let mut escaped = false;
        for (ix, character) in rest.char_indices() {
            match character {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '[' => depth += 1,
                ']' if depth > 0 => depth -= 1,
                ']' => {
                    alt_end = Some(ix);
                    break;
                }
                _ => {}
            }
        }
        let alt_end = alt_end?;
        let alt = &rest[..alt_end];
        let inside = rest[alt_end + 1..].strip_prefix('(')?.strip_suffix(')')?;
        let inside = inside.trim();
        let (address, title) = if let Some(angled) = inside.strip_prefix('<') {
            let end = angled.find('>')?;
            let title = match angled[end + 1..].trim() {
                "" => None,
                // Nothing but a title may follow.
                quoted => Some(
                    split_title(quoted)
                        .filter(|(before, _)| before.is_empty())?
                        .1,
                ),
            };
            (&angled[..end], title)
        } else {
            match split_title(inside) {
                Some((address, title)) => (address, Some(title)),
                None => (inside, None),
            }
        };
        // A quote or an angle in it, and this is something else than an
        // address: a title left open, say. So are parentheses that do not
        // pair up, which is where one picture ends and more of the line
        // begins.
        if address.is_empty() || address.contains(['"', '<', '>']) || !parentheses_pair(address) {
            return None;
        }
        Some(Self {
            alt: alt.to_string(),
            address: address.to_string(),
            title: title.map(str::to_string),
            width: None,
        })
    }

    /// `<img src="address" alt="alt" width="320" />`, with nothing this
    /// module would not write itself.
    fn parse_html(source: &str) -> Option<Self> {
        let inner = source.get(4..)?.strip_suffix('>')?;
        let inner = inner.strip_suffix('/').unwrap_or(inner);
        // A name has to end where the tag's does.
        if !inner.starts_with(char::is_whitespace) {
            return None;
        }
        let mut picture = Self {
            alt: String::new(),
            address: String::new(),
            title: None,
            width: None,
        };
        let mut rest = inner.trim();
        while !rest.is_empty() {
            let (name, after) = rest.split_once('=')?;
            let quote = after
                .trim_start()
                .chars()
                .next()
                .filter(|c| *c == '"' || *c == '\'')?;
            let after = &after.trim_start()[1..];
            let end = after.find(quote)?;
            let value = unescape(&after[..end]);
            match name.trim().to_ascii_lowercase().as_str() {
                "src" => picture.address = value,
                "alt" => picture.alt = value,
                "title" => picture.title = Some(value),
                "width" => {
                    let number = value.trim().trim_end_matches("px");
                    picture.width = Some(number.parse().ok().filter(|width| *width > 0)?);
                }
                // A height, a style, a class: someone wrote this by hand.
                _ => return None,
            }
            rest = after[end + 1..].trim_start();
        }
        (!picture.address.is_empty()).then_some(picture)
    }

    /// The block as it is written into the document.
    pub fn to_markdown(&self) -> String {
        match self.width {
            Some(width) => {
                let mut written = format!(
                    "<img src=\"{}\" alt=\"{}\"",
                    escape(&self.address),
                    escape(&self.alt)
                );
                if let Some(title) = &self.title {
                    written.push_str(&format!(" title=\"{}\"", escape(title)));
                }
                written.push_str(&format!(" width=\"{width}\" />"));
                written
            }
            None => match &self.title {
                Some(title) => format!("![{}]({} \"{}\")", self.alt, self.address, title),
                None => format!("![{}]({})", self.alt, self.address),
            },
        }
    }

    /// The same picture shown `width` wide, or as wide as it is.
    pub fn with_width(mut self, width: Option<u32>) -> Self {
        self.width = width;
        self
    }
}

/// Takes the title off the end of what stands between the parentheses of a
/// picture: `"…"` or `'…'` after a space, with none of its own quote inside.
/// Answers what is before it, and it.
fn split_title(inside: &str) -> Option<(&str, &str)> {
    let quote = inside
        .chars()
        .next_back()
        .filter(|c| *c == '"' || *c == '\'')?;
    let body = &inside[..inside.len() - 1];
    let open = body.rfind(quote)?;
    let before = &body[..open];
    // Set apart from the address, or all there is.
    if !before.is_empty() && !before.ends_with([' ', '\t']) {
        return None;
    }
    Some((before.trim_end(), &body[open + 1..]))
}

/// Whether every parenthesis in `address` has its other, in order. One
/// behind a backslash is a character like any.
fn parentheses_pair(address: &str) -> bool {
    let mut depth = 0usize;
    let mut escaped = false;
    for character in address.chars() {
        match character {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '(' => depth += 1,
            ')' if depth == 0 => return false,
            ')' => depth -= 1,
            _ => {}
        }
    }
    depth == 0
}

/// Spells out what would end an attribute's value.
fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn unescape(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// A picture found in a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundPicture {
    /// Where in the source it is written.
    pub range: std::ops::Range<usize>,
    pub alt: String,
    pub address: String,
    /// Whether it is written as `![…](…)` in the way every reader of
    /// Markdown takes for a picture. The others are ones only this app
    /// reads as pictures: written as HTML, or with spaces in the address.
    pub plain: bool,
}

/// The pictures in `source`, in the order they come: the ones standing
/// alone, read as the live view reads them, and the ones within text.
/// Pictures named by a reference are left out.
pub fn find_pictures(source: &str) -> Vec<FoundPicture> {
    use markdown::{ParseOptions, mdast::Node};

    fn has_picture(node: &Node) -> bool {
        matches!(node, Node::Image(_))
            || node
                .children()
                .is_some_and(|children| children.iter().any(has_picture))
    }

    fn collect(node: &Node, source: &str, found: &mut Vec<FoundPicture>) {
        let range = node
            .position()
            .map(|position| position.start.offset..position.end.offset);
        if let (Node::Image(image), Some(range)) = (node, range.clone()) {
            found.push(FoundPicture {
                range,
                alt: image.alt.clone(),
                address: image.url.clone(),
                plain: true,
            });
            return;
        }
        // One that stands alone may be written in a way only this app
        // reads as a picture: as HTML, or with spaces in its address.
        if matches!(node, Node::Paragraph(_) | Node::Html(_))
            && !has_picture(node)
            && let Some(range) = range
            && let Some(picture) = source.get(range.clone()).and_then(PictureBlock::parse)
        {
            found.push(FoundPicture {
                range,
                alt: picture.alt,
                address: picture.address,
                plain: false,
            });
            return;
        }
        for child in node.children().into_iter().flatten() {
            collect(child, source, found);
        }
    }

    let mut options = ParseOptions::gfm();
    options.constructs.frontmatter = true;
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    // As for the block map: a document the parser chokes on has none.
    if super::is_nested_too_deeply(source) {
        return Vec::new();
    }
    // Read as the views read it; the places are the same in both.
    let parsed = super::for_parser(source, true);
    let root = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        markdown::to_mdast(&parsed, &options)
    }));
    let mut found = Vec::new();
    if let Ok(Ok(root)) = root {
        collect(&root, source, &mut found);
    }
    found
}

/// `source` with some of its `pictures` written anew, as `![alt](address)`
/// with the address `rewrite` gives for each; the ones it gives none for
/// stay as they are. `pictures` are the ones [`find_pictures`] found in
/// this `source`.
///
/// This is for handing a document to something else that reads Markdown,
/// which has to be shown each picture in the one way all readers take; the
/// address given has to be without spaces and parentheses for that.
pub fn rewrite_pictures(
    source: &str,
    pictures: &[FoundPicture],
    mut rewrite: impl FnMut(usize, &FoundPicture) -> Option<String>,
) -> String {
    let mut rewritten = String::with_capacity(source.len());
    let mut copied = 0;
    for (ix, picture) in pictures.iter().enumerate() {
        // They come in order and apart; one that does not is left alone.
        if picture.range.start < copied || picture.range.end > source.len() {
            continue;
        }
        let Some(address) = rewrite(ix, picture) else {
            continue;
        };
        rewritten.push_str(&source[copied..picture.range.start]);
        // What would end the name early, or the line, is left out of it.
        let alt: String = picture
            .alt
            .chars()
            .filter(|ch| !matches!(ch, '[' | ']' | '\\' | '\n' | '\r'))
            .collect();
        rewritten.push_str(&format!("![{alt}]({address})"));
        copied = picture.range.end;
    }
    rewritten.push_str(&source[copied..]);
    rewritten
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(alt: &str, address: &str, title: Option<&str>, width: Option<u32>) -> PictureBlock {
        PictureBlock {
            alt: alt.into(),
            address: address.into(),
            title: title.map(str::to_string),
            width,
        }
    }

    #[test]
    fn a_picture_alone_is_read_as_one() {
        assert_eq!(
            PictureBlock::parse("![图 1](assets/a%20b.png)"),
            Some(picture("图 1", "assets/a%20b.png", None, None))
        );
        assert_eq!(
            PictureBlock::parse("  ![](https://example.com/x.png \"说明\")  "),
            Some(picture("", "https://example.com/x.png", Some("说明"), None))
        );
        assert_eq!(
            PictureBlock::parse("![a [b] c](<my pictures/x.png>)"),
            Some(picture("a [b] c", "my pictures/x.png", None, None))
        );
        assert_eq!(
            PictureBlock::parse(
                "<img src=\"assets/a.png\" alt=\"图 &quot;1&quot;\" width=\"320\" />"
            ),
            Some(picture("图 \"1\"", "assets/a.png", None, Some(320)))
        );
        assert_eq!(
            PictureBlock::parse("<IMG width='240px' src='a.png'>"),
            Some(picture("", "a.png", None, Some(240)))
        );
        // Spaces that are not the plain one are part of a name.
        assert_eq!(
            PictureBlock::parse("![图](assets/截屏\u{3000}一\u{a0}二.png)"),
            Some(picture(
                "图",
                "assets/截屏\u{3000}一\u{a0}二.png",
                None,
                None
            ))
        );
    }

    #[test]
    fn an_address_may_have_spaces_and_parentheses_in_it() {
        // As a path is typed or pasted by hand.
        assert_eq!(
            PictureBlock::parse("![图](/Users/me/Desktop/截屏 2026-12-02 16.04.33.png)"),
            Some(picture(
                "图",
                "/Users/me/Desktop/截屏 2026-12-02 16.04.33.png",
                None,
                None
            ))
        );
        assert_eq!(
            PictureBlock::parse("![](my pictures/photo (1).png \"说 明\")"),
            Some(picture(
                "",
                "my pictures/photo (1).png",
                Some("说 明"),
                None
            ))
        );
        assert_eq!(
            PictureBlock::parse("![](it's here/a.png 'one')"),
            Some(picture("", "it's here/a.png", Some("one"), None))
        );
        assert_eq!(
            PictureBlock::parse("![](<my pictures/x.png> \"t\")"),
            Some(picture("", "my pictures/x.png", Some("t"), None))
        );
        // Written back as it was.
        let spaced = PictureBlock::parse("![a](my pictures/x 1.png \"t\")").unwrap();
        assert_eq!(spaced.to_markdown(), "![a](my pictures/x 1.png \"t\")");
        let sized = spaced.with_width(Some(200));
        assert_eq!(PictureBlock::parse(&sized.to_markdown()), Some(sized));
    }

    #[test]
    fn what_is_more_than_a_picture_is_not_read_as_one() {
        for other in [
            "",
            "text",
            // Text whose fourth byte is in the middle of a character.
            "# 图片",
            "图片",
            "a图",
            "![a](a.png) and words",
            "words ![a](a.png)",
            "![a](a.png)\n![b](b.png)",
            "[a](a.png)",
            "![a]",
            "![a]()",
            "![a](a.png \"unclosed)",
            "![a](a.png \"one\" \"two\")",
            "![a](<a.png> words)",
            "![a](<a.png> words \"t\")",
            "![a](a.png) ![b](b.png)",
            "![a](a.png) and (words)",
            "![a](a(.png)",
            "![a](\"only a title\")",
            // Written by hand, with what this would not write.
            "<img src=\"a.png\" height=\"40\">",
            "<img src=\"a.png\" style=\"zoom:50%\" />",
            "<img alt=\"no source\" />",
            "<img src=\"a.png\" width=\"wide\">",
            "<image src=\"a.png\">",
            "<img src=\"a.png\"> trailing",
        ] {
            assert_eq!(PictureBlock::parse(other), None, "{other:?}");
        }
    }

    #[test]
    fn a_width_is_written_as_html_and_taken_back_as_markdown() {
        let plain = picture("图", "assets/a.png", None, None);
        assert_eq!(plain.to_markdown(), "![图](assets/a.png)");
        let sized = plain.clone().with_width(Some(320));
        assert_eq!(
            sized.to_markdown(),
            "<img src=\"assets/a.png\" alt=\"图\" width=\"320\" />"
        );
        // What is written reads back the same, either way.
        assert_eq!(
            PictureBlock::parse(&sized.to_markdown()),
            Some(sized.clone())
        );
        assert_eq!(sized.with_width(None).to_markdown(), "![图](assets/a.png)");
        let titled = picture("a \"b\"", "x.png", Some("t <1>"), Some(100));
        assert_eq!(
            PictureBlock::parse(&titled.to_markdown()),
            Some(titled.clone())
        );
        let titled = titled.with_width(None);
        assert_eq!(titled.to_markdown(), "![a \"b\"](x.png \"t <1>\")");
    }

    #[test]
    fn the_pictures_of_a_document_are_found_wherever_they_are() {
        let source = "# 标题\n\n![一](assets/a.png)\n\n文字 ![二](https://example.com/b.png) 文字\n\n\
                      <img src=\"c.png\" width=\"300\">\n\n![四](pics dir/d e.png)\n\n\
                      - 列表 ![五](~/f.png)\n\n```\n![不是](code.png)\n```\n";
        let found = find_pictures(source);
        let seen: Vec<(&str, &str, bool)> = found
            .iter()
            .map(|picture| {
                (
                    picture.alt.as_str(),
                    picture.address.as_str(),
                    picture.plain,
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("一", "assets/a.png", true),
                ("二", "https://example.com/b.png", true),
                // Only this app reads these two as pictures.
                ("", "c.png", false),
                ("四", "pics dir/d e.png", false),
                ("五", "~/f.png", true),
            ]
        );
        // Each is found where it is written.
        assert_eq!(&source[found[0].range.clone()], "![一](assets/a.png)");
        assert_eq!(
            &source[found[2].range.clone()],
            "<img src=\"c.png\" width=\"300\">"
        );
        assert!(find_pictures("没有图片").is_empty());
    }

    #[test]
    fn pictures_are_written_anew_where_that_is_asked() {
        let source = "前 ![一](a b.png) 后\n\n<img src=\"c.png\" width=\"300\">\n\n\
                      ![三[x]](https://example.com/d.png)\n\n![四](pics dir/e.png)\n";
        let found = find_pictures(source);
        // The first is no picture to Markdown, with a space in its address.
        assert_eq!(found.len(), 3);
        let rewritten = rewrite_pictures(source, &found, |ix, picture| {
            (!picture.address.starts_with("https://")).then(|| format!("p{}.png", ix + 1))
        });
        assert_eq!(
            rewritten,
            "前 ![一](a b.png) 后\n\n![](p1.png)\n\n\
             ![三[x]](https://example.com/d.png)\n\n![四](p3.png)\n"
        );
        // What ends a name early does not go into one written anew.
        let renamed = rewrite_pictures(source, &found, |_, _| Some("x.png".into()));
        assert!(renamed.contains("![三x](x.png)"));
        // Nothing asked for, nothing changed.
        assert_eq!(rewrite_pictures(source, &found, |_, _| None), source);
    }
}
