//! The operators of Julia and how tightly each one holds its sides.

/// How tightly an infix operator holds its sides, weakest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// `=`, `+=`, `:=`, `~`
    Assign,
    /// `=>`
    Pair,
    /// `-->`, `→`
    Arrow,
    Or,
    And,
    /// `==`, `<:`, `in`, `isa`, `∈`
    Compare,
    /// `|>`, `<|`
    Pipe,
    /// `:`, `..`
    Colon,
    Plus,
    Times,
    /// `//`
    Rational,
    /// `<<`, `>>`
    Shift,
    Power,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Operator {
    pub length: usize,
    /// `None` for one that only stands before a value, such as `!`.
    pub infix: Option<Level>,
    pub prefix: bool,
}

/// Longest first, so a prefix of an operator is not read for it.
const ASCII: &[(&[u8], Level)] = &[
    (b">>>=", Level::Assign),
    (b"<-->", Level::Arrow),
    (b"+%=", Level::Assign),
    (b"-%=", Level::Assign),
    (b"*%=", Level::Assign),
    (b"===", Level::Compare),
    (b"!==", Level::Compare),
    (b"-->", Level::Arrow),
    (b"<--", Level::Arrow),
    (b">>>", Level::Shift),
    (b">>=", Level::Assign),
    (b"<<=", Level::Assign),
    (b"//=", Level::Assign),
    (b"&&=", Level::Assign),
    (b"||=", Level::Assign),
    (b"==", Level::Compare),
    (b"!=", Level::Compare),
    (b"<=", Level::Compare),
    (b">=", Level::Compare),
    (b"<:", Level::Compare),
    (b">:", Level::Compare),
    (b"=>", Level::Pair),
    (b"&&", Level::And),
    (b"||", Level::Or),
    (b"|>", Level::Pipe),
    (b"<|", Level::Pipe),
    (b"//", Level::Rational),
    (b"<<", Level::Shift),
    (b">>", Level::Shift),
    (b"++", Level::Plus),
    (b"+%", Level::Plus),
    (b"-%", Level::Plus),
    (b"*%", Level::Times),
    (b"+=", Level::Assign),
    (b"-=", Level::Assign),
    (b"*=", Level::Assign),
    (b"/=", Level::Assign),
    (b"\\=", Level::Assign),
    (b"^=", Level::Assign),
    (b"%=", Level::Assign),
    (b"&=", Level::Assign),
    (b"|=", Level::Assign),
    (b":=", Level::Assign),
    (b"=", Level::Assign),
    (b"~", Level::Assign),
    (b"<", Level::Compare),
    (b">", Level::Compare),
    (b"+", Level::Plus),
    (b"-", Level::Plus),
    (b"|", Level::Plus),
    (b"*", Level::Times),
    (b"/", Level::Times),
    (b"\\", Level::Times),
    (b"%", Level::Times),
    (b"&", Level::Times),
    (b"^", Level::Power),
];

/// The operator at `start`, with the dot that broadcasts it. `.`, `:`, `::`,
/// `->`, `?` and `$` are not operators: the cutter reads them for itself.
pub fn operator(src: &[u8], start: usize) -> Option<Operator> {
    let dot = usize::from(src.get(start) == Some(&b'.'));
    let rest = src.get(start + dot..)?;
    let found = match rest.first()? {
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'0'..=b'9' | b' ' | b'\t' | b'\n' | b'\r'
        | b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' | b';' | b'"' | b'\'' | b'#' | b'@' | b'$' | b'?' | b'.' => {
            return None;
        }
        b'!' if !rest.starts_with(b"!=") => Operator { length: 1, infix: None, prefix: true },
        b':' if dot == 1 => return None,
        b'-' if rest.starts_with(b"->") => return None,
        byte if byte.is_ascii() => {
            let (text, level) = ASCII.iter().find(|(text, _)| rest.starts_with(text))?;
            let prefix = matches!(*text, b"+" | b"-" | b"-%" | b"~" | b"&" | b"<:" | b">:");
            Operator { length: text.len(), infix: Some(*level), prefix }
        }
        _ => unicode(rest)?,
    };
    Some(Operator { length: found.length + dot, ..found })
}

