//! §6.2 Engine A support: single-pass lexical region classifier.
//!
//! Walks the byte stream once, tracking whether each position is
//! in code, a `//` line comment, a `/* */` block comment, a string
//! literal, or a character literal. Handles backslash escapes,
//! backslash-newline line continuation (inside `//` comments the
//! comment continues on the next line, as in C), and the `??/`
//! trigraph as a backslash. Unterminated strings recover at the
//! newline so one bad literal cannot poison the rest of the file.
//!
//! Known simplifications (documented AST-lite deviations): C++ raw
//! strings (`R"(...)"`) are not recognized — the opening quote
//! enters string mode and an inner quote ends it early; digit
//! separators (`1'000`) can be misread as a char literal start.

/// Lexical region of a byte position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    Code,
    LineComment,
    BlockComment,
    StrLit,
    CharLit,
}

impl Region {
    pub fn is_comment(self) -> bool {
        matches!(self, Region::LineComment | Region::BlockComment)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Code,
    LineComment,
    BlockComment,
    Str,
    Char,
}

/// Per-byte region map for one file's text.
#[derive(Debug, Clone)]
pub struct RegionMap {
    regions: Vec<Region>,
}

impl RegionMap {
    /// Classifies every byte of `text` in a single pass.
    pub fn classify(text: &str) -> RegionMap {
        let bytes = text.as_bytes();
        let mut regions = vec![Region::Code; bytes.len()];
        let mut state = State::Code;
        let mut i = 0usize;
        // Length of the effective escape at position i: a real
        // backslash is 1 byte, the `??/` trigraph is 3.
        let escape_len = |i: usize| -> Option<usize> {
            if bytes.get(i) == Some(&b'\\') {
                Some(1)
            } else if bytes[i..].starts_with(b"??/") {
                Some(3)
            } else {
                None
            }
        };
        while i < bytes.len() {
            match state {
                State::Code => {
                    if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
                        regions[i] = Region::LineComment;
                        regions[i + 1] = Region::LineComment;
                        state = State::LineComment;
                        i += 2;
                    } else if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                        regions[i] = Region::BlockComment;
                        regions[i + 1] = Region::BlockComment;
                        state = State::BlockComment;
                        i += 2;
                    } else if bytes[i] == b'"' {
                        regions[i] = Region::StrLit;
                        state = State::Str;
                        i += 1;
                    } else if bytes[i] == b'\'' {
                        regions[i] = Region::CharLit;
                        state = State::Char;
                        i += 1;
                    } else {
                        i += 1;
                    }
                }
                State::LineComment => {
                    regions[i] = Region::LineComment;
                    if bytes[i] == b'\n' {
                        // Does the line end in a continuation
                        // escape (backslash or `??/`)? The escape
                        // was consumed on the previous iteration;
                        // check the bytes just before this newline.
                        let continued = if i >= 1 && bytes[i - 1] == b'\\' {
                            true
                        } else {
                            i >= 3 && bytes[i - 3..i] == *b"??/"
                        };
                        if !continued {
                            state = State::Code;
                        }
                        i += 1;
                    } else {
                        i += 1;
                    }
                }
                State::BlockComment => {
                    if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                        regions[i] = Region::BlockComment;
                        regions[i + 1] = Region::BlockComment;
                        state = State::Code;
                        i += 2;
                    } else {
                        regions[i] = Region::BlockComment;
                        i += 1;
                    }
                }
                State::Str | State::Char => {
                    let region = if state == State::Str {
                        Region::StrLit
                    } else {
                        Region::CharLit
                    };
                    let quote = if state == State::Str { b'"' } else { b'\'' };
                    regions[i] = region;
                    if let Some(len) = escape_len(i) {
                        // Escape: the next byte is literal content.
                        for slot in &mut regions[i..(i + len).min(bytes.len())] {
                            *slot = region;
                        }
                        let next = i + len;
                        if next < bytes.len() {
                            regions[next] = region;
                            i = next + 1;
                        } else {
                            i = next;
                        }
                    } else if bytes[i] == quote {
                        state = State::Code;
                        i += 1;
                    } else if bytes[i] == b'\n' {
                        // Unterminated literal: recover as code.
                        state = State::Code;
                        i += 1;
                    } else {
                        i += 1;
                    }
                }
            }
        }
        RegionMap { regions }
    }

    /// Region at a byte offset (out-of-range reads as Code).
    pub fn region_at(&self, byte: usize) -> Region {
        self.regions.get(byte).copied().unwrap_or(Region::Code)
    }

    /// True when every byte in `start..end` lies in comment regions.
    pub fn is_comment_span(&self, start: usize, end: usize) -> bool {
        if start >= end {
            return false;
        }
        (start..end.min(self.regions.len()))
            .all(|i| self.regions[i].is_comment())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn regions(text: &str) -> Vec<Region> {
        let map = RegionMap::classify(text);
        (0..text.len()).map(|i| map.region_at(i)).collect()
    }

    #[test]
    fn classifies_code_comment_string_char() {
        let text = "int a; // io-pkt\n/* slogf( */ char *s = \"slog.h\"; char c = 'x';\n";
        let map = RegionMap::classify(text);
        let code_pos = text.find("int a").unwrap();
        assert_eq!(map.region_at(code_pos), Region::Code);
        let comment_pos = text.find("io-pkt").unwrap();
        assert_eq!(map.region_at(comment_pos), Region::LineComment);
        let block_pos = text.find("slogf(").unwrap();
        assert_eq!(map.region_at(block_pos), Region::BlockComment);
        let str_pos = text.find("slog.h").unwrap();
        assert_eq!(map.region_at(str_pos), Region::StrLit);
        let char_pos = text.find("'x'").unwrap() + 1;
        assert_eq!(map.region_at(char_pos), Region::CharLit);
    }

    #[test]
    fn escaped_quote_stays_in_string() {
        let text = "char *s = \"say \\\"io-pkt\\\" loudly\"; int after;\n";
        let map = RegionMap::classify(text);
        let pos = text.find("io-pkt").unwrap();
        assert_eq!(map.region_at(pos), Region::StrLit);
        let after = text.find("int after").unwrap();
        assert_eq!(map.region_at(after), Region::Code);
    }

    #[test]
    fn line_comment_continues_after_backslash() {
        let text = "// first \\\nsecond line still comment\nint code;\n";
        let r = regions(text);
        let second = text.find("second").unwrap();
        assert_eq!(r[second], Region::LineComment);
        let code = text.find("int code").unwrap();
        assert_eq!(r[code], Region::Code);
    }

    #[test]
    fn unterminated_string_recovers_at_newline() {
        let text = "char *s = \"oops\nint fine;\n";
        let r = regions(text);
        let pos = text.find("int fine").unwrap();
        assert_eq!(r[pos], Region::Code);
    }

    #[test]
    fn comment_markers_inside_strings_are_not_comments() {
        let text = "char *u = \"http://x\"; // real\n";
        let r = regions(text);
        let http = text.find("http").unwrap();
        assert_eq!(r[http], Region::StrLit);
        let real = text.find("real").unwrap();
        assert_eq!(r[real], Region::LineComment);
    }

    #[test]
    fn is_comment_span() {
        let text = "int a; /* word */\n";
        let map = RegionMap::classify(text);
        let start = text.find("word").unwrap();
        assert!(map.is_comment_span(start, start + 4));
        let code = text.find("int").unwrap();
        assert!(!map.is_comment_span(code, code + 3));
    }
}
