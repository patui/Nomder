//! Reading statistics for the status bar: CJK characters, non-CJK words,
//! total characters and an estimated reading time.
//!
//! The counter is streaming, so a large read-only document can be counted one
//! disk page at a time without holding the whole source in memory. A word or a
//! CRLF pair split across two chunks is still counted once.

/// CJK reading speed used for the estimate (characters per minute).
pub const CJK_CHARS_PER_MINUTE: f64 = 350.0;
/// Non-CJK reading speed used for the estimate (words per minute).
pub const WORDS_PER_MINUTE: f64 = 200.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadingStats {
    /// Han, Hiragana, Katakana and Hangul characters.
    pub cjk_chars: usize,
    /// Maximal runs of non-CJK letters, digits or combining marks.
    pub words: usize,
    /// Unicode scalar values, including whitespace and Markdown syntax.
    pub chars: usize,
}

impl ReadingStats {
    pub fn is_empty(&self) -> bool {
        self.chars == 0
    }

    /// Estimated reading time in minutes, combining both reading speeds.
    pub fn reading_minutes(&self) -> f64 {
        self.cjk_chars as f64 / CJK_CHARS_PER_MINUTE + self.words as f64 / WORDS_PER_MINUTE
    }

    /// "< 1 min", "1 min" or "N min"; None for an empty document.
    pub fn reading_time_label(&self) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let minutes = self.reading_minutes();
        if minutes < 1.0 {
            return Some("< 1 min".into());
        }
        Some(format!("{} min", minutes.round().max(1.0) as u64))
    }

    /// Compact single-line status bar summary; None for an empty document.
    pub fn status_label(&self) -> Option<String> {
        let time = self.reading_time_label()?;
        Some(format!(
            "{} CJK · {} {} · {} chars · {}",
            group(self.cjk_chars),
            group(self.words),
            if self.words == 1 { "word" } else { "words" },
            group(self.chars),
            time
        ))
    }
}

fn group(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// True for Han, Hiragana, Katakana and Hangul scalar values.
pub fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF      // Hangul Jamo
        | 0x2E80..=0x2EFF    // CJK Radicals Supplement
        | 0x2F00..=0x2FDF    // Kangxi Radicals
        | 0x3041..=0x309F    // Hiragana
        | 0x30A0..=0x30FF    // Katakana
        | 0x3100..=0x312F    // Bopomofo
        | 0x3131..=0x318E    // Hangul Compatibility Jamo
        | 0x31F0..=0x31FF    // Katakana Phonetic Extensions
        | 0x3400..=0x4DBF    // CJK Extension A
        | 0x4E00..=0x9FFF    // CJK Unified Ideographs
        | 0xA960..=0xA97C    // Hangul Jamo Extended-A
        | 0xAC00..=0xD7A3    // Hangul Syllables
        | 0xD7B0..=0xD7FB    // Hangul Jamo Extended-B
        | 0xF900..=0xFAFF    // CJK Compatibility Ideographs
        | 0xFF66..=0xFF9D    // Halfwidth Katakana
        | 0x20000..=0x2FA1F  // CJK Extensions B..F, Compatibility Supplement
        | 0x30000..=0x323AF  // CJK Extensions G, H
    )
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c as u32, 0x0300..=0x036F)
}

/// Incremental counter; feed chunks in document order, then call finish.
#[derive(Clone, Debug, Default)]
pub struct Counter {
    stats: ReadingStats,
    in_word: bool,
    pending_cr: bool,
}

impl Counter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_str(&mut self, chunk: &str) {
        for c in chunk.chars() {
            if self.pending_cr {
                self.pending_cr = false;
                if c == '\n' {
                    // CRLF is one line break and one character, as editors show it.
                    continue;
                }
            }
            self.stats.chars += 1;
            if c == '\r' {
                self.pending_cr = true;
                self.in_word = false;
            } else if is_cjk(c) {
                // Each CJK character counts on its own and ends a Latin word.
                self.stats.cjk_chars += 1;
                self.in_word = false;
            } else if is_word_char(c) {
                if !self.in_word {
                    self.stats.words += 1;
                    self.in_word = true;
                }
            } else {
                self.in_word = false;
            }
        }
    }

    pub fn finish(self) -> ReadingStats {
        self.stats
    }
}

