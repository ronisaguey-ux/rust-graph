use lsp_types::{Position, Range};

/// Per-file line table: byte offsets of line starts plus each line's UTF-16 length.
#[derive(Debug, Clone, Default)]
pub struct LineIndex {
    starts: Vec<u32>,
    line_lens: Vec<u32>,
    #[allow(dead_code)]
    text_len: u32,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut line_ranges: Vec<(usize, usize)> = Vec::new();
        let mut start = 0usize;
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'\n' {
                let mut end = i;
                if end > start && bytes[end - 1] == b'\r' {
                    end -= 1;
                }
                line_ranges.push((start, end));
                start = i + 1;
                i += 1;
            } else {
                i += 1;
            }
        }
        if start <= bytes.len() {
            line_ranges.push((start, bytes.len()));
        }
        if line_ranges.is_empty() {
            line_ranges.push((0, 0));
        }

        let mut starts = Vec::with_capacity(line_ranges.len());
        let mut line_lens = Vec::with_capacity(line_ranges.len());
        for (s, e) in &line_ranges {
            starts.push(*s as u32);
            let content = &text[*s..*e];
            let len: u32 = content.chars().map(|c| c.len_utf16() as u32).sum();
            line_lens.push(len);
        }

        LineIndex {
            starts,
            line_lens,
            text_len: text.len() as u32,
        }
    }

    pub fn line_count(&self) -> u32 {
        self.starts.len() as u32
    }

    pub fn line_start(&self, line0: u32) -> Option<usize> {
        let idx = line0 as usize;
        if idx >= self.starts.len() {
            return None;
        }
        Some(self.starts[idx] as usize)
    }

    pub fn line_length_utf16(&self, line0: u32) -> Option<u32> {
        let idx = line0 as usize;
        if idx >= self.line_lens.len() {
            return None;
        }
        Some(self.line_lens[idx])
    }

    pub fn position_to_offset(&self, text: &str, pos: Position) -> Option<usize> {
        let line = pos.line as usize;
        if line >= self.starts.len() {
            return None;
        }
        let line_start_byte = self.starts[line] as usize;
        let next_start = if line + 1 < self.starts.len() {
            self.starts[line + 1] as usize
        } else {
            text.len()
        };
        let mut content_end = next_start;
        let bytes = text.as_bytes();
        let mut stripped_nl = false;
        if content_end > line_start_byte
            && content_end - 1 < bytes.len()
            && bytes[content_end - 1] == b'\n'
        {
            content_end -= 1;
            stripped_nl = true;
        }
        if stripped_nl
            && content_end > line_start_byte
            && content_end - 1 < bytes.len()
            && bytes[content_end - 1] == b'\r'
        {
            content_end -= 1;
        }

        let content = &text[line_start_byte..content_end];
        let total: u32 = content.chars().map(|c| c.len_utf16() as u32).sum();
        if pos.character > total {
            return None;
        }

        let mut remaining = pos.character;
        let mut byte_offset = line_start_byte;
        for ch in content.chars() {
            if remaining == 0 {
                break;
            }
            let w = ch.len_utf16() as u32;
            if remaining < w {
                return None;
            }
            remaining -= w;
            byte_offset += ch.len_utf8();
        }
        if remaining != 0 {
            return None;
        }
        Some(byte_offset)
    }

    pub fn offset_to_position(&self, text: &str, offset: usize) -> Option<Position> {
        if offset > text.len() {
            return None;
        }
        if !text.is_char_boundary(offset) {
            return None;
        }
        if self.starts.is_empty() {
            if offset == 0 {
                return Some(Position {
                    line: 0,
                    character: 0,
                });
            }
            return None;
        }

        let key = offset as u32;
        let mut line = match self.starts.binary_search(&key) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        if line >= self.starts.len() {
            line = self.starts.len() - 1;
        }

        let line_start_byte = self.starts[line] as usize;
        let next_start = if line + 1 < self.starts.len() {
            self.starts[line + 1] as usize
        } else {
            text.len()
        };
        let mut content_end = next_start;
        let bytes = text.as_bytes();
        let mut stripped_nl = false;
        if content_end > line_start_byte
            && content_end - 1 < bytes.len()
            && bytes[content_end - 1] == b'\n'
        {
            content_end -= 1;
            stripped_nl = true;
        }
        if stripped_nl
            && content_end > line_start_byte
            && content_end - 1 < bytes.len()
            && bytes[content_end - 1] == b'\r'
        {
            content_end -= 1;
        }

        let effective_offset = if offset > content_end {
            content_end
        } else {
            offset
        };
        // ensure within [line_start, content_end]
        let effective_offset = effective_offset.max(line_start_byte).min(content_end);

        let slice = &text[line_start_byte..effective_offset];
        let col: u32 = slice.chars().map(|c| c.len_utf16() as u32).sum();
        Some(Position {
            line: line as u32,
            character: col,
        })
    }

    /// Range for 1-based inclusive start..=end lines as rust-graph records them.
    pub fn range_for_lines(&self, start_line: u32, end_line: u32) -> Range {
        let n = self.starts.len() as u32;
        if n == 0 {
            return Range {
                start: Position {
                    line: 0,
                    character: 0,
                },
                end: Position {
                    line: 0,
                    character: 0,
                },
            };
        }
        let s = start_line.clamp(1, n);
        let mut e = end_line.clamp(1, n);
        if e < s {
            e = s;
        }
        let start = Position {
            line: s - 1,
            character: 0,
        };
        let end_char = self.line_length_utf16(e - 1).unwrap_or(0);
        let end = Position {
            line: e - 1,
            character: end_char,
        };
        Range { start, end }
    }

    pub fn line_position(&self, line1: u32) -> Position {
        Position {
            line: line1.max(1).saturating_sub(1),
            character: 0,
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn pos(line: u32, character: u32) -> Position {
        Position { line, character }
    }

    #[test]
    fn ascii_lf_roundtrip() {
        let text = "abc\ndef\nghi";
        let idx = LineIndex::new(text);
        assert_eq!(idx.line_count(), 3);
        assert_eq!(idx.line_start(0), Some(0));
        assert_eq!(idx.line_start(1), Some(4));
        assert_eq!(idx.line_start(2), Some(8));
        assert_eq!(idx.line_length_utf16(0), Some(3));
        assert_eq!(idx.position_to_offset(text, pos(1, 2)), Some(6));
        assert_eq!(idx.offset_to_position(text, 6), Some(pos(1, 2)));
        assert_eq!(idx.position_to_offset(text, pos(0, 3)), Some(3));
        assert_eq!(idx.offset_to_position(text, 3), Some(pos(0, 3)));
        assert_eq!(idx.position_to_offset(text, pos(0, 4)), None);
        assert_eq!(idx.position_to_offset(text, pos(3, 0)), None);
    }

    #[test]
    fn crlf_line_lengths_and_positions() {
        let text = "ab\r\ncd\r\n";
        let idx = LineIndex::new(text);
        assert_eq!(idx.line_count(), 3);
        assert_eq!(idx.line_length_utf16(0), Some(2));
        assert_eq!(idx.line_length_utf16(1), Some(2));
        assert_eq!(idx.line_length_utf16(2), Some(0));
        assert_eq!(idx.position_to_offset(text, pos(0, 2)), Some(2));
        assert_eq!(idx.position_to_offset(text, pos(1, 0)), Some(4));
        // Offset inside \r\n clamps before the terminator.
        assert_eq!(idx.offset_to_position(text, 3), Some(pos(0, 2)));
        assert_eq!(idx.offset_to_position(text, 5), Some(pos(1, 1)));
        // EOF after trailing newline is the trailing empty line.
        assert_eq!(idx.offset_to_position(text, text.len()), Some(pos(2, 0)));
    }

    #[test]
    fn empty_text_has_one_line() {
        let idx = LineIndex::new("");
        assert_eq!(idx.line_count(), 1);
        assert_eq!(idx.line_length_utf16(0), Some(0));
        assert_eq!(idx.position_to_offset("", pos(0, 0)), Some(0));
        assert_eq!(idx.offset_to_position("", 0), Some(pos(0, 0)));
        assert_eq!(idx.position_to_offset("", pos(0, 1)), None);
    }

    #[test]
    fn emoji_surrogate_pair() {
        let text = "a\u{1F600}b";
        let idx = LineIndex::new(text);
        assert_eq!(idx.line_length_utf16(0), Some(4));
        assert_eq!(idx.position_to_offset(text, pos(0, 0)), Some(0));
        assert_eq!(idx.position_to_offset(text, pos(0, 1)), Some(1));
        // character 2 splits the surrogate pair -> invalid
        assert_eq!(idx.position_to_offset(text, pos(0, 2)), None);
        assert_eq!(idx.position_to_offset(text, pos(0, 3)), Some(5));
        assert_eq!(idx.position_to_offset(text, pos(0, 4)), Some(6));
        assert_eq!(idx.offset_to_position(text, 1), Some(pos(0, 1)));
        assert_eq!(idx.offset_to_position(text, 5), Some(pos(0, 3)));
        // offset in the middle of the 4-byte char is not a char boundary
        assert_eq!(idx.offset_to_position(text, 2), None);
    }

    #[test]
    fn combining_marks_and_cjk() {
        let text = "e\u{301}x\n\u{4F60}\u{597D}";
        let idx = LineIndex::new(text);
        assert_eq!(idx.line_length_utf16(0), Some(3));
        assert_eq!(idx.line_length_utf16(1), Some(2));
        assert_eq!(idx.position_to_offset(text, pos(0, 2)), Some(3));
        assert_eq!(idx.position_to_offset(text, pos(1, 1)), Some(8));
        assert_eq!(idx.offset_to_position(text, 8), Some(pos(1, 1)));
    }

    #[test]
    fn range_for_lines_clamps_and_maps_one_based() {
        let text = "one\ntwo\nthree\n";
        let idx = LineIndex::new(text);
        let r = idx.range_for_lines(2, 2);
        assert_eq!(r.start, pos(1, 0));
        assert_eq!(r.end, pos(1, 3));
        let clamped = idx.range_for_lines(3, 99);
        assert_eq!(clamped.start, pos(2, 0));
        assert_eq!(clamped.end, pos(3, 0));
        let inverted = idx.range_for_lines(3, 1);
        assert_eq!(inverted.start, pos(2, 0));
        assert_eq!(inverted.end, pos(2, 5));
        assert_eq!(idx.line_position(1), pos(0, 0));
        assert_eq!(idx.line_position(4), pos(3, 0));
    }
}
