//! Turns the tokens of one expression into its flow form. The form records how
//! values combine, not what they mean: a reader decides what is dangerous.
//!
//!     0                    a constant
//!     ["n","a.b"]          a name or attribute path
//!     ["m",[e,...]]        values combined (operator, format string, mapping)
//!     ["t",[e,...]]        a tuple or list, element by element
//!     ["c",id,recv,[arg]]  a call; `id` indexes the symbol's call table
//!     ["k","name",e]       a keyword argument, only inside a call's arguments

use crate::facts::Call;
use crate::json::push_string;
use crate::langs::Language;
use crate::lexer::{Kind, Lexer, Token};

/// Words that say something about a value without being one.
/// Keywords the lexer skips in the JavaScript family. `NOISE` below is the
/// cross-language list, and most of its entries (`lambda`, `is`, `and`, `my`,
/// `pub`) are ordinary identifiers in JavaScript: dropping them lost names the
/// source really read.
const JS_NOISE: [&str; 28] = [
    "await", "yield", "new", "typeof", "delete", "void", "throw", "async", "in", "of", "if", "else", "for", "do",
    "instanceof", "return", "let", "var", "const", "function", "class", "switch", "case", "try", "catch", "finally",
    "while", "as",
];
const PY_NOISE: [&str; 18] = [
    "await", "yield", "not", "raise", "async", "lambda", "in", "is", "and", "or", "if", "else", "for", "as", "return",
    "from", "assert", "del",
];
const NOISE: [&str; 38] = [
    "await", "yield", "new", "not", "typeof", "delete", "void", "throw", "raise", "async", "lambda", "in", "is", "and",
    "or", "if", "else", "for", "of", "as", "then", "do", "instanceof", "sizeof", "return", "my", "local", "let", "var",
    "const", "final", "mut", "ref", "unsafe", "defer", "go", "our", "pub",
];
/// Words the Rust reader must skip. `NOISE` above is a mix of JavaScript,
/// Python and Perl operators, and only a handful of them are Rust keywords;
/// skipping the rest lost real names (`self.line(lambda)` read as a call with
/// the constant 0, because `lambda` was treated as Python's lambda keyword).
const RS_NOISE: [&str; 20] = [
    "await", "yield", "async", "in", "as", "if", "else", "for", "while", "loop", "return", "let", "const", "mut",
    "ref", "unsafe", "pub", "move", "try", "use",
];
const GO_NOISE: [&str; 14] = [
    "if", "else", "for", "return", "var", "const", "type", "defer", "go", "chan", "select", "switch", "case", "default",
];
/// Zig keywords that shape expressions without naming a value or callee.
/// `orelse` and `catch` before `(` (`x orelse (try f())`) are operators, not
/// calls; meanwhile words in `NOISE` like `in`, `as`, `is`, `new`, `let`, `my`,
/// `local`, `our`, `ref`, `mut`, `go`, `do` are ordinary Zig identifiers or
/// `@builtin` names.
const ZIG_NOISE: [&str; 22] = [
    "if", "else", "for", "while", "switch", "return", "var", "const", "pub", "defer", "errdefer", "try", "catch",
    "orelse", "and", "or", "comptime", "inline", "noinline", "nosuspend", "extern", "export",
];
/// OCaml's reserved words. None is ever a callee or an argument, while the
/// words [`NOISE`] lists for other languages (`raise`, `ref`, `not`, `go`) are
/// ordinary OCaml functions: `split l in (a, b)` filed a call to `in`, and
/// `raise Not_found` filed nothing for `raise`.
pub(crate) const ML_NOISE: [&str; 54] = [
    "and", "as", "assert", "begin", "class", "constraint", "do", "done", "downto", "else", "end", "exception",
    "external", "for", "fun", "function", "functor", "if", "in", "include", "inherit", "initializer", "lazy", "let",
    "match", "method", "module", "mutable", "new", "nonrec", "object", "of", "open", "or", "private", "rec", "sig",
    "struct", "then", "to", "try", "type", "val", "virtual", "when", "while", "with", "mod", "land", "lor",
    "lxor", "lsl", "lsr", "asr",
];
const NAMED_ARGS_WITH_COLON: [&str; 3] = ["SWIFT", "DART", "EX"];
/// Kotlin's own keywords, which name no value. [`NOISE`] mixes in words of
/// other languages that are ordinary names here: skipping them lost the callee
/// of `yield(x)`, `async { … }` and `text.let { … }`. A keyword with a
/// parenthesised header (`when (x) { … }`) is not a call either, and `val`
/// binds the subject in `when (val x = …)`.
const KT_NOISE: [&str; 15] = [
    "when", "try", "finally", "val", "var", "if", "else", "for", "while", "do", "in", "is", "as", "return", "throw",
];
/// Words that describe a C declaration instead of naming a value. `const` and
/// `void` are already in [`NOISE`]; the rest are the storage classes and
/// type specifiers the one-pass reader emitted as names, so `static int h(int
/// x);` carried `n:static` and `extern hidden void g(int);` carried `n:extern`
/// where the CST writes the type and the declared name alone.
pub(crate) const C_SPECIFIERS: [&str; 20] = [
    "static", "extern", "register", "inline", "auto", "typedef", "_Noreturn", "thread_local", "_Thread_local",
    "__inline", "__inline__", "volatile", "restrict", "__restrict", "__restrict__", "signed", "unsigned", "short",
    "long", "struct",
];
/// The C words a declaration specifier can precede. A word in front of one of
/// these is an annotation macro (`LUAI_FUNC const TValue *f(..)`,
/// `hidden size_t f(..)`), not a value: no expression writes a name and then a
/// type, and every one of them was a name the source never read.
const C_TYPE_WORDS: [&str; 15] = [
    "void", "char", "short", "int", "long", "float", "double", "signed", "unsigned", "_Bool", "_Complex", "const",
    "volatile", "restrict", "struct",
];

/// Whether a word opens a C declaration: a storage class or a type
/// specifier. `int __cxa_atexit(void (*)(void *), void *);` and `static double
/// pzero(double), qzero(double);` open with one, and the one-pass reader wrote
/// the declarator as a call.
pub(crate) fn c_declaration_word(word: &str) -> bool {
    C_SPECIFIERS.contains(&word) || C_TYPE_WORDS.contains(&word) || matches!(word, "enum" | "union" | "_Atomic")
}

/// Function-level sampling profiler. `perf` is unusable on this machine
/// (`kernel.perf_event_paranoid=4`, `ptrace_scope=1`) and valgrind is not
/// installed, so the binary samples itself: `RG_SAMPLE=1` starts a thread that
/// every 200 µs reads the tag the code last set and rewrites a table of counts
/// to `$RG_SAMPLE` (or `/tmp/opencode/rg-profile.txt` when it is just `1`).
///
/// The tag is restored when the function returns — without that, every sample
/// after a nested call was credited to the child, and the parent (the statement
/// preamble) looked five times cheaper than it is.
///
/// The whole cost when the profiler is off is one relaxed load per call site.
pub mod prof {
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};

    const UNKNOWN: u8 = 2;
    static SAMPLING: AtomicU8 = AtomicU8::new(UNKNOWN);
    static PROBE: AtomicU8 = AtomicU8::new(0);
    static SAMPLES: [AtomicU64; 32] = [const { AtomicU64::new(0) }; 32];
    const NAMES: [&str; 13] = [
        "idle", "next_token", "end_statement", "values", "mix", "chain", "argument", "list", "ident", "event",
        "with_emit", "lexeme", "parse",
    ];

    /// Whether to sample. The first call resolves `RG_SAMPLE` and starts the
    /// thread; after that it is one relaxed load, so an off profiler costs a
    /// branch and the parse is the tree's own (measured, not assumed).
    #[inline]
    pub fn on() -> bool {
        match SAMPLING.load(Ordering::Relaxed) {
            UNKNOWN => {
                let value = std::env::var_os("RG_SAMPLE");
                let sampling = value.is_some();
                if sampling {
                    let path = value
                        .and_then(|text| text.into_string().ok())
                        .filter(|text| text.contains('/'))
                        .unwrap_or_else(|| "/tmp/opencode/rg-profile.txt".to_string());
                    std::thread::spawn(move || sample(path));
                }
                SAMPLING.store(sampling as u8, Ordering::Relaxed);
                sampling
            }
            other => other == 1,
        }
    }

    /// The tag to restore on drop: the caller's.
    pub struct Probe(u8);

    impl Probe {
        #[inline]
        pub fn enter(id: u8) -> Self {
            Probe(PROBE.swap(id, Ordering::Relaxed))
        }
    }

    impl Drop for Probe {
        #[inline]
        fn drop(&mut self) {
            PROBE.store(self.0, Ordering::Relaxed);
        }
    }

    fn sample(path: String) {
        let mut at = 0u32;
        loop {
            std::thread::sleep(std::time::Duration::from_micros(200));
            SAMPLES[PROBE.load(Ordering::Relaxed) as usize & 31].fetch_add(1, Ordering::Relaxed);
            at += 1;
            if at % 500 == 0 {
                write_table(&path);
            }
        }
    }

    fn write_table(path: &str) {
        use std::fmt::Write as _;
        let mut total = 0u64;
        let mut rows: Vec<(u64, usize)> = Vec::new();
        for (id, count) in SAMPLES.iter().enumerate() {
            let n = count.load(Ordering::Relaxed);
            total += n;
            rows.push((n, id));
        }
        rows.sort_by(|a, b| b.0.cmp(&a.0));
        let mut out = String::new();
        let _ = writeln!(out, "samples {total}");
        for (n, id) in rows {
            if n == 0 {
                continue;
            }
            let name = NAMES.get(id).copied().unwrap_or("?");
            let _ = writeln!(out, "{name}\t{n}\t{:.1}%", 100.0 * n as f64 / total.max(1) as f64);
        }
        let tmp = format!("{path}.tmp");
        if std::fs::write(&tmp, out).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

pub fn lexeme(src: &[u8], token: &Token, lang: &Language) -> String {
    let _probe = prof::on().then(|| prof::Probe::enter(11));
    let text = String::from_utf8_lossy(&src[token.start as usize..token.end as usize]);
    if lang.tag == "CS" {
        text.strip_prefix('@').unwrap_or(&text).to_string()
    } else if lang.case_insensitive {
        text.to_ascii_lowercase()
    } else if lang.tag == "CPP" && text.starts_with("operator") {
        // `operator ()` is one name, however its parts are spaced.
        text.split_whitespace().collect()
    } else {
        text.into_owned()
    }
}

/// The class a call constructs, going by the convention that classes are capitalised.
fn capitalised(path: &str) -> Option<String> {
    let last = path.rsplit('.').next()?;
    (last.starts_with(|ch: char| ch.is_uppercase()) && !last.contains('(')).then(|| path.to_string())
}

const MAX_EMIT_DEPTH: u32 = 512;

pub struct Emit<'a> {
    pub src: &'a [u8],
    pub lang: &'static Language,
    pub toks: &'a [Token],
    pub pos: usize,
    pub calls: &'a mut Vec<Call>,
    /// The name this function's receiver goes by, besides `self` and `this`.
    pub receiver: &'a str,
    /// The statement is a declaration with no block after it (see
    /// `Parser::bodyless`), so a generic method's name is a call.
    pub bodyless: bool,
    /// The fields of a Go `struct{ … }` type are being read.
    pub fields: bool,
    /// Recursion depth guard for deeply nested expressions / bareword chains.
    pub depth: u32,
}