/// Count a complete in-memory document.
pub fn count(text: &str) -> ReadingStats {
    let mut counter = Counter::new();
    counter.push_str(text);
    counter.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_document_has_no_statistics_or_reading_time() {
        let stats = count("");
        assert_eq!(stats, ReadingStats::default());
        assert!(stats.is_empty());
        assert_eq!(stats.reading_time_label(), None);
        assert_eq!(stats.status_label(), None);
    }

    #[test]
    fn pure_chinese_counts_each_han_character_and_no_words() {
        let text = "你好，世界！\n这是一段中文。";
        let stats = count(text);
        // 你好世界 + 这是一段中文 = 10 Han characters.
        assert_eq!(stats.cjk_chars, 10);
        assert_eq!(stats.words, 0);
        assert_eq!(stats.chars, text.chars().count());
        assert_eq!(stats.reading_time_label().as_deref(), Some("< 1 min"));
    }

    #[test]
    fn japanese_and_korean_count_as_cjk() {
        let stats = count("ひらがな カタカナ 한글 漢字");
        assert_eq!(stats.cjk_chars, 4 + 4 + 2 + 2);
        assert_eq!(stats.words, 0);
        assert!(is_cjk('𠀀'));
        assert!(!is_cjk('。'));
        assert!(!is_cjk('a'));
    }

    #[test]
    fn pure_english_counts_words_and_no_cjk() {
        let stats = count("The quick brown fox jumps over the lazy dog.");
        assert_eq!(stats.cjk_chars, 0);
        assert_eq!(stats.words, 9);
        assert_eq!(stats.chars, 44);
        assert_eq!(stats.status_label().as_deref(), Some("0 CJK · 9 words · 44 chars · < 1 min"));
        assert_eq!(count("word").words, 1);
        assert_eq!(count("word").status_label().as_deref(), Some("0 CJK · 1 word · 4 chars · < 1 min"));
    }

    #[test]
    fn mixed_cjk_english_code_and_punctuation() {
        let text = "# 标题 Title\n\n正文 mixed with English_words, numbers 42 and code().\n\n~~~rust\nfn main() {}\n~~~\n";
        let stats = count(text);
        // 标题 正文 = 4 Han characters.
        assert_eq!(stats.cjk_chars, 4);
        // Title mixed with English words numbers 42 and code rust fn main = 12.
        assert_eq!(stats.words, 12);
        assert_eq!(stats.chars, text.chars().count());
        // Combining accent stays inside the word.
        // café, naïve, 3 and 14 (the decimal point separates numbers).
        assert_eq!(count("cafe\u{301} naïve 3.14").words, 4);
        // A Latin word touching CJK is split from it.
        let touching = count("hello世界world");
        assert_eq!((touching.cjk_chars, touching.words), (2, 2));
    }

    #[test]
    fn crlf_counts_as_one_character_even_across_chunks() {
        assert_eq!(count("a\r\nb").chars, 3);
        assert_eq!(count("a\rb").chars, 3);
        let mut counter = Counter::new();
        counter.push_str("ab\r");
        counter.push_str("\ncd ef");
        let stats = counter.finish();
        assert_eq!(stats.chars, 8);
        assert_eq!(stats.words, 3);
    }

    #[test]
    fn chunked_counting_matches_whole_document_counting() {
        let text = "Hello 世界, streaming words\r\nacross ページ boundaries 한국어 ok\r\n".repeat(50);
        let whole = count(&text);
        for size in [1, 2, 3, 7, 64] {
            let mut counter = Counter::new();
            let mut start = 0;
            while start < text.len() {
                let mut end = (start + size).min(text.len());
                while !text.is_char_boundary(end) {
                    end += 1;
                }
                counter.push_str(&text[start..end]);
                start = end;
            }
            assert_eq!(counter.finish(), whole, "chunk size {size}");
        }
    }

    #[test]
    fn large_document_reading_time_rounds_cleanly() {
        // 7,000 Han characters / 350 = 20 minutes.
        let chinese = count(&"汉".repeat(7_000));
        assert_eq!(chinese.cjk_chars, 7_000);
        assert_eq!(chinese.reading_time_label().as_deref(), Some("20 min"));
        // 1,000 words / 200 = 5 minutes.
        let english = count(&"word ".repeat(1_000));
        assert_eq!(english.words, 1_000);
        assert_eq!(english.reading_time_label().as_deref(), Some("5 min"));
        // Mixed: 3,500 CJK (10 min) + 1,000 words (5 min) = 15 min.
        let mixed = count(&format!("{}{}", "字".repeat(3_500), "word ".repeat(1_000)));
        assert_eq!(mixed.reading_time_label().as_deref(), Some("15 min"));
        // 350 CJK = exactly 1 minute; just below rounds to "< 1 min".
        assert_eq!(count(&"字".repeat(350)).reading_time_label().as_deref(), Some("1 min"));
        assert_eq!(count(&"字".repeat(349)).reading_time_label().as_deref(), Some("< 1 min"));
        // 1.5 minutes rounds to 2 min.
        assert_eq!(count(&"word ".repeat(300)).reading_time_label().as_deref(), Some("2 min"));
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1_000), "1,000");
        assert_eq!(group(12_345_678), "12,345,678");
        let big = count(&"word ".repeat(12_345));
        assert!(big.status_label().unwrap().starts_with("0 CJK · 12,345 words · "));
    }
}
