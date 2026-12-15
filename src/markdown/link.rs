//! Finding the link a place in the text is in, as the renderer would draw
//! it: so that the live view can say where the link the caret is in leads,
//! and open it.

use std::ops::Range;

/// A link written in the text: where, and what it leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkAt {
    /// Where it is written, all of it: `[text](address)` and not the text
    /// alone.
    pub range: Range<usize>,
    pub leads_to: LinkTarget,
}

/// Where a link leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// An address written in the link itself.
    Address(String),
    /// The name of a definition, `[name]: address`, written elsewhere in
    /// the document. It is only a link if there is one.
    Reference(String),
}

/// The link that `offset` is in or right beside, on its line: written as
/// `[text](address)`, as `[text][name]`, `[name][]` or `[name]` by a
/// definition, as `<address>`, or as a web address written out
/// (`https://…`, `www.…`), which the renderer makes a link of too. Pictures
/// are not links here, nor is what is in a span of code.
pub fn link_at(source: &str, offset: usize) -> Option<LinkAt> {
    // A caret is always between characters; anything else is taken for the
    // place just before.
    let mut offset = offset.min(source.len());
    while !source.is_char_boundary(offset) {
        offset -= 1;
    }
    let line = super::scan::line_range_at(source, offset);
    links_on_line(&source[line.clone()], line.start)
        .into_iter()
        .find(|link| (link.range.start..=link.range.end).contains(&offset))
}

/// Every link in `source`, as [`link_at`] finds them, in order.
pub fn links_in(source: &str) -> Vec<LinkAt> {
    let mut links = Vec::new();
    let mut start = 0;
    for line in source.split_inclusive('\n') {
        links.extend(links_on_line(line.trim_end_matches(['\n', '\r']), start));
        start += line.len();
    }
    links
}

/// The links of one line, which starts at `start` of the text it is in:
/// those written with brackets first, then the others.
fn links_on_line(text: &str, start: usize) -> Vec<LinkAt> {
    let code = code_spans(text);
    let in_code = |ix: usize| code.iter().any(|span| span.contains(&ix));
    let found = |range: Range<usize>, leads_to: LinkTarget| LinkAt {
        range: start + range.start..start + range.end,
        leads_to,
    };

    let bracketed: Vec<_> = bracketed_links(text)
        .into_iter()
        .filter(|(range, _)| !in_code(range.start))
        .collect();
    let angled = angled_links(text);
    // An address written out inside one in brackets is that one's.
    let inside = |ix: usize| {
        bracketed.iter().any(|(range, _)| range.contains(&ix))
            || angled.iter().any(|range| range.contains(&ix))
    };
    let written_out: Vec<_> = written_out_links(text)
        .into_iter()
        .filter(|range| !inside(range.start))
        .collect();
    let inside_bracketed = |ix: usize| bracketed.iter().any(|(range, _)| range.contains(&ix));
    let others: Vec<_> = angled
        .into_iter()
        .filter(|range| !inside_bracketed(range.start))
        .chain(written_out)
        .filter(|range| !in_code(range.start))
        .map(|range| {
            let written = &text[range.clone()];
            let address = written
                .strip_prefix('<')
                .and_then(|inner| inner.strip_suffix('>'))
                .unwrap_or(written);
            let address = if address.starts_with("www.") {
                format!("http://{address}")
            } else if is_email(address) {
                format!("mailto:{address}")
            } else {
                address.to_string()
            };
            found(range, LinkTarget::Address(address))
        })
        .collect();
    bracketed
        .into_iter()
        .map(|(range, leads_to)| found(range, leads_to))
        .chain(others)
        .collect()
}

/// The spans of code on a line, backticks and all: a run of backticks
/// opens one, and the next run as long closes it.
fn code_spans(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let run_at = |from: usize| {
        let length = bytes[from..]
            .iter()
            .take_while(|byte| **byte == b'`')
            .count();
        from..from + length
    };
    let mut spans = Vec::new();
    let mut ix = 0;
    while ix < bytes.len() {
        if bytes[ix] != b'`' {
            ix += 1;
            continue;
        }
        let open = run_at(ix);
        let mut close = None;
        let mut next = open.end;
        while next < bytes.len() {
            if bytes[next] == b'`' {
                let run = run_at(next);
                if run.len() == open.len() {
                    close = Some(run);
                    break;
                }
                next = run.end;
            } else {
                next += 1;
            }
        }
        match close {
            Some(close) => {
                spans.push(open.start..close.end);
                ix = close.end;
            }
            None => ix = open.end,
        }
    }
    spans
}