impl Emit<'_> {
    fn tok(&self, offset: usize) -> Option<&Token> {
        self.toks.get(self.pos + offset)
    }

    fn is_op(&self, offset: usize, op: &[u8]) -> bool {
        self.tok(offset).is_some_and(|token| {
            token.kind == Kind::Op && &self.src[token.start as usize..token.end as usize] == op
        })
    }

    fn is_arrow(&self, offset: usize) -> bool {
        self.tok(offset).is_some_and(|token| {
            token.kind == Kind::Op && &self.src[token.start as usize..token.end as usize] == b"=>"
        })
    }

    /// `async (x) => …`: the parenthesised list is an arrow's parameter list,
    /// and `async` there names nothing. `async(callback)` is a plain call and is
    /// settled by the caller, not by the word alone. `open_at` is the offset of
    /// the `(` from the word under the cursor.
    fn async_arrow_head(&self, open_at: usize) -> bool {
        if !self.is_op(open_at, b"(") {
            return false;
        }
        let Some(after) = self.skip_balanced(self.pos + open_at, b"(", b")") else { return false };
        let Some(token) = self.toks.get(after) else { return false };
        token.kind == Kind::Op && &self.src[token.start as usize..token.end as usize] == b"=>"
    }

    /// Whether the `async` under the cursor is an ordinary name. It is a
    /// modifier only in front of what it modifies: a word (`async function`,
    /// `async x => …`, `async get() {}`), a generator star, a computed key, or
    /// an arrow's parameter list. Anywhere else it is a variable the source
    /// reads: `validate(defs.async, node, "async", async)` passes it, and
    /// `async.name.replace(…)` calls through it. Read as noise, the argument
    /// became the constant 0 and the chain lost its receiver.
    fn async_is_a_name(&self) -> bool {
        if self.op_byte(1) == b'(' {
            return !self.async_arrow_head(1);
        }
        if self.op_byte(1) == b'<' {
            if let Some(after) = self.skip_balanced(self.pos + 1, b"<", b">") {
                return !self.async_arrow_head(after - self.pos);
            }
        }
        let modified = self.word(1).is_some_and(|next| !matches!(next.as_str(), "in" | "instanceof" | "as" | "satisfies"));
        !(modified || matches!(self.op_byte(1), b'*' | b'['))
    }

    /// Whether the `as` at the cursor is a name rather than TypeScript's cast.
    /// The cast only ever follows a value (`x as T`, `f() as T`); in operand
    /// position — after `(`, `,`, `===`, `return` — or with a member access,
    /// separator or closer behind it, `as` is a variable: react-dom's
    /// `preload(href, as, options)` and oauth's `const as = …` both pass it.
    fn as_is_a_name(&self) -> bool {
        if matches!(self.op_byte(1), b'.' | b',' | b')' | b']' | b'}' | b';') || self.is_op(1, b"?.") || self.tok(1).is_none() {
            return true;
        }
        let Some(before) = self.pos.checked_sub(1).and_then(|at| self.toks.get(at)) else { return true };
        match before.kind {
            Kind::Num | Kind::Str | Kind::Lambda => false,
            Kind::Ident => JS_NOISE.contains(&lexeme(self.src, before, self.lang).as_str()),
            // `x! as T` casts a non-null value; `* as ns` names a namespace.
            Kind::Op => !matches!(&self.src[before.start as usize..before.end as usize], b")" | b"]" | b"}" | b"!" | b"*"),
            _ => true,
        }
    }

    fn op_byte(&self, offset: usize) -> u8 {
        match self.tok(offset) {
            Some(token) if token.kind == Kind::Op && token.end - token.start == 1 => self.src[token.start as usize],
            _ => 0,
        }
    }

    fn word(&self, offset: usize) -> Option<String> {
        self.tok(offset).filter(|token| token.kind == Kind::Ident).map(|token| lexeme(self.src, token, self.lang))
    }

    fn new_call(&mut self, path: String, line: u32) -> usize {
        self.calls.push(Call { path, line });
        self.calls.len() - 1
    }

    /// Comma-separated values up to `close` (0: the end of the tokens).
    pub fn list(&mut self, out: &mut String, close: u8, in_call: bool) -> usize {
        let _probe = prof::on().then(|| prof::Probe::enter(7));
        let mut count = 0;
        loop {
            let before = self.pos;
            let mark = out.len();
            if count > 0 {
                out.push(',');
            }
            let body = out.len();
            if in_call {
                self.argument(out, close);
            } else {
                self.mix(out, close);
            }
            let comma = self.op_byte(0) == b',';
            if self.pos == before && !comma {
                out.truncate(mark);
                break;
            }
            // An element that wrote nothing at all (a `..` in a macro, a
            // punctuation run) must not keep its separator: `[a,]` is not JSON.
            let body_text = &out[body..];
            let empty = body_text.is_empty() || (body_text == "0" && self.pos == before);
            if empty {
                out.truncate(mark);
            } else {
                count += 1;
            }
            if comma {
                self.pos += 1;
                continue;
            }
            break;
        }
        if close != 0 && self.op_byte(0) == close {
            self.pos += 1;
        }
        count
    }

    /// `set(v) { … }` starting at `at`: the index just past the body when the
    /// tokens spell a method definition, and nothing otherwise. One extra word
    /// is allowed in front (`get name() {…}`, `async run() {…}`), because the
    /// accessor word is part of the same definition.
    fn method_end(&self, at: usize) -> Option<usize> {
        let op_at = |index: usize, op: &[u8]| {
            self.toks.get(index).is_some_and(|token| {
                token.kind == Kind::Op && &self.src[token.start as usize..token.end as usize] == op
            })
        };
        // A method is an object entry, so it follows the opening brace or a
        // comma. Without this, `if num_truthy(h) {` in a Rust block read as a
        // method and the block's statements vanished from the value.
        let previous = at.checked_sub(1)?;
        if !op_at(previous, b"{") && !op_at(previous, b",") {
            return None;
        }
        let mut open = at + 1;
        if self
            .toks
            .get(open)
            .is_some_and(|token| matches!(token.kind, Kind::Ident | Kind::Str | Kind::Num))
        {
            open += 1;
        }
        if matches!(self.lang.tag, "TS" | "TSX") && op_at(open, b"<") {
            open = self.skip_balanced(open, b"<", b">")?;
        }
        if !op_at(open, b"(") {
            return None;
        }
        let mut index = self.skip_balanced(open, b"(", b")")?;
        if matches!(self.lang.tag, "TS" | "TSX") && op_at(index, b":") {
            index = self.skip_return_type(index + 1)?;
        }
        if !op_at(index, b"{") {
            return None;
        }
        self.skip_balanced(index, b"{", b"}")
    }

    fn skip_balanced(&self, start: usize, open: &[u8], close: &[u8]) -> Option<usize> {
        let mut depth = 0usize;
        let mut index = start;
        loop {
            let token = self.toks.get(index)?;
            if token.kind == Kind::Op {
                let raw = &self.src[token.start as usize..token.end as usize];
                if raw == open {
                    depth += 1;
                } else if raw == close {
                    depth -= 1;
                    if depth == 0 {
                        return Some(index + 1);
                    }
                } else if close == b">" && matches!(raw, b">>" | b">>>") {
                    depth = depth.saturating_sub(raw.len());
                    if depth == 0 {
                        return Some(index + 1);
                    }
                }
            }
            index += 1;
        }
    }

    fn skip_return_type(&self, mut index: usize) -> Option<usize> {
        let mut depth = 0usize;
        let mut body = None;
        loop {
            let Some(token) = self.toks.get(index) else {
                return body;
            };
            if token.kind == Kind::Op {
                let raw = &self.src[token.start as usize..token.end as usize];
                match raw {
                    b"(" | b"[" | b"<" => depth += 1,
                    b")" | b"]" | b">" => {
                        if depth == 0 {
                            return body;
                        }
                        depth -= 1;
                    }
                    b">>" | b">>>" => {
                        if depth == 0 {
                            return body;
                        }
                        depth = depth.saturating_sub(raw.len());
                    }
                    b"{" if depth == 0 => {
                        body = Some(index);
                        // A braced return type (`: { x: number } | null { … }`) is
                        // followed by type continuations and the method body `{`; a
                        // method body is followed by `,` or `}`.
                        let Some(after) = self.skip_balanced(index, b"{", b"}") else {
                            return body;
                        };
                        let continues = self.toks.get(after).is_some_and(|next| {
                            let next_raw = &self.src[next.start as usize..next.end as usize];
                            (next.kind == Kind::Op
                                && matches!(next_raw, b"{" | b"|" | b"&" | b"[" | b"?" | b":"))
                                || (next.kind == Kind::Ident && next_raw == b"extends")
                        });
                        if !continues {
                            return body;
                        }
                        index = after;
                        continue;
                    }
                    b"{" => depth += 1,
                    b"}" if depth > 0 => depth -= 1,
                    b"," | b";" | b"=" | b"}" if depth == 0 => return body,
                    _ => {}
                }
            }
            index += 1;
        }
    }

    /// If `index` (right after `:`) starts a TypeScript arrow return type
    /// (`(params): ReturnType => ...`), return the token index of `=>`.
    fn ts_arrow_after_return_type(&self, mut index: usize) -> Option<usize> {
        let mut depth = 0usize;
        while let Some(token) = self.toks.get(index) {
            if token.kind == Kind::Op {
                let raw = &self.src[token.start as usize..token.end as usize];
                match raw {
                    b"(" | b"[" | b"{" | b"<" => depth += 1,
                    b")" | b"]" | b"}" | b">" => {
                        if depth == 0 {
                            return None;
                        }
                        depth -= 1;
                    }
                    b">>" | b">>>" => {
                        if depth == 0 {
                            return None;
                        }
                        depth = depth.saturating_sub(raw.len());
                    }
                    b"=>" if depth == 0 => return Some(index),
                    b"," | b";" | b"=" | b"&&" | b"||" | b"??" | b"==" | b"===" | b"!="
                    | b"!==" | b"<=" | b">=" | b"+=" | b"-=" | b"*=" | b"/=" | b"%="
                        if depth == 0 =>
                    {
                        return None;
                    }
                    _ => {}
                }
            }
            index += 1;
        }
        None
    }

    /// Whether the argument list the cursor is in belongs to a C# attribute:
    /// `[Name(…)]` or one item of `[A, Name(…)]`. C# writes `name: value` there as a
    /// keyword argument (`k(...)`), and an attribute's `[NotNullWhen(returnValue: true)]`
    /// read `returnValue` as a variable. The same shape in an ordinary call is written
    /// as a merge by the CST, so the rule stays off outside attributes.
    fn csharp_attribute_args(&self) -> bool {
        let mut depth = 0usize;
        let mut open = None;
        for at in (0..self.pos).rev() {
            match self.op_byte_at(at) {
                b')' => depth += 1,
                b'(' if depth == 0 => {
                    open = Some(at);
                    break;
                }
                b'(' => depth -= 1,
                b';' | b'{' | b'}' if depth == 0 => return false,
                _ => {}
            }
        }
        let Some(open) = open else { return false };
        let mut depth = 0usize;
        let mut start = None;
        for at in (0..open).rev() {
            match self.op_byte_at(at) {
                b')' => depth += 1,
                b'(' if depth == 0 => return false,
                b'(' => depth -= 1,
                b'[' if depth == 0 => {
                    start = Some(at);
                    break;
                }
                b',' if depth == 0 => {}
                b']' | b'{' | b'}' | b';' if depth == 0 => return false,
                _ => {}
            }
        }
        let Some(start) = start else { return false };
        // `x = [Mocks(uniqueID: 0)]` is a collection expression, and so is `return [...]`:
        // an attribute list follows no `=`, `=>` or `return`.
        if start > 0 && (self.op_byte_at(start - 1) == b'=' || self.toks[start - 1].kind == Kind::Ident && self.raw_is(&self.toks[start - 1], b"return")) {
            return false;
        }
        // An attribute's `]` is followed by the declaration it decorates; a collection
        // expression is followed by `,`, `)`, `;` or `]`.
        let mut depth = 0usize;
        for at in start..self.toks.len() {
            match self.op_byte_at(at) {
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        let next = self.toks[at + 1..].iter().find(|token| token.kind != Kind::Newline);
                        return next.is_some_and(|token| token.kind == Kind::Ident);
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn argument(&mut self, out: &mut String, close: u8) {
        let _probe = prof::on().then(|| prof::Probe::enter(6));
        if let Some(name) = self.word(0) {
            let colon = self.op_byte(1) == b':'
                && (NAMED_ARGS_WITH_COLON.contains(&self.lang.tag)
                    || (self.lang.tag == "CS" && self.csharp_attribute_args()))
                && (self.lang.tag != "EX"
                    || self.tok(0).zip(self.tok(1)).is_some_and(|(k, c)| k.end == c.start));
            // `isNaN(it = +it)` in JS/TS, `AddLayer(rv = new A(), z)` in C#,
            // `g(x = 1)` / `cfg!(all(feature = "deep"))` in Rust, and
            // `QueueCommand(Obj, State = dsPause)` in Pascal: `=` in an
            // argument is an assignment, equality comparison, or macro
            // key-value token, not a keyword argument — the CST writes a merge,
            // never `k(...)`.
            let assigned = self.op_byte(1) == b'='
                && !matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX" | "RS" | "CS" | "PAS");
            if assigned || colon {
                self.pos += 2;
                out.push_str("[\"k\",");
                push_string(out, &name);
                out.push(',');
                let value = out.len();
                self.mix(out, close);
                if out.len() == value {
                    out.push('0');
                }
                out.push(']');
                return;
            }
        }
        self.mix(out, close);
    }

    /// Everything up to a comma or closer, combined.
    pub fn mix(&mut self, out: &mut String, close: u8) {
        if self.depth >= MAX_EMIT_DEPTH {
            while self.pos < self.toks.len() {
                let b = self.op_byte(0);
                if b == b',' || (close != 0 && b == close) {
                    break;
                }
                self.pos += 1;
            }
            out.push('0');
            return;
        }
        self.depth += 1;
        self.mix_inner(out, close);
        self.depth -= 1;
    }

    fn mix_inner(&mut self, out: &mut String, close: u8) {
        let _probe = prof::on().then(|| prof::Probe::enter(4));
        let start = out.len();
        // Calls written by the pattern: in Rust `Pat => value` drops everything
        // before the arrow, so a call the pattern spelled — `Some(q @ ..)` in
        // `Some(q @ (A | B)) => true` — has to leave the call table with its
        // text. The text was truncated and the record kept a call no CST writes.
        let calls_at_start = self.calls.len();
        let mut count = 0;
        // Where the first value of this item ends. An object property whose
        // value is an arrow keeps its key: `{ identify: v => … }` is one pair,
        // and the arrow rule below must truncate to the end of the key, not to
        // the start of the item (55 js losses: yaml tags, config tables).
        let mut first_end = 0usize;
        // The word that opened the first item. `delete: (r) => …` opens with a
        // keyword, so ident() never runs for the key and the first value came
        // from the arrow's parameter list: that is not a key/value pair.
        let mut first_word: Option<String> = None;
        // Where the item just written began. A conditional lifts its condition
        // out of the list, and the condition's own text holds commas, so the
        // boundary has to be remembered rather than searched for.
        let mut item_start = start;
        // Where the pattern ends. In `Pat if guard => value` the guard is a
        // value and its calls are real, so the arrow drops only the calls the
        // pattern wrote — those before the guard's `if`.
        let mut calls_after_pattern = calls_at_start;
        let mut guard_seen = false;
        let mut in_let = false;
        // `T { a, .. }`: the rest pattern names no value, and the CST writes
        // none. The generic empty-item rule at the end of this function pushes
        // a constant `0` for an item that produced nothing, which is right for
        // an absent operand and wrong for a rest — that `0` was the whole of
        // `assert_matches!(r, ActivityTask { variant: Some(x), .. })`.
        let mut rest_only = false;
        // A value reader that returns without moving the cursor is a hang, not a
        // wrong value: the caller's loop reads the same token forever. The ObjC
        // message reader did exactly that on a bare `[`, and one hostile-input
        // test sat on it until the suite was killed. This guard makes the loop
        // structurally unable to spin: after four attempts at the same token,
        // the token is consumed.
        let mut stalled = 0u32;
        let mut last_pos = usize::MAX;
        while let Some(token) = self.tok(0) {
            if self.pos == last_pos {
                stalled += 1;
                if stalled > 4 {
                    self.pos += 1;
                    stalled = 0;
                    continue;
                }
            } else {
                stalled = 0;
                last_pos = self.pos;
            }
            let kind = token.kind;
            if self.lang.tag == "RS" && kind == Kind::Ident && self.word(0).as_deref() == Some("if") {
                calls_after_pattern = self.calls.len();
                guard_seen = true;
            }
            if self.lang.tag == "RS" && kind == Kind::Ident && self.word(0).as_deref() == Some("let") {
                in_let = true;
            }
            // Inside a Kotlin `{ ... }` lambda body, `val x = rhs` / `var x = rhs`
            // and `prop = rhs` are declarations/assignments whose LHS names are
            // not part of the lambda's value; only the RHS expression is.
            if self.lang.tag == "KT" && close == b'}' && kind == Kind::Ident {
                if matches!(self.word(0).as_deref(), Some("val" | "var")) {
                    let mut at = 1usize;
                    let mut depth = 0i32;
                    let mut eq_at = None;
                    while let Some(next) = self.tok(at) {
                        if next.kind == Kind::Op {
                            if depth == 0 && self.raw_is(next, b"=") {
                                eq_at = Some(at);
                                break;
                            }
                            if depth == 0 && (self.raw_is(next, b";") || self.raw_is(next, b"}")) {
                                break;
                            }
                            match &self.src[next.start as usize..next.end as usize] {
                                b">>" if depth > 0 => depth = (depth - 2).max(0),
                                b"(" | b"[" | b"<" | b"{" => depth += 1,
                                b")" | b"]" | b">" | b"}" if depth > 0 => depth -= 1,
                                _ => {}
                            }
                        } else if depth == 0 && next.kind == Kind::Ident && self.raw_is(next, b"by") {
                            eq_at = Some(at);
                            break;
                        }
                        at += 1;
                    }
                    if let Some(at) = eq_at {
                        self.pos += at + 1;
                        continue;
                    }
                } else {
                    let mut at = 1usize;
                    while self.op_byte(at) == b'.' && self.tok(at + 1).is_some_and(|word| word.kind == Kind::Ident) {
                        at += 2;
                    }
                    if self.op_byte(at) == b'[' {
                        at = self.skip_balanced(self.pos + at, b"[", b"]").map_or(at, |after| after - self.pos);
                    }
                    if [&b"="[..], b"+=", b"-=", b"*=", b"/=", b"%="].iter().any(|op| self.is_op(at, op)) {
                        self.pos += at + 1;
                        continue;
                    }
                    // `infix fun Dep.on(o: Dep) { … }`: what is in front of a
                    // local function describes it.
                    if matches!(self.word(0).as_deref(), Some("infix" | "inline" | "suspend" | "tailrec" | "operator"))
                        && self.word(1).as_deref() == Some("fun")
                    {
                        self.pos += 1;
                        continue;
                    }
                }
            }
            // `pub(crate) meter: u64` — a visibility restriction is not a value:
            // the CST writes the field's name and type only, and `crate` in the
            // value lost every pub(crate) field line.
            if self.lang.tag == "RS" && kind == Kind::Ident && self.word(0).as_deref() == Some("pub") && self.op_byte(1) == b'(' {
                let mut at = 2;
                while let Some(next) = self.tok(at) {
                    if self.raw_is(next, b")") {
                        break;
                    }
                    at += 1;
                }
                self.pos += at + 1;
                continue;
            }
            // `|&id| self.nodes[id as usize].start`: a closure's parameter list
            // is not a value. Read as a bit-or, the parameter merged with the
            // body and the CST, which writes the body alone, lost the line
            // (50 corpus files).
            if self.lang.tag == "RS"
                && self.op_byte(0) == b'|'
                && self.op_byte(1) == b'&'
                && out.len() == start
            {
                let opening = self.toks[self.pos].line;
                let mut at = 1;
                let mut close_bar = None;
                while let Some(next) = self.tok(at) {
                    // A parameter list sits on one line: `a | b` with another
                    // `|` further down the block is a bit-or, not a closure.
                    if next.line != opening {
                        break;
                    }
                    if self.raw_is(next, b"|") {
                        close_bar = Some(at);
                        break;
                    }
                    let shape_ok = matches!(next.kind, Kind::Ident)
                        || ["&", ",", ":", "<", ">", "'", "(", ")", "[", "]"].iter().any(|op| self.raw_is(next, op.as_bytes()));
                    if !shape_ok {
                        break;
                    }
                    at += 1;
                }
                if let Some(close_bar) = close_bar {
                    self.pos += close_bar + 1;
                    continue;
                }
            }
            // `"abc" "def"`: Python and friends concatenate adjacent string
            // literals into one value. Counting two constants against the CST's
            // one node is a difference in how the text is spelled, not a fact.
            if kind == Kind::Str && self.pos > 0 && self.toks[self.pos - 1].kind == Kind::Str {
                self.pos += 1;
                // `'a, ' 'b {}'.format(x)`: the two literals are one value and
                // the dot binds to it, so the call is the value, not a second
                // item beside the literal. Only this shape reaches here — a
                // general dot continuation also swallowed JS index chains and
                // wrote a call with an empty receiver.
                // The literal is the item written last: `a + "b" "c".join(x)`.
                if count > 0 && self.op_byte(0) == b'.' && self.word(1).is_some() {
                    let value = out.split_off(item_start);
                    let line = self.toks[self.pos].line;
                    self.chain(out, value, String::new(), line);
                }
                continue;
            }
            // `key -> key.length()`, `() -> { use(); }`: a Java lambda's value
            // is its parameter list and its body, as the CST writes it
            // (`m:[params, body]`, `0` for an empty parameter list).
            if self.lang.tag == "JAVA" && self.is_op(0, b"->") {
                self.pos += 1;
                let params = out.split_off(start);
                let params = if params.is_empty() { "0".to_string() } else { params };
                if self.tok(0).is_some_and(|token| token.kind == Kind::Lambda) {
                    // The statements of a block body are read on their own.
                    self.pos += 1;
                    out.push_str(&params);
                } else {
                    let mut body = String::new();
                    self.mix(&mut body, close);
                    let body = if body.is_empty() { "0".to_string() } else { body };
                    out.push_str(&format!("[\"m\",[{params},{body}]]"));
                }
                count = 1;
                continue;
            }
            if self.is_arrow(0) || (self.lang.tag == "KT" && self.is_op(0, b"->")) {
                // In Rust `=>` opens a match arm: the pattern is not part of the
                // value, so it is dropped and the arm's expression stands (the
                // constant form below cost rust 100 files there).
                // In Kotlin `->` opens a `when` arm or lambda body: the
                // condition or parameter list before `->` is not part of the
                // body's value, though any call in a `when` condition is kept.
                if !matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX") {
                    out.truncate(start);
                    if self.lang.tag != "KT" {
                        if guard_seen {
                            // The pattern's calls sit between the item's start and the
                            // guard's `if`; the guard's own calls follow it and are real.
                            let end = calls_after_pattern.min(self.calls.len());
                            self.calls.drain(calls_at_start.min(end)..end);
                        } else {
                            self.calls.truncate(calls_at_start);
                        }
                    }
                    count = 0;
                    self.pos += 1;
                    continue;
                }
                // `map(s => s.name)`: the CST writes one constant for the whole
                // arrow. Dropping only the pattern left the parameter and the
                // body standing as the argument.
                // `{ key: v => … }` keeps the key and makes the value a
                // constant: truncate to the end of the key and write the second
                // item, so the pair wraps exactly as `key: value` does.
                // One value already written is the key: `createNode: () => new
                // Scalar(null)` spends its parameter list inside group() and
                // leaves count at 1, so count >= 2 was too strict.
                let key = first_word.as_deref().map(|w| {
                    let mut key = String::from("[\"n\",");
                    push_string(&mut key, w);
                    key.push(']');
                    key
                });
                let paired = close == b'}' && count >= 1 && first_end > start
                    && key.is_some_and(|k| out[start..first_end] == k[..]);
                if paired {
                    out.truncate(first_end);
                    out.push_str(",0");
                } else {
                    out.truncate(start);
                    out.push('0');
                }
                count = if paired { 2 } else { 1 };
                self.pos += 1;
                let mut depth = 0usize;
                while let Some(token) = self.tok(0) {
                    let byte = self.op_byte(0);
                    if token.kind == Kind::Op {
                        if depth == 0 && (byte == b',' || (close != 0 && byte == close)) {
                            break;
                        }
                        match byte {
                            b'(' | b'[' | b'{' => depth += 1,
                            b')' | b']' | b'}' if depth > 0 => depth -= 1,
                            _ => {}
                        }
                    }
                    self.pos += 1;
                }
                break;
            }
            // `{ @Suppress("X") if (it) … }`: an annotation decorates the value
            // behind it, and the exception a `catch (e: E)` names is a
            // declaration. Neither is a value of its own.
            if self.lang.tag == "KT" {
                let after = if self.is_op(0, b"@") && (self.pos == 0 || self.toks[self.pos - 1].kind == Kind::Op) {
                    self.kt_annotation(close)
                } else if self.word(0).as_deref() == Some("catch") && self.op_byte(1) == b'(' {
                    self.skip_balanced(self.pos + 1, b"(", b")")
                } else {
                    None
                };
                if let Some(after) = after {
                    self.pos = after;
                    continue;
                }
            }
            // `void f(@Size(min = 1) T t);`: an annotation is layout in Java,
            // wherever a declaration carries it.
            if self.lang.tag == "JAVA" && self.is_op(0, b"@") && self.word(1).as_deref() != Some("interface") {
                if let Some(after) = self.kt_annotation_end() {
                    self.pos = after;
                    continue;
                }
            }
            // `lambda *, a, /: a`: the marks of a parameter list name nothing.
            if self.lang.tag == "PY"
                && matches!(self.op_byte(0), b'*' | b'/')
                && self.op_byte(1) == b','
                && self.pos > 0
                && (self.op_byte_at(self.pos - 1) == b',' || self.raw_is(&self.toks[self.pos - 1], b"lambda"))
            {
                self.pos += 2;
                continue;
            }
            if count == 0 {
                first_word = self.word(0).map(|w| w.to_string());
            }
            let at = out.len();
            if count > 0 {
                out.push(',');
            }
            let body = out.len();
            match kind {
                Kind::Ident => {
                    // `configure<SpotlessExtension> { … }`: a Kotlin generic call
                    // whose only argument is a trailing lambda. The statement was
                    // split at the block, so `<…>` was dropped as layout and the
                    // type name became a second item (`m:[n:configure,n:SpotlessExtension]`)
                    // where the CST names the callee alone.
                    let mut kt_generic: Option<String> = None;
                    // `object : Serializable, FormatterFunc { … }`: a Kotlin
                    // object expression is one value that names its supertypes.
                    // Read member by member the commas split it into arguments
                    // the CST never has, and the body hung off the last one.
                    let mut kt_object: Option<String> = None;
                    if self.lang.tag == "KT" && self.word(0).as_deref() == Some("object") && matches!(self.op_byte(1), b':' | b'{') {
                        kt_object = self.kt_object_value();
                    }
                    if self.lang.tag == "KT" && self.op_byte(1) == b'<' {
                        if let Some(after) = self.skip_ts_type_args(self.pos + 1) {
                            // Only the trailing-lambda form (`…> {`), which the
                            // statement split at the brace, or a type list that
                            // ends the slice. `…> (` is a call and `ident`
                            // already reads it as one.
                            let trailing_lambda = self
                                .toks
                                .get(after)
                                .map_or(true, |t| t.kind == Kind::Op && self.raw_is(t, b"{"));
                            if trailing_lambda {
                                kt_generic = self.word(0);
                                self.pos = after;
                            }
                        }
                    }
                    if let Some(value) = kt_object {
                        out.push_str(&value);
                    } else if let Some(word) = kt_generic {
                        out.push_str("[\"n\",");
                        push_string(out, &word);
                        out.push(']');
                    } else {
                        // Swift `@Sendable (…) -> Void` and `@escaping (…) -> Void`: the word behind the
                        // `@` is an attribute on a closure type, never a call. Read as a call it invented
                        // `call Sendable` / `call escaping` on every closure-typed parameter and alias.
                        if self.lang.tag == "SWIFT" {
                            let start = self.toks[self.pos].start as usize;
                            let after_at = start > 0 && self.src[start - 1] == b'@';
                            if after_at {
                                self.pos += 1;
                                if self.op_byte(0) == b'(' {
                                    let mut skipped = String::new();
                                    self.list(&mut skipped, close, false);
                                }
                                if count > 0 {
                                    out.truncate(at);
                                }
                                break;
                            }
                        }
                        // `x as T` and `x satisfies T`: everything after the keyword
                        // is a type, erased at runtime, so the value ends there.
                        // Left as a name it became a merge item beside the value and
                        // the CST never wrote it.
                        if matches!(self.lang.tag, "TS" | "TSX")
                            && count > 0
                            && matches!(self.word(0).as_deref(), Some("as") | Some("satisfies"))
                        {
                            // The separator for this item is already written; drop it
                            // with the item, or the value ends in a stray comma and
                            // the event JSON stops parsing.
                            out.truncate(at);
                            break;
                        }
                        // `{ set(v) { … } }`: a method definition is one value to
                        // the CST, and the lexer read its body as part of the
                        // object. The key is dropped with it, exactly as the CST
                        // drops it, so the merge lists the same items.
                        let js_family = matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX");
                        if js_family && close == b'}' && self.op_byte(1) == b':' {
                            // `{ delete: 1 }` and `{ q: 1 }`: a key whose value is
                            // a constant is one pair to the CST. The keyword key is
                            // dropped by ident() as noise, and a number writes no
                            // item of its own, so the pair vanished.
                            let word = self.word(0).unwrap_or_default();
                            let constant = self.toks.get(self.pos + 2).is_some_and(|token| token.kind == Kind::Num);
                            if constant {
                                self.pos += 3;
                                out.push_str("[\"m\",[[\"n\",");
                                push_string(out, &word);
                                out.push_str("],0]]");
                            } else if NOISE.contains(&word.as_str()) && !self.lang.defs.contains(&word.as_str()) {
                                self.pos += 1;
                                out.push_str("[\"n\",");
                                push_string(out, &word);
                                out.push(']');
                            } else {
                                self.ident(out, close);
                            }
                        } else if close == b'}' && self.lang.tag != "KT" {
                            if let Some(end) = self.method_end(self.pos) {
                                self.pos = end;
                                out.push('0');
                            } else {
                                self.ident(out, close);
                            }
                        } else {
                            self.ident(out, close);
                        }
                    }
                }
                Kind::Str => {
                    if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX") && close == b'}' {
                        if let Some(end) = self.method_end(self.pos) {
                            self.pos = end;
                            out.push('0');
                        } else {
                            self.string(out);
                        }
                    } else {
                        self.string(out);
                    }
                }
                Kind::Num if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX") && close == b'}' => {
                    if let Some(end) = self.method_end(self.pos) {
                        self.pos = end;
                        out.push('0');
                    } else {
                        self.pos += 1;
                    }
                }
                // `3_usize.saturating_sub(n)`: a numeric literal followed by
                // `.method` starts a receiver chain, just like a string literal.
                Kind::Num if self.op_byte(1) == b'.' && self.word(2).is_some() => {
                    let line = self.toks[self.pos].line;
                    self.pos += 1;
                    self.chain(out, "0".to_string(), String::new(), line);
                }
                Kind::Op => {
                    let byte = self.op_byte(0);
                    // `drain(..label)` / `[..n]`: a prefix range with no start is
                    // one constant to the CST, and its bound names a place rather
                    // than a value the call carries. Only a range that opens an
                    // item is rewritten — `0..n` keeps its shape, where the CST
                    // writes the start and the bound as separate items.
                    let opens_item = self.pos == 0
                        || matches!(self.op_byte_at(self.pos - 1), b'(' | b'[' | b'{' | b',');
                    // A brace group is a struct literal, where `..base` is an
                    // update that names a value the CST keeps; only a call's or a
                    // subscript's prefix range is the constant.
                    if self.lang.tag == "CS" && opens_item && byte == b'.' && self.is_op(1, b".") {
                        self.pos += 2;
                        continue;
                    }
                    if close != b'}' && opens_item && count == 0 && byte == b'.' && self.is_op(1, b".") {
                        out.truncate(at);
                        out.push('0');
                        count += 1;
                        self.pos += 2;
                        if self.is_op(0, b"=") {
                            self.pos += 1;
                        }
                        while let Some(next) = self.tok(0) {
                            if matches!(next.kind, Kind::Ident | Kind::Num) {
                                self.pos += 1;
                            } else {
                                break;
                            }
                        }
                        continue;
                    }
                    if byte == b',' || (close != 0 && byte == close) {
                        out.truncate(at);
                        break;
                    }
                    match byte {
                        // `xs.map(f => …).join('…')`: a dot after a finished
                        // item continues that item's chain. Left to the default
                        // arm the dot was dropped and the member read as a call
                        // with no target, which the CST never writes.
                        b'.' if count > 0 && self.word(1).is_some() && out.ends_with(']') => {
                            let value = out.split_off(body);
                            let line = self.toks[self.pos].line;
                            self.chain(out, value, String::new(), line);
                        }
                        b'(' => {
                            // `(function (g, f) { … })(this, fn)`: a
                            // parenthesised function expression followed by a
                            // parameter list is a call of it, and the CST
                            // writes the call. Left alone the two groups read as
                            // a pair and the value the CST has was lost.
                            let line = self.toks[self.pos].line;
                            let prev_end = out.trim_end_matches(',').len();
                            let prev_start = out[..prev_end].rfind(',').map_or(0, |at| at + 1);
                            // Only a value that ended a block or a group is a
                            // callee here: `…}(args)` and `…)(args)` are
                            // calls, while `if (…)` and a TS cast followed by
                            // `(` are not.
                            // A function expression leaves an empty-span Lambda
                            // token behind it; a block or a group ends with
                            // `}` or `)`. Anything else in that position is
                            // not a callee. A Go group behind a group is the
                            // result list of a `func()`, a Java one the operand
                            // of a cast.
                            let ends_block = self.pos.checked_sub(1).and_then(|at| self.toks.get(at)).is_some_and(|token| {
                                token.kind == Kind::Lambda
                                    || self.raw_is(token, b"}")
                                    || (self.raw_is(token, b")") && !matches!(self.lang.tag, "GO" | "JAVA"))
                            });
                            let call_of_previous = count > 0 && ends_block && &out[prev_start..prev_end] == "0";
                            if call_of_previous {
                                // `(function (g) { … }(this, fn))`: the call is
                                // written inside the parentheses, so the value
                                // just read is the callee and this parenthesis
                                // is its argument list.
                                self.pos += 1;
                                let mut args = String::new();
                                self.list(&mut args, b')', false);
                                let id = self.new_call(String::new(), line);
                                out.truncate(prev_start);
                                out.push_str(&format!("[\"c\",{id},0,[{args}]]"));
                                continue;
                            }
                            let before = out.len();
                            self.group(out);
                            if matches!(self.lang.tag, "TS" | "TSX") && self.op_byte(0) == b':' {
                                if let Some(arrow) = self.ts_arrow_after_return_type(self.pos + 1) {
                                    self.pos = arrow;
                                    continue;
                                }
                            }
                            if self.op_byte(0) == b'(' && &out[before..] == "0" {
                                self.pos += 1;
                                let mut args = String::new();
                                self.list(&mut args, b')', false);
                                let id = self.new_call(String::new(), line);
                                out.truncate(before);
                                out.push_str(&format!("[\"c\",{id},0,[{args}]]"));
                            }
                        }
                        // `{ *gen() { … } }`: a generator method is one
                        // constant to the CST. Read as a call it was a call the
                        // source never made.
                        b'*' if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX")
                            && close == b'}'
                            && self.toks.get(self.pos + 1).is_some_and(|token| {
                                matches!(token.kind, Kind::Ident | Kind::Str | Kind::Num)
                            })
                            && self.op_byte(2) == b'(' =>
                        {
                            self.pos += 2;
                            let mut params = String::new();
                            self.list(&mut params, b')', false);
                            self.skip_block();
                            out.push('0');
                        }
                        b'[' if close == b'}' && self.display_is_method() => {
                            let key_path = self.computed_key_path();
                            // `{ [Symbol.iterator]() { … } }`: a computed-key
                            // method is one constant to the CST. Read as a
                            // display it became a pair with the method's body
                            // hanging off it.
                            self.display(out, b']', "t");
                            out.truncate(at);
                            if count > 0 {
                                out.push(',');
                            }
                            if matches!(self.lang.tag, "TS" | "TSX")
                                && self.toks.get(self.pos).is_some_and(|t| t.kind == Kind::Op && self.raw_is(t, b"<"))
                            {
                                if let Some(next) = self.skip_balanced(self.pos, b"<", b">") {
                                    self.pos = next;
                                }
                            }
                            if self.op_byte(0) == b'(' {
                                self.pos += 1;
                                let mut params = String::new();
                                self.list(&mut params, b')', false);
                            }
                            if matches!(self.lang.tag, "TS" | "TSX") && self.op_byte(0) == b':' {
                                if let Some(next) = self.skip_return_type(self.pos + 1) {
                                    self.pos = next;
                                }
                            }
                            self.skip_block();
                            // `[Hash.symbol]() { … }` keeps its path: the CST
                            // writes the name when the key is a member
                            // expression, and the constant 0 when it is a
                            // single word.
                            if key_path.contains('.') {
                                out.push_str("[\"n\",");
                                push_string(out, &key_path);
                                out.push(']');
                            } else {
                                out.push('0');
                            }
                        }
                        // `= [:]` is Swift's empty dictionary literal: the `:`
                        // is a key separator with nothing on either side, so
                        // the literal carries no element. Read as a list, the
                        // bare separator consumed a token and wrote the
                        // constant every empty element writes, so the value
                        // became a one-element tuple the CST never has
                        // (PDBCache.swift:34).
                        b'[' if self.lang.tag == "SWIFT" && self.is_op(1, b":") && self.is_op(2, b"]") => {
                            self.pos += 3;
                        }
                        // `[obj insertObject:x atIndex:1]`: an Objective-C
                        // message send is a call — the receiver is the
                        // expression in front of the selector and the name is
                        // the selector with one colon per keyword part — which
                        // is the shape the CST reader writes, so the guard can
                        // pair the line instead of losing it.
                        b'[' if self.lang.tag == "OBJC" => self.objc_message(out),
                        b'[' => {
                            let mut key = String::new();
                            self.display(&mut key, b']', "t");
                            // `{ [key]: 1 }`: a constant value is written with
                            // its key as one pair, as the CST has it.
                            if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX")
                                && close == b'}'
                                && self.op_byte(0) == b':'
                                && self.toks.get(self.pos + 1).is_some_and(|token| token.kind == Kind::Num)
                            {
                                self.pos += 2;
                                out.push_str("[\"m\",[");
                                out.push_str(&key);
                                out.push_str(",0]]");
                            } else {
                                out.push_str(&key);
                            }
                        }
                        // Swift has no object literal: a `{ … }` in a value
                        // position is a closure, and its body is statements of
                        // its own, never the expressions of one value. Read as a
                        // merge, every call in the body became a call the
                        // enclosing call carries as an argument, which the CST
                        // never writes (PDBCache.swift:65).
                        b'{' if self.lang.tag == "SWIFT" => self.skip_block(),
                        // `struct{ x ([32]int32) }`: a field's type may stand in
                        // parentheses, and a field calls nothing. Neither does
                        // a method of an `interface{ m(string) }`.
                        b'{' if self.lang.tag == "GO"
                            && self.pos > 0
                            && [&b"struct"[..], b"interface"].iter().any(|word| self.raw_is(&self.toks[self.pos - 1], word)) =>
                        {
                            let outer = std::mem::replace(&mut self.fields, true);
                            self.display(out, b'}', "m");
                            self.fields = outer;
                        }
                        b'{' => self.display(out, b'}', "m"),
                        // `<Stack …>…</Stack>`: a JSX element writes no names —
                        // its tags and its text are markup, not code — and the
                        // CST's record of it is the constant 0. Read as
                        // comparisons, every word of the tree merged into the
                        // value (the render's `r` event disagreed on 29 tsx
                        // rows) and the `{…}` expressions the element carries
                        // were never read, so their calls were missing too.
                        b'<' if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX") && self.jsx_head() =>
                        {
                            // The element is only a JSX one if its closing tag
                            // comes: `<Foo>bar` in a `.ts` file is a type
                            // assertion, and `.tsx` is read as TS, so the scan
                            // is what tells the two apart.
                            let start = self.pos;
                            match self.jsx_skip() {
                                Some(end) => {
                                    self.pos = end;
                                    out.push('0');
                                }
                                None => self.pos = start + 1,
                            }
                        }
                        // `a ? b : c ? b : a`: the whole conditional is one
                        // merge to the CST, and a conditional inside a branch
                        // is a merge inside it. Dropped as layout, the `?` and
                        // `:` left every name in one flat merge.
                        b'?' if count > 0
                            && !self.toks.get(self.pos).is_some_and(|token| {
                                let before = token.start.checked_sub(1).map(|at| self.src[at as usize]);
                                let after = self.src.get(token.end as usize).copied();
                                let nullish = after == Some(b'?')
                                    || before == Some(b'?')
                                    || after == Some(b'.')
                                    || after == Some(b'=');
                                nullish
                            })
                            && matches!(self.lang.tag, "JS" | "JSX")
                            && matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX") =>
                        {
                            // The condition is the item just written, not the
                            // `?` itself: lift it (and its separator) out and
                            // let the conditional be the one item.
                            let condition = out[item_start..at].to_string();
                            if condition.is_empty() {
                                // A constant condition writes no item of its
                                // own, so there is nothing to lift: only the
                                // separator this arm had already pushed.
                                out.truncate(at);
                            } else {
                                out.truncate(item_start);
                                count -= 1;
                            }
                            self.pos += 1;
                            let mut consequent = String::new();
                            self.mix(&mut consequent, b':');
                            if self.op_byte(0) == b':' {
                                self.pos += 1;
                            }
                            let mut alternate = String::new();
                            self.mix(&mut alternate, close);
                            out.push_str("[\"m\",[");
                            out.push_str(&condition);
                            out.push(',');
                            out.push_str(if consequent.is_empty() { "0" } else { &consequent });
                            out.push(',');
                            out.push_str(if alternate.is_empty() { "0" } else { &alternate });
                            out.push_str("]]");
                        }
                        // `let resets: Vec<String> = …`: inside an expression
                        // block (e.g. a match arm), the type annotation on a
                        // `let` binding is not a value; the CST skips it.
                        b':' if in_let && self.is_op(0, b":") => {
                            out.truncate(at);
                            in_let = false;
                            self.pos += 1;
                            self.skip_type();
                            continue;
                        }
                        b'=' | b';' if in_let => {
                            in_let = false;
                            self.pos += 1;
                        }
                        // A brace group's `..` is a rest pattern, never a
                        // prefix range: there is no bound to read and nothing
                        // for the value to hold.
                        b'.' if self.lang.tag == "RS"
                            && close == b'}'
                            && self.is_op(0, b".")
                            && self.is_op(1, b".")
                            && !matches!(
                                self.tok(2).map(|token| token.kind),
                                Some(Kind::Ident | Kind::Num)
                            ) =>
                        {
                            self.pos += 2;
                            rest_only = true;
                        }
                        _ => self.pos += 1,
                    }
                }
                _ => self.pos += 1,
            }
            if out.len() == body {
                out.truncate(at);
            } else {
                count += 1;
                if count == 1 {
                    first_end = out.len();
                }
                item_start = body;
            }
        }
        match count {
            0 if rest_only => {}
            0 => out.push('0'),
            1 => {}
            _ => {
                out.insert_str(start, "[\"m\",[");
                out.push_str("]]");
            }
        }
    }

    /// Whether the `<` at the cursor opens a JSX element rather than being a
    /// comparison: a tag name (or a fragment's `>`) followed by attribute
    /// syntax, and no value on its left. `<T>(x) => x` is a generic arrow —
    /// its `(` is not an attribute — so it stays a comparison.
    fn jsx_head(&self) -> bool {
        if self.pos > 0 {
            let before = &self.toks[self.pos - 1];
            let value_before = match before.kind {
                Kind::Ident => !matches!(
                    lexeme(self.src, before, self.lang).as_str(),
                    "return" | "case" | "typeof" | "new" | "await" | "yield" | "delete" | "void"
                        | "throw" | "else" | "do" | "in" | "of" | "instanceof" | "default" | "from"
                        | "as" | "satisfies" | "export"
                ),
                Kind::Num | Kind::Str => true,
                Kind::Op => {
                    self.raw_is(before, b")") || self.raw_is(before, b"]") || self.raw_is(before, b"}")
                }
                _ => false,
            };
            if value_before {
                return false;
            }
        }
        match self.tok(1).map(|token| token.kind) {
            Some(Kind::Ident) => match self.tok(2) {
                Some(token) if token.kind == Kind::Op => {
                    // `<React.Fragment …>`: a dotted (or dashed, or namespaced)
                    // tag name is several tokens.
                    self.raw_is(token, b">")
                        || self.raw_is(token, b"/")
                        || self.raw_is(token, b"{")
                        || self.raw_is(token, b"=")
                        || self.raw_is(token, b".")
                        || self.raw_is(token, b"-")
                        || self.raw_is(token, b":")
                }
                Some(token) => matches!(token.kind, Kind::Ident | Kind::Str),
                None => false,
            },
            // `<>…</>`: a fragment.
            Some(Kind::Op) => self.op_byte(1) == b'>',
            _ => false,
        }
    }

    /// One JSX tag, from its `<` to just past its `>`: `(closing, self_closing)`.
    /// The `{…}` groups of its attributes are read for the calls they spell.
    fn jsx_tag(&mut self) -> Option<(bool, bool)> {
        self.pos += 1;
        let closing = self.op_byte(0) == b'/';
        if closing {
            self.pos += 1;
        }
        loop {
            let token = self.tok(0)?;
            match token.kind {
                Kind::Ident | Kind::Num | Kind::Str => self.pos += 1,
                // A statement split leaves an empty-span Lambda token after a
                // function expression's closing brace. It is bookkeeping, not
                // markup: skipped, the JSX element around it reads whole.
                Kind::Lambda => self.pos += 1,
                Kind::Op => match self.op_byte(0) {
                    b'.' | b'-' | b':' | b'=' => self.pos += 1,
                    b'>' => {
                        self.pos += 1;
                        return Some((closing, false));
                    }
                    b'/' if self.op_byte(1) == b'>' => {
                        self.pos += 2;
                        return Some((closing, true));
                    }
                    // The attributes' own expressions are skipped with the
                    // element: the CST writes 0 for the whole element and
                    // records nothing inside it.
                    b'{' => match self.skip_balanced(self.pos, b"{", b"}") {
                        Some(after) => self.pos = after,
                        None => return None,
                    },
                    _ => return None,
                },
                _ => return None,
            }
        }
    }

    /// Skip a whole JSX element from its `<`: its tags, its text and its nested
    /// elements carry no names, while the `{…}` expressions it holds are code
    /// and their calls are real.
    fn jsx_skip(&mut self) -> Option<usize> {
        let start = self.pos;
        let (_, self_closing) = self.jsx_tag()?;
        if self_closing {
            return Some(self.pos);
        }
        let mut depth = 1usize;
        while depth > 0 {
            let Some(token) = self.tok(0) else {
                self.pos = start;
                return None;
            };
            if token.kind != Kind::Op {
                self.pos += 1;
                continue;
            }
            match self.op_byte(0) {
                b'<' => {
                    let Some((closing, self_closing)) = self.jsx_tag() else {
                        self.pos = start;
                        return None;
                    };
                    if closing {
                        depth -= 1;
                    } else if !self_closing {
                        depth += 1;
                    }
                }
                b'{' => match self.skip_balanced(self.pos, b"{", b"}") {
                    Some(after) => self.pos = after,
                    None => self.pos += 1,
                },
                _ => self.pos += 1,
            }
        }
        Some(self.pos)
    }

    /// Whether the `[` at the cursor opens a computed property name that is a
    /// method (`[key]() { … }`) rather than a plain computed key.
    fn display_is_method(&self) -> bool {
        let mut depth = 0usize;
        let mut at = self.pos;
        while let Some(token) = self.toks.get(at) {
            if token.kind == Kind::Op {
                match self.op_byte_at(at) {
                    b'[' => depth += 1,
                    b']' => {
                        depth -= 1;
                        if depth == 0 {
                            let mut next = at + 1;
                            if matches!(self.lang.tag, "TS" | "TSX")
                                && self.toks.get(next).is_some_and(|t| t.kind == Kind::Op && self.raw_is(t, b"<"))
                            {
                                let Some(after) = self.skip_balanced(next, b"<", b">") else {
                                    return false;
                                };
                                next = after;
                            }
                            return self.toks.get(next).is_some_and(|tok| tok.kind == Kind::Op && self.raw_is(tok, b"("));
                        }
                    }
                    _ => {}
                }
            }
            at += 1;
        }
        false
    }

    /// The path a computed key spells when it is a plain member chain
    /// (`Hash.symbol`), or empty when the key is anything else.
    fn computed_key_path(&self) -> String {
        let mut path = String::new();
        let mut depth = 0usize;
        let mut at = self.pos;
        let mut expect_dot = false;
        while let Some(token) = self.toks.get(at) {
            if token.kind == Kind::Op {
                match self.op_byte_at(at) {
                    b'[' => {
                        depth += 1;
                        if depth > 1 {
                            return String::new();
                        }
                    }
                    b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return path;
                        }
                    }
                    b'.' => expect_dot = true,
                    _ => return String::new(),
                }
            } else if token.kind == Kind::Ident {
                if !path.is_empty() && !expect_dot {
                    return String::new();
                }
                if expect_dot {
                    path.push('.');
                    expect_dot = false;
                }
                path.push_str(&lexeme(self.src, token, self.lang));
            } else {
                return String::new();
            }
            at += 1;
        }
        String::new()
    }

    fn op_byte_at(&self, at: usize) -> u8 {
        self.toks.get(at).filter(|t| t.kind == Kind::Op).map_or(0, |t| self.src[t.start as usize])
    }

    fn raw_is(&self, token: &Token, byte: &[u8]) -> bool {
        &self.src[token.start as usize..token.end as usize] == byte
    }

    /// Skip a `{ … }` block at the cursor.
    fn skip_block(&mut self) {
        if self.op_byte(0) != b'{' {
            return;
        }
        let mut depth = 0usize;
        loop {
            let Some(kind) = self.tok(0).map(|token| token.kind) else { break };
            let byte = self.op_byte(0);
            self.pos += 1;
            if kind == Kind::Op {
                if byte == b'{' {
                    depth += 1;
                } else if byte == b'}' {
                    depth -= 1;
                    if depth == 0 {
                        return;
                    }
                }
            }
        }
    }

    fn group(&mut self, out: &mut String) {
        let line = self.toks[self.pos].line;
        // `(*byte)(unsafe.Pointer(&b[0]))`, `(*T)(p)`: a Go conversion writes its
        // type in parentheses, and a type is not a value. Read as a name, it was
        // the only name the statement carried and no CST has it; the value of a
        // conversion is the argument group that follows the type.
        if self.lang.tag == "GO" && self.op_byte(1) == b'*' {
            if let Some(after) = self.skip_balanced(self.pos, b"(", b")") {
                if self.toks.get(after).is_some_and(|token| token.kind == Kind::Op && self.raw_is(token, b"(")) {
                    self.pos = after;
                    self.group(out);
                    return;
                }
            }
        }
        // `(ushort)(a + b)`, `(Name)(object)(x)`: in C# a type in parentheses in
        // front of a group casts it. The group is the operand, not arguments.
        if let Some(close) = Some(self.pos).filter(|_| self.lang.tag == "CS").and_then(|open| self.cs_cast_end(open)) {
            out.push_str(&names_form(&self.cs_type_names(self.pos + 1, close)));
            self.pos = close + 1;
            return;
        }
        self.pos += 1;
        if self.lang.prefix_calls {
            if let Some(name) = self.word(0) {
                self.pos += 1;
                let mut path = name;
                while self.op_byte(0) == b'/' || self.op_byte(0) == b'.' {
                    if let Some(next) = self.word(1) {
                        path.push('.');
                        path.push_str(&next);
                        self.pos += 2;
                    } else {
                        break;
                    }
                }
                let id = self.new_call(path, line);
                let mut args = String::new();
                self.list(&mut args, b')', false);
                out.push_str(&format!("[\"c\",{id},0,[{args}]]"));
                return;
            }
        }
        let opened = self.pos - 1;
        let mut items = String::new();
        let count = self.list(&mut items, b')', false);
        // `func(data []byte) (Key, error) {`, `([]byte)(s)`: in Go a parameter
        // list and a type in parentheses stand in front of a group too. The
        // group is a result list, or the operand of a conversion, not arguments.
        // Java calls names only: `(byte)(x >> 8)` is a cast, whatever it holds.
        if self.op_byte(0) == b'(' && (self.lang.tag == "JAVA" || self.lang.tag == "GO" && self.go_group_is_no_callee(opened)) {
            match count {
                0 => {}
                1 => out.push_str(&items),
                _ => out.push_str(&format!("[\"t\",[{items}]]")),
            }
            return;
        }
        let (value, path) = match count {
            0 => (String::new(), String::new()),
            // `(operations[node.type])(node)`: in JS/TS, parenthesizing a bare
            // callee name or subscript does not turn it into an anonymous `.call`.
            1 if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX") && self.op_byte(0) == b'(' => {
                match items.strip_prefix("[\"n\",\"").and_then(|rest| rest.strip_suffix("\"]")) {
                    Some(name) if !name.contains('\\') && !name.contains('.') => (String::new(), name.to_string()),
                    _ => (items, String::new()),
                }
            }
            1 => (items, String::new()),
            _ => (format!("[\"t\",[{items}]]"), String::new()),
        };
        self.chain(out, value, path, line);
    }

    /// Where the Go type that starts at `at` ends: `(chan int)(c)`,
    /// `(interface{})(x)`, `(func() T)(nil)`.
    fn go_type_end(&self, mut at: usize) -> Option<usize> {
        loop {
            let token = self.toks.get(at)?;
            if token.kind == Kind::Ident {
                let word = &self.src[token.start as usize..token.end as usize];
                match word {
                    b"chan" => {
                        at += 1;
                        if self.toks.get(at).is_some_and(|token| self.raw_is(token, b"<-")) {
                            at += 1;
                        }
                    }
                    b"map" => at = self.go_close(at + 1, b'[')?,
                    b"struct" | b"interface" => return self.go_close(at + 1, b'{'),
                    b"func" => {
                        at = self.go_close(at + 1, b'(')?;
                        match self.op_byte_at(at) {
                            b'(' => return self.go_close(at, b'('),
                            b')' | b',' => return Some(at),
                            _ => {}
                        }
                    }
                    _ => {
                        at += 1;
                        while self.op_byte_at(at) == b'.' && self.toks.get(at + 1).is_some_and(|token| token.kind == Kind::Ident) {
                            at += 2;
                        }
                        return if self.op_byte_at(at) == b'[' { self.go_close(at, b'[') } else { Some(at) };
                    }
                }
                continue;
            }
            match self.op_byte_at(at) {
                b'*' => at += 1,
                b'<' if self.raw_is(token, b"<-") => at += 1,
                b'[' => at = self.go_close(at, b'[')?,
                b'(' => return self.go_close(at, b'('),
                _ => return None,
            }
        }
    }

    /// The token behind the bracket that closes the `opener` at `at`.
    fn go_close(&self, at: usize, opener: u8) -> Option<usize> {
        if self.op_byte_at(at) != opener {
            return None;
        }
        let mut depth = 0i32;
        for (index, token) in self.toks.iter().enumerate().skip(at).filter(|(_, token)| token.kind == Kind::Op) {
            match self.src[token.start as usize] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return Some(index + 1);
            }
        }
        None
    }

    /// Whether the Go group opened at `open` and just read is the parameter
    /// list of a `func` or a type in parentheses: names, `.`, `*`, brackets.
    /// A name alone may be a function value, but Go calls that without the
    /// parentheses, and no syntax tells the two apart.
    fn go_group_is_no_callee(&self, open: usize) -> bool {
        let function = open.checked_sub(1).and_then(|at| self.toks.get(at));
        if function.is_some_and(|token| token.kind == Kind::Ident && self.raw_is(token, b"func")) {
            return true;
        }
        if self.go_type_end(open + 1) == Some(self.pos - 1) {
            return true;
        }
        let inside = self.toks.get(open + 1..self.pos - 1).unwrap_or_default();
        !inside.is_empty()
            && inside.iter().all(|token| match token.kind {
                Kind::Ident | Kind::Num => true,
                Kind::Op => [&b"."[..], b"*", b"**", b"[", b"]", b"..."].iter().any(|op| self.raw_is(token, op)),
                _ => false,
            })
    }

    /// Where the group at `open` closes when it is a type and another group
    /// follows it: `(System.Func<int, T?>[])(x)`, `(void*)(start + 1)`.
    fn cs_cast_end(&self, open: usize) -> Option<usize> {
        let mut at = self.cs_type_end(open + 1)?;
        while self.op_byte_at(at) == b'*' {
            at += 1;
        }
        (self.op_byte_at(at) == b')' && self.op_byte_at(at + 1) == b'(').then_some(at)
    }

    /// The token behind the C# type at `at`: a dotted name, its type arguments,
    /// `?` and array ranks.
    fn cs_type_end(&self, mut at: usize) -> Option<usize> {
        loop {
            if self.toks.get(at)?.kind != Kind::Ident {
                return None;
            }
            at += 1;
            if self.op_byte_at(at) == b'<' {
                at = self.cs_type_arguments_end(at)?;
            }
            if !self.toks.get(at).is_some_and(|token| self.raw_is(token, b".") || self.raw_is(token, b"::")) {
                break;
            }
            at += 1;
        }
        loop {
            match self.op_byte_at(at) {
                b'?' if self.toks.get(at).is_some_and(|token| self.raw_is(token, b"?")) => at += 1,
                b'[' => {
                    while self.op_byte_at(at + 1) == b',' {
                        at += 1;
                    }
                    if self.op_byte_at(at + 1) != b']' {
                        break;
                    }
                    at += 2;
                }
                _ => break,
            }
        }
        Some(at)
    }

    /// The token behind the C# type argument list that opens at `open`. Only
    /// what a type is written with can stand in it: `a < b && c > (d)` compares.
    fn cs_type_arguments_end(&self, open: usize) -> Option<usize> {
        let mut depth = 0i32;
        for at in open..self.toks.len() {
            let token = &self.toks[at];
            match &self.src[token.start as usize..token.end as usize] {
                b"<" => depth += 1,
                b">" => depth -= 1,
                b">>" => depth -= 2,
                b">>>" => depth -= 3,
                b"." | b"::" | b"," | b"?" | b"[" | b"]" | b"(" | b")" | b"*" => {}
                _ if token.kind == Kind::Ident => {}
                _ => return None,
            }
            if depth <= 0 {
                return (depth == 0).then_some(at + 1);
            }
        }
        None
    }

    /// `[receiver selector]` at the cursor, read as one call. Objective-C has
    /// no other meaning for a `[` that opens a value.
    fn objc_message(&mut self, out: &mut String) {
        let all = self.toks;
        let start = self.pos;
        let mut depth = 0usize;
        let mut end = None;
        let mut at = start;
        while let Some(token) = all.get(at) {
            if token.kind == Kind::Op {
                match self.op_byte_at(at) {
                    b'[' => depth += 1,
                    b']' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(at);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            at += 1;
        }
        let Some(end) = end else {
            // An unterminated `[` has no closer to read. Consuming the opener is
            // what makes the caller's loop advance: a bare `[` or `@[` at the end
            // of a file used to be read forever, and one hostile-input test sat
            // on that loop until the suite was killed.
            self.pos += 1;
            return;
        };
        // The selector starts at the first name with a `:` after it; a message
        // with no keyword part (`[obj go]`) is the last name before the `]`.
        let mut selector_start = None;
        let mut d = 0usize;
        for i in start + 1..end {
            if all[i].kind == Kind::Op {
                match self.op_byte_at(i) {
                    b'(' | b'[' | b'{' => d += 1,
                    b')' | b']' | b'}' => d = d.saturating_sub(1),
                    _ => {}
                }
                continue;
            }
            if d == 0 && all[i].kind == Kind::Ident && self.op_byte_at(i + 1) == b':' {
                selector_start = Some(i);
                break;
            }
        }
        let (receiver_end, selector_start) = match selector_start {
            Some(s) => (s, s),
            None => {
                let last = (start + 1..end).rev().find(|&i| all[i].kind == Kind::Ident);
                match last {
                    Some(l) if l > start + 1 => (l, l),
                    // `[]`: no name to read, so there is no message to write.
                    // Skipping the group is what keeps the caller's loop moving.
                    _ => {
                        self.pos = end + 1;
                        return;
                    }
                }
            }
        };
        let receiver = self.token_range_value(start + 1, receiver_end);
        let line = all[start].line;
        let mut selector = String::new();
        let mut args: Vec<String> = Vec::new();
        let mut i = selector_start;
        while i < end {
            if all[i].kind != Kind::Ident {
                i += 1;
                continue;
            }
            selector.push_str(&lexeme(self.src, &all[i], self.lang));
            if self.op_byte_at(i + 1) != b':' {
                i += 1;
                continue;
            }
            selector.push(':');
            // The argument runs to the next keyword part or the `]`, and a
            // comma separates several arguments of one part.
            let mut arg_end = i + 2;
            let mut d2 = 0usize;
            while arg_end < end {
                if all[arg_end].kind == Kind::Op {
                    match self.op_byte_at(arg_end) {
                        b'(' | b'[' | b'{' => d2 += 1,
                        b')' | b']' | b'}' => d2 = d2.saturating_sub(1),
                        _ => {}
                    }
                } else if d2 == 0 && all[arg_end].kind == Kind::Ident && self.op_byte_at(arg_end + 1) == b':' {
                    break;
                }
                arg_end += 1;
            }
            let mut from = i + 2;
            let mut d3 = 0usize;
            for at in i + 2..=arg_end {
                let split = at == arg_end
                    || (all[at].kind == Kind::Op && self.op_byte_at(at) == b',' && d3 == 0);
                if !split {
                    if all[at].kind == Kind::Op {
                        match self.op_byte_at(at) {
                            b'(' | b'[' | b'{' => d3 += 1,
                            b')' | b']' | b'}' => d3 = d3.saturating_sub(1),
                            _ => {}
                        }
                    }
                    continue;
                }
                args.push(self.token_range_value(from, at));
                from = at + 1;
            }
            i = arg_end;
        }
        if selector.is_empty() {
            // `[ ]` and `@[]` spell no selector: nothing to call, and the group
            // still has to be consumed or the caller reads `[` forever.
            self.pos = end + 1;
            return;
        }
        let id = self.new_call(selector, line);
        out.push_str(&format!("[\"c\",{id},{receiver},[{}]]", args.join(",")));
        self.pos = end + 1;
    }

    /// The value of one run of tokens, read by the same machinery as the rest
    /// of the expression: the tokens are lent to the reader as if they were the
    /// whole file, so a name, a dotted path and a call in an argument all come
    /// back in the shape the CST reader writes.
    fn token_range_value(&mut self, from: usize, to: usize) -> String {
        if from >= to {
            return "0".to_string();
        }
        let saved_toks = self.toks;
        let saved_pos = self.pos;
        self.toks = &saved_toks[from..to];
        self.pos = 0;
        let mut items = String::new();
        let count = self.list(&mut items, 0, false);
        self.toks = saved_toks;
        self.pos = saved_pos;
        match count {
            0 => "0".to_string(),
            1 => items,
            _ => format!("[\"m\",[{items}]]"),
        }
    }

    fn display(&mut self, out: &mut String, close: u8, form: &str) {
        let line = self.toks[self.pos].line;
        // `[k: v]` is a Swift dictionary literal, which is a list of pairs and
        // not a list of values: read flat, the colon writes no item of its own,
        // so `= [:]` became one constant (`t:[0]`) against the CST's empty
        // value and `= ["x": 1]` a bare constant against `t:[m:[0,0]]`. Every
        // typed dictionary default in the swift corpus lost its initialiser
        // that way (ElfImageCache, PDBCache, PeImageCache, MinimalCollections,
        // TypeIndexed, DetailViewController, EmptyCollectionSingleton).
        if form == "t" && self.lang.tag == "SWIFT" && self.bracket_is_dictionary() {
            let mut items = String::new();
            let count = self.dictionary(&mut items);
            let value = if count == 0 { String::new() } else { format!("[\"{form}\",[{items}]]") };
            self.chain(out, value, String::new(), line);
            return;
        }
        let value = self.display_value(close, form);
        self.chain(out, value, String::new(), line);
    }

    /// The value between a bracket and its closer, without what is read from it.
    fn display_value(&mut self, close: u8, form: &str) -> String {
        self.pos += 1;
        let mut items = String::new();
        let count = self.list(&mut items, close, false);
        if count == 0 {
            String::new()
        } else if self.lang.tag == "KT" && form == "m" && items == "0" {
            // `{ 0 }`: a block that is one constant is that constant.
            items
        } else {
            format!("[\"{form}\",[{items}]]")
        }
    }

    /// Whether the `[` at the cursor opens a Swift dictionary literal: a `:`
    /// between the brackets that is not inside a nested group and does not
    /// belong to a conditional. `[Int]` and `[1, 2]` are arrays, `[:]` and
    /// `["k": v]` are dictionaries, and `[c ? a : b]` is an array of one
    /// conditional.
    fn bracket_is_dictionary(&self) -> bool {
        let mut depth = 0usize;
        let mut conditional = false;
        let mut at = self.pos;
        while let Some(token) = self.toks.get(at) {
            if token.kind == Kind::Op {
                match self.op_byte_at(at) {
                    b'[' | b'(' | b'{' => depth += 1,
                    b']' | b')' | b'}' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            return false;
                        }
                    }
                    b'?' if depth == 1 => conditional = true,
                    b':' if depth == 1 => {
                        if !conditional {
                            return true;
                        }
                        conditional = false;
                    }
                    _ => {}
                }
            }
            at += 1;
        }
        false
    }

    /// The pairs of a Swift dictionary literal, from the `[` at the cursor to
    /// its `]`: `["k": v]` is `t:[m:[k,v]]`, `[:]` holds nothing at all (the
    /// empty value, as `[]` is), and a segment with no colon is one plain item.
    fn dictionary(&mut self, out: &mut String) -> usize {
        let all = self.toks;
        let start = self.pos;
        let mut end = start + 1;
        let mut depth = 0usize;
        while let Some(token) = all.get(end) {
            if token.kind == Kind::Op {
                match self.op_byte_at(end) {
                    b'[' | b'(' | b'{' => depth += 1,
                    b']' | b')' | b'}' => {
                        if depth == 0 {
                            break;
                        }
                        depth -= 1;
                    }
                    _ => {}
                }
            }
            end += 1;
        }
        let mut count = 0usize;
        let mut from = start + 1;
        let mut colon = None;
        let mut at = from;
        let mut depth = 0usize;
        while at < end {
            if all[at].kind == Kind::Op {
                match self.op_byte_at(at) {
                    b'[' | b'(' | b'{' => depth += 1,
                    b']' | b')' | b'}' => depth = depth.saturating_sub(1),
                    b',' if depth == 0 => {
                        if self.pair(out, from, at, colon, &mut count) {
                            colon = None;
                        }
                        from = at + 1;
                    }
                    b':' if depth == 0 => colon = Some(at),
                    _ => {}
                }
            }
            at += 1;
        }
        self.pair(out, from, end, colon, &mut count);
        self.pos = (end + 1).min(all.len());
        count
    }

    /// One segment of a dictionary literal: `key: value` becomes one pair, a
    /// segment with no colon is the item itself, and a segment with no tokens
    /// is not an item. Returns whether the segment was written.
    fn pair(&mut self, out: &mut String, from: usize, to: usize, colon: Option<usize>, count: &mut usize) -> bool {
        if from >= to {
            return false;
        }
        let key = match colon {
            // `[:]`: a bare separator with nothing on either side is the empty
            // dictionary, which holds no pair at all — the empty value, as `[]`.
            Some(at) if from >= at && at + 1 >= to => return false,
            Some(at) => self.range_value(from, at),
            None => self.range_value(from, to),
        };
        let text = match colon {
            Some(at) => {
                let value = self.range_value(at + 1, to);
                let mut text = String::from("[\"m\",[");
                text.push_str(if key.is_empty() { "0" } else { &key });
                text.push(',');
                text.push_str(if value.is_empty() { "0" } else { &value });
                text.push_str("]]");
                text
            }
            None => key,
        };
        if text.is_empty() {
            return false;
        }
        if *count > 0 {
            out.push(',');
        }
        out.push_str(&text);
        *count += 1;
        true
    }

    /// The value of one token range, read as a list item reads it: the pairs of
    /// a dictionary literal are their keys and values as the reader would spell
    /// them anywhere else.
    fn range_value(&mut self, from: usize, to: usize) -> String {
        let all = self.toks;
        let src = self.src;
        let lang = self.lang;
        let receiver = self.receiver;
        if from >= to {
            return String::new();
        }
        let mut nested = Emit { src, lang, toks: &all[from..to], pos: 0, calls: self.calls, receiver, bodyless: false, fields: false, depth: self.depth + 1 };
        let mut value = String::new();
        nested.mix(&mut value, 0);
        value
    }

    fn string_value(&mut self) -> (u32, String) {
        let line = self.toks[self.pos].line;
        let mut parts = String::new();
        let mut count = 0;
        loop {
            let token = &self.toks[self.pos];
            if let Some(ranges) = &token.interp {
                for &(start, end) in ranges.iter() {
                    let slice = &self.src[start as usize..end as usize];
                    let interp_line = token.line
                        + self.src[token.start as usize..start as usize]
                            .iter()
                            .filter(|&&b| b == b'\n')
                            .count() as u32;
                    let mut lexer = Lexer::nested(slice, self.lang, interp_line);
                    let mut tokens = Vec::new();
                    loop {
                        let inner = lexer.next();
                        match inner.kind {
                            Kind::Eof => break,
                            Kind::Newline => {}
                            _ => tokens.push(inner),
                        }
                    }
                    let mut nested =
                        Emit { src: slice, lang: self.lang, toks: &tokens, pos: 0, calls: self.calls, receiver: self.receiver, bodyless: false, fields: false, depth: self.depth + 1 };
                    let mut value = String::new();
                    nested.mix(&mut value, 0);
                    if value != "0" {
                        if count > 0 {
                            parts.push(',');
                        }
                        parts.push_str(&value);
                        count += 1;
                    }
                }
            }
            self.pos += 1;
            // Python joins adjacent literals: `"a" f"{f(x)}"` is one value with
            // the fields of all of them.
            if self.lang.tag != "PY" || !self.tok(0).is_some_and(|next| next.kind == Kind::Str) {
                break;
            }
        }
        // A string with nothing interpolated in it is a constant, not an
        // absence: `name: "{"` is a field holding a value, and dropping the
        // value would leave the field's name standing for the whole pair.
        let value = match count {
            0 => "0".to_string(),
            1 => parts,
            _ => format!("[\"m\",[{parts}]]"),
        };
        (line, value)
    }

    fn string(&mut self, out: &mut String) {
        let (line, value) = self.string_value();
        self.chain(out, value, String::new(), line);
    }

    /// Whether the token `offset` places from the cursor is `++` or `--`.
    fn increment_token(&self, offset: i32) -> bool {
        let at = self.pos as i64 + offset as i64;
        let at = usize::try_from(at).ok();
        let Some(token) = at.and_then(|at| self.toks.get(at)) else { return false };
        if token.kind != Kind::Op {
            return false;
        }
        matches!(&self.src[token.start as usize..token.end as usize], b"++" | b"--")
    }

    /// Whether the cursor sits on `typeof` followed by `(Name<,…>)`, an open
    /// generic whose type arguments are all empty. Returns the index just past
    /// the closing `)`, or `None` for anything else (`typeof(Foo<int>)` keeps
    /// its arguments and goes through the ordinary reader).
    fn cs_open_generic_typeof(&self) -> Option<usize> {
        self.word(2)?;
        if self.op_byte(3) != b'<' {
            return None;
        }
        let mut at = 4;
        while self.op_byte(at) == b',' {
            at += 1;
        }
        if self.op_byte(at) != b'>' || self.op_byte(at + 1) != b')' {
            return None;
        }
        Some(self.pos + at + 2)
    }

    /// Skip one type expression written after `as` (or `satisfies`): it runs to
    /// the first token that cannot continue a type at depth zero.
    fn skip_type(&mut self) {
        let mut depth = 0usize;
        while let Some(token) = self.tok(0) {
            let raw = &self.src[token.start as usize..token.end as usize];
            if token.kind == Kind::Op {
                match raw {
                    b"(" | b"[" | b"{" | b"<" => depth += 1,
                    b")" | b"]" | b"}" | b">" => {
                        if depth == 0 {
                            return;
                        }
                        depth -= 1;
                    }
                    b">>" => {
                        if depth >= 2 {
                            depth -= 2;
                        } else {
                            return;
                        }
                    }
                    b";" | b"," | b"=" if depth == 0 => return,
                    _ => {}
                }
            }
            self.pos += 1;
        }
    }

    /// Whether the word at the cursor describes the declaration that follows
    /// (`static`, `extern`, a calling-convention or annotation macro) rather
    /// than naming a value read by the statement.
    fn c_specifier(&self, word: &str) -> bool {
        if C_SPECIFIERS.contains(&word) {
            return true;
        }
        // An annotation macro sits exactly where a type does: `hidden size_t
        // __strftime_l(..)`, `LUAI_FUNC const TValue *luaH_getnum(..)`. No
        // expression writes a name and then a type, so the word before a type
        // is a specifier.
        if self.word(1).is_some_and(|next| C_TYPE_WORDS.contains(&next.as_str())) {
            return true;
        }
        // The same macro in front of a name that is not a keyword: `LUAI_FUNC
        // TString *luaS_newlstr(..)`, `hidden size_t __strftime_l(..)`. A
        // statement cannot open with two words unless the first one declares
        // the type, so the word that opens a statement and is followed by
        // another word is a specifier.
        self.pos == 0 && self.word(1).is_some()
    }

    fn ident(&mut self, out: &mut String, close: u8) {
        let _probe = prof::on().then(|| prof::Probe::enter(8));
        let token = &self.toks[self.pos];
        let ident_start = token.start as usize;
        let line = token.line;
        let word = lexeme(self.src, token, self.lang);
        // C#'s `@this` is a parameter somebody named `this`.
        let verbatim = self.lang.tag == "CS" && self.src[ident_start] == b'@';
        if self.lang.call_words.contains(&word.as_str()) {
            self.pos += 1;
            if let Some(name) = self.word(0) {
                if self.op_byte(1) != b'(' {
                    self.pos += 1;
                    let id = self.new_call(name, line);
                    let mut args = String::new();
                    self.list(&mut args, close, false);
                    out.push_str(&format!("[\"c\",{id},0,[{args}]]"));
                }
            }
            return;
        }
        // Scala's `new Foo { ... }` and `new A with B { ... }` build an
        // anonymous class: a constructor call on the first type, not a run of
        // type words and template members. The lexer read the `with` chain and
        // the body as values (`m:[n:A,n:with,...]`), where the CST writes one
        // call with no arguments and records the type as a call.
        if word == "new" && self.lang.tag == "SCALA" {
            if let Some(name) = self.word(1) {
                let line = self.toks[self.pos + 1].line;
                let mut at = 2usize;
                let mut anonymous = false;
                loop {
                    while self.op_byte(at) == b'.' {
                        match self.word(at + 1) {
                            Some(_) => at += 2,
                            None => break,
                        }
                    }
                    if self.word(at).as_deref() == Some("with") && self.word(at + 1).is_some() {
                        anonymous = true;
                        at += 2;
                    } else {
                        break;
                    }
                }
                let mut end = self.pos + at;
                if self.op_byte(at) == b'{' {
                    if let Some(close) = self.skip_balanced(self.pos + at, b"{", b"}") {
                        anonymous = true;
                        end = close;
                    }
                }
                if anonymous {
                    self.pos = end;
                    let id = self.new_call(name, line);
                    out.push_str(&format!("[\"c\",{id},0,[]]"));
                    return;
                }
            }
        }
        // `new ArrayList<>()`, `new HashMap<K, V>()`: Java's diamond and a
        // constructor's type arguments sit between the class name and its
        // argument list. The one-pass reader dropped `new` as noise and then
        // stopped the chain at `<`, so the value was the class name where the
        // CST writes a call (java, the largest cluster in the shape table).
        // `new System.NotSupportedException()`: a C# qualified constructor call
        // constructs the named type rather than calling a method on the
        // namespace prefix, so its receiver is empty (`0`).
        if word == "new" && self.lang.tag == "CS" {
            let mut at = 1usize;
            let mut name = String::new();
            if let Some(first) = self.word(at) {
                name.push_str(&first);
                at += 1;
                while self.op_byte(at) == b'.' {
                    match self.word(at + 1) {
                        Some(segment) => {
                            name.push('.');
                            name.push_str(&segment);
                            at += 2;
                        }
                        None => break,
                    }
                }
            }
            let types = self.pos + at;
            let open = if self.op_byte(at) == b'<' { self.cs_type_arguments_end(types) } else { Some(types) };
            if let Some(open) = open.filter(|&open| name.contains('.') && self.op_byte_at(open) == b'(') {
                let line = self.toks[self.pos + 1].line;
                self.pos = open + 1;
                let id = self.new_call(name, line);
                let mut args = String::new();
                self.list(&mut args, b')', true);
                let mut value = String::new();
                self.chain(&mut value, format!("[\"c\",{id},0,[{args}]]"), String::new(), line);
                out.push_str(&with_names(self.cs_type_names(types, open), value));
                return;
            }
        }
        // `o instanceof Box(var a, int b)`: the pattern takes the value apart
        // and calls nothing; its types and variables are names.
        if word == "instanceof" && self.lang.tag == "JAVA" {
            if let Some(end) = self.java_record_pattern_end(self.pos + 1) {
                let mut names = self.cs_type_names(self.pos + 1, end);
                names.retain(|name| !matches!(name.as_str(), "var" | "final" | "_"));
                self.pos = end;
                out.push_str(&names_form(&names));
                return;
            }
        }
        if word == "new" && matches!(self.lang.tag, "JAVA" | "KT") {
            let mut at = 1usize;
            let mut name = String::new();
            if let Some(first) = self.word(at) {
                name.push_str(&first);
                at += 1;
                while self.op_byte(at) == b'.' {
                    match self.word(at + 1) {
                        Some(segment) => {
                            name.push('.');
                            name.push_str(&segment);
                            at += 2;
                        }
                        None => break,
                    }
                }
            }
            if !name.is_empty() && self.op_byte(at) == b'<' {
                let after = self.skip_balanced(self.pos + at, b"<", b">");
                if let Some(after) = after.filter(|&after| self.op_byte_at(after) == b'(') {
                    // The call is stamped where the class name is, the way the
                    // CST writes it: a type argument list may run over several
                    // lines and its own line is not the statement's.
                    let line = self.toks[self.pos + 1].line;
                    self.pos = after;
                    self.chain(out, String::new(), name, line);
                    return;
                }
            }
        }
        // Scala's `new ConcurrentHashMap[String, X]` with no argument list is a
        // constructor call: the type arguments sit between the class name and
        // the call. The CST writes an anonymous call there, where the lexer read
        // the bare class name, which names the class and not the instance built.
        // Only when the constructor ends its statement: `new ArrayBuffer[T] ++=
        // xs` continues with an operator, and a class body or mixin is not this.
        if word == "new" && self.lang.tag == "SCALA" && self.word(1).is_some() && self.op_byte(2) == b'[' {
            if let Some(after) = self.skip_balanced(self.pos + 2, b"[", b"]") {
                let line = self.toks[self.pos + 1].line;
                let ends = self.toks.get(after).map_or(true, |t| t.line != line)
                    || matches!(self.op_byte_at(after), b';' | b')' | b'}' | b',');
                let mixin = matches!(self.word(after - self.pos).as_deref(), Some("with" | "extends"));
                if ends && !mixin {
                    let name = self.word(1).unwrap_or_default();
                    self.pos = after;
                    let id = self.new_call(name, line);
                    out.push_str(&format!("[\"c\",{id},0,[]]"));
                    return;
                }
            }
        }
        // `new Fab;` with no parentheses is still a constructor call: the
        // grammar writes the call, the lexer dropped `new` as layout and left
        // the callee standing as a name. `new.target` is not a call, and a
        // dotted or parenthesised callee keeps the old path.
        // `<` is the fourth way a constructor has something after its callee:
        // `new Map<keyof Events, Array<Handler<any>>>()` writes type arguments,
        // which are erased at runtime. Read as the no-parenthesis form, the
        // call was emitted with no arguments and the type argument list was
        // read as a value of its own, so the statement carried a merge the CST
        // never writes.
        if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX")
            && word == "new"
            && self.op_byte(1) != b'.'
            && self.op_byte(1) != b'('
            && self.word(1).is_some()
            && self.op_byte(2) != b'.'
            && self.op_byte(2) != b'('
            && self.op_byte(2) != b'['
            && self.op_byte(2) != b'<'
        {
            let name = self.word(1).unwrap_or_default();
            let target = self.toks[self.pos + 1].line;
            self.pos += 2;
            // `new Map<keyof Events | '*', Array<Handler<any>>>()`: TypeScript
            // type arguments sit between the callee and its argument list, and
            // read as a value they put the type's words (`keyof`, `Events`) in
            // the record where the CST has one call and nothing else. The
            // group after them is that call's arguments, so it is read here.
            if matches!(self.lang.tag, "TS" | "TSX") && self.is_op(0, b"<") {
                if let Some(after) = self.skip_ts_type_args(self.pos) {
                    // The call sits on the callee's line, the way the CST
                    // writes it: the type list may run over several lines and
                    // the argument list opens on another one, and a call
                    // stamped with the argument's line is a call the CST does
                    // not have.
                    self.pos = after + 1;
                    let id = self.new_call(name.clone(), target);
                    let mut args = String::new();
                    self.list(&mut args, b')', true);
                    let value = format!("[\"c\",{id},0,[{args}]]");
                    self.chain(out, value, String::new(), target);
                    return;
                }
            }
            let id = self.new_call(name, target);
            out.push_str(&format!("[\"c\",{id},0,[]]"));
            return;
        }
        // `f(function (st) { ... })`: a function expression is a value, and the
        // CST records it as one constant. Read as a name, `function` became a
        // call whose arguments were its parameter list, and the statement was
        // blamed for a call the source never made.
        if word == "function" && self.lang.defs.contains(&word.as_str()) {
            self.pos += 1;
            if self.op_byte(0) == b'*' {
                self.pos += 1;
            }
            if self.word(0).is_some() {
                self.pos += 1;
            }
            if self.op_byte(0) == b'(' {
                self.pos += 1;
                let mut params = String::new();
                self.list(&mut params, b')', false);
            }
            if self.op_byte(0) == b'{' {
                let mut depth = 0usize;
                loop {
                    let Some(token) = self.tok(0) else { break };
                    let (kind, start, end) = (token.kind, token.start as usize, token.end as usize);
                    self.pos += 1;
                    if kind == Kind::Op {
                        match &self.src[start..end] {
                            b"{" => depth += 1,
                            b"}" => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                }
            } else if self.tok(0).is_some_and(|t| t.kind == Kind::Lambda) {
                self.pos += 1;
            }
            self.chain(out, "0".to_string(), String::new(), line);
            return;
        }
        // `{} as Record<string, number>`: a type assertion's type is not a
        // value. `as` is already noise, but the type that followed it was read
        // like an expression, so the lexer's value carried the type arguments
        // while the CST writes only the value being cast.
        if matches!(self.lang.tag, "TS" | "TSX") && word == "as" {
            self.pos += 1;
            self.skip_type();
            return;
        }
        // `b'A'` / `b"…"` (and raw `br"…"`): a byte literal is one constant.
        // The lexer read the prefix as a name and merged it with the literal,
        // so the value was `m:[n:b,0]` where the CST writes the constant 0.
        if self.lang.tag == "RS" && matches!(word.as_str(), "b" | "br") {
            if let (Some(current), Some(next)) = (self.tok(0), self.tok(1)) {
                if next.kind == Kind::Str && current.end == next.start {
                    self.pos += 1;
                    return;
                }
            }
        }
        // `pub(crate) meter: T`: the visibility is not part of the field. `pub`
        // is already noise, but the parenthesised group survived it and its
        // constant became a member of the merge - the CST writes neither.
        if self.lang.tag == "RS" && word == "pub" && self.is_op(1, b"(") {
            self.pos += 1;
            let mut depth = 0usize;
            loop {
                let Some(token) = self.tok(0) else { break };
                let (kind, start, end) = (token.kind, token.start as usize, token.end as usize);
                self.pos += 1;
                if kind == Kind::Op {
                    match &self.src[start..end] {
                        b"(" => depth += 1,
                        b")" => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            return;
        }
        // `override fun visitMethod(...): MethodVisitor = ...`, `fun(x: Int) = x`:
        // in Kotlin `fun` introduces a function declaration or anonymous
        // function, never a call. Left to `chain()`, the declared name was
        // read as a callee (`call visitMethod` inside `object : ... { ... }`).
        // Checked before `noise` because `"fun"` is in `NOISE`.
        if self.lang.tag == "KT" && word == "fun" {
            self.pos += 1;
            self.skip_kt_fun_header();
            return;
        }
        if self.lang.tag == "ML" {
            // `let f x y =`, `fun x y ->`: the names are bound, not applied.
            if matches!(word.as_str(), "let" | "and" | "fun" | "method") {
                self.ml_binding_head(word == "fun");
                return;
            }
            if self.ml_annotation() {
                return;
            }
        }
        // Swift's `defer { … }` is a statement keyword, never a name: the CST
        // writes the block's calls and nothing for the word itself.
        let go_word = match word.as_str() {
            "go" => !matches!(self.lang.tag, "GO" | "SH"),
            "defer" => !matches!(self.lang.tag, "GO" | "SWIFT"),
            // `pub.X.Bytes()`: `pub` is Rust's visibility keyword and an ordinary
            // name in Go. Skipped, the first segment of the receiver vanished
            // (`c(n:X;[])` where the CST writes `pub.X`) (jwk.go: 2 rows).
            "pub" => self.lang.tag == "GO",
            _ => false,
        };
        // `typeof(Foo<,>)` in C#: an open generic names its type and nothing
        // else. Read as a parenthesized group, the commas inside `<,>` split the
        // argument into `Foo<` and `>`, and the empty slots became constant 0s
        // the CST never writes; the CST names the type alone (`n:Foo`), as it
        // does for `typeof(Foo)`. Only a bare name with empty slots is taken.
        if self.lang.tag == "CS" && word == "typeof" && self.op_byte(1) == b'(' {
            if let Some(after) = self.cs_open_generic_typeof() {
                let line = self.toks[self.pos].line;
                let name = self.word(2).unwrap_or_default();
                self.pos = after;
                self.chain(out, String::new(), name, line);
                return;
            }
        }
        // `new` is a keyword in the JavaScript family and an ordinary name in
        // Rust: reading it as noise left `new.is_none()` calling nothing, and
        // the record differed by a constant that was never there.
        let js_family = matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX");
        let noise = if js_family {
            // `async(callback)(null, x)`: `async` is an ordinary name being
            // called, and reading it as noise left the call with no callee
            // (the first argument was recorded instead). Only an arrow head
            // (`async (x) => …`) is a keyword that names nothing.
            // `new.target` is a meta-property: `new` is its receiver, not an
            // operator. Dropped as noise, the record named a bare `target` the
            // source never reads, where the CST names `new.target` (node's
            // util.js `ReflectConstruct(fn, args, new.target)`).
            JS_NOISE.contains(&word.as_str())
                && !(word == "async" && self.async_is_a_name())
                && !(word == "new" && self.op_byte(1) == b'.')
                && !(word == "as" && self.as_is_a_name())
        } else if self.lang.tag == "PY" {
            PY_NOISE.contains(&word.as_str())
        } else if self.lang.tag == "KT" {
            KT_NOISE.contains(&word.as_str())
        } else if self.lang.tag == "RS" {
            // `async move { … }` / `move ||`: `move` names a closure, not a
            // binding; the CST writes no value for it.
            RS_NOISE.contains(&word.as_str())
        } else if self.lang.tag == "GO" {
            GO_NOISE.contains(&word.as_str())
        } else if self.lang.tag == "ZIG" {
            // Zig `if (cond) (expr)` / `while (cond) (expr)`: the parenthesised
            // condition is followed by the branch expression, never a call on
            // the condition itself. Reading `(cond)` via `list()` without
            // `chain()` stops a following `(expr)` from becoming a call.
            if matches!(word.as_str(), "if" | "while" | "switch") && self.op_byte(1) == b'(' {
                self.pos += 2;
                let mut items = String::new();
                let count = self.list(&mut items, b')', false);
                match count {
                    0 => {}
                    1 => out.push_str(&items),
                    _ => out.push_str(&format!("[\"t\",[{items}]]")),
                }
                return;
            }
            ZIG_NOISE.contains(&word.as_str())
        } else if self.lang.tag == "ML" {
            ML_NOISE.contains(&word.as_str())
        } else {
            // Swift's `try` marks a throwing call and names no value: the CST
            // writes `try build()` as the call alone, so the word is noise here.
            // C#'s `checked` / `unchecked` are operator keywords that wrap an
            // expression in parentheses without being a call; `default(T)` is
            // a default-value expression rather than a call to `default`.
            // `Var var = (Var) value; gen.push(var.ns.name.toString())`: `var` is
            // a reserved type name in Java, not a keyword, so a variable called
            // `var` is read through its members like any other receiver.
            ((NOISE.contains(&word.as_str())
                && !(self.lang.tag == "CS" && (word == "lambda" || (word == "async" && self.async_is_a_name()))))
                && !(self.lang.tag == "JAVA" && matches!(word.as_str(), "my" | "local" | "our" | "let"))
                && !(self.lang.tag == "JAVA" && word == "var" && self.op_byte(1) == b'.')
                // `in` and `ref` are ordinary Java identifiers: the shared list
                // carries them for JS/Python/Rust (`for (k in o)`, `x in y`,
                // `&ref x`). Dropped as noise, `in.length` read as `length` and
                // `ref.discovered` as `discovered`, so a file that used either
                // as a variable lost its receiver (11 rows, 7 files).
                && !(self.lang.tag == "JAVA" && matches!(word.as_str(), "in" | "ref"))
                // SQL trigger conditions reference the transition row via
                // `NEW.col`: `new` is a record receiver here, not a constructor.
                && !(self.lang.tag == "SQL" && word == "new" && self.op_byte(1) == b'.'))
                || (self.lang.tag == "SWIFT" && word == "try")
                // `s -> { synchronized (lock) { … } }`: a block read as part of
                // a value brings its statements' keywords along. They are
                // reserved, so none is ever a name or a callee.
                || (self.lang.tag == "JAVA"
                    && matches!(word.as_str(), "try" | "finally" | "synchronized" | "while" | "switch" | "assert"))
                || (self.lang.tag == "CS" && matches!(word.as_str(), "checked" | "unchecked"))
                // `public static X operator !(X b) { … }`: `operator` is the keyword
                // that introduces an operator overload, and the operator after it is
                // its name. Read as a callee, the header filed a call to `operator`
                // the CST never writes (AvaloniaProperty, IndexerDescriptor,
                // ExpressionVariant, Constraint). The word can never name a value in C#.
                || (self.lang.tag == "CS" && word == "operator")
                || (self.lang.tag == "CS" && word == "default" && self.op_byte(1) == b'(')
                // `make(chan (chan acceptResponse))`: `chan` is Go's channel
                // type keyword, and a parenthesised element type after it is
                // not a call to `chan`.
                || (self.lang.tag == "GO" && word == "chan")
                // `yield from $gen;`: `from` is the yield's keyword, not a callee.
                // Read as one, the lexer filed a call the CST (a yield_expression)
                // never writes, and the file fell back
                // (laravel Collections/LazyCollection.php:502).
                || (self.lang.tag == "PAS"
                    && matches!(
                        word.as_str(),
                        "xor" | "mod" | "div" | "shl" | "shr" | "case" | "class" | "procedure"
                            | "function" | "begin" | "until" | "while" | "with" | "repeat"
                    ))
                || (self.lang.tag == "PHP"
                    && word == "from"
                    && self.pos > 0
                    && self.toks[self.pos - 1].kind == Kind::Ident
                    && lexeme(self.src, &self.toks[self.pos - 1], self.lang) == "yield")
        };
        if noise && !go_word {
            self.pos += 1;
            return;
        }
        // Swift's `guard` is a keyword that opens a condition, never a name: the
        // CST writes the condition's values and nothing for the word itself, so
        // `guard a <= b else` must not file `n:guard` with them.
        if self.lang.tag == "SWIFT" && word == "guard" {
            self.pos += 1;
            return;
        }
        // Swift's `any`/`some` qualify the type that follows (`(any P).self`):
        // the modifier names no value, and the CST writes only the type name, so
        // reading both words made the value two names the source never had.
        // Only an identifier on the same line is a type being qualified —
        // `any.map { … }` and `let any = 1` keep the word as a name.
        if self.lang.tag == "SWIFT"
            && matches!(word.as_str(), "any" | "some")
            && self.tok(1).is_some_and(|token| token.kind == Kind::Ident && token.line == self.toks[self.pos].line)
        {
            self.pos += 1;
            return;
        }
        // Swift's `throws` / `throws(Err)` is an effect specifier, never a
        // value or a call: `{ () throws(Err) in ... }` and `do throws(Err) {`
        // annotate the closure or block's error type, not a callee named
        // `throws`.
        if self.lang.tag == "SWIFT" && word == "throws" {
            self.pos += 1;
            if self.op_byte(0) == b'(' {
                if let Some(after) = self.skip_balanced(self.pos, b"(", b")") {
                    self.pos = after;
                }
            }
            return;
        }
        // `private nonisolated(unsafe) var value`: `nonisolated` is a Swift
        // declaration modifier and `(unsafe)` its argument, so neither is a
        // call. The CST still writes a call here, a separate grammar gap.
        if self.lang.tag == "SWIFT" && word == "nonisolated" && self.op_byte(1) == b'(' && self.word(2).is_some() && self.op_byte(3) == b')' {
            self.pos += 4;
            return;
        }
        // A C declaration's specifiers are not values. `static int h(int x);`
        // read `static` as a name, `LUAI_FUNC const TValue *luaH_getnum(..)`
        // read the annotation macro, and `extern hidden void j(int);` read
        // both; the CST writes the type and the declared name and nothing else,
        // so each was a name the source never had as a value (c corpus).
        if matches!(self.lang.tag, "C" | "CPP") && self.c_specifier(&word) {
            self.pos += 1;
            return;
        }
        // `decltype(f(x))`, `noexcept(a.b())`: a keyword that asks something
        // about the expression in its brackets. It is called by nobody.
        if self.lang.tag == "CPP"
            && matches!(word.as_str(), "decltype" | "noexcept" | "alignas" | "alignof")
            && (self.op_byte(1) == b'(' || word == "noexcept")
        {
            self.pos += 1;
            return;
        }
        // `typename T::value_type`, `x.template get<int>()`: a hint for the
        // parser about the name that follows.
        if self.lang.tag == "CPP" && matches!(word.as_str(), "typename" | "template") {
            self.pos += 1;
            return;
        }
        self.pos += 1;
        // `break (Operation::Read(Err(e)), buf);` (tokio fs/file.rs): in Rust
        // `break` carries the loop's value, and a parenthesised value is a
        // tuple, not arguments. Left to `chain()` it filed a call to `break`
        // the CST never writes; the word stays a name, as in `break a(x)`, and
        // the group is read next as the value.
        if self.lang.tag == "RS" && word == "break" && self.op_byte(0) == b'(' {
            out.push_str("[\"n\",\"break\"]");
            return;
        }
        // `break 'outer (a, b);`: the same tuple after a loop label. The label
        // is read as the word after its quote, and a label or lifetime is never
        // a callee, so the group is the value, as above, not its arguments.
        if self.lang.tag == "RS"
            && self.op_byte(0) == b'('
            && self.toks[self.pos - 1].start > 0
            && self.src[self.toks[self.pos - 1].start as usize - 1] == b'\''
        {
            out.push_str("[\"n\",");
            push_string(out, &word);
            out.push(']');
            return;
        }
        // `strings.FieldsFunc(line, func(r rune) bool { … })`: in Go `func`
        // introduces a function literal or type, never a call. Left to
        // `chain()` it read the parameter list as arguments to a callee named
        // `func`, adding a call atom the CST never writes.
        if self.lang.tag == "GO" && word == "func" && self.op_byte(0) == b'(' {
            return;
        }
        // `(map[string]string)(nil)`: `map[K]V` is a type, and a type is not a
        // value. Its words read as names (`map`, `string`) on the conversion.
        if self.lang.tag == "GO" && word == "map" && self.op_byte(0) == b'[' {
            self.skip_type();
            return;
        }
        // `private (A, B) _f;`, `private readonly (A, B) _f;`,
        // `protected abstract (A, B) M();`, `delegate(object s, EventArgs a) {}`:
        // C# visibility/member modifiers before a tuple type and `delegate`
        // before an anonymous method's parameter list are keywords, never
        // callees. Left to `chain()`, the lexer read the keyword as a call
        // whose arguments were the tuple elements or parameter list.
        if self.lang.tag == "CS"
            && matches!(
                word.as_str(),
                "private"
                    | "protected"
                    | "public"
                    | "internal"
                    | "readonly"
                    | "static"
                    | "abstract"
                    | "virtual"
                    | "override"
                    | "sealed"
                    | "extern"
                    | "partial"
                    | "volatile"
                    | "delegate"
            )
            && self.op_byte(0) == b'('
        {
            return;
        }
        // `public delegate int MyDelegate(int x);` and `static extern int kill(int pid);`:
        // a C# delegate or extern declaration is not a call to `MyDelegate` or `kill`.
        // Stop reading the declaration header so `chain()` does not emit the declared
        // name as a call.
        if self.lang.tag == "CS" && !verbatim && matches!(word.as_str(), "delegate" | "extern") {
            self.pos = self.toks.len();
            return;
        }
        // `typealias H = suspend (Int) -> Unit`, `val w: suspend C.() -> Unit`:
        // a suspend function *type*. The group is its parameter list and the
        // type after `->` is its result, so the construct names no value at all;
        // read as a call it invented a callee called `suspend` in every file
        // that wrote one.
        if self.lang.tag == "KT" && word == "suspend" && self.op_byte(0) == b'(' {
            self.pos += 1;
            let mut params = String::new();
            self.list(&mut params, b')', false);
            if self.is_op(0, b"->") {
                self.pos += 1;
                while let Some(token) = self.tok(0) {
                    let op = if token.kind == Kind::Op { self.src[token.start as usize..token.end as usize].to_vec() } else { Vec::new() };
                    let is_type = token.kind == Kind::Ident || matches!(op.as_slice(), b"?" | b"." | b"::" | b"<");
                    if !is_type {
                        break;
                    }
                    self.pos += 1;
                }
            }
            return;
        }
        // `pick: fn(&Corners) -> f64`: a function *type*. `fn` is a keyword that
        // names no value, its parentheses are a parameter list, and the type
        // after `->` is a type. Read as a value chain the two words `fn` and
        // `f64` reached the record as a name, and the CST — which writes the
        // parameter's type name and nothing else — was blamed for them.
        if self.lang.tag == "RS" && word == "fn" && self.op_byte(0) == b'(' {
            self.pos += 1;
            let mut params = String::new();
            self.list(&mut params, b')', false);
            if self.is_op(0, b"->") {
                self.pos += 2;
                let mut depth = 0usize;
                while let Some(token) = self.tok(0) {
                    if token.kind == Kind::Op {
                        let raw = &self.src[token.start as usize..token.end as usize];
                        match raw {
                            b"(" | b"[" | b"<" => depth += 1,
                            b">" => {
                                if depth == 0 {
                                    break;
                                }
                                depth -= 1;
                            }
                            b"{" | b")" | b"]" | b"}" | b"," | b";" | b"=" | b"|" if depth == 0 => break,
                            _ => {}
                        }
                    }
                    self.pos += 1;
                }
            }
            return;
        }
        // `await import('./x.js')`: a dynamic import is a module load, not a
        // call. The CST records no call for it, and the lexer's `import` call
        // lost 12 js files; the value it produces is its argument group.
        if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX") && word == "import" && self.op_byte(0) == b'(' {
            let mut value = String::new();
            self.group(&mut value);
            out.push_str(&value);
            return;
        }
        if self.lang.arg_words.contains(&word.as_str()) {
            out.push_str("[\"n\",\"_\"]");
            return;
        }
        // Swift's `true`, `false` and `nil` are literals, not names: the CST
        // writes each as the constant 0, so the one-pass reader must not file
        // `n:true` for `isFixedLengthCollection: true`, or `n:nil` for `(nil)`.
        if self.lang.tag == "SWIFT" && matches!(word.as_str(), "true" | "false" | "nil") && self.op_byte(0) != b'.' {
            out.push('0');
            return;
        }
        // `++i` and `i++`: an increment is not a read of the variable, and the
        // CST writes the whole update expression as a constant. Reading the
        // name here made the file lose a value the source never produced.
        // `++this.counter` increments a member, not a name: the CST reads the
        // path, so only a bare operand is written as the constant.
        if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX" | "KT")
            && self.op_byte(0) != b'.'
            && (self.increment_token(-2) || self.increment_token(0))
        {
            out.push('0');
            return;
        }
        // Swift's `@convention(c)` and `@convention(block)` are type attributes:
        // the parentheses name the convention, not a call. The CST writes none
        // (`_type_attribute: "@" _name`), so the one-pass reader must not file
        // a `convention` call for every such typealias.
        if self.lang.tag == "SWIFT"
            && word == "convention"
            && self.op_byte(0) == b'('
            && self.pos >= 2
            && self.raw_is(&self.toks[self.pos - 2], b"@")
        {
            if let Some(after) = self.skip_balanced(self.pos, b"(", b")") {
                // The function type's parameter list follows the attribute:
                // `(UnsafeMutablePointer<T>) -> Int`. It is a type, not the
                // arguments of a call on the attribute's value.
                self.pos = after;
                if self.op_byte(0) == b'(' {
                    if let Some(params) = self.skip_balanced(self.pos, b"(", b")") {
                        self.pos = params;
                    }
                }
                out.push('0');
                return;
            }
        }
        // Rust has no `this` keyword. The CST keeps the word in a path
        // (`this::this_type(cont)`) and in a parameter (`(*this).base`), but
        // writes a field access on it as the receiver (`let this =
        // self.project(); this.done` -> `self.done`), so only a `this`
        // directly before `.` is read as the receiver.
        let this_is_receiver = word == "this" && !verbatim && (self.lang.tag != "RS" || self.is_op(0, b"."));
        let head = if this_is_receiver || word == "self" || (!self.receiver.is_empty() && word == self.receiver) {
            "self".to_string()
        } else if self.lang.tag == "SWIFT"
            && self.op_byte(0) != b'('
            && self.pos >= 2
            && self.raw_is(&self.toks[self.pos - 2], b"#")
            && self.toks[self.pos - 2].end == self.toks[self.pos - 1].start
        {
            // Swift's `#function`, `#file`, `#line`, `#column`, `#dsohandle` are
            // `#`-prefixed special literals: the CST names them with their `#`,
            // while the lexer split `#` off as an operator and read `function`.
            format!("#{word}")
        } else {
            word
        };
        // `returns() implies (condition)`, `a shl (b)`: in Kotlin an infix
        // function whose right operand is parenthesised is an infix expression,
        // not a call to `implies(...)` or `shl(...)`. Leave the `(` for
        // `group()` so both readers record the name and the operand without a
        // spurious call.
        // `return@lazy (x)` names the lambda it leaves, and calls nothing.
        if self.lang.tag == "KT" && self.op_byte(0) == b'(' && (self.kt_infix_before(self.pos - 1) || self.kt_label(self.pos - 1)) {
            out.push_str("[\"n\",");
            push_string(out, &head);
            out.push(']');
            return;
        }
        if self.lang.tag == "CS" {
            if let Some(end) = self.cs_uncalled_name() {
                out.push_str(&names_form(&self.cs_type_names(self.pos - 1, end)));
                self.pos = end;
                return;
            }
        }
        self.chain(out, String::new(), head, line);
        if self.lang.command_calls || self.lang.apply_calls {
            self.juxtaposed(out, close, line, ident_start);
        }
    }

    /// Whether the name in front of `at` is the type of a test or a cast:
    /// `x is Key<*, *>`, `x as? Map.Entry<K, V>`.
    fn kt_cast_type(&self, at: usize) -> bool {
        let mut first = at.saturating_sub(1);
        while first >= 2 && self.raw_is(&self.toks[first - 1], b".") {
            first -= 2;
        }
        let mut words = self.toks[..first].iter().rev().skip_while(|token| self.raw_is(token, b"?"));
        words.next().is_some_and(|token| token.kind == Kind::Ident && (self.raw_is(token, b"is") || self.raw_is(token, b"as")))
    }

    /// Whether the word at `at` is the label of a jump, `return@label`.
    fn kt_label(&self, at: usize) -> bool {
        at >= 1 && {
            let sign = &self.toks[at - 1];
            self.raw_is(sign, b"@") && self.src[..sign.start as usize].last().is_some_and(|b| b.is_ascii_alphanumeric())
        }
    }

    /// Whether the parenthesis at `at` holds the head of `if (…)` or a loop.
    /// Read from the source: the keyword may be cut off the statement already.
    fn kt_head_parens(&self, at: usize) -> bool {
        let before = self.src[..self.toks[at].start as usize].trim_ascii_end();
        [&b"if"[..], b"for", b"while", b"catch", b"when"].iter().any(|word| {
            before.strip_suffix(*word).is_some_and(|rest| !rest.last().is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_'))
        })
    }

    /// `object : Serializable, FormatterFunc { … }`: a Kotlin object expression
    /// is one value that names its supertypes. The body is not part of the
    /// value, and the commas between the supertypes do not split it.
    fn kt_object_value(&mut self) -> Option<String> {
        let mut parts = String::new();
        parts.push_str("[\"n\",");
        push_string(&mut parts, "object");
        parts.push(']');
        let named = self.op_byte(1) == b':';
        let mut at = self.pos + if named { 2 } else { 1 };
        while named {
            let Some(token) = self.toks.get(at) else { break };
            if token.kind == Kind::Op && self.raw_is(token, b",") {
                at += 1;
                continue;
            }
            // `object : Logger by Factory.get("x")`: the delegate is a value
            // of its own behind the supertypes.
            if self.raw_is(token, b"by") {
                self.pos = at + 1;
                return Some(format!("[\"m\",[{parts}]]"));
            }
            if token.kind != Kind::Ident {
                break;
            }
            let line = token.line;
            let mut name = lexeme(self.src, token, self.lang);
            at += 1;
            while self.toks.get(at).is_some_and(|dot| self.raw_is(dot, b"."))
                && self.toks.get(at + 1).is_some_and(|word| word.kind == Kind::Ident)
            {
                name.push('.');
                name.push_str(&lexeme(self.src, &self.toks[at + 1], self.lang));
                at += 2;
            }
            if self.toks.get(at).is_some_and(|t| t.kind == Kind::Op && self.raw_is(t, b"?")) {
                at += 1;
            }
            if self.toks.get(at).is_some_and(|t| t.kind == Kind::Op && self.raw_is(t, b"<")) {
                at = self.skip_balanced(at, b"<", b">")?;
            }
            // `object : AbstractSet() { … }`: a supertype with arguments is a
            // class that is constructed.
            if self.toks.get(at).is_some_and(|t| t.kind == Kind::Op && self.raw_is(t, b"(")) {
                let after = self.skip_balanced(at, b"(", b")")?;
                let index = self.new_call(name, line);
                parts.push_str(&format!(",[\"c\",{index},0,["));
                self.pos = at + 1;
                self.list(&mut parts, b')', true);
                parts.push_str("]]");
                at = after;
                continue;
            }
            parts.push_str(",[\"n\",");
            push_string(&mut parts, &name);
            parts.push(']');
        }
        if named && !parts.contains("],[") {
            return None;
        }
        self.pos = at;
        if self.op_byte(0) == b'{' {
            self.skip_block();
        }
        Some(format!("[\"m\",[{parts}]]"))
    }

    /// Skip a Kotlin `<...>` type-argument or type-parameter list at `self.pos`.
    fn skip_kt_angles(&mut self) {        if !self.is_op(0, b"<") && !self.is_op(0, b"<<") {
            return;
        }
        let mut depth = 0i32;
        while let Some(token) = self.tok(0) {
            if token.kind == Kind::Op {
                match &self.src[token.start as usize..token.end as usize] {
                    b"<" => depth += 1,
                    b"<<" => depth += 2,
                    b">" => depth -= 1,
                    b">>" => depth -= 2,
                    _ => {}
                }
            }
            self.pos += 1;
            if depth <= 0 {
                break;
            }
        }
    }

    /// Skip a Kotlin `fun` header (type params, receiver/name, parameter list,
    /// and optional `: ReturnType`) so `object : ... { override fun f() = ... }`
    /// does not emit a call for `f` while still walking its body.
    fn skip_kt_fun_header(&mut self) {
        self.skip_kt_angles();
        while let Some(token) = self.tok(0) {
            if token.kind == Kind::Ident || self.is_op(0, b".") || self.is_op(0, b"?") {
                self.pos += 1;
                self.skip_kt_angles();
            } else {
                break;
            }
        }
        if self.op_byte(0) == b'(' {
            if let Some(after) = self.skip_balanced(self.pos, b"(", b")") {
                self.pos = after;
            }
        }
        if self.is_op(0, b":") {
            self.pos += 1;
            let mut depth = 0i32;
            while let Some(token) = self.tok(0) {
                if token.kind == Kind::Op {
                    match &self.src[token.start as usize..token.end as usize] {
                        b"(" | b"[" | b"<" => depth += 1,
                        b"<<" => depth += 2,
                        b")" | b"]" if depth > 0 => depth -= 1,
                        b">" if depth > 0 => depth -= 1,
                        b">>" if depth > 0 => depth -= 2,
                        b"{" | b"=" | b")" | b"]" | b"}" | b"," | b";" if depth <= 0 => break,
                        _ => {}
                    }
                }
                self.pos += 1;
            }
        }
    }

    /// Whether the Kotlin identifier at `ident_pos` sits immediately after a
    /// same-line expression, making `ident (...)` an infix call rather than a
    /// parenthesised function call.
    fn kt_infix_before(&self, ident_pos: usize) -> bool {
        let Some(prev_pos) = ident_pos.checked_sub(1) else {
            return false;
        };
        self.toks[prev_pos].line == self.toks[ident_pos].line && self.kt_is_expr_end(prev_pos)
    }

    /// Whether the token at `pos` ends a Kotlin expression (and is not itself
    /// an infix operator or keyword).
    fn kt_is_expr_end(&self, pos: usize) -> bool {
        let tok = &self.toks[pos];
        match tok.kind {
            Kind::Num | Kind::Str => true,
            // `?: return@lazy emptyList()`: a label ends the jump, not a value.
            Kind::Ident if self.kt_label(pos) => false,
            Kind::Ident => {
                let word = lexeme(self.src, tok, self.lang);
                if matches!(
                    word.as_str(),
                    "return"
                        | "throw"
                        | "else"
                        | "in"
                        | "is"
                        | "as"
                        | "do"
                        | "by"
                        | "where"
                        | "if"
                        | "when"
                        | "try"
                        | "catch"
                        | "finally"
                        | "for"
                        | "while"
                        | "fun"
                        | "val"
                        | "var"
                        | "object"
                        | "class"
                        | "interface"
                        | "typealias"
                        | "import"
                        | "package"
                ) {
                    return false;
                }
                // Two adjacent identifiers on the same line alternate:
                // `expr infix_op expr ...`. If `pos - 1` ended an expression on
                // the same line, then `pos` is an infix operator, not an
                // expression end. The block of `run { … } shouldBe list(3)` is
                // a statement of its own, so its brace is read from the source.
                let before = &self.src[..tok.start as usize];
                let gap = before.iter().rev().take_while(|b| matches!(b, b' ' | b'\t')).count();
                !(pos == 0 && before[..before.len() - gap].ends_with(b"}")) && !pos
                    .checked_sub(1)
                    .is_some_and(|prev| self.toks[prev].line == tok.line && self.kt_is_expr_end(prev))
            }
            Kind::Op => {
                let raw = &self.src[tok.start as usize..tok.end as usize];
                if raw == b"]" || raw == b"}" || (raw == b"!" && pos > 0 && self.raw_is(&self.toks[pos - 1], b"!")) {
                    return true;
                }
                if raw != b")" {
                    return false;
                }
                let mut depth = 0usize;
                let mut j = pos;
                loop {
                    let t = &self.toks[j];
                    if t.kind == Kind::Op {
                        let r = &self.src[t.start as usize..t.end as usize];
                        if r == b")" {
                            depth += 1;
                        } else if r == b"(" {
                            depth -= 1;
                            if depth == 0 {
                                let annotates = j >= 2
                                    && self.toks[j - 1].kind == Kind::Ident
                                    && self.raw_is(&self.toks[j - 2], b"@");
                                return !annotates && !self.kt_head_parens(j);
                            }
                        }
                    }
                    if j == 0 {
                        return false;
                    }
                    j -= 1;
                }
            }
            _ => false,
        }
    }

    /// `system "ls"` and `f x y`: the name just emitted was a call after all.
    /// Skip an OCaml binding head at the cursor: `let f x (y, z) : t =` up to
    /// its `=`, `fun x y ->` up to its arrow. Only the default of an optional
    /// parameter, `?(x = f y)`, is an expression, and its calls are kept.
    fn ml_binding_head(&mut self, function: bool) {
        self.pos += 1;
        let mut open = Vec::new();
        while let Some(token) = self.tok(0) {
            let raw = &self.src[token.start as usize..token.end as usize];
            if token.kind == Kind::Ident {
                if open.is_empty() && matches!(raw, b"in" | b"open" | b"module" | b"exception") {
                    return;
                }
            } else if token.kind == Kind::Op {
                match raw {
                    b"(" | b"[" | b"{" => open.push(raw[0]),
                    b")" | b"]" | b"}" => {
                        if open.pop().is_none() {
                            return;
                        }
                    }
                    b"=" if open.last() == Some(&b'(') => {
                        self.pos += 1;
                        let mut default = String::new();
                        self.list(&mut default, b')', true);
                        open.pop();
                        continue;
                    }
                    b"=" | b"->" if open.is_empty() && function == (raw == b"->") => {
                        self.pos += 1;
                        return;
                    }
                    _ => {}
                }
            }
            self.pos += 1;
        }
    }

    /// Skip the name an OCaml attribute or extension node opens with. An
    /// attribute, `[@@deprecated "..."]`, says nothing the program computes and
    /// goes whole; an extension, `[%expr e]` or `match%lwt e with`, holds code.
    fn ml_annotation(&mut self) -> bool {
        let start = self.toks[self.pos].start as usize;
        let sigils = self.src[..start].iter().rev().take_while(|byte| matches!(**byte, b'@' | b'%')).count();
        let Some(before) = (start - sigils).checked_sub(1).filter(|_| sigils > 0) else { return false };
        let in_brackets = self.src[before] == b'[';
        if in_brackets && self.src[start - 1] == b'@' {
            let mut depth = 0usize;
            while self.pos < self.toks.len() {
                match self.op_byte(0) {
                    b'[' => depth += 1,
                    b']' if depth == 0 => break,
                    b']' => depth -= 1,
                    _ => {}
                }
                self.pos += 1;
            }
            return true;
        }
        let after_keyword = self.toks[..self.pos]
            .iter()
            .rfind(|token| token.kind == Kind::Ident)
            .is_some_and(|token| token.end as usize == before + 1 && ML_NOISE.contains(&lexeme(self.src, token, self.lang).as_str()));
        if self.src[start - 1] != b'%' || !(in_brackets || after_keyword) {
            return false;
        }
        self.pos += 1;
        while self.is_op(0, b".") && self.word(1).is_some() {
            self.pos += 2;
        }
        true
    }

    /// Whether the OCaml name that starts at byte `start` is an argument of the
    /// application before it, `x` in `f x (g y)` and in `f ~key:x (g y)`, or a
    /// type variable.
    fn ml_argument(&self, start: usize) -> bool {
        // `'a list`: a type variable is applied to nothing.
        if start > 0 && self.src[start - 1] == b'\'' {
            return true;
        }
        let Some(mut at) = self.toks[..self.pos].iter().rposition(|token| token.start as usize == start) else {
            return false;
        };
        while at > 0 && matches!(self.op_byte_at(at - 1), b'~' | b'?' | b'!' | b'`') {
            at -= 1;
        }
        let Some(before) = at.checked_sub(1).map(|at| &self.toks[at]) else { return false };
        match before.kind {
            Kind::Ident => !ML_NOISE.contains(&lexeme(self.src, before, self.lang).as_str()),
            Kind::Str | Kind::Num => true,
            Kind::Op if self.raw_is(before, b":") => at >= 3 && matches!(self.op_byte_at(at - 3), b'~' | b'?'),
            Kind::Op => [&b")"[..], b"]", b"}"].iter().any(|close| self.raw_is(before, close)),
            _ => false,
        }
    }

    fn juxtaposed(&mut self, out: &mut String, close: u8, line: u32, ident_start: usize) {
        if self.depth >= MAX_EMIT_DEPTH {
            return;
        }
        let Some(next) = self.tok(0) else { return };
        let is_value = matches!(next.kind, Kind::Ident | Kind::Str | Kind::Num)
            || (self.lang.apply_calls && self.op_byte(0) == b'(');
        if !is_value || next.line != line || !out.ends_with("\"]") {
            return;
        }
        if self.lang.tag == "ML" && self.ml_argument(ident_start) {
            return;
        }
        if self.lang.tag == "SH" {
            // `<<EOF` heredoc bodies and `2>&1` / `2>/dev/null` file-descriptor
            // redirections are shell I/O redirections, not command arguments.
            if next.kind == Kind::Str
                && self.src.get(next.start as usize..next.start as usize + 2) == Some(b"<<")
            {
                return;
            }
            if next.kind == Kind::Num
                && matches!(self.src.get(next.end as usize), Some(b'>' | b'<'))
            {
                return;
            }
            // Top-level words of a `for` / `select` header (`for x in a b c; do`)
            // are loop items; only nested `$(...)` groups (`close == b')'`) call.
            if close == 0
                && self.toks.first().is_some_and(|t| {
                    t.kind == Kind::Ident
                        && matches!(&self.src[t.start as usize..t.end as usize], b"for" | b"select")
                })
            {
                return;
            }
            let ident_end = self.toks[self.pos - 1].end as usize;
            // Slash-separated paths (`/usr/bin/env`, `./run.sh`, `>/dev/null`,
            // `a/b`) and colon-joined words (`kube::util::read-array`, `a:b`) are
            // composite shell words (`is_ident == false` in the CST reader, save
            // `zsh/<mod>`), never bare command callees.
            let after_zsh = ident_start >= 4 && &self.src[ident_start - 4..ident_start] == b"zsh/";
            let prev_sep = ident_start > 0
                && matches!(self.src[ident_start - 1], b'/' | b':')
                && !after_zsh;
            let next_sep = matches!(self.src.get(ident_end), Some(b'/' | b':'));
            if prev_sep || next_sep {
                return;
            }
        }
        let noise_list: &[&str] = if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX") {
            &JS_NOISE
        } else if self.lang.tag == "PY" {
            &PY_NOISE
        } else if self.lang.tag == "ML" {
            &ML_NOISE
        } else {
            &NOISE
        };
        if next.kind == Kind::Ident && self.word(0).is_some_and(|word| noise_list.contains(&word.as_str())) {
            return;
        }
        let Some(open) = out.rfind("[\"n\",") else { return };
        let path = out[open + 6..out.len() - 2].to_string();
        if self.lang.tag == "SH" && path.bytes().next().is_some_and(|b| b.is_ascii_digit()) {
            return;
        }
        out.truncate(open);
        let id = self.new_call(path, line);
        let mut args = String::new();
        if self.lang.apply_calls {
            let mut count = 0;
            while let Some(token) = self.tok(0) {
                let atom = matches!(token.kind, Kind::Ident | Kind::Str | Kind::Num) || self.op_byte(0) == b'(';
                // `if f a then ()`: a reserved word ends the application.
                let reserved = self.lang.tag == "ML"
                    && token.kind == Kind::Ident
                    && self.word(0).is_some_and(|word| ML_NOISE.contains(&word.as_str()));
                if !atom || reserved {
                    break;
                }
                let mut value = String::new();
                match token.kind {
                    Kind::Ident => {
                        let word = self.word(0).unwrap_or_default();
                        self.pos += 1;
                        let line = self.toks[self.pos - 1].line;
                        self.chain(&mut value, String::new(), word, line);
                    }
                    Kind::Str => self.string(&mut value),
                    Kind::Num => self.pos += 1,
                    _ => self.group(&mut value),
                }
                if !value.is_empty() {
                    if count > 0 {
                        args.push(',');
                    }
                    args.push_str(&value);
                    count += 1;
                }
            }
        } else {
            self.list(&mut args, close, true);
        }
        out.push_str(&format!("[\"c\",{id},0,[{args}]]"));
    }

    /// A value followed by any run of `.name`, `[index]` and `(args)`.
    /// Whether the `(` at the cursor closes a Rust type rather than a call:
    /// `dyn Fn(..)`, `: Fn(..)`, `impl Fn(..)`, `fn(..)`.
    fn rust_type_group(&self) -> bool {
        let Some(token) = self.pos.checked_sub(2).and_then(|at| self.toks.get(at)) else {
            return false;
        };
        // Only a word that can find nothing else: `:` and `<` also precede a
        // real call (`f: g(x)`, `a < b(1)`), and reading those as types broke
        // 133 corpus files.
        if self.raw_is(token, b"fn") {
            return true;
        }
        matches!(lexeme(self.src, token, self.lang).as_str(), "dyn" | "impl")
    }

    /// The end of `(Class::*)(int, char)` at the cursor.
    fn cpp_function_pointer(&self) -> Option<usize> {
        let mut at = 1;
        while self.word(at).is_some() || self.is_op(at, b"::") {
            at += 1;
        }
        if !(self.is_op(at, b"*") && self.is_op(at + 1, b")") && self.is_op(at + 2, b"(")) {
            return None;
        }
        let mut depth = 0i32;
        for index in self.pos + at + 2..self.toks.len() {
            match self.op_byte_at(index) {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return Some(index + 1);
            }
        }
        None
    }

    /// If `start` opens a TypeScript type-argument list (`<T, U>`) followed by
    /// `(`, return the token index of that `(`.
    fn skip_ts_type_args(&self, start: usize) -> Option<usize> {
        if !self.toks.get(start).is_some_and(|t| t.kind == Kind::Op && self.raw_is(t, b"<")) {
            return None;
        }
        let mut angle = 1usize;
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut brace = 0usize;
        let mut index = start + 1;
        while let Some(token) = self.toks.get(index) {
            if token.kind == Kind::Op {
                let raw = &self.src[token.start as usize..token.end as usize];
                match raw {
                    b"(" => paren += 1,
                    b")" => paren = paren.checked_sub(1)?,
                    b"[" => bracket += 1,
                    b"]" => bracket = bracket.checked_sub(1)?,
                    b"{" => brace += 1,
                    b"}" => brace = brace.checked_sub(1)?,
                    b"<" if paren == 0 && bracket == 0 && brace == 0 => angle += 1,
                    b">" | b">>" | b">>>" if paren == 0 && bracket == 0 && brace == 0 => {
                        angle = angle.checked_sub(raw.len())?;
                        if angle == 0 {
                            // `configure<SpotlessExtension> { … }`: a Kotlin
                            // generic call whose only argument is a trailing
                            // lambda. Read as a comparison the `<…>` became a
                            // member (`m:[n:configure,n:SpotlessExtension]`)
                            // where the CST names the callee alone.
                            let opens_call = match self.toks.get(index + 1) {
                                Some(t) => {
                                    t.kind == Kind::Op
                                        && (self.raw_is(t, b"(") || (self.lang.tag == "KT" && self.raw_is(t, b"{")))
                                }
                                // `configure<SpotlessExtension>` ends the
                                // statement's token slice: the trailing lambda
                                // is the block the statement was split at.
                                None => self.lang.tag == "KT",
                            };
                            return opens_call.then_some(index + 1);
                        }
                    }
                    b";" | b"&&" | b"||" | b"??" | b"==" | b"===" | b"!=" | b"!=="
                    | b"<=" | b">=" | b"+=" | b"-=" | b"*=" | b"/=" | b"%=" | b"="
                        if paren == 0 && bracket == 0 && brace == 0 =>
                    {
                        return None;
                    }
                    _ => {}
                }
            }
            index += 1;
        }
        None
    }

    /// Reads the annotation at the cursor for the call it makes and gives the
    /// index behind it. One that has nothing behind it is a statement of its
    /// own, and is left to be read as one.
    fn kt_annotation(&mut self, close: u8) -> Option<usize> {
        // `return@label (x)`: the sign ends a word and starts no annotation.
        if self.kt_label(self.pos + 1) {
            return Some(self.pos + 2);
        }
        let after = self.kt_annotation_end()?;
        let next = self.toks.get(after)?;
        if next.kind == Kind::Op && close != 0 && self.op_byte_at(after) == close {
            return None;
        }
        let mut at = self.pos + 1;
        let Some(mut path) = self.word(1) else { return Some(after) };
        while self.op_byte_at(at + 1) == b'.' && at + 2 < after {
            path.push('.');
            path.push_str(&lexeme(self.src, &self.toks[at + 2], self.lang));
            at += 2;
        }
        if self.op_byte_at(at + 1) == b'(' {
            let line = self.toks[at].line;
            self.new_call(path, line);
            self.pos = at + 2;
            self.list(&mut String::new(), b')', true);
        }
        Some(after)
    }

    /// The offset just past a Kotlin annotation at the cursor: `@Name`,
    /// `@get:Name`, `@a.b.Name("arg")`, or a bracketed list
    /// `@[Suppress("x") OptIn(Y::class)]`.
    fn kt_annotation_end(&self) -> Option<usize> {
        let text = |token: &Token| -> String {
            String::from_utf8_lossy(&self.src[token.start as usize..token.end as usize]).into_owned()
        };
        let mut index = self.pos + 1;
        let first = self.toks.get(index)?;
        if first.kind == Kind::Op && text(first) == "[" {
            let mut depth = 0usize;
            while let Some(token) = self.toks.get(index) {
                if token.kind == Kind::Op {
                    match text(token).as_str() {
                        "[" => depth += 1,
                        "]" => {
                            depth -= 1;
                            index += 1;
                            if depth == 0 {
                                return Some(index);
                            }
                            continue;
                        }
                        _ => {}
                    }
                }
                index += 1;
            }
            return None;
        }
        let mut named = false;
        while let Some(token) = self.toks.get(index) {
            if token.kind != Kind::Ident {
                break;
            }
            named = true;
            index += 1;
            match self.toks.get(index) {
                Some(op) if op.kind == Kind::Op && matches!(text(op).as_str(), "." | ":") => {
                    index += 1
                }
                _ => break,
            }
        }
        if !named {
            return None;
        }
        if self.toks.get(index).is_some_and(|token| token.kind == Kind::Op && text(token) == "(") {
            let mut depth = 0usize;
            while let Some(token) = self.toks.get(index) {
                if token.kind == Kind::Op {
                    match text(token).as_str() {
                        "(" => depth += 1,
                        ")" => depth -= 1,
                        _ => {}
                    }
                }
                index += 1;
                if depth == 0 {
                    break;
                }
            }
        }
        Some(index)
    }

    /// The dotted name that is all of the group closing in front of the
    /// cursor, and the line it starts on. A subscript in it is no part of the
    /// name, and behind a call or a literal the name starts with its point:
    /// `.P` for `(g(x).P)`.
    fn grouped_name(&self) -> Option<(String, u32)> {
        let close = self.pos.checked_sub(1).filter(|&at| self.op_byte_at(at) == b')')?;
        let mut depth = 0usize;
        let open = (0..=close).rev().find(|&at| {
            match self.op_byte_at(at) {
                b')' | b']' | b'}' => depth += 1,
                b'(' | b'[' | b'{' => depth -= 1,
                _ => {}
            }
            depth == 0
        })?;
        let (mut name, mut word, mut line) = (String::new(), false, 0);
        for (index, token) in self.toks[open + 1..close].iter().enumerate() {
            let byte = if token.kind == Kind::Op { self.src[token.start as usize] } else { 0 };
            match byte {
                b'(' | b'[' | b'{' if depth > 0 || (byte != b'(' && index == 0) || (byte != b'{' && word) => {
                    depth += 1;
                    if byte == b'(' && depth == 1 {
                        name.clear();
                    }
                    word = true;
                }
                b')' | b']' | b'}' if depth > 0 => depth -= 1,
                _ if depth > 0 => {}
                0 if token.kind == Kind::Str && index == 0 => word = true,
                0 if token.kind == Kind::Ident && !word => {
                    name.push_str(&lexeme(self.src, token, self.lang));
                    (word, line) = (true, token.line);
                }
                b'.' if word && self.raw_is(token, b".") => {
                    name.push('.');
                    word = false;
                }
                _ => return None,
            }
        }
        (word && !name.is_empty()).then_some((name, line))
    }

    fn chain(&mut self, out: &mut String, mut value: String, mut path: String, line: u32) {
        let _probe = prof::on().then(|| prof::Probe::enter(5));
        let start = self.pos;
        let mut constructed = None;
        let mut type_arg_line = None;
        let mut generic_callee = false;
        let mut type_names = Vec::new();
        loop {
            // `-> @Suppress("UNCHECKED_CAST") (ReverseOrderComparator as
            // Comparator<T>)`: in Kotlin an annotation decorates an expression
            // as well as a declaration. Read as a value its name became a call
            // the CST never writes (`call Suppress line 302 in reversed`,
            // stdlib Comparisons.kt); the annotated expression is the value and
            // the annotation names nothing. Only in front of a value: a label
            // (`return@f`) follows a word, not an operator.
            if self.lang.tag == "KT"
                && self.is_op(0, b"@")
                && (self.pos == 0 || self.toks[self.pos - 1].kind == Kind::Op)
            {
                if let Some(after) = self.kt_annotation_end() {
                    self.pos = after;
                    continue;
                }
            }
            // `list.<T>get(x)`, `Type::<T>name`: Java writes the type
            // arguments of a call in front of the method's name.
            if self.lang.tag == "JAVA" && (self.is_op(0, b".") || self.is_op(0, b"::")) && self.is_op(1, b"<") {
                if let Some(after) = self.skip_balanced(self.pos + 1, b"<", b">") {
                    if let Some(name) = self.word(after - self.pos) {
                        self.pos = after + 1;
                        path.push('.');
                        path.push_str(&name);
                        continue;
                    }
                }
            }
            // `.collect::<Vec<_>>()`: a turbofish names a type, not a value.
            // Reading its words as names put `Vec` and `_` in the record where
            // the CST has a call and nothing else.
            if self.is_op(0, b"::") && (self.is_op(1, b"<") || self.is_op(1, b"<<")) {
                let opened = self.toks[self.pos].line;
                self.pos += 1;
                // `None::<Vec<Entry<T>>>`: the tokenizer reads `>>` as one
                // operator, and here it closes two lists (`<<` opens two, in
                // `f::<<T as Tr>::Out>`). Counting only a lone `>` never closed
                // such a turbofish, so the skip ran to the end of the statement
                // and took every later argument and call with it.
                let mut depth = 0i32;
                while let Some(token) = self.tok(0) {
                    match &self.src[token.start as usize..token.end as usize] {
                        b"<" => depth += 1,
                        b"<<" => depth += 2,
                        b">" => depth -= 1,
                        b">>" => depth -= 2,
                        _ => {}
                    }
                    self.pos += 1;
                    if depth <= 0 {
                        break;
                    }
                }
                // `transmute::<` newline `A,` newline `>(x)`: the call is
                // written where its name is, which is the line the CST stamps;
                // the parenthesis can be any number of lines further down.
                if self.op_byte(0) == b'(' {
                    type_arg_line = Some(opened);
                }
                continue;
            }
            // `method!!.name` (Kotlin): the assertion changes no name either.
            if self.lang.tag == "KT" && self.op_byte(0) == b'!' && self.op_byte(1) == b'!' {
                self.pos += 2;
                continue;
            }
            // `Array<Any?>::class`, `Iterable<*>::iterator`, `x is Key<*, *>`:
            // what is meant is the type, whatever its arguments are.
            if self.lang.tag == "KT" && self.is_op(0, b"<") {
                if let Some(after) = self.skip_balanced(self.pos, b"<", b">").filter(|&after| {
                    self.toks.get(after).is_some_and(|token| self.raw_is(token, b"::")) || self.kt_cast_type(self.pos)
                }) {
                    self.pos = after;
                    continue;
                }
            }
            // `x!.length`: the non-null assertion is a type marker between the
            // value and its member, and the CST keeps the chain whole.
            if matches!(self.lang.tag, "TS" | "TSX") && self.is_op(0, b"!") {
                self.pos += 1;
                continue;
            }
            // `remainingPath!.count` (Swift) and `row.N_N_Bool!.Value` / `_list![i]` (C#):
            // the postfix force-unwrap / null-forgiving `!` is the same kind of
            // marker before `.`, `[`, or `(`, and ending the value at `!` split
            // the chain into two merged items (`m:[n:_list,t:[n:index]]`).
            if matches!(self.lang.tag, "SWIFT" | "CS")
                && self.is_op(0, b"!")
                && matches!(self.op_byte(1), b'.' | b'[' | b'(')
                // C#'s `where !(x)` negates what follows the word.
                && (self.lang.tag == "SWIFT" || self.toks[self.pos - 1].end == self.toks[self.pos].start)
            {
                self.pos += 1;
                continue;
            }
            // `z.string().brand<"username">()`: TypeScript/Kotlin type arguments before
            // `(` are types, not `< ... >` comparisons or runtime constants.
            if matches!(self.lang.tag, "TS" | "TSX" | "KT" | "SWIFT") && self.is_op(0, b"<") {
                if let Some(after) = self.skip_ts_type_args(self.pos) {
                    type_arg_line = Some(self.toks[self.pos].line);
                    generic_callee = self.lang.tag == "SWIFT";
                    self.pos = after;
                    continue;
                }
            }
            // `parse<Node, 3>(input)`: a C++ call of a template. A cast is no call.
            if self.lang.tag == "CPP" && self.is_op(0, b"<") && !path.is_empty() && !path.ends_with("_cast") {
                if let Some(after) = self.skip_ts_type_args(self.pos) {
                    type_arg_line = Some(self.toks[self.pos].line);
                    self.pos = after;
                    continue;
                }
            }
            // `int (Node::*)(char)`: the type of a pointer to a function.
            if self.lang.tag == "CPP" && self.op_byte(0) == b'(' {
                if let Some(after) = self.cpp_function_pointer() {
                    self.pos = after;
                    continue;
                }
            }
            // `services.Add<IStore, Store>(x)`, `Vector<float>.Zero`: C# type
            // arguments belong to the name in front of them. The types stay in
            // the value, beside the call or the member.
            if self.lang.tag == "CS" && self.is_op(0, b"<") && !path.is_empty() {
                let after = self.cs_type_arguments_end(self.pos);
                if let Some(after) = after.filter(|&after| matches!(self.op_byte_at(after), b'(' | b'.')) {
                    type_names.extend(self.cs_type_names(self.pos, after));
                    type_arg_line = Some(self.toks[self.pos].line);
                    self.pos = after;
                    continue;
                }
            }
            // `this@asList.isEmpty()`: a labelled receiver names the enclosing
            // scope, not a member. Left in the chain the label became part of
            // the callee (`asList.isEmpty`) where the CST names `self.isEmpty`.
            if self.lang.tag == "KT"
                && matches!(path.as_str(), "self" | "super")
                && self.is_op(0, b"@")
                && self.word(1).is_some()
            {
                self.pos += 2;
                continue;
            }
            // `client.borrow()?` newline `.core_client`: in Rust `?` is a
            // postfix operator between the call and its member, and the CST
            // keeps the chain whole. Ending the value there split one chain into
            // two merged items (46 files).
            if self.lang.tag == "RS" && self.is_op(0, b"?") {
                self.pos += 1;
                continue;
            }
            // `start.await.status`: `.await` is the other postfix operator, and
            // it is no more a member than `?` is. Kept as a segment the lexer
            // named `start.await.status` where the CST, which reads through an
            // `await_expression`, names `start.status`.
            if self.lang.tag == "RS" && self.is_op(0, b".") && self.word(1).as_deref() == Some("await") {
                self.pos += 2;
                continue;
            }
            let separator = self.is_op(0, b".")
                // Java's `->` opens a lambda body, Elixir's `->` separates a
                // clause pattern from its body, and OCaml's `->` is a function
                // arrow; read as a member separator they named `key.new`,
                // `_.unquote` or `key.key` where the source has none.
                || (self.is_op(0, b"->") && !matches!(self.lang.tag, "KT" | "JAVA" | "SH" | "ML" | "EX"))
                // Lua has no `::` scope operator: `::name::` is a goto label,
                // and chaining through it glued the next statement's call onto
                // the label's name (`err::post_rpc_event(...)`).
                // Elixir uses `::` for type and bitstring annotations
                // (`day :: non_neg_integer()`, `<<v::binary>>`), never member access.
                || (self.is_op(0, b"::") && !matches!(self.lang.tag, "SH" | "LUA" | "EX"))
                || self.is_op(0, b"?.")
                || (self.is_op(0, b":") && self.op_byte(2) == b'(' && self.lang.tag == "LUA");
            if separator {
                // `a?.()`: the optional chain is a call with no member name
                // between the separator and the parenthesis. Leaving it to be
                // rescanned as an operator made the lexer read the whole thing
                // as the name `a`, so the call the CST records was lost.
                if self.is_op(0, b"?.") && self.op_byte(1) == b'(' {
                    self.pos += 1;
                    continue;
                }
                // `a?.[1]`: the CST keeps the name and drops the optional
                // subscript entirely (`a?.[i].x` is `a.x`, with no `i`), while
                // the lexer read the bracket as a display and the name as a
                // value the source never had.
                if self.is_op(0, b"?.") && self.op_byte(1) == b'[' {
                    self.pos += 2;
                    let mut index = String::new();
                    self.list(&mut index, b']', false);
                    continue;
                }
                // `want.1.targets`: a tuple field's name is a number, and the
                // chain keeps it — the CST writes `want.1.targets` while the
                // lexer ended the name at `want` and left `1` as a constant of
                // its own (ten corpus files and this repository's own guard).
                if self.is_op(0, b".")
                    && self.tok(1).is_some_and(|token| token.kind == Kind::Num)
                    && (self.is_op(2, b".") || self.is_op(2, b"::"))
                {
                    let token = &self.toks[self.pos + 1];
                    let number = &self.src[token.start as usize..token.end as usize];
                    self.pos += 2;
                    path.push('.');
                    path.push_str(std::str::from_utf8(number).unwrap_or("0"));
                    continue;
                }
                // `it->~Node()` calls the destructor, not the constructor.
                if self.lang.tag == "CPP" && self.is_op(1, b"~") {
                    if let Some(name) = self.word(2) {
                        self.pos += 3;
                        path.push_str(".~");
                        path.push_str(&name);
                        continue;
                    }
                }
                // `T::template rebind<U>()`: the word only says what `<` is.
                if self.lang.tag == "CPP" && self.word(1).as_deref() == Some("template") {
                    if let Some(name) = self.word(2) {
                        self.pos += 3;
                        path.push('.');
                        path.push_str(&name);
                        continue;
                    }
                }
                if let Some(name) = self.word(1) {
                    self.pos += 2;
                    path.push('.');
                    // The CST names a private member without its hash; the
                    // hash is how the source spells the name, not part of it.
                    path.push_str(name.trim_start_matches('#'));
                    continue;
                }
                if path.is_empty() && self.is_op(0, b".") && self.tok(1).is_some_and(|t| t.kind == Kind::Num) {
                    self.pos += 2;
                    continue;
                }
            }
            if self.op_byte(0) == b'[' {
                let opened = self.toks[self.pos].line;
                self.pos += 1;
                let mut index = String::new();
                self.list(&mut index, b']', false);
                // `OrderedSet[` newline `str` newline `]()`: the call stands
                // where its name does.
                if self.lang.tag == "PY" && !path.is_empty() && self.op_byte(0) == b'(' {
                    type_arg_line = Some(opened);
                }
                continue;
            }
            // OCaml applies by juxtaposition, and a group is one more argument
            // (`min (f x) (g y)`): `juxtaposed` reads them together.
            // A Kotlin or Go argument list starts on the line its callee ends
            // on: a parenthesis below it opens the next statement.
            if matches!(self.lang.tag, "KT" | "GO")
                && self.op_byte(0) == b'('
                && self.pos > 0
                && self.toks[self.pos - 1].line < self.toks[self.pos].line
            {
                break;
            }
            if self.op_byte(0) == b'(' && self.lang.tag != "ML" && !self.fields {
                // `f()()`, `Function(source)()`: the CST records the inner call
                // and nothing else — the outer call, its target and its
                // arguments never reach the record.
                if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX")
                    && path.is_empty()
                    && value.starts_with("[\"c\",")
                {
                    self.pos += 1;
                    let mut args = String::new();
                    self.list(&mut args, b')', true);
                    continue;
                }
                // `dyn Fn(i32) -> Fut`, `where F: Fn(..) -> Self`, `Arc<dyn
                // Fn(..)>`: in Rust a group after a type context is a function
                // *type*. Read as a call it invented a callee called `Fn` on
                // every trait bound in the corpus.
                if self.lang.tag == "RS" && self.rust_type_group() {
                    self.pos += 1;
                    let mut args = String::new();
                    self.list(&mut args, b')', true);
                    continue;
                }
                // `Other(#[from] AnyhowError)`: a group whose first token is an
                // attribute declares the fields of an enum variant, it does not
                // call anything. Read as a call it invented a callee named after
                // the variant (7 corpus files).
                if self.lang.tag == "RS" && self.op_byte(1) == b'#' && self.op_byte(2) == b'[' {
                    self.pos += 1;
                    let mut args = String::new();
                    self.list(&mut args, b')', true);
                    continue;
                }
                // `Other(#[from] AnyhowError)`: a group whose first token is an
                // attribute declares the fields of an enum variant, it does not
                // call anything. Read as a call it invented a callee named after
                // the variant (7 corpus files).
                if self.lang.tag == "RS" && self.op_byte(1) == b'#' && self.op_byte(2) == b'[' {
                    self.pos += 1;
                    let mut args = String::new();
                    self.list(&mut args, b')', true);
                    continue;
                }
                // `(self.run)()`: parentheses around a Python name change nothing
                // about the call.
                if self.lang.tag == "PY" && path.is_empty() && self.pos == start {
                    if let Some((name, line)) = self.grouped_name() {
                        path = name;
                        if !path.starts_with('.') {
                            value.clear();
                        }
                        type_arg_line = Some(line);
                    }
                }
                let line = type_arg_line.take().unwrap_or(self.toks[self.pos].line);
                self.pos += 1;
                // `CFUNCTYPE(c_void_p, c_size_t)(addr)`: the value a
                // constructor built is applied, and an application has no
                // name, exactly like `f(x)(y)`. Glued to the class it was
                // `CFUNCTYPE().call` - a method no source spells, which the
                // CST never writes and the resolver would tie to any method
                // that happens to be named `call`.
                let applied = path.is_empty();
                let (receiver, mut target) = self.split_receiver(&value, &path);
                // `Foo<Int8>(x)`: the CST writes the type as the callee and an anonymous call,
                // so a bare name that carried type arguments names no call.
                if generic_callee && value.is_empty() && !path.is_empty() && !path.contains('.') {
                    target.clear();
                }
                if target.starts_with('.') {
                    if let Some(class) = constructed.take().filter(|_| !applied) {
                        target = format!("{class}(){target}");
                    }
                }
                constructed = capitalised(&target);
                let id = self.new_call(target, line);
                let mut args = String::new();
                self.list(&mut args, b')', true);
                value = format!("[\"c\",{id},{receiver},[{args}]]");
                path.clear();
                continue;
            }
            // `tag`...``: a tagged template literal in the JS/TS family is a
            // call to the tag with the template's interpolations as arguments.
            if matches!(self.lang.tag, "JS" | "TS" | "JSX" | "TSX")
                && self.tok(0).is_some_and(|t| t.kind == Kind::Str && self.src[t.start as usize] == b'`')
            {
                let (t_line, inner) = self.string_value();
                let applied = path.is_empty();
                let (receiver, mut target) = self.split_receiver(&value, &path);
                if target.starts_with('.') {
                    if let Some(class) = constructed.take().filter(|_| !applied) {
                        target = format!("{class}(){target}");
                    }
                }
                constructed = capitalised(&target);
                let id = self.new_call(target, t_line);
                let args = if inner == "0" { String::new() } else { inner };
                value = format!("[\"c\",{id},{receiver},[{args}]]");
                path.clear();
                continue;
            }
            // `ServletHandler().apply { ... }`: in Kotlin, a trailing `{ ... }`
            // after a chained member call is a lambda argument of that call,
            // not a separate map/block literal merged beside the receiver.
            if self.lang.tag == "KT"
                && self.op_byte(0) == b'{'
                && !value.is_empty()
                && path.starts_with('.')
            {
                let line = type_arg_line.take().unwrap_or(self.toks[self.pos].line);
                let (receiver, mut target) = self.split_receiver(&value, &path);
                if target.starts_with('.') {
                    if let Some(class) = constructed.take() {
                        target = format!("{class}(){target}");
                    }
                }
                constructed = capitalised(&target);
                let id = self.new_call(target, line);
                // `xs.map { … }.first()`: the step behind the lambda is read
                // from the call, not from the lambda.
                let args = self.display_value(b'}', "m");
                value = format!("[\"c\",{id},{receiver},[{args}]]");
                path.clear();
                continue;
            }
            break;
        }
        let _ = line;
        if !path.is_empty() && !path.starts_with('.') {
            value = names_form(&[path]);
        }
        out.push_str(&with_names(type_names, value));
    }

    /// Where the Java record pattern `Outer.Box<T>(…)` that starts at `at` ends.
    fn java_record_pattern_end(&self, mut at: usize) -> Option<usize> {
        self.toks.get(at).filter(|token| token.kind == Kind::Ident)?;
        at += 1;
        while self.op_byte_at(at) == b'.' && self.toks.get(at + 1).is_some_and(|token| token.kind == Kind::Ident) {
            at += 2;
        }
        if self.op_byte_at(at) == b'<' {
            at = self.skip_balanced(at, b"<", b">")?;
        }
        (self.op_byte_at(at) == b'(').then(|| self.skip_balanced(at, b"(", b")"))?
    }

    /// The names written in the C# type arguments between `from` and `to`, or
    /// in a Java record pattern.
    fn cs_type_names(&self, from: usize, to: usize) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for at in from..to {
            if self.toks[at].kind != Kind::Ident {
                continue;
            }
            let word = lexeme(self.src, &self.toks[at], self.lang);
            match names.last_mut() {
                Some(name) if matches!(self.op_byte_at(at - 1), b'.' | b':') => {
                    name.push('.');
                    name.push_str(&word);
                }
                _ => names.push(word),
            }
        }
        names
    }

    /// The token behind the C# name whose first word was just read, when the
    /// group that follows it is no argument list: `where (x > 0)` and
    /// `select (a, b)` are the words of a query, `x is Shape.Point(1, var y)`
    /// takes a value apart and `operator Name[](Path p)` declares.
    fn cs_uncalled_name(&self) -> Option<usize> {
        if self.pos < 2 {
            return None;
        }
        let text = |token: &Token| &self.src[token.start as usize..token.end as usize];
        let previous = &self.toks[self.pos - 2];
        let query = matches!(
            text(&self.toks[self.pos - 1]),
            b"where" | b"select" | b"orderby" | b"group" | b"by" | b"join" | b"on" | b"equals" | b"when"
        );
        if query && self.op_byte(0) == b'(' {
            // Two values in a row: only a word between them can join them.
            let joins = match previous.kind {
                Kind::Ident => {
                    !matches!(text(previous), b"return" | b"await" | b"throw" | b"in" | b"out" | b"ref" | b"else" | b"new")
                }
                Kind::Num | Kind::Str => true,
                _ => matches!(text(previous), b")" | b"]" | b"}"),
            };
            return joins.then_some(self.pos);
        }
        if previous.kind != Kind::Ident || !matches!(text(previous), b"is" | b"not" | b"case" | b"or" | b"and" | b"operator") {
            return None;
        }
        self.cs_type_end(self.pos - 1).filter(|&end| self.op_byte_at(end) == b'(')
    }

    fn split_receiver(&self, value: &str, path: &str) -> (String, String) {
        if path.is_empty() {
            return (if value.is_empty() { "0".into() } else { value.into() }, ".call".into());
        }
        if path.starts_with('.') {
            return (if value.is_empty() { "0".into() } else { value.into() }, path.into());
        }
        match path.rfind('.') {
            Some(dot) => {
                let mut receiver = String::from("[\"n\",");
                push_string(&mut receiver, &path[..dot]);
                receiver.push(']');
                (receiver, path.into())
            }
            None => ("0".into(), path.into()),
        }
    }
}

/// One name as itself, several as their merge.
fn names_form(names: &[String]) -> String {
    let mut out = String::new();
    for name in names {
        out.push_str(if out.is_empty() { "[\"n\"," } else { ",[\"n\"," });
        push_string(&mut out, name);
        out.push(']');
    }
    if names.len() > 1 {
        out = format!("[\"m\",[{out}]]");
    }
    out
}

/// `value` beside the names of the types it was given.
fn with_names(names: Vec<String>, value: String) -> String {
    if names.is_empty() {
        return value;
    }
    let names: Vec<String> = names.iter().map(|name| names_form(std::slice::from_ref(name))).collect();
    format!("[\"m\",[{},{}]]", names.join(","), if value.is_empty() { "0" } else { &value })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::langs::by_content;

    fn form(suffix: &str, body: &str) -> (String, Vec<String>) {
        let lang = by_content(suffix, body.as_bytes()).unwrap();
        let mut lexer = Lexer::new(body.as_bytes(), lang);
        let mut tokens = Vec::new();
        loop {
            let token = lexer.next();
            match token.kind {
                Kind::Eof => break,
                Kind::Newline => {}
                _ => tokens.push(token),
            }
        }
        let mut calls = Vec::new();
        let mut emit = Emit { src: body.as_bytes(), lang, toks: &tokens, pos: 0, calls: &mut calls, receiver: "", bodyless: false, fields: false, depth: 0 };
        let mut out = String::new();
        emit.mix(&mut out, 0);
        (out, calls.into_iter().map(|call| call.path).collect())
    }

    #[test]
    fn a_call_is_one_row_and_never_a_merge_of_its_own_callee() {
        // The failure this catches: the callee written twice, once as the call
        // and once as a name beside it, so one source call reads as a merge of
        // a call and a path. Counting the call rows against the call table is
        // the invariant — every shape below is one call per source call, nested
        // through the receiver, never emitted a second time as an operand.
        let shapes = [
            ("js", "a.b(c)"),
            ("js", "f()(g)"),
            ("js", "new Foo(x)"),
            ("js", "a.b().c(d)"),
            ("js", "console.log(a)(b)"),
            ("js", "f(a, g(b))"),
            ("js", "x.y.z(1)"),
            ("js", "a.b(c)(d)(e)"),
            ("py", "f(x).g(y)"),
            ("js", "f(...a)"),
            ("js", "f(function(){})"),
            ("rb", "system \"ls\""),
        ];
        for (suffix, body) in shapes {
            let (value, calls) = form(suffix, body);
            let rows = value.matches("[\"c\",").count();
            assert_eq!(
                rows,
                calls.len(),
                "{suffix} {body}: {rows} call rows for {} calls: {value}",
                calls.len()
            );
            for path in &calls {
                // A bare callee (no receiver) has no business also standing as
                // a value; a method's path stays in the call table.
                let mut as_name = String::from("[\"n\",");
                push_string(&mut as_name, path);
                as_name.push(']');
                assert!(
                    !path.contains('.') || !value.contains(&as_name),
                    "{suffix} {body}: callee {path} also rendered as a name: {value}"
                );
            }
        }
    }

    #[test]
    fn a_new_without_parentheses_is_still_a_call() {
        // `var fab = new Fab;` invokes a constructor with no arguments. The
        // grammar writes the call and the lexer dropped `new` as layout, so the
        // callee stood as a name the CST never wrote — 32 losses in the corpus.
        let (value, calls) = form("js", "var fab = new Fab;");
        assert!(value.contains(r#"["c""#), "`new Fab` is a constructor call: {value}");
        assert_eq!(calls, vec!["Fab".to_string()]);
        // `new.target` is a property, not a call, and a parenthesised callee is
        // read by the normal call path.
        assert_eq!(form("js", "new.target").1.len(), 0);
        assert_eq!(form("js", "new Foo()").1, vec!["Foo".to_string()]);
    }

    #[test]
    fn an_object_key_is_json_escaped_before_it_is_compared() {
        // The arrow pairing compares the key the object already wrote with a
        // key rebuilt from the source word. Rust's debug escaping is not JSON
        // escaping: a zero-width character becomes \\u{200b}, which no JSON
        // reader accepts, so the rebuilt key never matched and the real key was
        // dropped. The source spelling must survive as a JSON string.
        let (value, _) = form("js", "{ a\u{200b}b: v => x }");
        assert!(value.contains("a\u{200b}b"), "object key was dropped: {value}");
        let mut chars = value.chars();
        while let Some(ch) = chars.next() {
            if ch != '\\' {
                continue;
            }
            let escaped = chars.next().expect("a trailing backslash is not JSON");
            assert!(
                matches!(escaped, '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't' | 'u'),
                "invalid JSON escape \\\\{escaped} in {value}"
            );
        }
    }

    #[test]
    fn an_arrow_argument_stays_one_constant_and_a_match_arm_keeps_its_value() {
        // The c5e5996 rule, pinned so it cannot drift back: in the JS family an
        // arrow is one constant for the whole argument, because dropping only
        // the pattern left the parameter and the body standing as the argument.
        assert_eq!(form("js", "xs.map(s => s.name)").0, r#"["c",0,["n","xs"],[0]]"#);
        assert_eq!(form("js", "f(x => { return x; })").0, r#"["c",0,0,[0]]"#);
        assert_eq!(form("ts", "items.filter((x: T) => x.ok)").0, r#"["c",0,["n","items"],[0]]"#);
        // In Rust `=>` opens a match arm, not an arrow: the pattern is dropped
        // and the arm's expression is the value. Reading it as a constant cost
        // rust a hundred files when it was last tried.
        assert_eq!(
            form("rs", "match y { _ => a.b }").0,
            r#"["m",[["n","match"],["n","y"],["m",[["n","a.b"]]]]]"#
        );
    }


    #[test]
    fn an_object_method_is_a_constant() {
        // `{ set(v) { … } }`: the CST writes the method as one value, and the
        // lexer read the body into the object's merge.
        assert_eq!(form("js", "{ set(v) { v; } }").0, r#"["m",[0]]"#);
        assert_eq!(form("js", "{ get name() { return a; } }").0, r#"["m",[0]]"#);
        assert_eq!(form("js", r#"{ "a"() { return a; } }"#).0, r#"["m",[0]]"#);
        assert_eq!(form("js", r#"{ get "a"() { return a; } }"#).0, r#"["m",[0]]"#);
        assert_eq!(form("js", r#"{ *"a"() { return a; } }"#).0, r#"["m",[0]]"#);
        assert_eq!(form("js", "{ 1() { return a; } }").0, r#"["m",[0]]"#);
        assert_eq!(form("ts", "{ m<T extends R<A>>(x: T): R<A<B>, C<D>> { return g(x); } }").0, r#"["m",[0]]"#);
    }

    #[test]
    fn a_function_expression_is_a_constant() {
        // `f(function (st) { st; })`: the CST records the function expression
        // as one value, and reading `function` as a name made it a call whose
        // arguments were the parameter list.
        let (value, calls) = form("js", "f(function (st) { st; })");
        assert_eq!(value, r#"["c",0,0,[0]]"#);
        assert_eq!(calls, ["f"]);
        let (value, _) = form("js", "f(function st(x) { g(x); })");
        assert_eq!(value, r#"["c",0,0,[0]]"#);
        let (value, calls) = form("js", "f(function () { this.sign(); }.bind(this))");
        assert_eq!(value, r#"["c",0,0,[["c",1,0,[["n","self"]]]]]"#);
        assert_eq!(calls, ["f", ".bind"]);
    }

    #[test]
    fn a_constant_is_zero_and_a_name_is_a_path() {
        assert_eq!(form("py", "'x'").0, "0");
        assert_eq!(form("py", "a.b[1].c").0, r#"["n","a.b.c"]"#);
    }

    #[test]
    fn operators_and_format_strings_combine_values() {
        // A string with nothing interpolated is the constant it is: it used to
        // vanish from the sum while a lone string was already 0.
        assert_eq!(form("py", "'s ' + a + b").0, r#"["m",[0,["n","a"],["n","b"]]]"#);
        assert_eq!(form("py", "f'{a} {b.c}'").0, r#"["m",[["n","a"],["n","b.c"]]]"#);
        assert_eq!(form("js", "`x ${a}`").0, r#"["n","a"]"#);
    }

    #[test]
    fn a_call_keeps_its_receiver_and_keywords() {
        let (out, calls) = form("py", "a.b(x, shell=True).c(y)");
        assert_eq!(calls, ["a.b", ".c"]);
        assert_eq!(out, r#"["c",1,["c",0,["n","a"],[["n","x"],["k","shell",["n","True"]]]],[["n","y"]]]"#);
    }

    #[test]
    fn a_tuple_stays_element_by_element() {
        assert_eq!(form("py", "(a, 'k', b)").0, r#"["t",[["n","a"],0,["n","b"]]]"#);
    }

    #[test]
    fn calls_without_parentheses_are_calls() {
        let (out, calls) = form("rb", "system \"ls #{a}\"");
        assert_eq!(calls, ["system"]);
        assert_eq!(out, r#"["c",0,0,[["n","a"]]]"#);
        assert_eq!(form("hs", "f x y").1, ["f"]);
    }

    #[test]
    fn ts_call_type_arguments_are_skipped() {
        let (out, calls) = form("ts", r#"z.string().brand<"username">()"#);
        assert_eq!(calls, ["z.string", ".brand"]);
        assert_eq!(out, r#"["c",1,["c",0,["n","z"],[]],[]]"#);
        let (out, calls) = form("ts", "foo<Array<number>>(x)");
        assert_eq!(calls, ["foo"]);
        assert_eq!(out, r#"["c",0,0,[["n","x"]]]"#);
        let (out, calls) = form("ts", "a < b && c > (d)");
        assert!(calls.is_empty());
        assert_eq!(out, r#"["m",[["n","a"],["n","b"],["n","c"],["n","d"]]]"#);
    }

    #[test]
    fn a_turbofish_closes_where_its_angle_brackets_do() {
        // `>>` is one token to the tokenizer and two closers to a turbofish.
        // The skip used to run past it to the end of the statement, so the
        // arguments after `None::<Vec<Entry<T>>>` left the record.
        let (out, calls) = form("rs", "f(a, None::<Vec<Entry<T>>>, g(b))");
        assert_eq!(calls, ["f", "g"]);
        assert_eq!(out, r#"["c",0,0,[["n","a"],["n","None"],["c",1,0,[["n","b"]]]]]"#);
        let (out, calls) = form("rs", "x.collect::<Vec<Vec<u8>>>().len()");
        assert_eq!(calls, ["x.collect", ".len"]);
        assert_eq!(out, r#"["c",1,["c",0,["n","x"],[]],[]]"#);
        // `<<` opens two lists the same way, and the call behind them is read.
        let (out, calls) = form("rs", "size_of::<<T as Tr>::Out>() + n");
        assert_eq!(calls, ["size_of"]);
        assert_eq!(out, r#"["m",[["c",0,0,[]],["n","n"]]]"#);
        // A lone `>` still closes one list, and the path goes on behind it.
        assert_eq!(form("rs", "Option::<T>::None").0, r#"["n","Option.None"]"#);
    }

    #[test]
    fn js_parenthesized_callee_keeps_its_name() {
        let (out, calls) = form("js", "(operations[node.type])(node, initialScope)");
        assert_eq!(calls, ["operations"]);
        assert_eq!(out, r#"["c",0,0,[["n","node"],["n","initialScope"]]]"#);
    }

    #[test]
    fn applying_a_constructed_value_is_an_anonymous_call() {
        // `CFUNCTYPE(c_void_p)(addr)` applies the value the constructor built.
        // No method is named, so the call is `.call` like `f(x)(y)`; a member
        // called on the same value still carries the class that built it.
        let (out, calls) = form("py", "CFUNCTYPE(c_void_p, c_size_t)(addr)");
        assert_eq!(calls, ["CFUNCTYPE", ".call"]);
        assert_eq!(out, r#"["c",1,["c",0,0,[["n","c_void_p"],["n","c_size_t"]]],[["n","addr"]]]"#);
        assert_eq!(form("py", "f(x)(y)").1, ["f", ".call"]);
        assert_eq!(form("py", "Repo(db).find(key)").1, ["Repo", "Repo().find"]);
        assert_eq!(form("py", "Repo(db).call(key)").1, ["Repo", "Repo().call"]);
        assert_eq!(form("py", "Repo(db)(key).find(x)").1, ["Repo", ".call", ".find"]);
    }

    #[test]
    fn a_java_variable_named_var_keeps_its_members() {
        // `Var var = (Var) value; gen.push(var.ns.name.toString())`: `var` is a
        // reserved type name, not a keyword, so the receiver stays in the path.
        let (out, calls) = form("java", "gen.push(var.ns.name.toString())");
        assert_eq!(calls, ["gen.push", "var.ns.name.toString"]);
        assert!(out.contains(r#"["n","var.ns.name"]"#) || out.contains("var.ns.name"), "{out}");
    }

    #[test]
    fn sql_new_trigger_record_keeps_its_receiver() {
        let (out, _) = form("sql", "WHEN (NEW.b < 0 AND OLD.b <> NEW.a)");
        assert!(out.contains(r#"["n","new.b"]"#), "{out}");
        assert!(out.contains(r#"["n","new.a"]"#), "{out}");
    }

    #[test]
    fn zig_try_decl_literal_does_not_bind_try_as_receiver() {
        let (out, calls) = form("zig", r#"try .init("127.0.0.1")"#);
        assert_eq!(calls, ["init"]);
        assert_eq!(out, r#"["c",0,0,[0]]"#);

        let (ov, ocalls) = form("zig", "(try p.f()) orelse (try p.g())");
        assert!(!ocalls.iter().any(|c| c == "orelse"), "orelse must not be a callee: {ocalls:?} ({ov})");

        let (iv, _) = form("zig", "if (F != f80) (@as(rep_t, 1) << sig_bits) else 0");
        assert!(!iv.starts_with("[\"c\","), "if (cond) (expr) must not call (cond): {iv}");
    }

    #[test]
    fn pascal_operator_and_keyword_noise_do_not_emit_calls() {
        let (out, calls) = form("pas", "sig mod (sizeof(c) * 8) xor (mask div (2))");
        assert!(calls.is_empty(), "unexpected calls: {calls:?} ({out})");
        assert!(!out.contains(r#""mod""#) && !out.contains(r#""xor""#) && !out.contains(r#""div""#), "{out}");
    }

    #[test]
    fn pascal_equals_in_call_argument_is_comparison_not_keyword_arg() {
        let (out, _) = form("pas", "QueueCommand(NextCmd, DebuggerState = dsInternalPause)");
        assert!(!out.contains(r#"["k","#), "Pascal = in call args must not emit k(...): {out}");
        assert!(out.contains(r#""debuggerstate""#) && out.contains(r#""dsinternalpause""#), "{out}");
    }
}