/// The length of what is no operator and still has a name: `:->`, `:(.)`.
pub fn spelled(rest: &[u8]) -> Option<usize> {
    match rest {
        [b'.', b'.', b'.', ..] => Some(3),
        [b'.', b'.', ..] => Some(2),
        [b'.', ..] => Some(1),
        [b'-', b'>', ..] | [b':', b':', ..] => Some(2),
        [b'?' | b'$', ..] => Some(1),
        _ => None,
    }
}

fn unicode(rest: &[u8]) -> Option<Operator> {
    // The operators stand in U+00AC to U+2AFF: two or three bytes each.
    let (code, length) = match *rest {
        [first @ 0xc2..=0xdf, second, ..] => (u32::from(first & 0x1f) << 6 | u32::from(second & 0x3f), 2),
        [first @ 0xe0..=0xef, second, third, ..] => {
            (u32::from(first & 0x0f) << 12 | u32::from(second & 0x3f) << 6 | u32::from(third & 0x3f), 3)
        }
        _ => return None,
    };
    let level = match char::from_u32(code)? {
        '¬' | '√' | '∛' | '∜' => return Some(Operator { length, infix: None, prefix: true }),
        '÷' | '⊻' if rest[length..].starts_with(b"=") && !rest[length..].starts_with(b"==") => {
            return Some(Operator { length: length + 1, infix: Some(Level::Assign), prefix: false });
        }
        '≔' | '⩴' | '≕' => Level::Assign,
        '…' | '⁝' | '⋮' | '⋱' | '⋰' | '⋯' => Level::Colon,
        '↑' | '↓' | '⇵' | '⟰' | '⟱' => Level::Power,
        '±' | '∓' | '⊕' | '⊖' | '⊞' | '⊟' | '∪' | '∨' | '⊔' | '⊻' | '⊽' | '⋎' | '⋓' | '∸' | '≏' | '¦' => Level::Plus,
        '×' | '·' | '÷' | '⋅' | '∘' | '∩' | '∧' | '⊗' | '⊘' | '⊙' | '⊚' | '⊛' | '⊠' | '⊡' | '⊓' | '∗' | '∙' | '∤' | '⅋' | '≀'
        | '⊼' | '⋄' | '⋆' | '⋇' | '⋉' | '⋊' | '⋋' | '⋌' | '⋏' | '⋒' | '⟑' | '⦸' | '⦼' | '⦾' | '⦿' | '⧶' | '⧷' | '⨝' | '⟕'
        | '⟖' | '⟗' => Level::Times,
        // Names, though they stand among the operators.
        '∀'..='∇' | '∎'..='−' | '∞'..='∢' | '∫'..='∳' | '⊤' | '⊥' | '⋀'..='⋃' => return None,
        '←'..='⇿' | '⟵'..='⟿' | '⤀'..='⥿' => Level::Arrow,
        '∈'..='⋿' | '⟂' | '⦷' | '⩦'..='⫺' => Level::Compare,
        _ => return None,
    };
    Some(Operator { length, infix: Some(level), prefix: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(text: &str) -> Option<(usize, Option<Level>)> {
        operator(text.as_bytes(), 0).map(|found| (found.length, found.infix))
    }

    #[test]
    fn the_longest_operator_is_read() {
        assert_eq!(level("===b"), Some((3, Some(Level::Compare))));
        assert_eq!(level(".+b"), Some((2, Some(Level::Plus))));
        assert_eq!(level(".&&b"), Some((3, Some(Level::And))));
        assert_eq!(level("!b"), Some((1, None)));
        assert_eq!(level("->b"), None);
        assert_eq!(level(".b"), None);
    }

    #[test]
    fn letters_beside_the_unicode_operators_are_names() {
        assert_eq!(level("≤ b"), Some((3, Some(Level::Compare))));
        assert_eq!(level("⊻= b"), Some((4, Some(Level::Assign))));
        assert_eq!(level("√b"), Some((3, None)));
        for name in ["∇f", "∞", "α", "∑", "é"] {
            assert_eq!(level(name), None, "{name}");
        }
    }
}
