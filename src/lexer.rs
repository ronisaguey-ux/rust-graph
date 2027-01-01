//! A pull lexer driven by the language table. It walks the bytes once and
//! hands out tokens; nothing downstream looks at a byte of source twice,
//! except the inside of an interpolated string, which is lexed when reached.

use crate::langs::{Imports, Interp, Language};

/// Fortran's line rules, one file for both readers: std only, so the build
/// without the deep reader compiles it too.
#[allow(dead_code)]
#[path = "../crates/deep-grammars/src/batch_f/fortran_lines.rs"]
mod fortran_lines;

/// Where an R token ends, one file for both readers.
#[allow(dead_code)]
#[path = "../crates/deep-grammars/src/batch_d/r_tokens.rs"]
pub(crate) mod r_tokens;

/// The Julia cutter, one for both readers.
#[path = "../crates/deep-grammars/src/batch_d/julia_operators.rs"]
pub(crate) mod julia_operators;
#[path = "../crates/deep-grammars/src/batch_d/julia_scan.rs"]
mod julia_scan;
#[path = "../crates/deep-grammars/src/batch_d/julia_tokens.rs"]
pub(crate) mod julia_tokens;

/// The Crystal cutter, one for both readers.
#[path = "../crates/deep-grammars/src/batch_e/crystal_scan.rs"]
pub(crate) mod crystal_scan;
#[path = "../crates/deep-grammars/src/batch_e/crystal_tokens.rs"]
pub(crate) mod crystal_tokens;

/// The Ruby cutter, one for both readers.
#[path = "../crates/deep-grammars/src/batch_b/ruby_scan.rs"]
mod ruby_scan;
#[path = "../crates/deep-grammars/src/batch_b/ruby_tokens.rs"]
pub(crate) mod ruby_tokens;

/// The PHP cutter, one for both readers.
#[path = "../crates/deep-grammars/src/batch_b/php_scan.rs"]
pub(crate) mod php_scan;
#[path = "../crates/deep-grammars/src/batch_b/php_tokens.rs"]
pub(crate) mod php_tokens;

/// The Nim cutter, one for both readers.
#[path = "../crates/deep-grammars/src/batch_e/d_scan.rs"]
pub(crate) mod d_scan;
#[path = "../crates/deep-grammars/src/batch_e/d_tokens.rs"]
pub(crate) mod d_tokens;
#[path = "../crates/deep-grammars/src/batch_e/nim_scan.rs"]
pub(crate) mod nim_scan;
#[path = "../crates/deep-grammars/src/batch_e/nim_tokens.rs"]
pub(crate) mod nim_tokens;

/// The Groovy cutter, one for both readers.
#[path = "../crates/deep-grammars/src/batch_f/groovy_scan.rs"]
pub(crate) mod groovy_scan;
#[path = "../crates/deep-grammars/src/batch_f/groovy_tokens.rs"]
pub(crate) mod groovy_tokens;
#[path = "../crates/deep-grammars/src/batch_f/dart_scan.rs"]
pub(crate) mod dart_scan;
#[path = "../crates/deep-grammars/src/batch_f/dart_tokens.rs"]
pub(crate) mod dart_tokens;
#[path = "../crates/deep-grammars/src/batch_d/lua_scan.rs"]
pub(crate) mod lua_scan;
#[path = "../crates/deep-grammars/src/batch_d/lua_tokens.rs"]
pub(crate) mod lua_tokens;
#[path = "../crates/deep-grammars/src/batch_d/zig_scan.rs"]
pub(crate) mod zig_scan;
#[path = "../crates/deep-grammars/src/batch_d/solidity_scan.rs"]
pub(crate) mod solidity_scan;
#[path = "../crates/deep-grammars/src/batch_d/solidity_tokens.rs"]
pub(crate) mod solidity_tokens;
#[path = "../crates/deep-grammars/src/batch_d/awk_scan.rs"]
pub(crate) mod awk_scan;
#[path = "../crates/deep-grammars/src/batch_d/awk_tokens.rs"]
pub(crate) mod awk_tokens;

/// The COBOL cutter, one for both readers.
#[path = "../crates/deep-grammars/src/batch_f/cobol_lines.rs"]
mod cobol_lines;
#[path = "../crates/deep-grammars/src/batch_f/cobol_scan.rs"]
mod cobol_scan;
#[path = "../crates/deep-grammars/src/batch_f/cobol_tokens.rs"]
pub(crate) mod cobol_tokens;
#[path = "../crates/deep-grammars/src/batch_f/cobol_words.rs"]
mod cobol_words;

/// The PowerShell cutter, one for both readers.
#[path = "../crates/deep-grammars/src/batch_f/powershell_scan.rs"]
pub(crate) mod powershell_scan;
#[path = "../crates/deep-grammars/src/batch_f/powershell_tokens.rs"]
pub(crate) mod powershell_tokens;

/// The Perl cutter, one for both readers.
#[path = "../crates/deep-grammars/src/batch_d/perl_scan.rs"]
pub(crate) mod perl_scan;
#[path = "../crates/deep-grammars/src/batch_d/perl_tokens.rs"]
pub(crate) mod perl_tokens;

/// The Swift cutter, one for both readers.
#[path = "../crates/deep-grammars/src/batch_b/swift_scan.rs"]
pub(crate) mod swift_scan;
#[path = "../crates/deep-grammars/src/batch_b/swift_tokens.rs"]
pub(crate) mod swift_tokens;

/// The Visual Basic cutter, one for both readers.
#[path = "../crates/deep-grammars/src/batch_f/visual_basic_scan.rs"]
pub(crate) mod visual_basic_scan;
#[path = "../crates/deep-grammars/src/batch_f/visual_basic_tokens.rs"]
pub(crate) mod visual_basic_tokens;

/// The Haskell cutter, one for both readers.
#[path = "../crates/deep-grammars/src/batch_e/haskell_scan.rs"]
pub(crate) mod haskell_scan;
#[path = "../crates/deep-grammars/src/batch_e/haskell_tokens.rs"]
pub(crate) mod haskell_tokens;

/// The OCaml cutter, one for both readers.
#[path = "../crates/deep-grammars/src/batch_e/ocaml_tokens.rs"]
pub(crate) mod ocaml_tokens;

/// The Elm cutter, one for both readers. It reads what Elm shares with Haskell
/// with the cutter above.
#[path = "../crates/deep-grammars/src/batch_f/elm_scan.rs"]
pub(crate) mod elm_scan;
#[path = "../crates/deep-grammars/src/batch_f/elm_tokens.rs"]
pub(crate) mod elm_tokens;
#[path = "../crates/deep-grammars/src/batch_f/matlab_scan.rs"]
pub(crate) mod matlab_scan;
#[path = "../crates/deep-grammars/src/batch_f/matlab_tokens.rs"]
pub(crate) mod matlab_tokens;

/// The Erlang cutter, one for both readers.
#[path = "../crates/deep-grammars/src/batch_d/erlang_tokens.rs"]
pub(crate) mod erlang_tokens;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Ident,
    Str,
    Num,
    Op,
    Newline,
    /// `#include` and friends: the whole line.
    Directive,
    /// A function body that has already been read into its own symbol.
    Lambda,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: Kind,
    pub start: u32,
    pub end: u32,
    pub line: u32,
    pub col: u32,
    /// Byte ranges of the expressions inside an interpolated string.
    pub interp: Option<Box<Vec<(u32, u32)>>>,
}

const OPS3: [&[u8]; 10] = [b"===", b"!==", b"...", b"**=", b"//=", b">>=", b"<<=", b"&&=", b"||=", b"??="];
const OPS2: [&[u8]; 28] = [
    b"==", b"!=", b"<=", b">=", b"=>", b"->", b"::", b":=", b"+=", b"-=", b"*=", b"/=", b"%=", b".=", b"|=", b"&=",
    b"^=", b"?.", b"&&", b"||", b"<<", b">>", b"**", b"//", b"=~", b"<-", b"++", b"--",
];
/// After these words a `/` opens a regex, not a division.
const BEFORE_REGEX: [&[u8]; 12] =
    [b"return", b"typeof", b"split", b"grep", b"map", b"if", b"unless", b"and", b"or", b"not", b"when", b"case"];

pub struct Lexer<'a> {
    pub src: &'a [u8],
    lang: &'static Language,
    pos: usize,
    line: u32,
    line_start: usize,
    /// The previous token could end an expression.
    after_value: bool,
    at_line_start: bool,
    heredocs: Vec<Vec<u8>>,
    /// How many interpolated strings are open: `"#{"#{…}"}"` nests the
    /// scanner once per level, so it is bounded.
    interp_depth: usize,
    /// How many `{` tokens Tcl has open. A Tcl `#` comment inside a braced
    /// word still ends where that word's `}` closes it.
    tcl_brace_depth: usize,
    /// `{` seen inside a Tcl comment while a braced word is open. Tcl's brace
    /// scanner counts them, so a later comment `}` may only close one of these
    /// and not the braced word itself.
    tcl_hidden_braces: usize,
}

/// The word of a directive line and the condition behind it, without the
/// comment: `# if DEBUG // x` is `if` and `DEBUG`.
fn directive_words(line: &[u8]) -> (&[u8], &[u8]) {
    let text = line[1..].trim_ascii();
    let end = text.iter().position(|byte| !byte.is_ascii_alphabetic()).unwrap_or(text.len());
    let condition = &text[end..];
    let sl = condition.windows(2).position(|pair| pair == b"//").unwrap_or(condition.len());
    let bl = condition.windows(2).position(|pair| pair == b"/*").unwrap_or(condition.len());
    (&text[..end], condition[..sl.min(bl)].trim_ascii())
}

fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a [u8], lang: &'static Language) -> Self {
        let mut lexer = Lexer {
            src,
            lang,
            pos: 0,
            line: 1,
            line_start: 0,
            after_value: false,
            at_line_start: true,
            heredocs: Vec::new(),
            interp_depth: 0,
            tcl_brace_depth: 0,
            tcl_hidden_braces: 0,
        };
        if src.starts_with(b"#!") {
            lexer.skip_to_newline();
        }
        // A byte-order mark is not the first name of the file. Read as one it
        // glued the first line to whatever followed: nearly every C# file in
        // the corpus opens with a BOM and a `#region`, so the merge carried
        // the region's words and the first `using` into one event on line 1.
        if src.starts_with(&[0xEF, 0xBB, 0xBF]) {
            lexer.pos = 3;
            lexer.line_start = 3;
        }
        lexer
    }

    /// Lex a slice of an outer file, keeping its line number.
    pub fn nested(src: &'a [u8], lang: &'static Language, line: u32) -> Self {
        let mut lexer = Lexer::new(src, lang);
        lexer.line = line;
        lexer
    }

    fn peek(&self, offset: usize) -> u8 {
        self.src.get(self.pos + offset).copied().unwrap_or(0)
    }

    fn is_ident(&self, byte: u8) -> bool {
        byte.is_ascii_alphanumeric()
            || byte == b'_'
            || byte >= 0x80
            || self.lang.ident_extra.contains(&byte)
            // Java's `$` is an identifier character anywhere in a name: `Ne$ted`
            // is one class, and the CST writes it whole.
            || (byte == b'$' && matches!(self.lang.tag, "JS" | "TS" | "JAVA" | "C" | "CPP" | "OBJC"))
    }

    /// Whether the `/` at `start`, right after a `<`, closes a JSX tag:
    /// `</name>`. The one-pass reader has no JSX text mode, so the `/` in
    /// `</b>` looked like a regex opener and swallowed the tag as `/b></`;
    /// `jsx_skip` then never saw the element's end and every name in it was
    /// read as code. In real JavaScript a `/` there is a regex only if it
    /// closes before the tag's `>`, which `</name>` never does.
    fn jsx_closing_tag(&self, start: usize) -> bool {
        if !matches!(self.lang.tag, "JS" | "JSX" | "TS" | "TSX") || start == 0 || self.src[start - 1] != b'<' {
            return false;
        }
        let mut at = start + 1;
        let Some(&first) = self.src.get(at) else { return false; };
        if !(is_ident_start(first) || first == b'$') {
            return false;
        }
        while let Some(&byte) = self.src.get(at) {
            if self.is_ident(byte) || matches!(byte, b'.' | b'-' | b':') {
                at += 1;
            } else {
                break;
            }
        }
        let at = at + self.src[at..].iter().take_while(|byte| byte.is_ascii_whitespace()).count();
        self.src.get(at) == Some(&b'>')
    }

    /// `/* outer /* inner */ outer */` nests in Kotlin and Rust: the first
    /// `*/` closes the inner comment only. Stopping there handed the rest of a
    /// KDoc to the statement reader, so the code fence
    /// (`public fun uiTest() { /* … */ }`) and every line after it up to the
    /// next statement were read as code, and the annotation following the KDoc
    /// carried the fence's line number (6 files of the kotlin dump).
    fn skip_block_nested(&mut self, open: &[u8], close: &[u8]) {
        let mut depth = 1usize;
        while self.pos < self.src.len() {
            if self.src[self.pos..].starts_with(open) {
                depth += 1;
                self.pos += open.len();
                continue;
            }
            if self.src[self.pos..].starts_with(close) {
                depth -= 1;
                self.pos += close.len();
                if depth == 0 {
                    return;
                }
                continue;
            }
            if self.src[self.pos] == b'\n' {
                self.newline();
            } else {
                self.pos += 1;
            }
        }
    }

    fn skip_to_newline(&mut self) {
        while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
            self.pos += 1;
        }
    }

    /// Tcl `#` starts a comment that runs to the line end, but inside a
    /// braced word `}` still closes that word: `[namespace code {Set… ;#}]`
    /// ends its braced script at the `}`, not at the newline. Skipping both
    /// the `}` and `]` left the bracket open, so every following line folded
    /// into one statement and expression parsing recursed until the stack
    /// overflowed on `tcllibrary/tcltest/tcltest.tcl`.
    fn skip_tcl_comment(&mut self) {
        self.pos += 1;
        if self.tcl_brace_depth == 0 && self.tcl_hidden_braces == 0 {
            self.skip_to_newline();
            return;
        }
        while self.pos < self.src.len() {
            match self.src[self.pos] {
                b'\n' => return,
                b'\\' => {
                    // A brace behind a backslash belongs to the word. A
                    // backslash-newline continues the comment on the next
                    // line, as Tcl folds it to a space before parsing.
                    if self.peek(1) == b'\r' && self.peek(2) == b'\n' {
                        self.pos += 2;
                        self.newline();
                    } else if self.peek(1) == b'\n' {
                        self.pos += 1;
                        self.newline();
                    } else if self.pos + 1 >= self.src.len() {
                        self.pos += 1;
                    } else {
                        self.pos += 2;
                    }
                }
                b'{' => {
                    // Tcl's braced-word scan counts braces even inside what
                    // is a comment to the script reader. Keep them so a later
                    // `}` that balances this one is not mistaken for the end
                    // of the enclosing braced word.
                    self.tcl_hidden_braces += 1;
                    self.pos += 1;
                }
                b'}' => {
                    if self.tcl_hidden_braces > 0 {
                        self.tcl_hidden_braces -= 1;
                        self.pos += 1;
                    } else if self.tcl_brace_depth > 0 {
                        // This `}` closes a braced word the parser has open:
                        // emit it instead of hiding it in the comment.
                        return;
                    } else {
                        self.pos += 1;
                    }
                }
                _ => self.pos += 1,
            }
        }
    }

    /// A directive ends at a newline that is not escaped. A `\` before the
    /// newline continues the same directive, so a multi-line `#define` is one
    /// directive and its body is text for the macro, not statements. The
    /// grammar drops a directive as trivia; stopping at the first newline made
    /// the lexer read every continuation line as code and file the calls in it,
    /// which no CST can have because the node does not exist.
    ///
    /// The counter moves with the position, so a token after a multi-line
    /// directive is still stamped with the line it is on.
    fn skip_directive(&mut self) {
        while self.pos < self.src.len() {
            // `#define AE_BARRIER 4 /* With WRITABLE …` with the comment
            // running on to the next line: the comment is not code, so the
            // directive does not end inside it and the lines it covers must
            // not be read as statements. Ending the directive at the first
            // newline made the lexer read the comment's words as a value
            // (`m:[n:event,n:already,n:fired…]`) that no CST can have.
            if self.src[self.pos] == b'/' && self.peek(1) == b'*' {
                self.pos += 2;
                self.skip_until(b"*/");
                continue;
            }
            if self.src[self.pos] == b'\n' {
                let mut at = self.pos;
                let mut slashes = 0;
                while at > 0 && self.src[at - 1] == b'\\' {
                    slashes += 1;
                    at -= 1;
                }
                if slashes % 2 == 1 {
                    self.pos += 1;
                    self.line += 1;
                    self.line_start = self.pos;
                    continue;
                }
                break;
            }
            self.pos += 1;
        }
    }

    /// Skips to the line of the `#else`, `#elif` or `#endif` that ends a branch.
    fn skip_branch(&mut self) {
        let mut depth = 0u32;
        while self.pos < self.src.len() {
            self.newline();
            let end = self.src[self.pos..].iter().position(|&byte| byte == b'\n').map_or(self.src.len(), |at| self.pos + at);
            let line = self.src[self.pos..end].trim_ascii();
            if line.starts_with(b"#") {
                match directive_words(line).0 {
                    b"if" | b"ifdef" | b"ifndef" => depth += 1,
                    b"else" | b"elif" | b"endif" if depth == 0 => return,
                    b"endif" => depth -= 1,
                    _ => {}
                }
            }
            self.pos = end;
        }
    }

    fn newline(&mut self) {
        self.pos += 1;
        self.line += 1;
        self.line_start = self.pos;
        self.at_line_start = true;
    }

    fn skip_until(&mut self, close: &[u8]) {
        while self.pos < self.src.len() {
            if self.src[self.pos..].starts_with(close) {
                self.pos += close.len();
                return;
            }
            if self.src[self.pos] == b'\n' {
                self.newline();
            } else {
                self.pos += 1;
            }
        }
    }

    /// Skips blanks and comments. True when a comment ran to a line end.
    fn skip_trivia(&mut self) {
        loop {
            let byte = self.peek(0);
            if self.pos >= self.src.len() {
                return;
            }
            if byte == b' ' || byte == b'\t' || byte == b'\r' || byte == 0x0c {
                self.pos += 1;
                continue;
            }
            if byte == b'\\' && matches!(self.peek(1), b'\n' | b'\r') {
                self.pos += 1;
                if self.peek(0) == b'\r' {
                    self.pos += 1;
                }
                let at_start = self.at_line_start;
                self.newline();
                self.at_line_start = at_start;
                continue;
            }
            let rest = &self.src[self.pos..];
            if let Some((open, close)) = self.lang.block_comments.iter().find(|pair| rest.starts_with(pair.0.as_bytes())) {
                let needs_line_start = open.starts_with('=');
                if !needs_line_start || self.pos == self.line_start {
                    let directive = self.at_line_start && self.lang.imports == Imports::Include;
                    self.pos += open.len();
                    if self.lang.nested_comments {
                        self.skip_block_nested(open.as_bytes(), close.as_bytes());
                    } else {
                        self.skip_until(close.as_bytes());
                    }
                    // `/* old */ #define A 1`: a comment is a blank there.
                    self.at_line_start = directive;
                    continue;
                }
            }
            if self.lang.line_comments.iter().any(|comment| rest.starts_with(comment.as_bytes())) {
                if self.lang.tag == "TCL" {
                    self.skip_tcl_comment();
                } else {
                    self.skip_to_newline();
                }
                continue;
            }
            return;
        }
    }

    fn token(&mut self, kind: Kind, start: usize, line: u32, col: u32) -> Token {
        if self.lang.tag == "TCL" && kind == Kind::Op {
            match &self.src[start..self.pos] {
                b"{" => self.tcl_brace_depth += 1,
                b"}" => self.tcl_brace_depth = self.tcl_brace_depth.saturating_sub(1),
                _ => {}
            }
        }
        self.after_value = match kind {
            Kind::Ident | Kind::Num | Kind::Str => true,
            Kind::Op => matches!(self.src[self.pos - 1], b')' | b']' | b'}'),
            _ => false,
        };
        if kind == Kind::Ident && BEFORE_REGEX.contains(&&self.src[start..self.pos]) {
            self.after_value = false;
        }
        Token { kind, start: start as u32, end: self.pos as u32, line, col, interp: None }
    }

    /// Moves to `end`, counting the lines passed.
    fn advance_to(&mut self, end: usize) {
        while self.pos < end {
            if self.src[self.pos] == b'\n' {
                self.newline();
            } else {
                self.pos += 1;
            }
        }
    }

    /// The next Fortran token. A statement ends at a `Newline`, which is
    /// written once and only where the next line of code does not continue it.
    fn fortran_next(&mut self) -> Token {
        use fortran_lines as lines;
        let src = self.src;
        loop {
            let start = self.pos;
            if start == self.line_start && start < src.len() {
                if lines::comment_line(src, start) {
                    self.skip_to_newline();
                    continue;
                }
                let prefix = lines::continuation(src, start);
                if prefix > 0 {
                    self.pos += prefix;
                    continue;
                }
            }
            let (line, col) = (self.line, (start - self.line_start) as u32);
            let kind = match self.peek(0) {
                0 if start >= src.len() => Kind::Eof,
                b' ' | b'\t' | b'\r' | 0x0c => {
                    self.pos += 1;
                    continue;
                }
                b'!' => {
                    self.skip_to_newline();
                    continue;
                }
                b'&' => {
                    self.advance_to(lines::resumed(src, start).unwrap_or(start + 1));
                    continue;
                }
                b'\n' => {
                    let ends = !self.at_line_start && lines::joined(src, start).is_none();
                    self.newline();
                    if !ends {
                        continue;
                    }
                    return Token { kind: Kind::Newline, start: start as u32, end: self.pos as u32, line, col, interp: None };
                }
                b'"' | b'\'' => {
                    self.advance_to(lines::string_end(src, start).unwrap_or_else(|end| end));
                    Kind::Str
                }
                b'0'..=b'9' => {
                    self.pos += lines::number_len(src, start);
                    Kind::Num
                }
                b'.' if self.peek(1).is_ascii_digit() => {
                    self.pos += lines::number_len(src, start);
                    Kind::Num
                }
                b'.' => match lines::dotted(src, start) {
                    Some((width, word)) => {
                        self.pos += width;
                        if !matches!(&word[..], b"TRUE" | b"FALSE") {
                            Kind::Op
                        } else {
                            if self.peek(0) == b'_' {
                                self.pos += src[self.pos..].iter().take_while(|byte| lines::is_word(**byte)).count();
                            }
                            Kind::Num
                        }
                    }
                    None => {
                        self.pos += 1;
                        Kind::Op
                    }
                },
                byte if byte.is_ascii_alphabetic() || byte == b'_' => {
                    self.pos += lines::word_len(src, start);
                    // `Z'FF'`: a constant in another base.
                    let base = self.pos == start + 1 && matches!(byte.to_ascii_uppercase(), b'B' | b'O' | b'Z' | b'X');
                    if base && matches!(self.peek(0), b'"' | b'\'') {
                        self.advance_to(lines::string_end(src, self.pos).unwrap_or_else(|end| end));
                        Kind::Num
                    } else {
                        Kind::Ident
                    }
                }
                byte => {
                    let pair = matches!(
                        (byte, self.peek(1)),
                        (b'=', b'=' | b'>') | (b'/', b'=' | b'/') | (b'<' | b'>', b'=') | (b'*', b'*') | (b':', b':')
                    );
                    self.pos += 1 + usize::from(pair);
                    Kind::Op
                }
            };
            self.at_line_start = false;
            return Token { kind, start: start as u32, end: self.pos as u32, line, col, interp: None };
        }
    }

    fn read_heredoc_bodies(&mut self) {
        let terminators = std::mem::take(&mut self.heredocs);
        for terminator in terminators {
            while self.pos < self.src.len() {
                let start = self.pos;
                self.skip_to_newline();
                let line = &self.src[start..self.pos];
                let done = line.trim_ascii() == terminator.as_slice();
                if self.pos < self.src.len() {
                    self.newline();
                }
                if done {
                    break;
                }
            }
        }
    }

    /// `<<EOF`, `<<-EOF`, `<<~EOF`, `<<'EOF'`, `<<<EOF`. Leaves pos alone if not one.
    fn try_heredoc(&mut self) -> bool {
        if self.lang.tag == "SH" {
            return self.try_shell_heredoc();
        }
        let mut at = self.pos + 2;
        let bytes = self.src;
        if bytes.get(at) == Some(&b'<') {
            at += 1;
        }
        if matches!(bytes.get(at), Some(b'-' | b'~')) {
            at += 1;
        }
        let quote = matches!(bytes.get(at), Some(b'"' | b'\''));
        if quote {
            at += 1;
        }
        let start = at;
        while bytes.get(at).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_') {
            at += 1;
        }
        let word = &bytes[start..at];
        if word.is_empty() || !word[0].is_ascii_uppercase() {
            return false;
        }
        self.heredocs.push(word.to_vec());
        self.pos = if quote { at + 1 } else { at };
        true
    }

    fn try_shell_heredoc(&mut self) -> bool {
        let bytes = self.src;
        let mut at = self.pos + 2;
        if bytes.get(at) == Some(&b'<') {
            return false;
        }
        let prefix = &bytes[self.line_start..self.pos];
        if let Some(open) = prefix.windows(2).rposition(|w| w == b"((") {
            if !prefix[open + 2..].windows(2).any(|w| w == b"))") {
                return false;
            }
        }
        let strip_tabs = bytes.get(at) == Some(&b'-');
        if strip_tabs {
            at += 1;
        }
        while matches!(bytes.get(at), Some(b' ' | b'\t')) {
            at += 1;
        }
        match bytes.get(at).copied() {
            Some(quote @ (b'\'' | b'"')) => {
                at += 1;
                let start = at;
                while bytes.get(at).is_some_and(|&b| b != quote && b != b'\n' && b != b'\r') {
                    at += 1;
                }
                if bytes.get(at) != Some(&quote) || at == start {
                    return false;
                }
                self.heredocs.push(bytes[start..at].to_vec());
                self.pos = at + 1;
                true
            }
            Some(b'\\') => {
                at += 1;
                let start = at;
                while bytes
                    .get(at)
                    .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'!' | b'.'))
                {
                    at += 1;
                }
                if at == start {
                    return false;
                }
                self.heredocs.push(bytes[start..at].to_vec());
                self.pos = at;
                true
            }
            _ => {
                let start = at;
                while bytes
                    .get(at)
                    .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'!'))
                {
                    at += 1;
                }
                let word = &bytes[start..at];
                if word.is_empty() || word[0].is_ascii_digit() || bytes.get(at..at + 2) == Some(b">>") {
                    return false;
                }
                let shaped = strip_tabs
                    || word[0].is_ascii_uppercase()
                    || word.starts_with(b"__")
                    || (word.len() > 2 && word.starts_with(b"!") && word.ends_with(b"!"));
                if !shaped {
                    return false;
                }
                self.heredocs.push(word.to_vec());
                self.pos = at;
                true
            }
        }
    }

    fn scan_verbatim(&mut self, interp: Interp) -> Vec<(u32, u32)> {
        let mut parts = Vec::new();
        while self.pos < self.src.len() {
            match self.src[self.pos] {
                b'"' => {
                    if self.peek(1) == b'"' {
                        self.pos += 2;
                    } else {
                        self.pos += 1;
                        return parts;
                    }
                }
                b'\n' => self.newline(),
                b'{' if interp == Interp::PyFormat => {
                    if self.peek(1) == b'{' {
                        self.pos += 2;
                    } else {
                        self.pos += 1;
                        let (start, end) = self.balanced_py_field(1);
                        self.py_format_parts(start, end, &mut parts);
                    }
                }
                _ => self.pos += 1,
            }
        }
        parts
    }

    /// `named_escapes` is set for a Python f-string that is not raw: there
    /// `\N{NAME}` names a character and its braces open no field.
    fn scan_interpolated(&mut self, close: &[u8], interp: Interp, multi_line: bool, named_escapes: bool, braces: usize) -> Vec<(u32, u32)> {
        let open_line = self.line;
        let mut parts = Vec::new();
        while self.pos < self.src.len() {
            let rest = &self.src[self.pos..];
            // Kotlin and F# raw triple-quoted strings have no escapes and close
            // with the last three of a run of quotes: `"""src="x""""` ends in
            // one of its own.
            let raw = close.len() == 3 && matches!(self.lang.tag, "KT" | "FS");
            if rest.starts_with(close) {
                self.pos += close.len();
                while raw && self.peek(0) == close[0] {
                    self.pos += 1;
                }
                return parts;
            }
            let byte = rest[0];
            if raw && byte == b'\\' {
                self.pos += 1;
                continue;
            }
            match byte {
                b'\\' => {
                    // `f"\N{GREEK CAPITAL LETTER DELTA}"`: the braces belong to
                    // the escape, and read as a replacement field the
                    // character's name became four names the CST never writes
                    // (test_fstring's `\N{…}` checks, 7 rows).
                    if named_escapes && self.peek(1) == b'N' && self.peek(2) == b'{' {
                        let name = &self.src[self.pos + 3..];
                        if let Some(at) = name.iter().position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-'))) {
                            if name[at] == b'}' {
                                self.pos += 3 + at + 1;
                                continue;
                            }
                        }
                    }
                    // A backslash never hides a brace: `f"\{x}"` is still a
                    // field and `f"\{{"` an escaped brace, as the CST reads
                    // them. Skipping the `{` left the second one to open a
                    // field the CST never writes (test_fstring's backslash
                    // before a double bracket).
                    if interp == Interp::PyFormat && matches!(self.peek(1), b'{' | b'}') {
                        self.pos += 1;
                        continue;
                    }
                    self.pos += 1;
                    if self.peek(0) == b'\n' {
                        self.newline();
                    } else {
                        self.pos = (self.pos + 1).min(self.src.len());
                    }
                }
                b'\n' => {
                    if !multi_line {
                        return parts;
                    }
                    self.newline();
                }
                b'{' if interp == Interp::PyFormat => {
                    // A raw interpolated string with n dollars opens a hole with
                    // n braces: $$"""{{x}}""" has the hole x, and a single brace
                    // is literal. With one dollar the Python-style escape ({{ is
                    // a literal brace) is what C# writes too.
                    if braces > 1 {
                        let mut run = 0;
                        while self.peek(run) == b'{' {
                            run += 1;
                        }
                        if run >= braces {
                            self.pos += braces;
                            let (start, end) = self.balanced_py_field(braces);
                            self.py_format_parts(start, end, &mut parts);
                        } else {
                            self.pos += run;
                        }
                    } else if self.peek(1) == b'{' {
                        self.pos += 2;
                    } else {
                        self.pos += 1;
                        let (start, end) = self.balanced_py_field(1);
                        self.py_format_parts(start, end, &mut parts);
                    }
                }
                b'$' if interp == Interp::Template && self.peek(1) == b'{' => {
                    self.pos += 2;
                    parts.push(self.balanced_expr(b'{', b'}'));
                }
                b'#' if interp == Interp::Hash && self.peek(1) == b'{' => {
                    self.pos += 2;
                    parts.push(self.balanced_expr(b'{', b'}'));
                }
                b'[' if self.lang.tag == "TCL" && interp == Interp::Dollar && self.line == open_line => {
                    // `[Cat "(? " $eexpr]`: inside a Tcl quoted word a
                    // `[...]` command substitution is parsed as its own
                    // script, so a quote in it closes there and not the
                    // surrounding string. Read as plain text, the inner `"`
                    // ended the token and left an unmatched `(` that folded
                    // every following statement into this line. Only a
                    // substitution completed on the opening line is trusted:
                    // the shared lexer often enters string mode inside a
                    // braced word, where a multi-line scan would swallow code.
                    let at = self.pos;
                    let (line, line_start, at_line_start) = (self.line, self.line_start, self.at_line_start);
                    let kept = parts.len();
                    self.pos += 1;
                    if !self.scan_tcl_bracket(&mut parts) {
                        self.pos = at;
                        self.line = line;
                        self.line_start = line_start;
                        self.at_line_start = at_line_start;
                        parts.truncate(kept);
                        self.pos += 1;
                    }
                }
                b'$' if interp == Interp::Dollar && self.lang.tag == "SH" && self.peek(1) == b'(' => {
                    // `"$(cmd "arg")"`: the substitution is code of its own, so a
                    // quote inside it closes there and not the string around it.
                    // Read as plain text, `"an alias's --only"` opened a single
                    // quote that ran on to the next apostrophe in the file and
                    // the word that followed became a call (`_∞`).
                    self.pos += 2;
                    self.balanced_expr(b'(', b')');
                }
                b'$' if interp == Interp::Dollar => {
                    if self.peek(1) == b'{' {
                        self.pos += 2;
                        if self.lang.tag == "SH" {
                            let body_start = self.pos;
                            if let Some(body_end) = Self::shell_param_end(self.src, body_start, true) {
                                while self.pos <= body_end {
                                    if self.src[self.pos] == b'\n' {
                                        self.newline();
                                    } else {
                                        self.pos += 1;
                                    }
                                }
                                let body = &self.src[body_start..body_end];
                                if Self::shell_param_is_text(body) {
                                    Self::collect_shell_param_vars(self.src, body_start, body_end, &mut parts);
                                } else {
                                    parts.push((body_start as u32, body_end as u32));
                                }
                            } else {
                                parts.push(self.balanced_expr(b'{', b'}'));
                            }
                        } else {
                            parts.push(self.balanced_expr(b'{', b'}'));
                        }
                    } else if is_ident_start(self.peek(1)) || self.peek(1).is_ascii_digit() {
                        self.pos += 1;
                        let start = self.pos;
                        // Dart `$ident` interpolation uses IDENTIFIER_NO_DOLLAR so
                        // `"$host$uri"` stops at the second `$` rather than merging.
                        while self.is_ident(self.peek(0))
                            && !(self.lang.tag == "DART" && self.peek(0) == b'$')
                        {
                            self.pos += 1;
                        }
                        if !(self.lang.tag == "TCL"
                            && self.src[start..self.pos].iter().all(|b| b.is_ascii_digit()))
                        {
                            parts.push((start as u32, self.pos as u32));
                        }
                    } else {
                        self.pos += 1;
                    }
                }
                _ => self.pos += 1,
            }
        }
        parts
    }

    /// Scan a single-line Tcl `[...]` command substitution inside a quoted
    /// word, from just after its `[` through its matching `]`. Inner quotes and
    /// braces protect `]` and nested `[...]` nests. The scanner gives up at the
    /// first newline: the shared lexer often enters string mode inside a braced
    /// word, where accepting a multi-line substitution would swallow code.
    /// Variables substituted along the way are added to `parts`.
    fn scan_tcl_bracket(&mut self, parts: &mut Vec<(u32, u32)>) -> bool {
        // Frame kinds: `[` command script (bool: a command may start here),
        // `"` quoted word, `{` braced word.
        let mut stack: Vec<(u8, bool)> = vec![(b'[', true)];
        while self.pos < self.src.len() {
            let top = *stack.last().unwrap();
            let byte = self.src[self.pos];
            if top.0 == b'{' {
                match byte {
                    b'\\' => {
                        if self.tcl_escape() {
                            return false;
                        }
                    }
                    b'{' => {
                        stack.push((b'{', false));
                        self.pos += 1;
                    }
                    b'}' => {
                        stack.pop();
                        self.pos += 1;
                        if let Some(parent) = stack.last_mut() {
                            if parent.0 == b'[' {
                                parent.1 = false;
                            }
                        }
                    }
                    b'\n' => return false,
                    _ => self.pos += 1,
                }
                continue;
            }
            if top.0 == b'"' {
                match byte {
                    b'\\' => {
                        if self.tcl_escape() {
                            return false;
                        }
                    }
                    b'"' => {
                        stack.pop();
                        self.pos += 1;
                        if let Some(parent) = stack.last_mut() {
                            if parent.0 == b'[' {
                                parent.1 = false;
                            }
                        }
                    }
                    b'[' => {
                        stack.push((b'[', true));
                        self.pos += 1;
                    }
                    b'$' => {
                        if !self.tcl_string_dollar(parts) {
                            return false;
                        }
                    }
                    b'\n' => return false,
                    _ => self.pos += 1,
                }
                continue;
            }
            match byte {
                b'\\' => {
                    if self.tcl_escape() {
                        return false;
                    }
                    if let Some(frame) = stack.last_mut() {
                        frame.1 = false;
                    }
                }
                b'\n' => return false,
                b' ' | b'\t' | b'\r' => self.pos += 1,
                b'#' if top.1 => {
                    // A comment runs to the end of the line and hides quotes,
                    // braces and `]`; reaching that line end aborts the scan.
                    self.pos += 1;
                    while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
                        if self.src[self.pos] == b'\\' {
                            if self.tcl_escape() {
                                return false;
                            }
                        } else {
                            self.pos += 1;
                        }
                    }
                }
                b';' => {
                    self.pos += 1;
                    if let Some(frame) = stack.last_mut() {
                        frame.1 = true;
                    }
                }
                b'"' if top.1 => {
                    if let Some(frame) = stack.last_mut() {
                        frame.1 = false;
                    }
                    stack.push((b'"', false));
                    self.pos += 1;
                }
                b'{' if top.1 => {
                    if let Some(frame) = stack.last_mut() {
                        frame.1 = false;
                    }
                    stack.push((b'{', false));
                    self.pos += 1;
                }
                b'[' => {
                    if let Some(frame) = stack.last_mut() {
                        frame.1 = false;
                    }
                    stack.push((b'[', true));
                    self.pos += 1;
                }
                b']' => {
                    stack.pop();
                    self.pos += 1;
                    if stack.is_empty() {
                        return true;
                    }
                    if let Some(parent) = stack.last_mut() {
                        if parent.0 == b'[' {
                            parent.1 = false;
                        }
                    }
                }
                b'$' => {
                    if let Some(frame) = stack.last_mut() {
                        frame.1 = false;
                    }
                    if !self.tcl_string_dollar(parts) {
                        return false;
                    }
                }
                _ => {
                    self.pos += 1;
                    if let Some(frame) = stack.last_mut() {
                        frame.1 = false;
                    }
                }
            }
        }
        false
    }

    /// Skip a Tcl backslash escape. Returns whether it was a line continuation
    /// (`\` before newline), which is whitespace rather than the start of a
    /// word.
    fn tcl_escape(&mut self) -> bool {
        self.pos += 1;
        if self.pos >= self.src.len() {
            return false;
        }
        match self.src[self.pos] {
            b'\r' if self.src.get(self.pos + 1) == Some(&b'\n') => {
                self.pos += 1;
                self.newline();
                true
            }
            b'\n' => {
                self.newline();
                true
            }
            _ => {
                self.pos += 1;
                false
            }
        }
    }

    /// A single-line Tcl `$` substitution inside a command substitution.
    /// Its name is recorded in `parts`, and the scanner advances past it.
    /// Returns false when the substitution would cross a newline.
    fn tcl_string_dollar(&mut self, parts: &mut Vec<(u32, u32)>) -> bool {
        if self.peek(1) == b'{' {
            self.pos += 2;
            let body = self.pos;
            let mut depth = 1usize;
            while self.pos < self.src.len() {
                match self.src[self.pos] {
                    b'\\' => {
                        if self.tcl_escape() {
                            return false;
                        }
                    }
                    b'{' => {
                        depth += 1;
                        self.pos += 1;
                    }
                    b'}' => {
                        depth -= 1;
                        self.pos += 1;
                        if depth == 0 {
                            parts.push((body as u32, (self.pos - 1) as u32));
                            return true;
                        }
                    }
                    b'\n' => return false,
                    _ => self.pos += 1,
                }
            }
            return true;
        } else if is_ident_start(self.peek(1)) || self.peek(1).is_ascii_digit() {
            self.pos += 1;
            let start = self.pos;
            while self.is_ident(self.peek(0)) {
                self.pos += 1;
            }
            if !self.src[start..self.pos].iter().all(|b| b.is_ascii_digit()) {
                parts.push((start as u32, self.pos as u32));
            }
        } else {
            self.pos += 1;
        }
        true
    }

    /// Closing `}` of a Shell `${...}` parameter expansion starting right after
    /// `${`. Inside `${...}`, `#` is a length or pattern-strip operator rather
    /// than a comment, and `\x` escapes a single character without opening a
    /// quote.
    fn shell_param_end(src: &[u8], start: usize, allow_newline: bool) -> Option<usize> {
        let mut at = start;
        let mut depth = 1usize;
        while at < src.len() {
            match src[at] {
                b'\\' => {
                    if at + 1 >= src.len() {
                        return None;
                    }
                    if src[at + 1] == b'\n' && !allow_newline {
                        return None;
                    }
                    at += 2;
                }
                b'\n' => {
                    if !allow_newline {
                        return None;
                    }
                    at += 1;
                }
                b'{' => {
                    depth += 1;
                    at += 1;
                }
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(at);
                    }
                    at += 1;
                }
                _ => at += 1,
            }
        }
        None
    }

    /// Whether a Shell `${...}` body holds text and not only names: quotes and
    /// patterns, or the words of a default or message, `1:?Missing argument`,
    /// of which the first is no command.
    fn shell_param_is_text(body: &[u8]) -> bool {
        if body.iter().any(|&b| matches!(b, b'#' | b'\'' | b'"' | b'\\')) {
            return true;
        }
        let name = body.iter().take_while(|&&b| b.is_ascii_alphanumeric() || b == b'_').count();
        let rest = &body[name..];
        let words = rest.strip_prefix(b":").unwrap_or(rest);
        name > 0
            && matches!(words.first(), Some(b'-' | b'?' | b'=' | b'+'))
            && words.contains(&b' ')
            && !words.contains(&b'`')
            && !words.windows(2).any(|pair| pair == b"$(")
    }

    /// Variable identifier spans referenced inside a Shell `${...}` slice
    /// `src[start..end]`, skipping `#` length/strip operators, glob patterns,
    /// and Zsh prompt flags (`${(%):-%N}`).
    fn collect_shell_param_vars(src: &[u8], start: usize, end: usize, out: &mut Vec<(u32, u32)>) {
        if start >= end {
            return;
        }
        let mut i = start;
        if src[i] == b'#' {
            i += 1;
            while i < end && (src[i].is_ascii_alphanumeric() || src[i] == b'_') {
                i += 1;
            }
        } else if src[i].is_ascii_alphabetic() || src[i] == b'_' {
            let id_start = i;
            i += 1;
            while i < end && (src[i].is_ascii_alphanumeric() || src[i] == b'_') {
                i += 1;
            }
            out.push((id_start as u32, i as u32));
            if i + 1 < end && src[i] == b'[' && (src[i + 1].is_ascii_alphabetic() || src[i + 1] == b'_') {
                let sub_start = i + 1;
                let mut sub_end = sub_start + 1;
                while sub_end < end && (src[sub_end].is_ascii_alphanumeric() || src[sub_end] == b'_') {
                    sub_end += 1;
                }
                if sub_end < end && src[sub_end] == b']' {
                    out.push((sub_start as u32, sub_end as u32));
                    i = sub_end + 1;
                }
            }
        }
        while i < end {
            match src[i] {
                b'\\' => i = (i + 2).min(end),
                b'$' if i + 1 < end && src[i + 1] == b'{' => {
                    if let Some(inner_end) = Self::shell_param_end(src, i + 2, true) {
                        let clamped = inner_end.min(end);
                        Self::collect_shell_param_vars(src, i + 2, clamped, out);
                        i = (clamped + 1).min(end);
                    } else {
                        i += 2;
                    }
                }
                b'$' if i + 1 < end && (src[i + 1].is_ascii_alphabetic() || src[i + 1] == b'_') => {
                    let ns = i + 1;
                    let mut ne = ns + 1;
                    while ne < end && (src[ne].is_ascii_alphanumeric() || src[ne] == b'_') {
                        ne += 1;
                    }
                    out.push((ns as u32, ne as u32));
                    i = ne;
                }
                _ => i += 1,
            }
        }
    }

    /// Past an opener in an interpolated expression: advance with `next()` so
    /// strings, regexes, and comments do not unbalance the delimiter search.
    fn balanced_expr(&mut self, open: u8, close: u8) -> (u32, u32) {
        let start = self.pos;
        let saved_after = self.after_value;
        self.after_value = false;
        let mut depth = 1usize;
        loop {
            let tok = self.next();
            match tok.kind {
                Kind::Eof => {
                    self.after_value = saved_after;
                    return (start as u32, self.pos as u32);
                }
                Kind::Op if tok.end - tok.start == 1 => {
                    let ch = self.src[tok.start as usize];
                    if ch == open {
                        depth += 1;
                    } else if ch == close {
                        depth -= 1;
                        if depth == 0 {
                            self.after_value = saved_after;
                            return (start as u32, tok.start);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Past an opener: the range up to its partner, and pos after the partner.
    fn balanced(&mut self, open: u8, close: u8) -> (u32, u32) {
        let start = self.pos;
        let mut depth = 1;
        while self.pos < self.src.len() {
            let byte = self.src[self.pos];
            if byte == open {
                depth += 1;
            } else if byte == close {
                depth -= 1;
                if depth == 0 {
                    self.pos += 1;
                    return (start as u32, (self.pos - 1) as u32);
                }
            } else if byte == b'\n' {
                self.newline();
                continue;
            }
            self.pos += 1;
        }
        (start as u32, self.pos as u32)
    }

    /// `{...}` of a Python replacement field: the partner brace, with a quoted
    /// string inside the field read as text. Counting the string's braces,
    /// `f'{"{"}'` never closed its field and the part ran on into the next
    /// statement, whose code was then read again as a call.
    fn balanced_py_field(&mut self, braces: usize) -> (u32, u32) {
        let start = self.pos;
        let mut depth = braces;
        while self.pos < self.src.len() {
            let byte = self.src[self.pos];
            match byte {
                b'\'' | b'"' => {
                    let end = Self::py_string_end(self.src, self.pos);
                    while self.pos < end {
                        if self.src[self.pos] == b'\n' {
                            self.newline();
                        } else {
                            self.pos += 1;
                        }
                    }
                }
                // `f"""{ # comment
                // }"""`: a `#` in the expression runs to the end of the
                // line, and its braces are text. A `#` in a format spec
                // (`f'{x:#x}'`) is text too, and there a `}` follows on the
                // same line, so a `#` with no `}` before the newline is the
                // only one read as a comment.
                b'#' => {
                    let mut at = self.pos + 1;
                    while at < self.src.len() && !matches!(self.src[at], b'\n' | b'}') {
                        at += 1;
                    }
                    if at >= self.src.len() || self.src[at] == b'\n' {
                        self.pos = at;
                    } else {
                        self.pos += 1;
                    }
                }
                b'{' => {
                    depth += 1;
                    self.pos += 1;
                }
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        self.pos += 1;
                        return (start as u32, (self.pos - braces) as u32);
                    }
                    self.pos += 1;
                }
                b'\n' => {
                    self.newline();
                }
                _ => self.pos += 1,
            }
        }
        (start as u32, self.pos as u32)
    }

    /// The index past the string literal that starts at `at` (a quote byte):
    /// a triple quote closes only on its own triple, and a backslash escapes
    /// the next byte. `"""eric"s"""` is one string, not `""` `eric` `"s"` `""`.
    fn py_string_end(bytes: &[u8], at: usize) -> usize {
        let q = bytes[at];
        let triple = bytes.len() >= at + 3 && bytes[at + 1] == q && bytes[at + 2] == q;
        let mut i = at + if triple { 3 } else { 1 };
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i = (i + 2).min(bytes.len()),
                b if b == q => {
                    if !triple {
                        return i + 1;
                    }
                    if bytes.len() >= i + 3 && bytes[i + 1] == q && bytes[i + 2] == q {
                        return i + 3;
                    }
                    i += 1;
                }
                _ => i += 1,
            }
        }
        bytes.len()
    }

    fn py_format_parts(&self, start: u32, end: u32, parts: &mut Vec<(u32, u32)>) {
        let bytes = &self.src[start as usize..end as usize];
        let mut depth = 0usize;
        let mut i = 0usize;
        let mut expr_end = bytes.len();
        let mut spec_start = None;
        while i < bytes.len() {
            match bytes[i] {
                b'\'' | b'"' => {
                    i = Self::py_string_end(bytes, i);
                    continue;
                }
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth = depth.saturating_sub(1),
                b'!' if depth == 0 && bytes.get(i + 1) != Some(&b'=') => {
                    expr_end = expr_end.min(i);
                }
                b':' if depth == 0 && bytes.get(i + 1) != Some(&b'=') => {
                    expr_end = expr_end.min(i);
                    spec_start = Some(i + 1);
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        parts.push((start, start + expr_end as u32));
        if let Some(mut j) = spec_start {
            while j < bytes.len() {
                if bytes[j] == b'{' {
                    let mut d = 1usize;
                    let sub_start = j + 1;
                    j += 1;
                    while j < bytes.len() && d > 0 {
                        match bytes[j] {
                            // A nested field may hold a string with a brace
                            // in it: `f'{3:{"}"}>10}'` closed at the string's
                            // `}` and the spec read a broken expression.
                            b'\'' | b'"' => {
                                j = Self::py_string_end(bytes, j);
                            }
                            b'{' => {
                                d += 1;
                                j += 1;
                            }
                            b'}' => {
                                d -= 1;
                                j += 1;
                            }
                            _ => j += 1,
                        }
                    }
                    let sub_end = if d == 0 { j - 1 } else { j };
                    self.py_format_parts(start + sub_start as u32, start + sub_end as u32, parts);
                } else {
                    j += 1;
                }
            }
        }
    }

    /// How many interpolated strings may nest before the body is read flat.
    const MAX_INTERP_DEPTH: usize = 32;

    fn string(&mut self, start: usize, line: u32, col: u32, formatted: bool) -> Token {
        let quote = self.peek(0);
        // The prefix runs from `start` to the quote: `rf"…"` is raw, and a raw
        // string has no escapes for its braces to belong to.
        let named_escapes = formatted
            && self.lang.tag == "PY"
            && !self.src[start..self.pos].iter().any(|b| matches!(b, b'r' | b'R'));
        // A shell takes `'\'` as it stands; only `$'\n'` has escapes.
        let is_shell_raw = self.lang.tag == "SH" && quote == b'\'' && !self.src[..start].ends_with(b"$");
        let is_dart_raw = self.lang.tag == "DART" && &self.src[start..self.pos] == b"r";
        let triple = self.lang.triple_quotes && self.peek(1) == quote && self.peek(2) == quote;
        let closer = [quote; 3];
        let close: &[u8] = if triple { &closer } else { &closer[..1] };
        self.pos += close.len();
        let scala_interpolated = self.lang.tag == "SCALA"
            && (formatted
                || (start > 0
                    && (self.src[start - 1].is_ascii_alphanumeric() || self.src[start - 1] == b'_')
                    && !(start >= 3
                        && &self.src[start - 3..start] == b"raw"
                        && (start == 3
                            || !(self.src[start - 4].is_ascii_alphanumeric() || self.src[start - 4] == b'_')))));
        let interp = match self.lang.interp {
            Interp::PyFormat if formatted => Interp::PyFormat,
            Interp::Template if quote == b'`' => Interp::Template,
            Interp::Hash if quote == b'"' || (self.lang.tag == "EX" && quote == b'\'') => self.lang.interp,
            Interp::Dollar if quote == b'"' && !is_dart_raw && (self.lang.tag != "SCALA" || scala_interpolated) => self.lang.interp,
            _ => Interp::None,
        };
        // A Rust string literal may carry a raw newline, and the CST reads one
        // token where a line-bounded scanner reads a dangling word followed by
        // whatever the next line starts with.
        let multi_line = triple
            || quote == b'`'
            || self.lang.sigils
            || self.lang.interp == Interp::Hash
            // A Clojure docstring is an ordinary string that carries raw
            // newlines, and the `(f x)` forms its prose quotes are text. Read
            // as a line-bounded string, those brackets counted as code and the
            // enclosing `defn` never closed: `clojure/string.clj`'s `replace`
            // swallowed every following definition, so the one-pass reader put
            // hundreds of other forms' names on its line and the deep reader,
            // which does track the string across lines, could not match them.
            || self.lang.tag == "CLJ"
            // OCaml's strings carry raw newlines too: a deprecation notice
            // written over several lines filed its prose as code.
            || self.lang.tag == "ML"
            || self.lang.tag == "RS";
        // A Go raw string has no escapes: a backslash is an ordinary byte, so
        // `\\?\` closes at its final backtick rather than swallowing it.
        let parts = if is_dart_raw || is_shell_raw {
            // Dart raw strings (`r'\'`, `r"$tag"`, `r'''...'''`) disable both
            // backslash escapes and `$` interpolation.
            while self.pos < self.src.len() && !self.src[self.pos..].starts_with(close) {
                if self.src[self.pos] == b'\n' {
                    if !multi_line {
                        break;
                    }
                    self.newline();
                } else {
                    self.pos += 1;
                }
            }
            if self.src[self.pos..].starts_with(close) {
                self.pos += close.len();
            }
            Vec::new()
        } else if self.lang.tag == "PAS" && quote == b'\'' {
            // Pascal single-quoted strings are single-line and escape quotes by
            // doubling (`''`); backslashes are literal characters (e.g. `'\'`).
            while self.pos < self.src.len() {
                match self.src[self.pos] {
                    b'\'' => {
                        if self.src.get(self.pos + 1) == Some(&b'\'') {
                            self.pos += 2;
                        } else {
                            self.pos += 1;
                            break;
                        }
                    }
                    b'\n' => break,
                    _ => self.pos += 1,
                }
            }
            Vec::new()
        } else if self.lang.tag == "SQL" && quote == b'\'' {
            // SQL single-quoted strings span lines and escape quotes by
            // doubling (`''`); backslashes are literal except inside PostgreSQL
            // `E'...'` / `e'...'` escape strings.
            let is_escape_str = start >= 1
                && matches!(self.src[start - 1], b'e' | b'E')
                && (start < 2 || !(self.src[start - 2].is_ascii_alphanumeric() || self.src[start - 2] == b'_'));
            while self.pos < self.src.len() {
                match self.src[self.pos] {
                    b'\\' if is_escape_str => {
                        self.pos += 1;
                        if self.pos < self.src.len() {
                            if self.src[self.pos] == b'\n' {
                                self.newline();
                            } else {
                                self.pos += 1;
                            }
                        }
                    }
                    b'\'' => {
                        if self.src.get(self.pos + 1) == Some(&b'\'') {
                            self.pos += 2;
                        } else {
                            self.pos += 1;
                            break;
                        }
                    }
                    b'\n' => self.newline(),
                    _ => self.pos += 1,
                }
            }
            Vec::new()
        } else if self.lang.tag == "GO" && quote == b'`' {
            while self.pos < self.src.len() && self.src[self.pos] != b'`' {
                if self.src[self.pos] == b'\n' {
                    self.newline();
                } else {
                    self.pos += 1;
                }
            }
            self.pos = (self.pos + 1).min(self.src.len());
            Vec::new()
        } else if self.interp_depth >= Self::MAX_INTERP_DEPTH {
            // Past the bound the body is plain text: a flat scan to the closer.
            // A pathological nesting then costs one string token, not the
            // stack - the scanner recurses through `next()` once per level.
            while self.pos < self.src.len() && !self.src[self.pos..].starts_with(close) {
                if self.src[self.pos] == b'\\' {
                    self.pos = (self.pos + 2).min(self.src.len());
                } else if self.src[self.pos] == b'\n' {
                    self.newline();
                } else {
                    self.pos += 1;
                }
            }
            self.pos = (self.pos + close.len()).min(self.src.len());
            Vec::new()
        } else {
            self.interp_depth += 1;
            // C# raw interpolated strings: the dollar count is the brace count
            // of an interpolation hole ($$"""{{x}}"""). Only a triple-quoted
            // string can carry more than one dollar, and for one dollar the
            // Python-style escape already matches C#.
            let dollars = self.src[start..self.pos].iter().filter(|byte| **byte == b'$').count();
            let braces = if triple && dollars > 1 { dollars } else { 1 };
            let parts = self.scan_interpolated(close, interp, multi_line, named_escapes, braces);
            self.interp_depth -= 1;
            parts
        };
        if self.lang.tag == "CS"
            && quote == b'"'
            && matches!(self.src.get(self.pos..self.pos + 2), Some(b"u8" | b"U8"))
            && !self.src.get(self.pos + 2).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        {
            self.pos += 2;
        }
        let mut token = self.token(Kind::Str, start, line, col);
        if !parts.is_empty() {
            token.interp = Some(Box::new(parts));
        }
        token
    }

    /// A `/` where a value is expected.
    fn try_regex(&mut self) -> bool {
        let mut at = self.pos + 1;
        let mut in_class = false;
        while let Some(&byte) = self.src.get(at) {
            match byte {
                b'\n' => return false,
                b'\\' => {
                    if self.src.get(at + 1) == Some(&b'\n') {
                        return false;
                    }
                    at += 1;
                }
                b'[' => in_class = true,
                b']' => in_class = false,
                b'/' if !in_class => {
                    at += 1;
                    while self.src.get(at).is_some_and(|b| b.is_ascii_alphabetic()) {
                        at += 1;
                    }
                    self.pos = at;
                    return true;
                }
                _ => {}
            }
            at += 1;
        }
        false
    }

    /// Elixir sigils (`~S"""..."""`, `~S'''...'''`, `~s(...)`, `~r/.../i`, `~N[...]`, etc.).
    /// Lowercase sigils interpolate `#{...}`; uppercase sigils are raw.
    fn try_elixir_sigil(&mut self, start: usize, line: u32, col: u32) -> Option<Token> {
        let first = self.peek(1);
        if !first.is_ascii_alphabetic() {
            return None;
        }
        let interp = first.is_ascii_lowercase();
        let mut at = self.pos + 1;
        while self.src.get(at).is_some_and(|b| b.is_ascii_alphabetic()) {
            at += 1;
        }
        let open = *self.src.get(at)?;
        let triple = matches!(open, b'"' | b'\'')
            && self.src.get(at + 1) == Some(&open)
            && self.src.get(at + 2) == Some(&open);
        if triple {
            let closer = [open; 3];
            self.pos = at + 3;
            let mut parts = Vec::new();
            if interp && self.interp_depth < Self::MAX_INTERP_DEPTH {
                self.interp_depth += 1;
                parts = self.scan_interpolated(&closer, Interp::Hash, true, false, 1);
                self.interp_depth -= 1;
            } else {
                while self.pos < self.src.len() {
                    if self.src[self.pos..].starts_with(&closer) {
                        self.pos += 3;
                        break;
                    }
                    if interp && self.src[self.pos] == b'\\' {
                        self.pos += 1;
                        if self.peek(0) == b'\n' {
                            self.newline();
                        } else if self.pos < self.src.len() {
                            self.pos += 1;
                        }
                        continue;
                    }
                    if self.src[self.pos] == b'\n' {
                        self.newline();
                    } else {
                        self.pos += 1;
                    }
                }
            }
            while self.peek(0).is_ascii_alphabetic() {
                self.pos += 1;
            }
            let mut token = self.token(Kind::Str, start, line, col);
            if !parts.is_empty() {
                token.interp = Some(Box::new(parts));
            }
            return Some(token);
        }
        let close = match open {
            b'(' => b')',
            b'[' => b']',
            b'{' => b'}',
            b'<' => b'>',
            b'/' | b'|' | b'"' | b'\'' => open,
            _ => return None,
        };
        let nested = open != close;
        self.pos = at + 1;
        let mut depth = 1u32;
        let mut parts = Vec::new();
        while self.pos < self.src.len() {
            let b = self.src[self.pos];
            if b == b'\\' {
                self.pos += 1;
                if self.peek(0) == b'\n' {
                    self.newline();
                } else if self.pos < self.src.len() {
                    self.pos += 1;
                }
                continue;
            }
            if interp && b == b'#' && self.peek(1) == b'{' && self.interp_depth < Self::MAX_INTERP_DEPTH {
                self.pos += 2;
                self.interp_depth += 1;
                parts.push(self.balanced_expr(b'{', b'}'));
                self.interp_depth -= 1;
                continue;
            }
            if b == b'\n' {
                self.newline();
                continue;
            }
            self.pos += 1;
            if nested && b == open {
                depth += 1;
            } else if b == close {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
        }
        while self.peek(0).is_ascii_alphabetic() {
            self.pos += 1;
        }
        let mut token = self.token(Kind::Str, start, line, col);
        if !parts.is_empty() {
            token.interp = Some(Box::new(parts));
        }
        Some(token)
    }

    /// The next R token. A newline is always written: whether it ends anything
    /// depends on the bracket it stands in, which the parser knows.
    fn r_next(&mut self) -> Token {
        use r_tokens::Class;
        loop {
            let start = self.pos;
            let (line, col) = (self.line, (start - self.line_start) as u32);
            let kind = if start >= self.src.len() {
                Kind::Eof
            } else {
                let (class, end) = r_tokens::scan(self.src, start);
                self.advance_to(end);
                match class {
                    Class::Blank | Class::Comment => continue,
                    Class::Newline => Kind::Newline,
                    Class::Word | Class::Quoted => Kind::Ident,
                    Class::Number => Kind::Num,
                    Class::Text | Class::Broken => Kind::Str,
                    Class::Operator | Class::Other => Kind::Op,
                }
            };
            return Token { kind, start: start as u32, end: self.pos as u32, line, col, interp: None };
        }
    }

    pub fn next(&mut self) -> Token {
        if self.lang.tag == "F90" {
            return self.fortran_next();
        }
        if self.lang.tag == "R" {
            return self.r_next();
        }
        self.skip_trivia();
        let start = self.pos;
        let line = self.line;
        let col = (start - self.line_start) as u32;
        if start >= self.src.len() {
            return Token { kind: Kind::Eof, start: start as u32, end: start as u32, line, col, interp: None };
        }
        let byte = self.src[start];
        let first_on_line = self.at_line_start;
        self.at_line_start = false;
        if byte == b'\n' {
            self.pos += 1;
            let token = self.token(Kind::Newline, start, line, col);
            self.pos -= 1;
            self.newline();
            self.after_value = false;
            if !self.heredocs.is_empty() {
                self.read_heredoc_bodies();
            }
            return token;
        }
        // `#region License`, `#nullable disable`: a C# preprocessor line is
        // layout exactly as an include is. Left as tokens it swallowed the
        // statement that followed it - `#region License … namespace X` came out
        // as one event on line 1 of nearly every file in the corpus.
        if byte == b'#'
            && first_on_line
            && (self.lang.imports == Imports::Include || self.lang.tag == "CS")
        {
            self.skip_directive();
            // `#if false` (C#) and `#if 0` (C): no build compiles the lines up
            // to the next branch.
            let words = directive_words(&self.src[start..self.pos]);
            if (self.lang.tag == "CS" && words == (b"if", b"false"))
                || (self.lang.tag == "C" && words == (b"if", b"0"))
            {
                self.skip_branch();
            }
            return self.token(Kind::Directive, start, line, col);
        }
        // `sed s/\"//g`: a quote behind a backslash opens no string.
        if self.lang.tag == "SH" && byte == b'\\' && self.lang.quotes.contains(&self.peek(1)) {
            self.pos += 2;
            return self.token(Kind::Op, start, line, col);
        }
        // SQL single-line tagged dollar-quoted strings (`$re$(barbeque$re$`):
        // multi-line `$$ ... $$` / `$fn$ ... $fn$` routine bodies stay open so
        // calls inside procedural SQL remain visible, while a single-line
        // `$tag$...$tag$` literal never leaves an unbalanced `(` in the lexer.
        if self.lang.tag == "SQL" && byte == b'$' {
            let rest = &self.src[start..];
            let mut tag_end = 1usize;
            while tag_end < rest.len() && (rest[tag_end].is_ascii_alphanumeric() || rest[tag_end] == b'_') {
                tag_end += 1;
            }
            if tag_end > 1 && rest.get(tag_end) == Some(&b'$') {
                let tag = &rest[..=tag_end];
                let line_end = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
                if let Some(rel) = rest[tag.len()..line_end].windows(tag.len()).position(|w| w == tag) {
                    self.pos = start + tag.len() + rel + tag.len();
                    return self.token(Kind::Str, start, line, col);
                }
            }
        }
        if self.lang.tag == "SH" && byte == b'$' {
            if matches!(self.peek(1), b'#' | b'?' | b'!' | b'$' | b'*' | b'@' | b'-') {
                self.pos += 2;
                return self.token(Kind::Op, start, line, col);
            }
            if self.peek(1) == b'{' {
                let body_start = start + 2;
                if let Some(body_end) = Self::shell_param_end(self.src, body_start, false) {
                    let body = &self.src[body_start..body_end];
                    if Self::shell_param_is_text(body) {
                        self.pos = body_end + 1;
                        let mut parts = Vec::new();
                        Self::collect_shell_param_vars(self.src, body_start, body_end, &mut parts);
                        if parts.len() == 1 && parts[0].0 as usize == body_start {
                            self.after_value = true;
                            return Token {
                                kind: Kind::Ident,
                                start: parts[0].0,
                                end: parts[0].1,
                                line,
                                col,
                                interp: None,
                            };
                        }
                        let mut token = self.token(Kind::Str, start, line, col);
                        if !parts.is_empty() {
                            token.interp = Some(Box::new(parts));
                        }
                        return token;
                    }
                }
            }
        }
        // Elixir sigils (`~S"""..."""`, `~r/.../i`, `~N[...]`, `~s(...)`) and
        // character codepoint literals (`?"`, `?'`, `?a`, `?\n`, `?\x41`).
        if self.lang.tag == "EX" {
            if byte == b'~' && self.peek(1).is_ascii_alphabetic() {
                if let Some(tok) = self.try_elixir_sigil(start, line, col) {
                    return tok;
                }
            }
            if byte == b'?' && !matches!(self.peek(1), 0 | b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
                if self.peek(0) == b'\\' {
                    self.pos += 1;
                    let esc = self.peek(0);
                    if self.pos < self.src.len() {
                        self.pos += 1;
                    }
                    if matches!(esc, b'x' | b'u') {
                        if self.peek(0) == b'{' {
                            while self.pos < self.src.len() && self.peek(0) != b'}' {
                                self.pos += 1;
                            }
                            if self.peek(0) == b'}' {
                                self.pos += 1;
                            }
                        } else {
                            while self.peek(0).is_ascii_hexdigit() {
                                self.pos += 1;
                            }
                        }
                    }
                } else {
                    let lead = self.peek(0);
                    let width = if lead >= 0xf0 { 4 } else if lead >= 0xe0 { 3 } else if lead >= 0xc0 { 2 } else { 1 };
                    self.pos = (self.pos + width).min(self.src.len());
                }
                return self.token(Kind::Num, start, line, col);
            }
        }
        if self.lang.sigils && matches!(byte, b'$' | b'@') {
            let next = self.peek(1);
            if is_ident_start(next) || (byte == b'$' && next.is_ascii_digit()) {
                self.pos += 1;
                let name = self.pos;
                while self.is_ident(self.peek(0)) {
                    self.pos += 1;
                }
                // Purely numeric `$1` / `$4` in Tcl (crypt salts `{$1$}`, troff
                // `\\$4""`) are constants, not identifiers or callees; alphanumeric
                // names like `$2dhampm` stay identifiers.
                if self.lang.tag == "TCL"
                    && byte == b'$'
                    && self.src[name..self.pos].iter().all(|b| b.is_ascii_digit())
                {
                    return self.token(Kind::Num, start, line, col);
                }
                return self.token(Kind::Ident, name, line, col);
            }
        }
        // C#'s `@event` is the name `event`: the mark stays on the token, so no
        // reader takes the word for the keyword, and `lexeme` drops it.
        if self.lang.tag == "CS" && byte == b'@' && is_ident_start(self.peek(1)) {
            self.pos += 1;
            while self.is_ident(self.peek(0)) {
                self.pos += 1;
            }
            return self.token(Kind::Ident, start, line, col);
        }
        // A JavaScript private name is one identifier: `this.#secret` is a
        // member access, not a name followed by a hash and another name. Without
        // this the lexer wrote both halves and every private field read as a
        // merge of two names the CST writes as one path.
        if byte == b'#' && matches!(self.lang.tag, "JS" | "TS") && is_ident_start(self.peek(1)) {
            self.pos += 1;
            while self.is_ident(self.peek(0)) {
                self.pos += 1;
            }
            return self.token(Kind::Ident, start, line, col);
        }
        // A Kotlin backticked identifier (`in`, `java-library`,
        // `implementation(npm(decamelize))`) is one identifier, not backtick
        // operators around inner tokens.
        if self.lang.tag == "KT" && byte == b'`' {
            let mut end = start + 1;
            while end < self.src.len() && !matches!(self.src[end], b'`' | b'\n' | b'\r') {
                end += 1;
            }
            if end > start + 1 && end < self.src.len() && self.src[end] == b'`' {
                self.pos = end + 1;
                return self.token(Kind::Ident, start, line, col);
            }
        }
        if is_ident_start(byte)
            || (byte == b'$' && matches!(self.lang.tag, "JS" | "TS" | "JAVA" | "DART"))
            // `\u6F22\u5B57`: a C# name may spell its letters as escapes.
            || (byte == b'\\' && self.lang.tag == "CS" && matches!(self.peek(1), b'u' | b'U'))
        {
            while self.is_ident(self.peek(0)) {
                self.pos += 1;
            }
            let word = &self.src[start..self.pos];
            let next = self.peek(0);
            // `r"…"` is a raw string: a backslash is a literal byte, so reading
            // it as an escape never found the closing quote and the rest of the
            // file became code — a `linear-gradient(` inside a stylesheet
            // string was recorded as a call.
            if self.lang.tag == "RS" && matches!(word, b"r" | b"br" | b"cr") && next == b'"' {
                self.pos += 1;
                self.skip_until(b"\"");
                return self.token(Kind::Str, start, line, col);
            }
            // Python 3.14's `t"…{f(x)}"` holds code as an f-string does.
            let template = |b: &u8| self.lang.tag == "PY" && matches!(b, b't' | b'T');
            if self.lang.quotes.contains(&next) && word.len() <= 2 && word.iter().all(|b| b"rRbBuUfF".contains(b) || template(b)) {
                let formatted = word.iter().any(|b| matches!(b, b'f' | b'F') || template(b));
                return self.string(start, line, col, formatted);
            }
            if self.lang.tag == "RS" && matches!(word, b"r" | b"br" | b"cr") && next == b'#' {
                let mut hashes = 0;
                while self.peek(hashes) == b'#' {
                    hashes += 1;
                }
                if self.peek(hashes) == b'"' {
                    self.pos += hashes + 1;
                    let mut close = vec![b'"'];
                    close.resize(hashes + 1, b'#');
                    self.skip_until(&close);
                    return self.token(Kind::Str, start, line, col);
                }
            }
            // `r#type: 1` is one raw identifier, not `r` followed by `#type`:
            // read as two names the field was a merge of `r` and `type` while
            // the CST writes the one name it is (000993 `r#type: ""`).
            if self.lang.tag == "RS" && word == b"r" && next == b'#' && is_ident_start(self.peek(1)) {
                self.pos += 1;
                while self.is_ident(self.peek(0)) {
                    self.pos += 1;
                }
                return self.token(Kind::Ident, start, line, col);
            }
            return self.token(Kind::Ident, start, line, col);
        }
        if byte.is_ascii_digit() {
            while self.peek(0).is_ascii_alphanumeric() || self.peek(0) == b'_' || (self.peek(0) == b'.' && self.peek(1).is_ascii_digit()) {
                self.pos += 1;
            }
            // `x = 1234.` newline `y = 1`: a Go number may end in its point,
            // and an operator there would carry the statement on. The letters
            // of `0x1.fp0` and `0.i` belong to the number too.
            if self.lang.tag == "GO" && self.peek(0) == b'.' && !self.src[start..self.pos].contains(&b'.') {
                self.pos += 1;
                while self.peek(0).is_ascii_alphanumeric() || self.peek(0) == b'_' {
                    self.pos += 1;
                }
            }
            // `k*1. for k in xs`: so may a Python float. A letter behind the
            // point belongs to it alone (`1.e5`, `1.j`), a word does not.
            if self.lang.tag == "PY" && self.peek(0) == b'.' && !self.src[start..self.pos].contains(&b'.') {
                self.pos += 1;
                if !self.peek(1).is_ascii_alphabetic() {
                    while self.peek(0).is_ascii_alphanumeric() || self.peek(0) == b'_' {
                        self.pos += 1;
                    }
                }
            }
            // `5.`, `1.f`, `2.e5`: a C number may end in its point too. The
            // three points of `1...3` are a range.
            if matches!(self.lang.tag, "C" | "CPP" | "OBJC")
                && self.peek(0) == b'.'
                && self.peek(1) != b'.'
                && !self.src[start..self.pos].iter().any(|byte| matches!(byte, b'.' | b'x' | b'X'))
            {
                self.pos += 1;
                while self.peek(0).is_ascii_alphanumeric() {
                    self.pos += 1;
                }
                if matches!(self.src[self.pos - 1], b'e' | b'E') && matches!(self.peek(0), b'+' | b'-') {
                    self.pos += 1;
                    while self.peek(0).is_ascii_alphanumeric() {
                        self.pos += 1;
                    }
                }
            }
            // `0x1.fffp-1`: the letters behind the point of a hexadecimal
            // number are its digits, and its exponent carries a sign.
            if matches!(self.lang.tag, "JAVA" | "C" | "CPP" | "OBJC") && byte == b'0' && matches!(self.src.get(start + 1), Some(b'x' | b'X')) {
                if self.peek(0) == b'.' && self.peek(1).is_ascii_hexdigit() {
                    self.pos += 1;
                    while self.peek(0).is_ascii_alphanumeric() || self.peek(0) == b'_' {
                        self.pos += 1;
                    }
                }
                if matches!(self.src[self.pos - 1], b'p' | b'P') && matches!(self.peek(0), b'+' | b'-') {
                    self.pos += 1;
                    while self.peek(0).is_ascii_alphanumeric() {
                        self.pos += 1;
                    }
                }
            }
            return self.token(Kind::Num, start, line, col);
        }
        if self.lang.quotes.contains(&byte) || (self.lang.tag == "EX" && byte == b'\'') {
            return self.string(start, line, col, false);
        }
        if byte == b'\'' {
            // A char literal may hold a longer escape than `\n`: `\x0c` is four
            // characters, `\u{1F600}` is braced Unicode, and Go rune literals
            // also allow octal (`\000`), `\uXXXX`, and `\UXXXXXXXX`.
            let width = if self.peek(1) == b'\\' {
                match self.peek(2) {
                    b'x' => 5,
                    b'u' if self.lang.tag == "GO" && (3..7).all(|i| self.peek(i).is_ascii_hexdigit()) => 7,
                    b'U' if self.lang.tag == "GO" && (3..11).all(|i| self.peek(i).is_ascii_hexdigit()) => 11,
                    b'0'..=b'7' if self.lang.tag == "GO" && (2..5).all(|i| matches!(self.peek(i), b'0'..=b'7')) => 5,
                    b'u' => {
                        let mut at = 3;
                        while at < 12 && self.peek(at) != b'}' {
                            at += 1;
                        }
                        at + 1
                    }
                    _ => 3,
                }
            } else {
                // A char literal's payload is one UTF-8 scalar, so its width is
                // the lead byte's, not one byte: `'\u{2020}'` written literally is
                // five bytes and a fixed width of two ended the literal before
                // its quote, which left the character to be read as a name
                // (001440:545, `const FOOTNOTE_MARKS: &[char]`).
                let lead = self.peek(1);
                let len = if lead >= 0xf0 {
                    4
                } else if lead >= 0xe0 {
                    3
                } else if lead >= 0xc0 {
                    2
                } else {
                    1
                };
                1 + len
            };
            if self.peek(width) == b'\'' {
                self.pos += width + 1;
                return self.token(Kind::Str, start, line, col);
            }
        }
        // Zig multiline string literals (`\\...`) run to end of line as string
        // data rather than code tokens, matching `lex_zig` in `batch_d/zig.rs`.
        if self.lang.tag == "ZIG" && byte == b'\\' && self.peek(1) == b'\\' {
            self.pos += 2;
            while self.pos < self.src.len() && !matches!(self.src[self.pos], b'\n' | b'\r') {
                self.pos += 1;
            }
            return self.token(Kind::Str, start, line, col);
        }
        // Clojure character literals (`\"`, `\;`, `\(`, `\newline`, `\u0041`)
        // take the character after `\` verbatim so `\"` never opens a string
        // and `\;` never starts a line comment, matching `lex_clojure` in
        // `crates/deep-grammars/src/batch_d/clojure.rs`.
        if self.lang.tag == "CLJ" && byte == b'\\' && self.pos + 1 < self.src.len() {
            self.pos += 1;
            let lead = self.src[self.pos];
            if lead == b'\n' {
                self.newline();
            } else {
                let width = if lead >= 0xf0 {
                    4
                } else if lead >= 0xe0 {
                    3
                } else if lead >= 0xc0 {
                    2
                } else {
                    1
                };
                self.pos = (self.pos + width).min(self.src.len());
                if lead.is_ascii_alphabetic() {
                    while self.pos < self.src.len() {
                        let b = self.src[self.pos];
                        if b.is_ascii_whitespace()
                            || matches!(b, b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'"' | b';' | b',')
                        {
                            break;
                        }
                        self.pos += 1;
                    }
                }
            }
            return self.token(Kind::Str, start, line, col);
        }
        // A C# or F# verbatim string (`@"..."`, `$@"..."`, `@$"..."`) spans lines,
        // treats `\` as literal, and escapes a quote by doubling it (`""`).
        if matches!(self.lang.tag, "CS" | "FS") {
            let prefix = match (byte, self.peek(1), self.peek(2)) {
                (b'@', b'"', _) => 1,
                (b'$', b'@', b'"') | (b'@', b'$', b'"') => 2,
                _ => 0,
            };
            if prefix > 0 {
                self.pos += prefix + 1;
                let interp = if prefix == 2 && self.lang.tag == "CS" { Interp::PyFormat } else { Interp::None };
                let parts = self.scan_verbatim(interp);
                let mut token = self.token(Kind::Str, start, line, col);
                if !parts.is_empty() {
                    token.interp = Some(Box::new(parts));
                }
                return token;
            }
        }
        // $$""" ... """: C# raw interpolated strings may carry more than one
        // dollar, and only one was consumed before the quote, so the quote was
        // read from the second dollar and the literal never opened.
        if byte == b'$' && self.peek(1) == b'$' {
            let mut ahead = 1;
            while self.peek(ahead) == b'$' {
                ahead += 1;
            }
            if self.lang.quotes.contains(&self.peek(ahead)) {
                self.pos += ahead;
                return self.string(start, line, col, true);
            }
        }
        if matches!(byte, b'$' | b'@') && self.lang.quotes.contains(&self.peek(1)) {
            self.pos += 1;
            return self.string(start, line, col, byte == b'$');
        }
        // OCaml's quoted string, `{|...|}` or `{id|...|id}`, has no escapes.
        if self.lang.tag == "ML" && byte == b'{' {
            let name = self.src[start + 1..].iter().take_while(|b| b.is_ascii_lowercase() || **b == b'_').count();
            if self.src.get(start + 1 + name) == Some(&b'|') {
                let mut close = vec![b'|'];
                close.extend_from_slice(&self.src[start + 1..start + 1 + name]);
                close.push(b'}');
                self.pos += name + 2;
                self.skip_until(&close);
                return self.token(Kind::Str, start, line, col);
            }
        }
        if byte == b'/'
            && self.lang.regex_literals
            && !self.after_value
            && !self.jsx_closing_tag(start)
            && self.try_regex()
        {
            return self.token(Kind::Str, start, line, col);
        }
        if self.lang.heredocs && byte == b'<' && self.peek(1) == b'<' && self.try_heredoc() {
            return self.token(Kind::Str, start, line, col);
        }
        let rest = &self.src[start..];
        // In Elixir, `:=` is not an assignment operator; `:==` / `:===` are
        // operator atoms (not `:=` followed by `=`).
        let width = if self.lang.tag == "EX" && rest.starts_with(b":==") {
            1
        } else if matches!(
            self.lang.tag,
            "JAVA" | "PY" | "C" | "CPP" | "OBJC" | "CS" | "D" | "JS" | "JSX" | "TS" | "TSX" | "DART" | "ZIG"
        ) && rest.starts_with(b"=~")
        {
            // `int q=~p;`, `sum(x, where=~m)`: an `=` and a complement. These
            // languages have no match operator.
            1
        } else if self.lang.tag == "JAVA" && rest.starts_with(b">>>=") {
            4
        } else if OPS3.iter().any(|op| rest.starts_with(op)) {
            3
        } else if OPS2.iter().any(|op| rest.starts_with(op)) {
            2
        } else {
            1
        };
        self.pos += width;
        self.token(Kind::Op, start, line, col)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::langs::by_content;

    fn words(suffix: &str, body: &str) -> Vec<String> {
        let lang = by_content(suffix, body.as_bytes()).unwrap();
        let mut lexer = Lexer::new(body.as_bytes(), lang);
        let mut out = Vec::new();
        loop {
            let token = lexer.next();
            match token.kind {
                Kind::Eof => return out,
                Kind::Ident => out.push(String::from_utf8_lossy(&body.as_bytes()[token.start as usize..token.end as usize]).into_owned()),
                _ => {}
            }
        }
    }

    #[test]
    fn clojure_docstrings_hold_no_identifiers_or_brackets() {
        // A docstring quotes `(f x)` and `[a b]` as prose. If the string ends at
        // the newline those brackets are read as code, the `defn` never closes,
        // and every following form's names land on the definition's line.
        let src = "(defn f\n  \"Prose about (:use clojure.string)\n  and [a b] here\n\"\n  [x]\n  (inc x))\nafter\n";
        assert_eq!(words("clj", src), ["defn", "f", "x", "inc", "x", "after"]);
    }

    #[test]
    fn clojure_char_literals_stay_balanced() {
        // `\"` must not open a string literal, `\;` must not start a comment,
        // and named literals like `\newline` / `\u0041` stay single literals.
        let src = "(do (.append w \\\") (str \\& % \\;) [\\newline \\u0041 \\\\] (after x))\n";
        assert_eq!(words("clj", src), ["do", "append", "w", "str", "after", "x"]);
    }

    #[test]
    fn comments_and_strings_hold_no_identifiers() {
        assert_eq!(words("py", "a # b\n'c'\n\"\"\"d\ne\"\"\"\nf\n"), ["a", "f"]);
        assert_eq!(words("js", "a // b\n/* c */ 'd' e\n"), ["a", "e"]);
        assert_eq!(words("rb", "a\n=begin\nb\n=end\nc\n"), ["a", "c"]);
    }

    #[test]
    fn a_raw_identifier_is_one_name() {
        assert_eq!(
            words("rs", "let afi = Foo { r#type: 1 };\nlet r#fn = 2;\ng(r#type, x);\n"),
            ["let", "afi", "Foo", "r#type", "let", "r#fn", "g", "r#type", "x"]
        );
    }

    #[test]
    fn a_regex_is_not_division() {
        assert_eq!(words("js", "x = /a b/.exec(s)\n"), ["x", "exec", "s"]);
        assert_eq!(words("js", "x = a / b / c\n"), ["x", "a", "b", "c"]);
    }

    #[test]
    fn heredoc_bodies_are_data() {
        assert_eq!(words("rb", "x = <<~SQL\n  eval(y)\nSQL\nz\n"), ["x", "z"]);
    }

    #[test]
    fn a_rust_char_with_a_quote_does_not_open_a_string() {
        assert_eq!(words("rs", "let c = '\"'; let d = 1;\n"), ["let", "c", "let", "d"]);
    }

    #[test]
    fn interpolation_ranges_are_recorded() {
        let body = b"f\"a {x} b\"";
        let lang = by_content("py", body).unwrap();
        let token = Lexer::new(body, lang).next();
        let parts = token.interp.unwrap();
        assert_eq!(&body[parts[0].0 as usize..parts[0].1 as usize], b"x");
    }

    #[test]
    fn raw_interpolated_string_holes_use_the_dollar_count_braces() {
        // $$"""a {{x}} b {y} """: with two dollars a hole opens with two braces,
        // so x is a hole and the single-brace y is literal text.
        let body = b"$$\"\"\"a {{x}} b {y} \"\"\"";
        let lang = by_content("cs", body).unwrap();
        let token = Lexer::new(body, lang).next();
        let parts = token.interp.unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(&body[parts[0].0 as usize..parts[0].1 as usize], b"x");
        // One dollar keeps the single-brace hole.
        let one = b"$\"\"\"a {x} b \"\"\"";
        let lang = by_content("cs", one).unwrap();
        let token = Lexer::new(one, lang).next();
        let parts = token.interp.unwrap();
        assert_eq!(&one[parts[0].0 as usize..parts[0].1 as usize], b"x");
    }

    #[test]
    fn template_interpolation_skips_strings_and_regexes() {
        let body = b"`${b(\"{\")}`; `importScripts(${c});`";
        let lang = by_content("js", body).unwrap();
        let mut lexer = Lexer::new(body, lang);
        let first = lexer.next();
        let parts = first.interp.unwrap();
        assert_eq!(&body[parts[0].0 as usize..parts[0].1 as usize], b"b(\"{\")");
        assert_eq!(lexer.next().kind, Kind::Op);
        let second = lexer.next();
        assert_eq!(second.kind, Kind::Str);
        assert_eq!(&body[second.start as usize..second.end as usize], b"`importScripts(${c});`");

        let regex_body = b"`${s.replace(/\"/g, '')}`";
        let regex_tok = Lexer::new(regex_body, lang).next();
        let regex_parts = regex_tok.interp.unwrap();
        assert_eq!(&regex_body[regex_parts[0].0 as usize..regex_parts[0].1 as usize], b"s.replace(/\"/g, '')");
    }

    #[test]
    fn shell_heredocs_and_hash_parameters_stay_balanced() {
        assert_eq!(
            words(
                "sh",
                "while [[ $# -gt 0 ]]; do\n  x=${path#*/}\n  n=${#arr[@]}\n  cat << EOF\n  inside_space\nEOF\n  cat <<\\EOF\n  inside_backslash\nEOF\n  cat <<'__USAGE__'\n  inside_quoted\n__USAGE__\ndone\nafter\n"
            ),
            ["while", "gt", "do", "x", "path", "n", "cat", "cat", "cat", "done", "after"]
        );
    }

    #[test]
    fn shell_quoted_and_nested_parameter_expansions_stay_balanced() {
        let src_text = "v=\"${VERSION#v}\"\nq=\"$deq${rest%%[\\\\\\'\\\"]*}\"\nz=\"${${ZERO:-${0:#$ZSH_ARGZERO}}:-${(%):-%N}}\"\na=\"∞\"\nt=${target_path/#\\~/$HOME}\nafter\n";
        let body = src_text.as_bytes();
        assert_eq!(words("sh", src_text), ["v", "q", "z", "a", "t", "after"]);
        let lang = by_content("sh", body).unwrap();
        let mut lexer = Lexer::new(body, lang);
        assert_eq!(lexer.next().kind, Kind::Ident); // v
        assert_eq!(lexer.next().kind, Kind::Op);    // =
        let v_str = lexer.next();
        let v_parts = v_str.interp.unwrap();
        assert_eq!(v_parts.len(), 1);
        assert_eq!(&body[v_parts[0].0 as usize..v_parts[0].1 as usize], b"VERSION");
    }

    #[test]
    fn the_words_of_a_shell_default_are_text() {
        let names = |src: &str| -> Vec<String> {
            let mut lexer = Lexer::new(src.as_bytes(), by_content("sh", src.as_bytes()).unwrap());
            let parts = lexer.next().interp.unwrap_or_default();
            parts.iter().map(|part| src[part.0 as usize..part.1 as usize].to_string()).collect()
        };
        assert_eq!(names("\"${1:?Missing argument: PidFile}\""), [""; 0]);
        assert_eq!(names("\"${dir:-no such $name}\""), ["dir", "name"]);
        assert_eq!(names("\"${dir:-$(find it)}\""), ["dir:-$(find it)"]);
        assert_eq!(names("\"${dir:-other}\""), ["dir:-other"]);
    }

    #[test]
    fn shell_command_substitution_inside_quotes_closes_its_own_quotes() {
        // `"$(cmd "an alias's --only")"`: the apostrophe belongs to the
        // substitution's own string. Read as plain text it opened a single
        // quote that ran on to the next apostrophe in the file, and the word
        // after that became a call (`_∞` in nvm.sh).
        let src_text = "v=\"$(norm \"${A#x}\" \"an alias's \\`--only\\`\")\"\ny='_∞'\nafter\n";
        assert_eq!(words("sh", src_text), ["v", "y", "after"]);
        let body = src_text.as_bytes();
        let lang = by_content("sh", body).unwrap();
        let mut lexer = Lexer::new(body, lang);
        lexer.next(); // v
        lexer.next(); // =
        let v_str = lexer.next();
        assert_eq!(v_str.kind, Kind::Str);
        assert_eq!(&body[v_str.start as usize..v_str.end as usize], b"\"$(norm \"${A#x}\" \"an alias's \\`--only\\`\")\"");
    }

    #[test]
    fn go_rune_escape_literals_lex_as_strings() {
        let src_text = "quote := '\\000'\nstart := 0\nconst BOM = '\\uFEFF'\nnextLo := '\\u0000'\nmaxRune := '\\U0010FFFF'\n";
        assert_eq!(words("go", src_text), ["quote", "start", "const", "BOM", "nextLo", "maxRune"]);
        let lang = by_content("go", src_text.as_bytes()).unwrap();
        let mut lexer = Lexer::new(src_text.as_bytes(), lang);
        let strs: Vec<&str> = std::iter::from_fn(|| {
            let tok = lexer.next();
            (tok.kind != Kind::Eof).then_some(tok)
        })
        .filter(|tok| tok.kind == Kind::Str)
        .map(|tok| &src_text[tok.start as usize..tok.end as usize])
        .collect();
        assert_eq!(strs, ["'\\000'", "'\\uFEFF'", "'\\u0000'", "'\\U0010FFFF'"]);
    }

    #[test]
    fn ocaml_comments_nest_and_strings_run_over_lines() {
        assert_eq!(words("ml", "(* a (* b *) c *) d"), ["d"]);
        assert_eq!(words("ml", "f \"one\ntwo\" g"), ["f", "g"]);
        assert_eq!(words("ml", "f {|a \" b|} {id|a |} b|id} g"), ["f", "g"]);
    }

    #[test]
    fn elixir_sigils_charlists_and_char_literals_stay_balanced() {
        let src_text = "@doc ~S\"\"\"\nuse `~p\"/posts/#{post}\"` and \"unmatched\n\"\"\"\n@moduledoc ~S'''\nprose with \"quote\" and 'single'\n'''\na = ~N[2026-12-23 00:00:00]\nb = <<?\", ?\\', ?\\x41>>\nc = ~r/foo \"bar\"/i\nd = 'charlist \"ok\"'\nafter_all\n";
        assert_eq!(words("ex", src_text), ["doc", "moduledoc", "a", "b", "c", "d", "after_all"]);
    }

    #[test]
    fn elixir_operator_atoms_do_not_split_equals() {
        let src_text = "defexception context: :==, strict: :===\n";
        let lang = by_content("ex", src_text.as_bytes()).unwrap();
        let mut lexer = Lexer::new(src_text.as_bytes(), lang);
        let ops: Vec<&str> = std::iter::from_fn(|| {
            let tok = lexer.next();
            (tok.kind != Kind::Eof).then_some(tok)
        })
        .filter(|tok| tok.kind == Kind::Op)
        .map(|tok| &src_text[tok.start as usize..tok.end as usize])
        .collect();
        assert_eq!(ops, [":", ":", "==", ",", ":", ":", "==="]);
    }

    #[test]
    fn dart_raw_strings_and_dollar_identifiers() {
        let src_text = "const a = r'\\';\nconst b = r\"$nativeTag\";\nconst c = _$add_event;\nconst d = \"$host$uri\";\n";
        assert_eq!(words("dart", src_text), ["const", "a", "const", "b", "const", "c", "_$add_event", "const", "d"]);
        let lang = by_content("dart", src_text.as_bytes()).unwrap();
        let mut lexer = Lexer::new(src_text.as_bytes(), lang);
        let mut interp_spans = Vec::new();
        loop {
            let tok = lexer.next();
            if tok.kind == Kind::Eof {
                break;
            }
            if tok.kind == Kind::Str {
                if let Some(parts) = tok.interp {
                    for &(s, e) in parts.iter() {
                        interp_spans.push(&src_text[s as usize..e as usize]);
                    }
                }
            }
        }
        assert_eq!(interp_spans, ["host", "uri"]);
    }

    #[test]
    fn sql_single_quoted_strings_span_lines_and_double_quotes() {
        let src_text = "SELECT /* outer /* don't */ still */ f('line1 ''still''\nline2 fake_call(x)'), 'slash\\', E'esc\\'more', after_ok;\n";
        assert_eq!(words("sql", src_text), ["SELECT", "f", "E", "after_ok"]);
    }

    #[test]
    fn zig_multiline_strings_lex_as_strings() {
        let src_text = "const s =\n    \\\\fn fake(x: u8) noreturn {}\n    \\\\mov %sp, %fp\n;\nconst after_ok = 1;\n";
        assert_eq!(words("zig", src_text), ["const", "s", "const", "after_ok"]);
    }

    #[test]
    fn pascal_single_quoted_strings_treat_backslash_literally() {
        let src_text = "if c in ['\\', ':'] then s := 'it''s\\' + after_ok;\n";
        assert_eq!(words("pas", src_text), ["if", "c", "in", "then", "s", "after_ok"]);
    }

    #[test]
    fn tcl_pure_digit_dollar_is_num_while_alnum_stays_ident() {
        let src_text = "set x {$1$}\nputs $4 $2dhampm\n";
        assert_eq!(words("tcl", src_text), ["set", "x", "puts", "2dhampm"]);
    }

    #[test]
    fn scala_plain_string_does_not_interpolate_dollar() {
        let lang = crate::langs::by_content("scala", b"").unwrap();
        let find_str = |src: &[u8]| {
            let mut lx = Lexer::new(src, lang);
            loop {
                let t = lx.next();
                if t.kind == Kind::Str {
                    return t;
                }
                assert!(t.kind != Kind::Eof, "no string token found");
            }
        };
        let plain_str = find_str(b"val s = \"$_setter_$\"\n");
        assert!(plain_str.interp.is_none(), "plain Scala string must not interpolate $: {:?}", plain_str.interp);

        let raw_str = find_str(b"val r = raw\"$name\"\n");
        assert!(raw_str.interp.is_none(), "raw Scala string must not interpolate $: {:?}", raw_str.interp);

        let interp_str = find_str(b"val t = s\"$name ${f(x)}\"\n");
        assert_eq!(interp_str.interp.as_ref().map(|p| p.len()), Some(2), "s-string must keep both interpolations: {:?}", interp_str.interp);
    }

    #[test]
    fn fsharp_verbatim_and_triple_quoted_strings_do_not_leak_code() {
        let src_text = "let a = @\"line1 \"\"quoted\"\"\nfakeCall(x) don't leak\"\nlet b = \"\"\"has \"quote\" and \\ and\nfake2(y)\"\"\"\nlet c = $\"\"\"/doc[contains(@name, \":{xmlName}\")]\"\"\"\nlet after_ok = 1\n";
        assert_eq!(words("fs", src_text), ["let", "a", "let", "b", "let", "c", "let", "after_ok"]);
    }
}
