//! Where the code of each line of a COBOL source stands.
//!
//! A line of the fixed format is a punched card: six columns for a number, one
//! for a mark, the code, and from column 73 a name that is no code. Files of a
//! free format have none of these, and there is no word in a file that says
//! which of them it is, so the lines are asked.

/// The code of a line is `from..to`; the line ends at `end`, before its break.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub start: usize,
    pub from: usize,
    pub to: usize,
    pub end: usize,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Code,
    /// Goes on with the last word or text of the line before.
    Continued,
    /// A comment, a directive or nothing.
    Skipped,
}

const NUMBERED: usize = 6;
const CARD: usize = 72;

/// The byte at which column `at` (from 0) of the line starts, and whether the
/// line gets that far. A tab goes on to the next multiple of eight.
#[inline]
fn column(line: &[u8], at: usize) -> usize {
    let limit = at.min(line.len());
    if !line[..limit].iter().any(|&b| b == b'\t' || b >= 0x80) {
        return limit;
    }
    let mut seen = 0;
    for (index, byte) in line.iter().enumerate() {
        if seen >= at {
            return index;
        }
        match byte {
            b'\t' => seen = (seen / 8 + 1) * 8,
            0x80..=0xbf => {}
            _ => seen += 1,
        }
    }
    line.len()
}

fn trimmed(text: &[u8]) -> &[u8] {
    text.trim_ascii()
}

fn contains_ignore_ascii_case(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|part| part.eq_ignore_ascii_case(needle))
}

/// The bytes of each line without its break, with their start.
fn split(src: &[u8]) -> impl Iterator<Item = (usize, &[u8])> {
    let mut at = 0;
    src.split_inclusive(|byte| *byte == b'\n').map(move |line| {
        let start = at;
        at += line.len();
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        (start, line.strip_suffix(b"\r").unwrap_or(line))
    })
}

/// `>>SOURCE FORMAT IS FREE`, `$SET SOURCEFORMAT"FREE"`
fn stated(line: &[u8]) -> Option<bool> {
    let line = trimmed(line);
    if !(line.starts_with(b">>") || line.starts_with(b"$")) || !contains_ignore_ascii_case(line, b"SOURCE") {
        return None;
    }
    match (contains_ignore_ascii_case(line, b"FREE"), contains_ignore_ascii_case(line, b"FIXED")) {
        (true, _) => Some(false),
        (_, true) => Some(true),
        _ => None,
    }
}

/// True for what a card has after its code: a name or a number, no code.
fn is_label(text: &[u8]) -> bool {
    text.last() != Some(&b'.') && text.iter().all(|byte| byte.is_ascii_alphanumeric() || b".#@$*-_+/<>=".contains(byte))
}

/// Detects `(is_fixed, has_labels)` in a single pass over `src`.
fn detect_layout(src: &[u8]) -> (bool, bool) {
    let (mut fixed, mut free) = (0usize, 0usize);
    let (mut labels, mut all) = (0usize, 0usize);
    let mut explicit: Option<bool> = None;
    for (_, line) in split(src) {
        if explicit.is_none() {
            if let Some(s) = stated(line) {
                explicit = Some(s);
                if !s {
                    return (false, false);
                }
            }
        }
        let at = column(line, NUMBERED);
        let rest = &line[at..];
        let mark = rest.first().copied().unwrap_or(b' ');
        if explicit.is_none() {
            let number = trimmed(&line[..at]);
            if number.is_empty() {
                match mark {
                    b'*' | b'/' | b'-' | b'$' => fixed += 1,
                    b'D' | b'd' if rest.get(1) == Some(&b' ') => fixed += 1,
                    b' ' | b'\t' => {}
                    _ => free += 1,
                }
            } else if number.contains(&b' ') || !matches!(mark, b'*' | b'/' | b'-' | b'D' | b'd' | b' ' | b'$') {
                free += 1;
            } else if !number.iter().all(u8::is_ascii_digit) && line[0] == b' ' {
                free += 1;
            } else if at == NUMBERED && line[0] != b' ' {
                fixed += 1;
            }
        }
        if line.len() > CARD && !matches!(mark, b'*' | b'/') {
            let tail = trimmed(&line[column(line, CARD)..]);
            if !tail.is_empty() {
                all += 1;
                labels += usize::from(is_label(tail));
            }
        }
    }
    let is_fixed = explicit.unwrap_or(fixed >= free);
    (is_fixed, is_fixed && labels * 2 >= all)
}

