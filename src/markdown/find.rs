//! Finding text in the document that is open: every place it is at, for
//! the bar of the search to count and to step through.

use std::ops::Range;

/// Every place `query` is at in `text`, in order, none reaching into the
/// next.
///
/// With `case_insensitive`, the letters of ASCII match whatever their case
/// and every other character only itself. That is how the source editor
/// finds, and the two are to find the same places: what is counted in one
/// view of a document is what is counted in the other.
pub fn find_all(text: &str, query: &str, case_insensitive: bool) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    let places = |text: &str, query: &str| {
        text.match_indices(query)
            .map(|(at, _)| at..at + query.len())
            .collect()
    };
    // Folding the letters of ASCII moves no byte: what is found in the
    // folded text is where it is in the text itself.
    if case_insensitive && query.bytes().any(|byte| byte.is_ascii_alphabetic()) {
        places(&text.to_ascii_lowercase(), &query.to_ascii_lowercase())
    } else {
        places(text, query)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_place_is_found_in_order() {
        assert_eq!(
            find_all("one two one\nthree one", "one", true),
            [0..3, 8..11, 18..21]
        );
        assert!(find_all("one two", "four", true).is_empty());
        assert!(find_all("one two", "", true).is_empty());
    }

    #[test]
    fn letters_match_whatever_their_case_unless_told_otherwise() {
        assert_eq!(find_all("Foo foo FOO", "foo", true), [0..3, 4..7, 8..11]);
        assert_eq!(find_all("Foo foo FOO", "foo", false), [4..7]);
        assert_eq!(find_all("Note@Draft7", "note@draft", true), [0..10]);
    }

    #[test]
    fn what_is_not_latin_is_found_where_it_is() {
        let text = "笔记写在本机，笔记不联网";
        let found = find_all(text, "笔记", true);
        assert_eq!(found.len(), 2);
        for range in found {
            assert_eq!(&text[range], "笔记");
        }
        // Only the letters of ASCII are folded: the rest is as written.
        let text = "Ünïcode ünïcode";
        let found = find_all(text, "ünïcode", true);
        assert_eq!(found.len(), 1);
        assert_eq!(&text[found[0].clone()], "ünïcode");
        assert_eq!(find_all("表A 表a", "表a", true), [0..4, 5..9]);
    }

    #[test]
    fn places_do_not_reach_into_each_other() {
        assert_eq!(find_all("aaaaa", "aa", true), [0..2, 2..4]);
    }
}
