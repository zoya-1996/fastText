/// Size of a document as shown in the status bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DocumentStats {
    /// CJK characters plus runs of other letters and digits.
    pub words: usize,
    /// Characters that are not whitespace.
    pub characters: usize,
    /// Lines in the source; an empty document has one.
    pub lines: usize,
}

impl DocumentStats {
    /// Counts `source` as it is written, markup included.
    pub fn of(source: &str) -> Self {
        let mut stats = Self {
            lines: 1,
            ..Self::default()
        };
        let mut in_word = false;
        for ch in source.chars() {
            if ch == '\n' {
                stats.lines += 1;
            }
            if !ch.is_whitespace() {
                stats.characters += 1;
            }
            if is_cjk(ch) {
                // Each ideograph or kana reads as a word of its own.
                stats.words += 1;
                in_word = false;
            } else if ch.is_alphanumeric() || (in_word && matches!(ch, '\'' | '’' | '-' | '_')) {
                if !in_word {
                    stats.words += 1;
                    in_word = true;
                }
            } else {
                in_word = false;
            }
        }
        stats
    }

    /// Minutes needed to read the document, at least one for any text.
    pub fn reading_minutes(&self) -> usize {
        const WORDS_PER_MINUTE: usize = 300;
        self.words.div_ceil(WORDS_PER_MINUTE)
    }
}

fn is_cjk(ch: char) -> bool {
    matches!(ch as u32,
        0x3040..=0x30FF      // Hiragana, Katakana
        | 0x3400..=0x4DBF    // CJK Extension A
        | 0x4E00..=0x9FFF    // CJK Unified Ideographs
        | 0xAC00..=0xD7AF    // Hangul syllables
        | 0xF900..=0xFAFF    // CJK Compatibility Ideographs
        | 0x20000..=0x2FA1F  // CJK Extensions B and later
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_cjk_characters_and_latin_words() {
        let stats =
            DocumentStats::of("中文与 English 混排，don't split well-known words。\n第二行");
        assert_eq!(stats.words, 3 + 1 + 2 + 4 + 3);
        assert_eq!(stats.lines, 2);
    }

    #[test]
    fn empty_document_has_one_line_and_no_reading_time() {
        let stats = DocumentStats::of("");
        assert_eq!((stats.words, stats.characters, stats.lines), (0, 0, 1));
        assert_eq!(stats.reading_minutes(), 0);
    }

    #[test]
    fn reading_time_rounds_up() {
        let stats = DocumentStats {
            words: 301,
            ..Default::default()
        };
        assert_eq!(stats.reading_minutes(), 2);
    }
}