/// True for a line that tells the compiler something: `CBL LIB`, `>>IF A`, `EJECT`.
fn is_directive(code: &[u8]) -> bool {
    let code = trimmed(code);
    if code.starts_with(b">>") || code.starts_with(b"$") || code.starts_with(b"*>") {
        return true;
    }
    // `*CBL NOLIST`, `*CONTROL SOURCE`
    if let Some(rest) = code.strip_prefix(b"*") {
        let word = rest.split(u8::is_ascii_whitespace).next().unwrap_or_default();
        return word.eq_ignore_ascii_case(b"CBL") || word.eq_ignore_ascii_case(b"CONTROL");
    }
    let end = code.iter().position(|byte| !byte.is_ascii_alphanumeric()).unwrap_or(code.len());
    let (word, rest) = (&code[..end], trimmed(&code[end..]));
    if word.eq_ignore_ascii_case(b"CBL") || word.eq_ignore_ascii_case(b"PROCESS") {
        code.get(end) == Some(&b' ') && !rest.is_empty() && !rest.starts_with(b".")
    } else if word.eq_ignore_ascii_case(b"EJECT")
        || word.eq_ignore_ascii_case(b"SKIP1")
        || word.eq_ignore_ascii_case(b"SKIP2")
        || word.eq_ignore_ascii_case(b"SKIP3")
    {
        matches!(rest, b"" | b".")
    } else if word.eq_ignore_ascii_case(b"TITLE") {
        rest.starts_with(b"'") || rest.starts_with(b"\"")
    } else {
        false
    }
}

/// Fast check for whether `src` may contain any continuation line (`-` in
/// column 1 or column 7).
pub fn has_continuation(src: &[u8]) -> bool {
    for (_, line) in split(src) {
        if line.first() == Some(&b'-') || line.get(column(line, NUMBERED)) == Some(&b'-') {
            return true;
        }
    }
    false
}

/// The lines, and whether they are of the fixed format.
pub fn lines(src: &[u8]) -> (Vec<Line>, bool) {
    let (fixed, cut) = detect_layout(src);
    let mut out = Vec::with_capacity(src.len() / 48 + 1);
    for (start, line) in split(src) {
        let end = start + line.len();
        let mark = if fixed { column(line, NUMBERED) } else { 0 };
        let to = if cut { column(line, CARD) } else { line.len() };
        let first = line.get(mark).copied().unwrap_or(b' ');
        // ACUCOBOL terminal format uses `\D` at column 1 for debugging lines.
        let acu_debug = !fixed
            && line.len() >= 2
            && line[0] == b'\\'
            && matches!(line[1], b'D' | b'd')
            && line.get(2).is_none_or(u8::is_ascii_whitespace);
        // Before the mark there may be a tab, and the code follows at once.
        let from = if acu_debug {
            2.min(to)
        } else if fixed && first != b'\t' {
            (mark + 1).min(to)
        } else {
            mark.min(to)
        };
        let line_of = |kind, from: usize| Line { start, from: start + from, to: start + to.max(from), end, kind };
        let mark_pos = mark.min(to);
        // A file of any format can have comments that start with the line.
        if line.first() == Some(&b'*')
            || matches!(first, b'*' | b'/')
            || is_directive(&line[from..to])
            || (mark_pos != from && is_directive(&line[mark_pos..to]))
        {
            out.push(line_of(Kind::Skipped, line.len()));
            continue;
        }
        // Without columns, `-` goes on with a text and nothing else.
        let goes_on = first == b'-' && (fixed || matches!(trimmed(&line[1..]).first(), Some(b'"' | b'\'')));
        let from = if goes_on { (mark + 1).min(to) } else { from };
        let item = match trimmed(&line[from..to]) {
            [] => line_of(Kind::Skipped, line.len()),
            _ if goes_on => line_of(Kind::Continued, from),
            _ => line_of(Kind::Code, from),
        };
        out.push(item);
    }
    (out, fixed)
}