/// The links of a line written with brackets: `[text](address "title")`,
/// `[text][name]`, `[name][]` and `[name]`. Pictures, `![…](…)`, are left
/// out, but a link around one is a link.
fn bracketed_links(text: &str) -> Vec<(Range<usize>, LinkTarget)> {
    let mut links = Vec::new();
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(found) = text[from..].find('[') {
        let open = from + found;
        from = open + 1;
        if open > 0 && bytes[open - 1] == b'\\' {
            continue;
        }
        let picture = open > 0 && bytes[open - 1] == b'!';
        // The bracket that closes this one, nested ones in between.
        let mut depth = 0usize;
        let mut close = None;
        for (ix, character) in text[open + 1..].char_indices() {
            match character {
                '[' => depth += 1,
                ']' if depth > 0 => depth -= 1,
                ']' => {
                    close = Some(open + 1 + ix);
                    break;
                }
                _ => {}
            }
        }
        let Some(close) = close else { continue };
        let label = &text[open + 1..close];
        let rest = &text[close + 1..];
        let (end, leads_to) = if let Some(inside) = rest.strip_prefix('(') {
            let Some((address, length)) = address_in_parentheses(inside) else {
                continue;
            };
            (close + 2 + length, LinkTarget::Address(address))
        } else if let Some(inside) = rest.strip_prefix('[') {
            let Some(end) = inside.find(']') else {
                continue;
            };
            let name = &inside[..end];
            let name = if name.trim().is_empty() { label } else { name };
            (close + 2 + end + 1, LinkTarget::Reference(name.to_string()))
        } else {
            // `[name]` alone, unless it is the name of a definition being
            // written, `[name]: address`, or a footnote's, `[^name]`.
            if rest.starts_with(':') || label.starts_with('^') || label.trim().is_empty() {
                continue;
            }
            (close + 1, LinkTarget::Reference(label.to_string()))
        };
        if picture {
            // What is around a picture may still be a link: carry on
            // after it.
            from = end;
            continue;
        }
        links.push((open..end, leads_to));
        from = end;
    }
    links
}

/// The address in `(address "title")`, from just after its `(`, and how
/// far the parentheses reach. The angle brackets an address with spaces is
/// written in, and the title, are left out.
fn address_in_parentheses(inside: &str) -> Option<(String, usize)> {
    let inside_trimmed = inside.trim_start();
    let lead = inside.len() - inside_trimmed.len();
    if let Some(angled) = inside_trimmed.strip_prefix('<') {
        let end = angled.find('>')?;
        let close = angled[end..].find(')')?;
        return Some((angled[..end].to_string(), lead + 1 + end + close + 1));
    }
    // Parentheses inside the address are fine as long as they pair up.
    let mut depth = 0usize;
    for (ix, character) in inside.char_indices() {
        match character {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            ')' => {
                let address = inside[..ix].trim();
                let address = address.split([' ', '\t']).next().unwrap_or_default();
                return (!address.is_empty()).then(|| (address.to_string(), ix + 1));
            }
            _ => {}
        }
    }
    None
}

/// `<https://…>` and `<someone@example.com>`.
fn angled_links(text: &str) -> Vec<Range<usize>> {
    let mut links = Vec::new();
    let mut from = 0;
    while let Some(found) = text[from..].find('<') {
        let open = from + found;
        from = open + 1;
        let Some(length) = text[open + 1..].find('>') else {
            break;
        };
        let inner = &text[open + 1..open + 1 + length];
        let is_address =
            !inner.contains(char::is_whitespace) && (has_scheme(inner) || is_email(inner));
        if is_address {
            links.push(open..open + length + 2);
            from = open + length + 2;
        }
    }
    links
}

/// Whether `text` opens with a scheme, `https:` say, as an address in
/// angle brackets must.
fn has_scheme(text: &str) -> bool {
    let Some((scheme, _)) = text.split_once(':') else {
        return false;
    };
    (2..=32).contains(&scheme.len())
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

fn is_email(text: &str) -> bool {
    let Some((name, domain)) = text.split_once('@') else {
        return false;
    };
    !name.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '-' | '_' | '+'))
}

/// Web addresses written out, which GFM makes links of: from `http://`,
/// `https://` or `www.` to the first space or `<`, less the punctuation
/// that ends a sentence and a `)` that opens nowhere in it.
fn written_out_links(text: &str) -> Vec<Range<usize>> {
    let mut links = Vec::new();
    let mut ix = 0;
    while ix < text.len() {
        let rest = &text[ix..];
        let starts = ["https://", "http://", "www."].iter().any(|lead| {
            rest.get(..lead.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(lead))
        });
        // Only where a word could start: not in the middle of one.
        let after_word = text[..ix]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '/' || c == '.');
        if !starts || after_word {
            ix += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        }
        let length = rest
            .find(|c: char| c.is_whitespace() || c == '<')
            .unwrap_or(rest.len());
        let mut end = ix + length;
        loop {
            let written = &text[ix..end];
            let Some(last) = written.chars().next_back() else {
                break;
            };
            let unpaired =
                last == ')' && written.matches(')').count() > written.matches('(').count();
            if matches!(
                last,
                '?' | '!' | '.' | ',' | ':' | '*' | '_' | '~' | '\'' | '"'
            ) || unpaired
            {
                end -= last.len_utf8();
            } else {
                break;
            }
        }
        let address = &text[ix..end];
        // A scheme and nothing after it is no address.
        let body = address.split_once("//").map_or(address, |(_, body)| body);
        let body = body.strip_prefix("www.").unwrap_or(body);
        if !body.is_empty() && body.contains('.') {
            links.push(ix..end);
        }
        ix += length.max(1);
    }
    links
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The link at `marker`'s place, with the marker taken out.
    fn at(written: &str) -> Option<(String, LinkTarget)> {
        let offset = written.find('|').expect("a | marks the place");
        let source = written.replacen('|', "", 1);
        link_at(&source, offset).map(|link| (source[link.range].to_string(), link.leads_to))
    }

    fn address(text: &str) -> LinkTarget {
        LinkTarget::Address(text.to_string())
    }

    #[test]
    fn a_link_with_its_address_is_found_anywhere_in_it_and_right_beside_it() {
        let link = "[网站](https://example.com \"标题\")";
        let whole = Some((link.to_string(), address("https://example.com")));
        assert_eq!(
            at(&format!("见 [网|站](https://example.com \"标题\") 一节")),
            whole
        );
        assert_eq!(at(&format!("见 |{link} 一节")), whole);
        assert_eq!(at(&format!("见 {link}| 一节")), whole);
        assert_eq!(
            at(&format!("见 [网站](https://exa|mple.com \"标题\") 一节")),
            whole
        );
        assert_eq!(at(&format!("|见 {link} 一节")), None);
        assert_eq!(at(&format!("见 {link} 一|节")), None);
        // Parentheses in the address, and one with spaces in angle brackets.
        assert_eq!(
            at("[维基](https://zh.wikipedia.org/wiki/A_(B)|)"),
            Some((
                "[维基](https://zh.wikipedia.org/wiki/A_(B))".to_string(),
                address("https://zh.wikipedia.org/wiki/A_(B)")
            ))
        );
        assert_eq!(
            at("[报告](<my rep|ort.pdf>)").map(|(_, to)| to),
            Some(address("my report.pdf"))
        );
    }

    #[test]
    fn a_picture_is_no_link_but_a_link_around_one_is() {
        assert_eq!(at("![图|](a.png)"), None);
        assert_eq!(at("![图](a.p|ng)"), None);
        assert_eq!(
            at("[![图](a.png)](https://exam|ple.com)").map(|(_, to)| to),
            Some(address("https://example.com"))
        );
    }

    #[test]
    fn a_link_by_a_definition_is_found_by_its_name() {
        let name = |name: &str| Some(LinkTarget::Reference(name.to_string()));
        assert_eq!(at("见 [网|站][site] 一节").map(|(_, to)| to), name("site"));
        assert_eq!(at("见 [si|te][] 一节").map(|(_, to)| to), name("site"));
        assert_eq!(at("见 [si|te] 一节").map(|(_, to)| to), name("site"));
        // The definition itself, and a footnote, are not links.
        assert_eq!(at("[si|te]: https://example.com"), None);
        assert_eq!(at("正文[^no|te]"), None);
    }

    #[test]
    fn addresses_in_angle_brackets_and_written_out_are_links() {
        assert_eq!(
            at("见 <https://exa|mple.com/a> 一节"),
            Some((
                "<https://example.com/a>".to_string(),
                address("https://example.com/a")
            ))
        );
        assert_eq!(
            at("写信到 <some|one@example.com>").map(|(_, to)| to),
            Some(address("mailto:someone@example.com"))
        );
        // Written out: to the first space, less what ends the sentence.
        assert_eq!(
            at("看 https://example.com/a?b=|1. 然后"),
            Some((
                "https://example.com/a?b=1".to_string(),
                address("https://example.com/a?b=1")
            ))
        );
        assert_eq!(
            at("(see www.exam|ple.com)").map(|(_, to)| to),
            Some(address("http://www.example.com"))
        );
        assert_eq!(
            at("(see https://example.com/|a)").map(|(written, _)| written),
            Some("https://example.com/a".to_string())
        );
        assert_eq!(at("https://|"), None);
        assert_eq!(at("not a link: xhttps://exam|ple.com"), None);
    }

    #[test]
    fn what_is_in_code_is_no_link() {
        assert_eq!(at("`[a](htt|ps://example.com)`"), None);
        assert_eq!(at("`` see https://exa|mple.com ``"), None);
        assert_eq!(
            at("`code` [a](htt|ps://example.com)").map(|(_, to)| to),
            Some(address("https://example.com"))
        );
    }

    #[test]
    fn every_link_of_a_text_is_listed_where_it_is() {
        let source = "a [x](https://a.cn) b\n`[y](https://b.cn)` <https://c.cn>\nwww.d.cn";
        let found: Vec<_> = links_in(source)
            .into_iter()
            .map(|link| (source[link.range].to_string(), link.leads_to))
            .collect();
        assert_eq!(
            found,
            [
                ("[x](https://a.cn)".to_string(), address("https://a.cn")),
                ("<https://c.cn>".to_string(), address("https://c.cn")),
                ("www.d.cn".to_string(), address("http://www.d.cn")),
            ]
        );
    }

    #[test]
    fn code_spans_pair_runs_of_the_same_length() {
        assert_eq!(code_spans("a `b` c"), [2..5]);
        assert_eq!(code_spans("``a ` b`` c"), [0..9]);
        assert_eq!(code_spans("a ` b"), Vec::<Range<usize>>::new());
    }
}
